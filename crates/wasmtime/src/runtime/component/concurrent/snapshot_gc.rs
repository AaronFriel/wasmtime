//! The garbage collected heap of a waiting instance, written down.
//!
//! The heap itself is never copied. What is written is the objects which the
//! globals, the tables and the open host calls can reach, field by field, and a
//! restore makes them again with the collector's own allocator. So there is no
//! header, free list or reference count in a snapshot to believe, and garbage
//! (cycles too) is left behind.
//!
//! A function is named by its core instance and its index there, a component
//! handle held as an `externref` by its place in the handle table. No address
//! is written. Any other host reference refuses the snapshot.
//!
//! Cost: `O(objects + bytes)` of the live heap both ways, plus `O(functions)`
//! to name functions.

use super::*;
use crate::component::func::gc_get_or_box_table_handle;
use crate::error::Context;
use crate::prelude::*;
use crate::runtime::gc::RootedGcRefImpl as _;
use crate::runtime::store::{Asyncness, InstanceId, StoreOpaque};
use crate::runtime::vm::component::ComponentHandleRef;
use crate::runtime::vm::{self, SendSyncPtr, TableElementType, VMFuncRef, VMGcRef};
use crate::{ExternRef, OwnedRooted, RootScope, StructRef};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr::NonNull;
use serde_derive::{Deserialize, Serialize};
use wasmtime_environ::component::TypeResourceTableIndex;
use wasmtime_environ::{
    Collector, EngineOrModuleTypeIndex, FuncIndex, GcLayout, PassiveElemIndex, TypeIndex,
    VMSharedTypeIndex, WasmCompositeInnerType, WasmHeapTopType, WasmHeapType, WasmRefType,
    WasmStorageType, WasmSubType, WasmValType, packed_option::ReservedValue,
};

/// What the live part of the heap holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct SnapshotGc {
    pub(super) objects: Vec<Object>,
    /// Every global which holds a reference, in instance order.
    pub(super) globals: Vec<Ref>,
    /// Every table of garbage collected references, in instance order.
    pub(super) tables: Vec<Vec<Ref>>,
}

/// A type, by a core instance of the component and an index in its module.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Name {
    pub(super) instance: u32,
    pub(super) ty: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Object {
    Struct {
        ty: Name,
        fields: Vec<Field>,
    },
    Array {
        ty: Name,
        elems: Elems,
    },
    /// An `externref` which stands for a component handle. `live` is false once
    /// the handle it stood for is gone.
    Handle {
        part: u32,
        ty: Option<u32>,
        index: u32,
        live: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Field {
    Bytes(Vec<u8>),
    Ref(Ref),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Elems {
    Bytes(Vec<u8>),
    Refs(Vec<Ref>),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Ref {
    Null,
    I31(u32),
    Object(u32),
    Func { instance: u32, func: u32 },
}

fn damaged<T>(what: &str) -> Result<T> {
    bail!("the snapshot is damaged: {what}")
}

fn width(ty: &WasmStorageType) -> Option<usize> {
    Some(match ty {
        WasmStorageType::I8 => 1,
        WasmStorageType::I16 => 2,
        WasmStorageType::Val(WasmValType::I32 | WasmValType::F32) => 4,
        WasmStorageType::Val(WasmValType::I64 | WasmValType::F64) => 8,
        WasmStorageType::Val(WasmValType::V128) => 16,
        WasmStorageType::Val(WasmValType::Ref(_)) => return None,
    })
}

/// The collector whose heap this writes down.
fn check_collector(store: &StoreOpaque) -> Result<()> {
    if store.engine().tunables().collector != Some(Collector::DeferredReferenceCounting) {
        bail!("not now: only the reference counting collector's heap is carried");
    }
    Ok(())
}

/// A type's definition and layout.
type Shape = Arc<(Arc<WasmSubType>, GcLayout)>;

/// Asks the engine's registry once a type, as it is behind a lock.
#[derive(Default)]
struct Shapes(BTreeMap<u32, Shape>);

impl Shapes {
    fn get(&mut self, store: &StoreOpaque, ty: VMSharedTypeIndex) -> Option<Shape> {
        if let Some(shape) = self.0.get(&ty.bits()) {
            return Some(shape.clone());
        }
        let signatures = store.engine().signatures();
        let shape = Arc::new((signatures.borrow(ty)?, signatures.layout(ty)?));
        self.0.insert(ty.bits(), shape.clone());
        Some(shape)
    }
}

/// The core instances of the store, and what is named by them.
struct Names {
    ids: Vec<InstanceId>,
    /// The engine's type to the first name it has.
    types: BTreeMap<u32, Name>,
    funcs: BTreeMap<usize, (u32, u32)>,
}

impl Names {
    fn shared(store: &StoreOpaque, ids: &[InstanceId], name: Name) -> Option<VMSharedTypeIndex> {
        let instance = store.instance(*ids.get(name.instance as usize)?);
        let types = &instance.env_module().types;
        if name.ty as usize >= types.len() {
            return None;
        }
        match types[TypeIndex::from_u32(name.ty)] {
            EngineOrModuleTypeIndex::Engine(t) => Some(t),
            EngineOrModuleTypeIndex::Module(t) => Some(instance.engine_type_index(t)),
            EngineOrModuleTypeIndex::RecGroup(_) => None,
        }
    }

    fn new(store: &mut StoreOpaque) -> Self {
        let ids = store.core_instance_ids();
        let mut types = BTreeMap::new();
        let mut funcs = BTreeMap::new();
        for (at, id) in ids.iter().enumerate() {
            let module = store.instance(*id).env_module().clone();
            for ty in 0..module.types.len() as u32 {
                let name = Name {
                    instance: at as u32,
                    ty,
                };
                if let Some(shared) = Self::shared(store, &ids, name) {
                    types.entry(shared.bits()).or_insert(name);
                }
            }
            for (index, func) in module.functions.iter() {
                if func.func_ref.is_reserved_value() {
                    continue;
                }
                if let Some(ptr) = func_ref(store, *id, index) {
                    funcs
                        .entry(ptr.as_ptr() as usize)
                        .or_insert((at as u32, index.as_u32()));
                }
            }
        }
        Names { ids, types, funcs }
    }

    fn func(&self, ptr: Option<NonNull<VMFuncRef>>) -> Result<Ref> {
        let Some(ptr) = ptr else { return Ok(Ref::Null) };
        match self.funcs.get(&(ptr.as_ptr() as usize)) {
            Some(&(instance, func)) => Ok(Ref::Func { instance, func }),
            None => bail!("not now: it holds a function which has no name"),
        }
    }
}

fn func_ref(
    store: &mut StoreOpaque,
    id: InstanceId,
    index: FuncIndex,
) -> Option<NonNull<VMFuncRef>> {
    let (_, registry, instance) = store.optional_gc_store_and_registry_and_instance_mut(id);
    instance.get_func_ref(registry, index)
}

/// The reference globals of one instance: index among the defined ones, type.
fn ref_globals(
    store: &StoreOpaque,
    id: InstanceId,
) -> Vec<(wasmtime_environ::DefinedGlobalIndex, WasmRefType)> {
    let instance = store.instance(id);
    let module = instance.env_module();
    let mut all = Vec::new();
    for at in 0..module.num_defined_globals() {
        let at = wasmtime_environ::DefinedGlobalIndex::from_u32(at as u32);
        if let WasmValType::Ref(mut ty) = module.globals[module.global_index(at)].wasm_ty {
            if let WasmHeapType::ConcreteFunc(t)
            | WasmHeapType::ConcreteArray(t)
            | WasmHeapType::ConcreteStruct(t) = &mut ty.heap_type
                && let EngineOrModuleTypeIndex::Module(m) = *t
            {
                *t = EngineOrModuleTypeIndex::Engine(instance.engine_type_index(m));
            }
            all.push((at, ty));
        }
    }
    all
}

/// Passive segments hold objects made at instantiation which nothing else
/// reaches, so a filled one is not carried.
fn passive_refs(store: &mut StoreOpaque, id: InstanceId) -> Result<()> {
    let module = store.instance(id).env_module().clone();
    for (index, (ty, _)) in module.passive_elements.iter() {
        if !ty.is_vmgcref_type() {
            continue;
        }
        let segment = store
            .instance_mut(id)
            .passive_element_segment(PassiveElemIndex::from_u32(index.as_u32()));
        if !segment.is_empty() {
            bail!("not now: it holds a segment of references");
        }
    }
    Ok(())
}

struct Walk<'a> {
    names: &'a Names,
    shapes: Shapes,
    ids: BTreeMap<u32, u32>,
    queue: VecDeque<VMGcRef>,
}

impl Walk<'_> {
    fn gc(&mut self, r: Option<&VMGcRef>) -> Result<Ref> {
        let Some(r) = r else { return Ok(Ref::Null) };
        if r.is_i31() {
            return Ok(Ref::I31(r.as_raw_u32()));
        }
        let next = self.ids.len() as u32;
        let id = *self.ids.entry(r.heap_index()?.get()).or_insert(next);
        if id == next {
            self.queue.push_back(r.unchecked_copy());
        }
        Ok(Ref::Object(id))
    }

    fn raw(&mut self, store: &StoreOpaque, top: WasmHeapTopType, raw: u32) -> Result<Ref> {
        match top {
            WasmHeapTopType::Any | WasmHeapTopType::Extern => {
                self.gc(VMGcRef::from_raw_u32(raw).as_ref())
            }
            WasmHeapTopType::Func => {
                let Some(id) = vm::FuncRefTableId::from_raw(raw) else {
                    return Ok(Ref::Null);
                };
                let f = store.require_gc_store()?.func_ref_table.get_untyped(id)?;
                self.names.func(f.map(|f| f.as_non_null()))
            }
            WasmHeapTopType::Exn | WasmHeapTopType::Cont if raw == 0 => Ok(Ref::Null),
            WasmHeapTopType::Exn | WasmHeapTopType::Cont => {
                bail!("not now: it holds an exception")
            }
        }
    }
}

/// Writes down what the globals, the tables and `calls` (the result structs of
/// open host calls) reach. Returns the object each of `calls` is.
pub(super) fn capture(
    store: &mut StoreOpaque,
    instance: Instance,
    ci: RuntimeComponentInstanceIndex,
    calls: &[OwnedRooted<StructRef>],
) -> Result<(SnapshotGc, Vec<u32>)> {
    let mut snapshot = SnapshotGc::default();
    if calls.len() > 1 << 20 {
        bail!("not now: too many calls");
    }
    if store.optional_gc_store().is_some() {
        check_collector(store)?;
    }
    let names = Names::new(store);
    let mut walk = Walk {
        names: &names,
        shapes: Shapes::default(),
        ids: BTreeMap::new(),
        queue: VecDeque::new(),
    };

    let mut ref_count = 0;
    for &id in &names.ids {
        passive_refs(store, id)?;
        for (at, ty) in ref_globals(store, id) {
            ref_count += 1;
            let def = store.instance(id).global_ptr(at);
            // SAFETY: the type says which member of the definition is used.
            let value = match ty.heap_type.top() {
                WasmHeapTopType::Func => names.func(unsafe { def.as_ref().get_func_ref() })?,
                _ => walk.gc(unsafe { def.as_ref().as_gc_ref() })?,
            };
            snapshot.globals.push(value);
        }
        for at in 0..store.instance(id).env_module().num_defined_tables() {
            let at = wasmtime_environ::DefinedTableIndex::from_u32(at as u32);
            let table = store.instance_mut(id).get_defined_table_mut(at);
            if table.element_type() != TableElementType::GcRef {
                continue;
            }
            let entries = table
                .gc_refs_mut()
                .iter()
                .map(|r| walk.gc(r.as_ref()))
                .collect::<Result<Vec<_>>>()?;
            snapshot.tables.push(entries);
        }
    }
    let mut all_refs = 0;
    let mut globals = Vec::new();
    store.for_each_global(|_, g| globals.push(g));
    for g in globals {
        if g._ty(store).content().is_ref() {
            all_refs += 1;
        }
    }
    if all_refs != ref_count {
        bail!("not now: a global of the host holds a reference");
    }

    let mut roots = Vec::new();
    for call in calls {
        let r = call.get_gc_ref(store).map(|r| r.unchecked_copy());
        match walk.gc(r.as_ref())? {
            Ref::Object(i) => roots.push(i),
            _ => bail!("not now: a host call's result has no place"),
        }
    }

    // Breadth first, so that an object's number is the order it is read in.
    while let Some(r) = walk.queue.pop_front() {
        let object = read(store, instance, ci, &mut walk, &r)?;
        snapshot.objects.push(object);
    }
    Ok((snapshot, roots))
}

fn read(
    store: &mut StoreOpaque,
    instance: Instance,
    ci: RuntimeComponentInstanceIndex,
    walk: &mut Walk<'_>,
    r: &VMGcRef,
) -> Result<Object> {
    let gc = store.require_gc_store()?;
    let header = gc.header(r)?;
    let Some(shared) = header.ty() else {
        let Some(ext) = r.as_externref(&**gc.gc_heap.get()) else {
            bail!("not now: it holds a host reference");
        };
        let Some(handle) = gc
            .externref_host_data(ext)?
            .downcast_ref::<ComponentHandleRef>()
        else {
            bail!("not now: it holds a host reference");
        };
        let handle = *handle;
        let ty = handle.ty.map(|t| t.as_u32());
        let of = match handle.ty {
            Some(t) => Some(instance.resource_handle_table_instance(store, t)),
            None => handle.runtime_instance,
        };
        if handle.instance_id != Some(instance.id()) || handle.store_id != store.id() {
            bail!("not now: a handle of another instance");
        }
        if of != Some(ci) {
            bail!("not now: a handle of another part");
        }
        let live = match handle.ty {
            Some(t) => instance.resource_handle_generation(store, t, handle.index),
            None => instance.handle_table_generation(store, ci, handle.index),
        }
        .is_ok_and(|g| g == handle.generation);
        return Ok(Object::Handle {
            part: ci.as_u32(),
            ty,
            index: handle.index,
            live,
        });
    };
    let Some(&name) = walk.names.types.get(&shared.bits()) else {
        bail!("not now: it holds an object of a type no module of it has");
    };
    let Some(shape) = walk.shapes.get(store, shared) else {
        bail!("not now: an unknown type");
    };
    match (&shape.0.composite_type.inner, &shape.1) {
        (WasmCompositeInnerType::Struct(s), GcLayout::Struct(l)) => {
            let mut fields = Vec::new();
            for (field, at) in s.fields.iter().zip(l.fields.iter()) {
                let data = store.require_gc_store()?.gc_object_data(r)?;
                fields.push(match (&field.element_type, width(&field.element_type)) {
                    (_, Some(n)) => Field::Bytes(data.slice(at.offset, n as u32)?.to_vec()),
                    (WasmStorageType::Val(WasmValType::Ref(t)), None) => {
                        let raw = data.read_u32(at.offset)?;
                        Field::Ref(walk.raw(store, t.heap_type.top(), raw)?)
                    }
                    _ => bail!("not now: an unknown field"),
                });
            }
            Ok(Object::Struct { ty: name, fields })
        }
        (WasmCompositeInnerType::Array(a), GcLayout::Array(l)) => {
            let gc = store.require_gc_store()?;
            let len = gc.array_len(r.as_arrayref_unchecked())?;
            let data = gc.gc_object_data(r)?;
            let elems = match (&a.0.element_type, width(&a.0.element_type)) {
                (_, Some(n)) => Elems::Bytes(
                    data.slice(l.base_size, len.checked_mul(n as u32).context("overflow")?)?
                        .to_vec(),
                ),
                (WasmStorageType::Val(WasmValType::Ref(t)), None) => {
                    let raws = (0..len)
                        .map(|i| data.read_u32(l.base_size + i * l.elem_size))
                        .collect::<Result<Vec<_>>>()?;
                    let top = t.heap_type.top();
                    Elems::Refs(
                        raws.into_iter()
                            .map(|raw| walk.raw(store, top, raw))
                            .collect::<Result<Vec<_>>>()?,
                    )
                }
                _ => bail!("not now: an unknown element"),
            };
            Ok(Object::Array { ty: name, elems })
        }
        _ => bail!("not now: it holds an exception"),
    }
}

/// What a value may be checked against.
struct Checker<'a, 'b> {
    store: &'a mut StoreOpaque,
    names: &'b Names,
    objects: &'b [Object],
    shared: Vec<Option<VMSharedTypeIndex>>,
    shapes: Shapes,
}

impl Checker<'_, '_> {
    fn func(&mut self, instance: u32, func: u32) -> Result<NonNull<VMFuncRef>> {
        let Some(&id) = self.names.ids.get(instance as usize) else {
            return damaged("a function's instance");
        };
        let module = self.store.instance(id).env_module();
        if func as usize >= module.functions.len() {
            return damaged("a function");
        }
        let index = FuncIndex::from_u32(func);
        if module.functions[index].func_ref.is_reserved_value() {
            return damaged("a function");
        }
        match func_ref(self.store, id, index) {
            Some(f) => Ok(f),
            None => damaged("a function"),
        }
    }

    fn concrete(t: EngineOrModuleTypeIndex) -> Result<VMSharedTypeIndex> {
        match t {
            EngineOrModuleTypeIndex::Engine(t) => Ok(t),
            _ => damaged("a type"),
        }
    }

    /// Whether `r` may be stored where the module says `ty`.
    fn fits(&mut self, r: Ref, ty: &WasmRefType) -> Result<()> {
        use WasmHeapType as H;
        let heap = ty.heap_type;
        let top = heap.top();
        let ok = match r {
            Ref::Null => ty.nullable,
            Ref::I31(v) => {
                v & 1 == 1
                    && match top {
                        WasmHeapTopType::Any => matches!(heap, H::Any | H::Eq | H::I31),
                        WasmHeapTopType::Extern => matches!(heap, H::Extern),
                        _ => false,
                    }
            }
            Ref::Func { instance, func } => {
                let f = self.func(instance, func)?;
                match heap {
                    H::Func => true,
                    H::ConcreteFunc(want) => {
                        // SAFETY: a function of this store.
                        let have = unsafe { f.as_ref().type_index };
                        let want = Self::concrete(want)?;
                        self.store.engine().signatures().is_subtype(have, want)
                    }
                    _ => false,
                }
            }
            Ref::Object(i) => {
                let Some(object) = self.objects.get(i as usize) else {
                    return damaged("a reference outside the heap");
                };
                let have = self.shared[i as usize];
                match top {
                    WasmHeapTopType::Extern => matches!(heap, H::Extern),
                    WasmHeapTopType::Any => match (heap, object) {
                        (H::Any, _) => true,
                        (H::Eq, Object::Struct { .. } | Object::Array { .. }) => true,
                        (H::Struct, Object::Struct { .. }) => true,
                        (H::Array, Object::Array { .. }) => true,
                        (H::ConcreteStruct(want), Object::Struct { .. })
                        | (H::ConcreteArray(want), Object::Array { .. }) => {
                            let want = Self::concrete(want)?;
                            have.is_some_and(|have| {
                                self.store.engine().signatures().is_subtype(have, want)
                            })
                        }
                        _ => false,
                    },
                    _ => false,
                }
            }
        };
        if !ok {
            return damaged("a reference of the wrong type");
        }
        Ok(())
    }

    fn shape(&mut self, i: usize) -> Result<Shape> {
        match self.shared[i].and_then(|ty| self.shapes.get(self.store, ty)) {
            Some(shape) => Ok(shape),
            None => damaged("an object's type"),
        }
    }
}

/// How long an array is, by what is written of it.
fn length(elems: &Elems, ty: &WasmStorageType) -> Result<u32> {
    let n = match (elems, width(ty)) {
        (Elems::Bytes(b), Some(w)) if b.len() % w == 0 => b.len() / w,
        (Elems::Refs(r), None) => r.len(),
        _ => return damaged("an array"),
    };
    match u32::try_from(n) {
        Ok(n) => Ok(n),
        Err(_) => damaged("an array"),
    }
}

/// Everything in `gc` is checked against this instance's modules and handles,
/// before anything is changed. `slot` says whether the handle table of `ci`
/// will hold, at an index, a handle of a resource type (or a waitable).
pub(super) fn check(
    store: &mut StoreOpaque,
    ci: RuntimeComponentInstanceIndex,
    resource_tables: usize,
    gc: &SnapshotGc,
    calls: &[u32],
    slot: &dyn Fn(Option<u32>, u32) -> bool,
) -> Result<()> {
    if gc.objects.len() > 1 << 24 {
        return damaged("too many objects");
    }
    if !gc.objects.is_empty() {
        check_collector(store)?;
    }
    let names = Names::new(store);
    let shared = gc
        .objects
        .iter()
        .map(|o| match o {
            Object::Struct { ty, .. } | Object::Array { ty, .. } => {
                Names::shared(store, &names.ids, *ty)
            }
            Object::Handle { .. } => None,
        })
        .collect();
    let mut c = Checker {
        store,
        names: &names,
        objects: &gc.objects,
        shared,
        shapes: Shapes::default(),
    };
    for (i, object) in gc.objects.iter().enumerate() {
        match object {
            Object::Struct { fields, .. } => {
                let shape = c.shape(i)?;
                let (WasmCompositeInnerType::Struct(s), GcLayout::Struct(l)) =
                    (&shape.0.composite_type.inner, &shape.1)
                else {
                    return damaged("not a structure");
                };
                if fields.len() != s.fields.len() || l.is_exception {
                    return damaged("a structure's fields");
                }
                for (value, field) in fields.iter().zip(s.fields.iter()) {
                    match (value, &field.element_type, width(&field.element_type)) {
                        (Field::Bytes(b), _, Some(n)) if b.len() == n => {}
                        (Field::Ref(r), WasmStorageType::Val(WasmValType::Ref(t)), None) => {
                            c.fits(*r, t)?
                        }
                        _ => return damaged("a field"),
                    }
                }
            }
            Object::Array { elems, .. } => {
                let shape = c.shape(i)?;
                let (WasmCompositeInnerType::Array(a), GcLayout::Array(l)) =
                    (&shape.0.composite_type.inner, &shape.1)
                else {
                    return damaged("not an array");
                };
                let n = length(elems, &a.0.element_type)?;
                if l.layout(n).is_none() {
                    return damaged("an array too long");
                }
                if let (Elems::Refs(refs), WasmStorageType::Val(WasmValType::Ref(t))) =
                    (elems, &a.0.element_type)
                {
                    for r in refs {
                        c.fits(*r, t)?;
                    }
                }
            }
            Object::Handle {
                part,
                ty,
                index,
                live,
            } => {
                if *part != ci.as_u32()
                    || ty.is_some_and(|t| t as usize >= resource_tables)
                    || (*live && !slot(*ty, *index))
                {
                    return damaged("a handle");
                }
            }
        }
    }

    let mut globals = gc.globals.iter();
    let mut tables = gc.tables.iter();
    for &id in &names.ids {
        passive_refs(c.store, id)?;
        for (_, ty) in ref_globals(c.store, id) {
            let Some(&value) = globals.next() else {
                return damaged("a global is missing");
            };
            c.fits(value, &ty)?;
        }
        for at in 0..c.store.instance(id).env_module().num_defined_tables() {
            let at = wasmtime_environ::DefinedTableIndex::from_u32(at as u32);
            let instance = c.store.instance(id);
            let table = instance.get_defined_table(at);
            if table.element_type() != TableElementType::GcRef {
                continue;
            }
            let module = instance.env_module();
            let mut ty = module.tables[module.table_index(at)].ref_type;
            if let WasmHeapType::ConcreteArray(t) | WasmHeapType::ConcreteStruct(t) =
                &mut ty.heap_type
                && let EngineOrModuleTypeIndex::Module(m) = *t
            {
                *t = EngineOrModuleTypeIndex::Engine(instance.engine_type_index(m));
            }
            let size = table.size();
            let Some(entries) = tables.next() else {
                return damaged("a table is missing");
            };
            if entries.len() != size {
                return damaged("a table's size");
            }
            for &value in entries {
                c.fits(value, &ty)?;
            }
        }
    }
    if globals.next().is_some() || tables.next().is_some() {
        return damaged("more globals or tables than there are");
    }
    // Two calls may answer into one struct, as a guest may ask them to.
    for &i in calls {
        let ok = matches!(gc.objects.get(i as usize), Some(Object::Struct { fields, .. }) if !fields.is_empty());
        if !ok {
            return damaged("a host call's result");
        }
    }
    Ok(())
}

/// Allocates, growing the heap as the store's limiter allows. Nothing is
/// collected meanwhile, for no object here is finished yet.
fn allocate<R>(
    store: &mut StoreOpaque,
    limiter: &mut Option<crate::runtime::store::StoreResourceLimiter<'_>>,
    mut alloc: impl FnMut(&mut vm::GcStore) -> Result<Result<R, u64>>,
) -> Result<R> {
    for _ in 0..64 {
        match alloc(store.require_gc_store_mut()?)? {
            Ok(r) => return Ok(r),
            Err(n) => vm::assert_ready(store.grow_gc_heap(limiter.as_mut(), n, Asyncness::No))?,
        }
    }
    bail!("the garbage collected heap cannot be made big enough")
}

/// Makes the objects again and points the globals and tables at them. The
/// handle tables must have been filled. Returns a root for each of `calls`.
/// [`check`] must have passed.
pub(super) fn restore<T: 'static>(
    mut store: StoreContextMut<'_, T>,
    instance: Instance,
    ci: RuntimeComponentInstanceIndex,
    gc: &SnapshotGc,
    calls: &[u32],
) -> Result<Vec<OwnedRooted<StructRef>>> {
    let names = Names::new(store.0);
    if !gc.objects.is_empty() {
        let (mut limiter, opaque) = store.0.resource_limiter_and_store_opaque();
        vm::assert_ready(opaque.ensure_gc_store(limiter.as_mut()))?;
    }

    // One reference to each object is held here until everything points at
    // what it should. Handles first: making one may collect.
    let mut made: Vec<Option<VMGcRef>> = gc.objects.iter().map(|_| None).collect();
    for (i, object) in gc.objects.iter().enumerate() {
        let Object::Handle {
            ty, index, live, ..
        } = *object
        else {
            continue;
        };
        let mut scope = RootScope::new(store.as_context_mut());
        let ty = ty.map(TypeResourceTableIndex::from_u32);
        let rooted = if live {
            let part = match ty {
                Some(t) => instance.resource_handle_table_instance(scope.as_context_mut().0, t),
                None => ci,
            };
            match gc_get_or_box_table_handle(&mut scope, instance, part, ty, index)? {
                crate::component::func::LoweredGcVal::Extern(r) => r,
                _ => bail!("a handle which is no externref"),
            }
        } else {
            let store_id = scope.as_context_mut().0.id();
            ExternRef::new(
                &mut scope,
                ComponentHandleRef {
                    store_id,
                    instance_id: Some(instance.id()),
                    runtime_instance: ty.is_none().then_some(ci),
                    ty,
                    index,
                    generation: u64::MAX,
                },
            )?
        };
        let store = scope.as_context_mut().0;
        let r = rooted
            .get_gc_ref(store)
            .context("the handle was not rooted")?
            .unchecked_copy();
        made[i] = Some(store.require_gc_store_mut()?.clone_gc_ref(&r));
    }

    let (mut limiter, store_opaque) = store.0.resource_limiter_and_store_opaque();
    let store = store_opaque;
    let mut shapes = Shapes::default();
    let mut shared = Vec::new();
    for (i, object) in gc.objects.iter().enumerate() {
        let name = match object {
            Object::Struct { ty, .. } | Object::Array { ty, .. } => *ty,
            Object::Handle { .. } => {
                shared.push(None);
                continue;
            }
        };
        let ty = Names::shared(store, &names.ids, name).context("a type")?;
        let shape = shapes.get(store, ty).context("a type")?;
        let r = match (object, &shape.0.composite_type.inner, &shape.1) {
            (Object::Struct { .. }, _, GcLayout::Struct(l)) => {
                let r: VMGcRef = allocate(store, &mut limiter, |gc| {
                    Ok(gc.alloc_uninit_struct(ty, l)?.map(|r| r.into()))
                })?;
                r
            }
            (Object::Array { elems, .. }, WasmCompositeInnerType::Array(a), GcLayout::Array(l)) => {
                let len = length(elems, &a.0.element_type)?;
                allocate(store, &mut limiter, |gc| {
                    Ok(gc.alloc_uninit_array(ty, len, l)?.map(|r| r.into()))
                })?
            }
            _ => bail!("an object of another kind"),
        };
        made[i] = Some(r);
        shared.push(Some(shape));
    }

    // The raw form of a reference as a field or a global keeps it, with the
    // count of its object raised.
    fn raw(
        store: &mut StoreOpaque,
        names: &Names,
        made: &[Option<VMGcRef>],
        top: WasmHeapTopType,
        r: Ref,
    ) -> Result<u32> {
        Ok(match r {
            Ref::Null if matches!(top, WasmHeapTopType::Func) => intern(store, None)?,
            Ref::Null => 0,
            Ref::I31(v) => v,
            Ref::Object(i) => {
                let r = made[i as usize].as_ref().context("an object")?;
                store.require_gc_store_mut()?.clone_gc_ref(r).as_raw_u32()
            }
            Ref::Func { instance, func } => {
                let f = func_ref(
                    store,
                    names.ids[instance as usize],
                    FuncIndex::from_u32(func),
                )
                .context("a function")?;
                intern(store, Some(f))?
            }
        })
    }
    fn intern(store: &mut StoreOpaque, f: Option<NonNull<VMFuncRef>>) -> Result<u32> {
        let table = &mut store.require_gc_store_mut()?.func_ref_table;
        // SAFETY: a function of this store, which outlives its heap.
        Ok(unsafe { table.intern(f.map(SendSyncPtr::new))? }.into_raw())
    }

    for (i, object) in gc.objects.iter().enumerate() {
        let Some(shape) = &shared[i] else {
            continue;
        };
        let me = made[i].as_ref().context("an object")?.unchecked_copy();
        match (object, &shape.0.composite_type.inner, &shape.1) {
            (
                Object::Struct { fields, .. },
                WasmCompositeInnerType::Struct(s),
                GcLayout::Struct(l),
            ) => {
                for ((value, field), at) in fields.iter().zip(s.fields.iter()).zip(l.fields.iter())
                {
                    match (value, &field.element_type) {
                        (Field::Bytes(b), _) => store
                            .require_gc_store_mut()?
                            .gc_object_data_mut(&me)?
                            .copy_from_slice(at.offset, b)?,
                        (Field::Ref(r), WasmStorageType::Val(WasmValType::Ref(t))) => {
                            let v = raw(store, &names, &made, t.heap_type.top(), *r)?;
                            store
                                .require_gc_store_mut()?
                                .gc_object_data_mut(&me)?
                                .write_u32(at.offset, v)?;
                        }
                        _ => bail!("a field"),
                    }
                }
            }
            (Object::Array { elems, .. }, WasmCompositeInnerType::Array(a), GcLayout::Array(l)) => {
                match (elems, &a.0.element_type) {
                    (Elems::Bytes(b), _) => store
                        .require_gc_store_mut()?
                        .gc_object_data_mut(&me)?
                        .copy_from_slice(l.base_size, b)?,
                    (Elems::Refs(refs), WasmStorageType::Val(WasmValType::Ref(t))) => {
                        for (n, r) in refs.iter().enumerate() {
                            let v = raw(store, &names, &made, t.heap_type.top(), *r)?;
                            store
                                .require_gc_store_mut()?
                                .gc_object_data_mut(&me)?
                                .write_u32(l.base_size + n as u32 * l.elem_size, v)?;
                        }
                    }
                    _ => bail!("an array"),
                }
            }
            _ => bail!("an object of another kind"),
        }
    }

    let mut globals = gc.globals.iter();
    let mut tables = gc.tables.iter();
    let value = |r: Ref, made: &[Option<VMGcRef>]| match r {
        Ref::Object(i) => made[i as usize].as_ref().map(|r| r.unchecked_copy()),
        Ref::I31(v) => VMGcRef::from_raw_u32(v),
        _ => None,
    };
    for &id in &names.ids {
        for (at, ty) in ref_globals(store, id) {
            let r = *globals.next().context("a global")?;
            let mut def = store.instance(id).global_ptr(at);
            if matches!(ty.heap_type.top(), WasmHeapTopType::Func) {
                let f = match r {
                    Ref::Func { instance, func } => func_ref(
                        store,
                        names.ids[instance as usize],
                        FuncIndex::from_u32(func),
                    ),
                    _ => None,
                };
                // SAFETY: the type says which member of the definition is used.
                unsafe { def.as_mut().set_func_ref(f) };
            } else {
                // SAFETY: as above.
                unsafe { def.as_mut().write_gc_ref(store, value(r, &made).as_ref())? };
            }
        }
        for at in 0..store.instance(id).env_module().num_defined_tables() {
            let at = wasmtime_environ::DefinedTableIndex::from_u32(at as u32);
            if store.instance(id).get_defined_table(at).element_type() != TableElementType::GcRef {
                continue;
            }
            let entries = tables.next().context("a table")?;
            for (n, r) in entries.iter().enumerate() {
                let new = value(*r, &made);
                let (heap, _, instance) = store.optional_gc_store_and_registry_and_instance_mut(id);
                let slot = &mut instance.get_defined_table_mut(at).gc_refs_mut()[n];
                vm::GcStore::write_gc_ref_optional_store(heap, slot, new.as_ref())?;
            }
        }
    }

    let mut roots = Vec::new();
    for &i in calls {
        let r = made[i as usize].as_ref().context("an object")?.as_raw_u32();
        roots.push(crate::component::func::gc_root_struct_ref(store, r)?);
    }
    for r in made.into_iter().flatten() {
        store.require_gc_store_mut()?.drop_gc_ref(r);
    }
    Ok(roots)
}
