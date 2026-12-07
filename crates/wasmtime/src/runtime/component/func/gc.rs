//! Helper utilities for lifting and lowering Component Model `gc`-ABI values.

use crate::component::Instance;
use crate::component::func::{LiftContext, LowerContext};
use crate::prelude::*;
#[cfg(feature = "gc")]
use crate::runtime::vm::{GcStore, VMGcRef};
#[cfg(feature = "gc")]
use crate::store::{AutoAssertNoGc, StoreOpaque};
#[cfg(feature = "gc")]
use crate::{
    AnyRef, ArrayRef, ArrayRefPre, ArrayType, AsContextMut, ExternRef, FieldType,
    Mutability, RootScope, Rooted, StorageType, StoreContextMut, StructRef, StructRefPre,
    StructType,
};
use crate::{Engine, ValRaw};
use core::mem::MaybeUninit;
use wasmtime_environ::component::{ComponentTypes, InterfaceType, OptionsIndex};
#[cfg(feature = "gc")]
use wasmtime_environ::component::StringEncoding;
#[cfg(feature = "gc")]
use wasmtime_environ::{VMGcKind, WasmHeapType};
use wasmtime_environ::{WasmStorageType, WasmValType};

/// Maximum number of flat core Wasm results in the `gc` canonical ABI (`#773`).
pub(crate) const MAX_FLAT_GC_RESULTS: usize = 16;

/// Computes the flat core Wasm value count for `ty` under the `gc` canonical
/// ABI (`#773` `flatten_type`), returning `None` if adding to `acc` exceeds
/// `max`.
#[allow(dead_code)]
pub(crate) fn gc_flat_count(
    types: &ComponentTypes,
    ty: &InterfaceType,
    max: usize,
) -> Option<usize> {
    let mut count = 0usize;
    gc_flat_count_into(types, ty, max, &mut count)?;
    Some(count)
}

/// Computes the total flat core Wasm value count for `tys` under the `gc`
/// canonical ABI (`#773` `flatten_types`), returning `None` if it exceeds `max`.
#[cfg_attr(not(feature = "gc"), allow(dead_code))]
pub(crate) fn gc_flat_count_list(
    types: &ComponentTypes,
    tys: &[InterfaceType],
    max: usize,
) -> Option<usize> {
    let mut count = 0usize;
    for ty in tys {
        gc_flat_count_into(types, ty, max, &mut count)?;
    }
    Some(count)
}

fn gc_flat_count_into(
    types: &ComponentTypes,
    ty: &InterfaceType,
    max: usize,
    acc: &mut usize,
) -> Option<()> {
    let mut bump = |n: usize| -> Option<()> {
        *acc = acc.checked_add(n)?;
        if *acc > max { None } else { Some(()) }
    };
    match ty {
        InterfaceType::Bool
        | InterfaceType::S8
        | InterfaceType::U8
        | InterfaceType::S16
        | InterfaceType::U16
        | InterfaceType::S32
        | InterfaceType::U32
        | InterfaceType::S64
        | InterfaceType::U64
        | InterfaceType::Float32
        | InterfaceType::Float64
        | InterfaceType::Char
        | InterfaceType::String
        | InterfaceType::List(_)
        | InterfaceType::FixedLengthList(_)
        | InterfaceType::Map(_)
        | InterfaceType::Variant(_)
        | InterfaceType::Enum(_)
        | InterfaceType::Option(_)
        | InterfaceType::Result(_)
        | InterfaceType::Flags(_)
        | InterfaceType::Own(_)
        | InterfaceType::Borrow(_)
        | InterfaceType::Future(_)
        | InterfaceType::Stream(_)
        | InterfaceType::ErrorContext(_) => bump(1),
        InterfaceType::Record(i) => {
            for field in types[*i].fields.iter() {
                gc_flat_count_into(types, &field.ty, max, acc)?;
            }
            Some(())
        }
        InterfaceType::Tuple(i) => {
            for ty in types[*i].types.iter() {
                gc_flat_count_into(types, ty, max, acc)?;
            }
            Some(())
        }
    }
}

/// Detects whether `core_tys` uses transitional `wasmparser 0.264.0` boxed
/// `record`/`tuple` arguments (1 `(ref struct)` per product) rather than
/// `#773` flattened fields.
#[cfg(feature = "gc")]
#[cfg_attr(not(feature = "gc"), allow(dead_code))]
pub(crate) fn is_legacy_boxed_products(
    types: &ComponentTypes,
    engine: &Engine,
    tys: &[InterfaceType],
    core_tys: &[WasmValType],
) -> bool {
    let flat = gc_flat_count_list(types, tys, usize::MAX);
    if flat != Some(core_tys.len()) {
        return true;
    }
    if tys.len() == 1 && core_tys.len() == 1 {
        if let InterfaceType::Tuple(_) | InterfaceType::Record(_) = tys[0] {
            if let WasmValType::Ref(r) = core_tys[0] {
                if let Ok(struct_ty) = struct_type_from_heap(engine, &r.heap_type) {
                    if struct_ty.registered_type().rec_group_shared_indices().len() == 1 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[cfg(not(feature = "gc"))]
#[cfg_attr(not(feature = "gc"), allow(dead_code))]
pub(crate) fn is_legacy_boxed_products(
    _types: &ComponentTypes,
    _engine: &Engine,
    _tys: &[InterfaceType],
    _core_tys: &[WasmValType],
) -> bool {
    false
}

#[cfg(feature = "gc")]
fn interface_singleton_chain_depth(types: &ComponentTypes, mut ty: InterfaceType) -> usize {
    let mut depth = 0;
    loop {
        match ty {
            InterfaceType::Record(ri) if types[ri].fields.len() == 1 => {
                depth += 1;
                ty = types[ri].fields[0].ty;
            }
            InterfaceType::Tuple(ti) if types[ti].types.len() == 1 => {
                depth += 1;
                ty = types[ti].types[0];
            }
            _ => break,
        }
    }
    depth
}

#[cfg(feature = "gc")]
fn core_singleton_struct_depth(engine: &Engine, mut st: StructType) -> usize {
    let mut depth = 0;
    loop {
        let fields = &st.registered_type().unwrap_struct().fields;
        if fields.len() != 1 {
            break;
        }
        depth += 1;
        match fields[0].element_type {
            WasmStorageType::Val(WasmValType::Ref(r)) => {
                match struct_type_from_heap(engine, &r.heap_type) {
                    Ok(next) => st = next,
                    Err(_) => break,
                }
            }
            _ => break,
        }
    }
    depth
}

/// Detects whether GC parameters overflow `max_flat` and are therefore boxed
/// into a single `#773` `$params` tuple struct at `core_params[0]`.
#[cfg(feature = "gc")]
pub(crate) fn is_gc_overflow_params(
    types: &ComponentTypes,
    engine: &Engine,
    tys: &[InterfaceType],
    core_params: &[WasmValType],
    max_flat: usize,
) -> bool {
    if core_params.len() != 1 {
        return false;
    }
    if tys.len() > 1 {
        return true;
    }
    if tys.len() == 1 && gc_flat_count_list(types, tys, max_flat).is_none() {
        if let WasmValType::Ref(r) = core_params[0] {
            if let Ok(st) = struct_type_from_heap(engine, &r.heap_type) {
                return core_singleton_struct_depth(engine, st)
                    > interface_singleton_chain_depth(types, tys[0]);
            }
        }
    }
    false
}

#[cfg(not(feature = "gc"))]
#[allow(dead_code)]
pub(crate) fn is_gc_overflow_params(
    _types: &ComponentTypes,
    _engine: &Engine,
    _tys: &[InterfaceType],
    _core_params: &[WasmValType],
    _max_flat: usize,
) -> bool {
    false
}

/// Scalar or raw GC reference read directly from `&GcStore` during lifting.
#[cfg(feature = "gc")]
#[derive(Debug)]
pub(crate) enum GcStorageRead {
    I8(u8),
    I16(u16),
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
    Ref(Option<VMGcRef>),
}

/// Opaque storage value passed into `Lift::gc_lift_storage` (including from
/// `component-macro`-generated code).
#[doc(hidden)]
pub struct GcLiftStorage {
    #[cfg(feature = "gc")]
    inner: GcStorageRead,
    #[cfg(not(feature = "gc"))]
    _unused: (),
}

impl GcLiftStorage {
    #[cfg(feature = "gc")]
    pub(crate) fn from_read(inner: GcStorageRead) -> Self {
        Self { inner }
    }

    pub fn from_flat_raw(core_ty: &WasmValType, raw: ValRaw) -> Result<Self> {
        #[cfg(feature = "gc")]
        {
            let inner = match core_ty {
                WasmValType::I32 => GcStorageRead::I32(raw.get_i32()),
                WasmValType::I64 => GcStorageRead::I64(raw.get_i64()),
                WasmValType::F32 => GcStorageRead::F32(raw.get_f32()),
                WasmValType::F64 => GcStorageRead::F64(raw.get_f64()),
                WasmValType::Ref(r) => {
                    let raw_u32 = match r.heap_type.top() {
                        wasmtime_environ::WasmHeapTopType::Extern => raw.get_externref(),
                        _ => raw.get_anyref(),
                    };
                    GcStorageRead::Ref(VMGcRef::from_raw_u32(raw_u32))
                }
                WasmValType::V128 => bail!("unexpected v128 in GC ABI"),
            };
            Ok(Self { inner })
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = (core_ty, raw);
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    #[cfg_attr(not(feature = "gc"), allow(dead_code))]
pub(crate) fn from_raw_anyref(raw: ValRaw) -> Result<Self> {
        #[cfg(feature = "gc")]
        {
            Ok(Self {
                inner: GcStorageRead::Ref(VMGcRef::from_raw_u32(raw.get_anyref())),
            })
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = raw;
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    pub fn as_u32(&self) -> Result<u32> {
        #[cfg(feature = "gc")]
        {
            match &self.inner {
                GcStorageRead::I8(b) => Ok(u32::from(*b)),
                GcStorageRead::I16(s) => Ok(u32::from(*s)),
                GcStorageRead::I32(w) => Ok(*w as u32),
                other => bail!("expected integer GC storage value, got {other:?}"),
            }
        }
        #[cfg(not(feature = "gc"))]
        bail!("GC canonical ABI requires the `gc` crate feature")
    }

    pub(crate) fn as_i64(&self) -> Result<i64> {
        #[cfg(feature = "gc")]
        {
            match &self.inner {
                GcStorageRead::I64(v) => Ok(*v),
                other => bail!("expected i64 GC storage value, got {other:?}"),
            }
        }
        #[cfg(not(feature = "gc"))]
        bail!("GC canonical ABI requires the `gc` crate feature")
    }

    pub(crate) fn as_f32_bits(&self) -> Result<u32> {
        #[cfg(feature = "gc")]
        {
            match &self.inner {
                GcStorageRead::F32(v) => Ok(*v),
                other => bail!("expected f32 GC storage value, got {other:?}"),
            }
        }
        #[cfg(not(feature = "gc"))]
        bail!("GC canonical ABI requires the `gc` crate feature")
    }

    pub(crate) fn as_f64_bits(&self) -> Result<u64> {
        #[cfg(feature = "gc")]
        {
            match &self.inner {
                GcStorageRead::F64(v) => Ok(*v),
                other => bail!("expected f64 GC storage value, got {other:?}"),
            }
        }
        #[cfg(not(feature = "gc"))]
        bail!("GC canonical ABI requires the `gc` crate feature")
    }

    #[cfg(feature = "gc")]
    pub(crate) fn is_ref(&self) -> bool {
        matches!(self.inner, GcStorageRead::Ref(_))
    }

    #[cfg(feature = "gc")]
    pub(crate) fn into_opt_gc_ref(self) -> Result<Option<VMGcRef>> {
        match self.inner {
            GcStorageRead::Ref(r) => Ok(r),
            other => bail!("expected GC ref, got {other:?}"),
        }
    }

    #[cfg(feature = "gc")]
    pub(crate) fn into_gc_ref(self, what: &str) -> Result<VMGcRef> {
        match self.inner {
            GcStorageRead::Ref(Some(r)) => Ok(r),
            GcStorageRead::Ref(None) => bail!("null GC reference for {what}"),
            other => bail!("expected GC ref for {what}, got {other:?}"),
        }
    }

    /// Reads all fields of a GC `struct` as `GcLiftStorage` entries (used by
    /// `#[derive(Lift)]` for `record` and by tuples).
    pub fn read_struct_fields(
        self,
        cx: &mut LiftContext<'_>,
        expected_fields: usize,
    ) -> Result<Vec<GcLiftStorage>> {
        #[cfg(feature = "gc")]
        {
            let gc_ref = self.into_gc_ref("struct")?;
            let gc_store = cx.gc_store()?;
            ensure!(
                !gc_ref.is_i31() && gc_store.kind(&gc_ref)?.matches(VMGcKind::StructRef),
                "expected structref"
            );
            let ty_idx = gc_store
                .header(&gc_ref)?
                .ty()
                .ok_or_else(|| format_err!("missing concrete struct type"))?;
            let struct_ty = StructType::from_shared_type_index(cx.engine(), ty_idx)
                .ok_or_else(|| format_err!("invalid struct type index"))?;
            let layout = struct_ty
                .registered_type()
                .layout()
                .ok_or_else(|| format_err!("missing struct layout"))?
                .unwrap_struct();
            let wasm_fields = &struct_ty.registered_type().unwrap_struct().fields;
            ensure!(
                wasm_fields.len() == expected_fields,
                "struct field count {} does not match expected {expected_fields}",
                wasm_fields.len()
            );
            let mut out = Vec::with_capacity(expected_fields);
            for (wf, lf) in wasm_fields.iter().zip(layout.fields.iter()) {
                out.push(GcLiftStorage::from_read(gc_read_storage_val(
                    gc_store,
                    &gc_ref,
                    &wf.element_type,
                    lf.offset,
                )?));
            }
            Ok(out)
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = (cx, expected_fields);
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    /// Reads discriminant and optional payload field of a GC `variant` (used by
    /// `#[derive(Lift)]` for `variant`, and by `Option`/`Result`).
    pub fn read_variant(self, cx: &mut LiftContext<'_>) -> Result<(u32, Option<GcLiftStorage>)> {
        #[cfg(feature = "gc")]
        {
            match self.inner {
                GcStorageRead::I8(b) => Ok((u32::from(b), None)),
                GcStorageRead::I16(s) => Ok((u32::from(s), None)),
                GcStorageRead::I32(w) => Ok((w as u32, None)),
                GcStorageRead::Ref(opt_ref) => {
                    let gc_ref =
                        opt_ref.ok_or_else(|| format_err!("null GC reference for variant"))?;
                    let gc_store = cx.gc_store()?;
                    ensure!(
                        !gc_ref.is_i31() && gc_store.kind(&gc_ref)?.matches(VMGcKind::StructRef),
                        "expected structref for variant"
                    );
                    let ty_idx = gc_store
                        .header(&gc_ref)?
                        .ty()
                        .ok_or_else(|| format_err!("missing concrete struct type"))?;
                    let actual_ty = StructType::from_shared_type_index(cx.engine(), ty_idx)
                        .ok_or_else(|| format_err!("invalid struct type index"))?;
                    let layout = actual_ty
                        .registered_type()
                        .layout()
                        .ok_or_else(|| format_err!("missing variant struct layout"))?
                        .unwrap_struct();
                    let fields = &actual_ty.registered_type().unwrap_struct().fields;
                    ensure!(
                        !fields.is_empty(),
                        "variant GC struct must have discriminant field"
                    );
                    let disc = GcLiftStorage::from_read(gc_read_storage_val(
                        gc_store,
                        &gc_ref,
                        &fields[0].element_type,
                        layout.fields[0].offset,
                    )?)
                    .as_u32()?;
                    let indices = actual_ty.registered_type().rec_group_shared_indices();
                    let expected_idx = usize::try_from(disc)
                        .ok()
                        .and_then(|d| d.checked_add(1))
                        .and_then(|idx| indices.get(idx))
                        .ok_or_else(|| {
                            format_err!(
                                "variant discriminant {disc} out of range for GC rec group"
                            )
                        })?;
                    ensure!(
                        *expected_idx == ty_idx,
                        "GC variant ref_test failed: runtime type {ty_idx:?} != expected case {disc} type {expected_idx:?}"
                    );
                    let payload = if fields.len() >= 2 {
                        Some(GcLiftStorage::from_read(gc_read_storage_val(
                            gc_store,
                            &gc_ref,
                            &fields[1].element_type,
                            layout.fields[1].offset,
                        )?))
                    } else {
                        None
                    };
                    Ok((disc, payload))
                }
                other => bail!("unexpected variant GC storage {other:?}"),
            }
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = cx;
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }
}

/// A lowered GC-ABI value held rooted in a `RootScope` until all allocations
/// for the call complete.
#[cfg(feature = "gc")]
pub(crate) enum LoweredGcVal {
    Raw(ValRaw),
    Any(Rooted<AnyRef>),
    Extern(Rooted<ExternRef>),
}

#[cfg(feature = "gc")]
impl LoweredGcVal {
    pub(crate) fn to_core_val(&self, storage_ty: &WasmStorageType) -> Result<crate::Val> {
        Ok(match (self, storage_ty) {
            (LoweredGcVal::Raw(r), WasmStorageType::I8 | WasmStorageType::I16)
            | (LoweredGcVal::Raw(r), WasmStorageType::Val(WasmValType::I32)) => {
                crate::Val::I32(r.get_i32())
            }
            (LoweredGcVal::Raw(r), WasmStorageType::Val(WasmValType::I64)) => {
                crate::Val::I64(r.get_i64())
            }
            (LoweredGcVal::Raw(r), WasmStorageType::Val(WasmValType::F32)) => {
                crate::Val::F32(r.get_f32())
            }
            (LoweredGcVal::Raw(r), WasmStorageType::Val(WasmValType::F64)) => {
                crate::Val::F64(r.get_f64())
            }
            (LoweredGcVal::Any(r), WasmStorageType::Val(WasmValType::Ref(_))) => {
                crate::Val::AnyRef(Some((*r).into()))
            }
            (LoweredGcVal::Extern(r), WasmStorageType::Val(WasmValType::Ref(_))) => {
                crate::Val::ExternRef(Some((*r).into()))
            }
            (_, other) => bail!("incompatible GC storage type `{other}` for lowered value"),
        })
    }
}

/// Opaque wrapper around [`LoweredGcVal`] exposed to `#[derive(Lower)]`.
#[doc(hidden)]
pub struct GcLowered {
    #[cfg(feature = "gc")]
    pub(crate) inner: LoweredGcVal,
    #[cfg(not(feature = "gc"))]
    _unused: (),
}

impl GcLowered {
    pub fn raw(raw: ValRaw) -> Self {
        #[cfg(feature = "gc")]
        {
            Self {
                inner: LoweredGcVal::Raw(raw),
            }
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = raw;
            unreachable!()
        }
    }

    #[cfg(feature = "gc")]
    pub(crate) fn any(r: Rooted<AnyRef>) -> Self {
        Self {
            inner: LoweredGcVal::Any(r),
        }
    }

    #[cfg(feature = "gc")]
    pub(crate) fn from_inner(inner: LoweredGcVal) -> Self {
        Self { inner }
    }
}

/// Rooted lowering context passed through `Lower::gc_*` methods.
#[doc(hidden)]
pub struct GcLowerContext<'a, 'b, T: 'static> {
    #[cfg(feature = "gc")]
    pub(crate) scope: RootScope<StoreContextMut<'a, T>>,
    #[cfg(not(feature = "gc"))]
    _marker: core::marker::PhantomData<(&'a mut T, &'b ())>,
    #[cfg(feature = "gc")]
    pub(crate) engine: Engine,
    pub types: &'b ComponentTypes,
    #[cfg(feature = "gc")]
    pub(crate) encoding: StringEncoding,
    #[cfg_attr(not(feature = "gc"), allow(dead_code))]
    pub(crate) instance: Instance,
    #[cfg_attr(not(feature = "gc"), allow(dead_code))]
    pub(crate) options: OptionsIndex,
}

impl<'a, 'b, T: 'static> GcLowerContext<'a, 'b, T> {
    #[cfg_attr(not(feature = "gc"), allow(dead_code))]
    pub(crate) fn run_with_lower_context(
        cx: &'b mut LowerContext<'a, T>,
        f: impl FnOnce(&mut GcLowerContext<'_, 'b, T>) -> Result<Vec<GcLowered>>,
        dst: &mut [MaybeUninit<ValRaw>],
    ) -> Result<()> {
        #[cfg(feature = "gc")]
        {
            cx.ensure_gc_store()?;
            let engine = cx.engine().clone();
            let encoding = cx.options().string_encoding;
            let types = cx.types;
            let instance = cx.instance_handle();
            let options = cx.options_index();
            let scope = RootScope::new(cx.store.as_context_mut());
            let mut gcx = GcLowerContext {
                scope,
                engine,
                types,
                encoding,
                instance,
                options,
            };
            let lowered = f(&mut gcx)?;
            let mut no_gc = AutoAssertNoGc::new(gcx.scope.as_context_mut().0);
            for (val, slot) in lowered.iter().zip(dst.iter_mut()) {
                let raw = match &val.inner {
                    LoweredGcVal::Raw(r) => *r,
                    LoweredGcVal::Any(r) => ValRaw::anyref(r._to_raw(&mut no_gc)?),
                    LoweredGcVal::Extern(r) => ValRaw::externref(r._to_raw(&mut no_gc)?),
                };
                slot.write(raw);
            }
            Ok(())
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = (cx, f, dst);
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    pub fn alloc_struct(
        &mut self,
        target: &WasmStorageType,
        expected_fields: usize,
        build: impl FnOnce(&mut Self, &[WasmStorageType]) -> Result<Vec<GcLowered>>,
    ) -> Result<GcLowered> {
        #[cfg(feature = "gc")]
        {
            let WasmStorageType::Val(WasmValType::Ref(r)) = target else {
                bail!("expected struct ref target, got `{target}`");
            };
            let struct_ty = struct_type_from_heap(&self.engine, &r.heap_type)?;
            let field_tys: Vec<WasmStorageType> = struct_ty
                .registered_type()
                .unwrap_struct()
                .fields
                .iter()
                .map(|f| f.element_type)
                .collect();
            ensure!(
                field_tys.len() == expected_fields,
                "struct field count {} != {expected_fields}",
                field_tys.len()
            );
            let lowered = build(self, &field_tys)?;
            let mut core_vals = Vec::with_capacity(lowered.len());
            for (lv, ft) in lowered.iter().zip(field_tys.iter()) {
                core_vals.push(lv.inner.to_core_val(ft)?);
            }
            let pre = StructRefPre::_new(self.scope.as_context_mut().0, struct_ty);
            let s = StructRef::new(&mut self.scope, &pre, &core_vals)?;
            Ok(GcLowered::any(s.to_anyref()))
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = (target, expected_fields, build);
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    pub fn alloc_variant(
        &mut self,
        target: &WasmStorageType,
        disc: u32,
        build_payload: impl FnOnce(&mut Self, &WasmStorageType) -> Result<Option<GcLowered>>,
    ) -> Result<GcLowered> {
        #[cfg(feature = "gc")]
        {
            match target {
                WasmStorageType::I8
                | WasmStorageType::I16
                | WasmStorageType::Val(WasmValType::I32) => Ok(GcLowered::raw(ValRaw::u32(disc))),
                WasmStorageType::Val(WasmValType::Ref(r)) => {
                    let base_ty = struct_type_from_heap(&self.engine, &r.heap_type)?;
                    if base_ty.registered_type().rec_group_shared_indices().len() <= 1
                        && base_ty.fields().len() == 0
                    {
                        bail!("variant GC representation requires component-model#773 wasm-tools");
                    }
                    let case_ty = gc_variant_case_struct_type(&self.engine, &base_ty, disc)?;
                    let field_tys: Vec<WasmStorageType> = case_ty
                        .registered_type()
                        .unwrap_struct()
                        .fields
                        .iter()
                        .map(|f| f.element_type)
                        .collect();
                    let mut core_vals = Vec::with_capacity(field_tys.len());
                    core_vals.push(crate::Val::I32(disc as i32));
                    if field_tys.len() >= 2 {
                        let payload = build_payload(self, &field_tys[1])?
                            .ok_or_else(|| format_err!("expected payload for variant case {disc}"))?;
                        core_vals.push(payload.inner.to_core_val(&field_tys[1])?);
                    }
                    let pre = StructRefPre::_new(self.scope.as_context_mut().0, case_ty);
                    let s = StructRef::new(&mut self.scope, &pre, &core_vals)?;
                    Ok(GcLowered::any(s.to_anyref()))
                }
                other => bail!("unexpected target `{other}` for variant"),
            }
        }
        #[cfg(not(feature = "gc"))]
        {
            let _ = (target, disc, build_payload);
            bail!("GC canonical ABI requires the `gc` crate feature")
        }
    }

    #[cfg(all(feature = "gc", feature = "component-model-async"))]
    pub(crate) fn lower_val(
        &mut self,
        val: &crate::component::Val,
        ty: InterfaceType,
        target: &WasmStorageType,
    ) -> Result<GcLowered> {
        let mut val_ctx = crate::component::values::GcValLowerCtx {
            scope: &mut self.scope,
            engine: &self.engine,
            types: self.types,
            encoding: self.encoding,
            instance: self.instance,
            options: self.options,
        };
        let lv = val.lower_gc_storage(&mut val_ctx, ty, target)?;
        Ok(GcLowered::from_inner(lv))
    }

    #[cfg(all(feature = "gc", feature = "component-model-async"))]
    pub(crate) fn write_struct_field0(
        cx: &mut LowerContext<'a, T>,
        out_struct: &crate::OwnedRooted<StructRef>,
        build: impl FnOnce(&mut GcLowerContext<'_, '_, T>, &WasmStorageType) -> Result<GcLowered>,
    ) -> Result<()> {
        cx.ensure_gc_store()?;
        let engine = cx.engine().clone();
        let encoding = cx.options().string_encoding;
        let types = cx.types;
        let instance = cx.instance_handle();
        let options = cx.options_index();
        let field0_ty = {
            let struct_ty = out_struct.ty(&cx.store)?;
            let fields = &struct_ty.registered_type().unwrap_struct().fields;
            ensure!(
                fields.len() == 1,
                "expected 1-field gc_async_results_type struct, got {}",
                fields.len()
            );
            fields[0].element_type
        };
        let scope = RootScope::new(cx.store.as_context_mut());
        let mut gcx = GcLowerContext {
            scope,
            engine,
            types,
            encoding,
            instance,
            options,
        };
        let lowered = build(&mut gcx, &field0_ty)?;
        let core_val = lowered.inner.to_core_val(&field0_ty)?;
        out_struct.set_field(&mut gcx.scope, 0, core_val)
    }

    #[cfg(feature = "gc")]
    pub(crate) fn lower_with_temp_context<R>(
        &mut self,
        f: impl FnOnce(&mut LowerContext<'_, T>) -> Result<R>,
    ) -> Result<R> {
        let mut lower =
            LowerContext::new_without_realloc(self.scope.as_context_mut(), self.options, self.instance);
        f(&mut lower)
    }

    #[cfg(feature = "gc")]
    pub(crate) fn box_resource_handle(
        &mut self,
        ty: wasmtime_environ::component::TypeResourceTableIndex,
        index: u32,
    ) -> Result<GcLowered> {
        Ok(GcLowered::from_inner(gc_box_resource_handle(
            &mut self.scope,
            self.instance,
            ty,
            index,
        )?))
    }
}

#[cfg(feature = "gc")]
fn gc_get_or_box_table_handle<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    instance: Instance,
    runtime_instance: wasmtime_environ::component::RuntimeComponentInstanceIndex,
    ty: Option<wasmtime_environ::component::TypeResourceTableIndex>,
    index: u32,
) -> Result<LoweredGcVal> {
    if let Some(existing) =
        instance.get_cached_handle_ref(scope.as_context_mut().0, runtime_instance, index)?
    {
        return Ok(LoweredGcVal::Extern(existing.to_rooted(&mut *scope)));
    }
    let store_id = scope.as_context_mut().0.id();
    let generation = {
        let store_opaque = scope.as_context_mut().0;
        if let Some(ty) = ty {
            instance.resource_handle_generation(store_opaque, ty, index)?
        } else {
            instance.handle_table_generation(store_opaque, runtime_instance, index)?
        }
    };
    let handle_ref = crate::runtime::vm::component::ComponentHandleRef {
        store_id,
        instance_id: Some(instance.id()),
        runtime_instance: if ty.is_some() {
            None
        } else {
            Some(runtime_instance)
        },
        ty,
        index,
        generation,
    };
    let ext = ExternRef::new(&mut *scope, handle_ref)?;
    let owned = ext.to_owned_rooted(&mut *scope)?;
    instance.set_cached_handle_ref(
        scope.as_context_mut().0,
        runtime_instance,
        index,
        generation,
        owned,
    )?;
    Ok(LoweredGcVal::Extern(ext))
}

#[cfg(feature = "gc")]
pub(crate) fn gc_box_resource_handle<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    instance: Instance,
    ty: wasmtime_environ::component::TypeResourceTableIndex,
    index: u32,
) -> Result<LoweredGcVal> {
    let runtime_instance = instance.resource_handle_table_instance(scope.as_context_mut().0, ty);
    match gc_get_or_box_table_handle(scope, instance, runtime_instance, Some(ty), index) {
        Ok(val) => Ok(val),
        Err(e) => {
            let _ = instance.resource_drop(scope.as_context_mut().0, ty, index);
            Err(e)
        }
    }
}

#[cfg(feature = "gc")]
pub(crate) fn gc_resource_table_index(
    ty: InterfaceType,
) -> Result<wasmtime_environ::component::TypeResourceTableIndex> {
    match ty {
        InterfaceType::Own(t) | InterfaceType::Borrow(t) => Ok(t),
        _ => bail!("expected `own` or `borrow` resource type"),
    }
}

#[cfg(feature = "gc")]
pub(crate) fn gc_unbox_resource_handle(
    cx: &mut LiftContext<'_>,
    ty: wasmtime_environ::component::TypeResourceTableIndex,
    gc_ref: &VMGcRef,
) -> Result<u32> {
    ensure!(!gc_ref.is_i31(), "expected externref resource handle");
    let store_id = cx.store_id();
    let instance = cx.instance_handle();
    let handle_ref = {
        let gc_store = cx.gc_store()?;
        let Some(ext) = gc_ref.as_externref(&**gc_store.gc_heap.get()) else {
            bail!("expected externref resource handle");
        };
        let host_data = gc_store.externref_host_data(ext)?;
        *host_data
            .downcast_ref::<crate::runtime::vm::component::ComponentHandleRef>()
            .ok_or_else(|| format_err!("externref is not a component resource handle"))?
    };
    ensure!(
        handle_ref.store_id == store_id,
        "resource handle belongs to a different store"
    );
    ensure!(
        handle_ref.instance_id == Some(instance.id()),
        "resource handle belongs to a different component instance"
    );
    ensure!(
        handle_ref.ty == Some(ty),
        "resource handle belongs to a different resource type"
    );
    let live_gen = cx.component_handle_generation(ty, handle_ref.index)?;
    ensure!(
        live_gen == handle_ref.generation,
        "stale or dropped resource handle"
    );
    Ok(handle_ref.index)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_box_async_handle<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    instance: Instance,
    runtime_instance: wasmtime_environ::component::RuntimeComponentInstanceIndex,
    index: u32,
) -> Result<LoweredGcVal> {
    gc_get_or_box_table_handle(scope, instance, runtime_instance, None, index)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_unbox_async_handle(
    cx: &mut LiftContext<'_>,
    runtime_instance: wasmtime_environ::component::RuntimeComponentInstanceIndex,
    gc_ref: &VMGcRef,
) -> Result<u32> {
    ensure!(!gc_ref.is_i31(), "expected externref handle");
    let store_id = cx.store_id();
    let instance = cx.instance_handle();
    let handle_ref = {
        let gc_store = cx.gc_store()?;
        let Some(ext) = gc_ref.as_externref(&**gc_store.gc_heap.get()) else {
            bail!("expected externref handle");
        };
        let host_data = gc_store.externref_host_data(ext)?;
        *host_data
            .downcast_ref::<crate::runtime::vm::component::ComponentHandleRef>()
            .ok_or_else(|| format_err!("externref is not a component handle"))?
    };
    ensure!(
        handle_ref.store_id == store_id,
        "handle belongs to a different store"
    );
    ensure!(
        handle_ref.instance_id == Some(instance.id()),
        "handle belongs to a different component instance"
    );
    ensure!(
        handle_ref.ty.is_none(),
        "resource handle cannot be used as an async handle"
    );
    ensure!(
        handle_ref.runtime_instance == Some(runtime_instance),
        "handle belongs to a different component sub-instance"
    );
    let live_gen = cx.async_handle_generation(runtime_instance, handle_ref.index)?;
    ensure!(
        live_gen == handle_ref.generation,
        "stale or dropped handle"
    );
    Ok(handle_ref.index)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_async_table_instance(
    types: &ComponentTypes,
    ty: InterfaceType,
) -> Result<wasmtime_environ::component::RuntimeComponentInstanceIndex> {
    match ty {
        InterfaceType::Stream(t) => Ok(types[t].instance),
        InterfaceType::Future(t) => Ok(types[t].instance),
        InterfaceType::ErrorContext(t) => Ok(types[t].instance),
        _ => bail!("expected `stream`, `future`, or `error-context` type"),
    }
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_lower_async_handle_storage<T: 'static>(
    cx: &mut GcLowerContext<'_, '_, T>,
    ty: InterfaceType,
    target: &WasmStorageType,
    to_index: impl FnOnce(&mut LowerContext<'_, T>) -> Result<u32>,
) -> Result<GcLowered> {
    match target {
        WasmStorageType::Val(WasmValType::I32) => {
            let idx = cx.lower_with_temp_context(to_index)?;
            Ok(GcLowered::raw(ValRaw::u32(idx)))
        }
        WasmStorageType::Val(WasmValType::Ref(_)) => {
            let runtime_instance = gc_async_table_instance(cx.types, ty)?;
            let idx = cx.lower_with_temp_context(to_index)?;
            Ok(GcLowered::from_inner(gc_box_async_handle(
                &mut cx.scope,
                cx.instance,
                runtime_instance,
                idx,
            )?))
        }
        other => bail!("unexpected target `{other}` for async handle"),
    }
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_lift_async_handle_storage<R>(
    cx: &mut LiftContext<'_>,
    ty: InterfaceType,
    storage: GcLiftStorage,
    from_index: impl FnOnce(&mut LiftContext<'_>, u32) -> Result<R>,
) -> Result<R> {
    let idx = if storage.is_ref() {
        let runtime_instance = gc_async_table_instance(cx.types, ty)?;
        let gc_ref = storage
            .into_opt_gc_ref()?
            .ok_or_else(|| crate::Error::from(crate::Trap::NullReference))?;
        gc_unbox_async_handle(cx, runtime_instance, &gc_ref)?
    } else {
        storage.as_u32()?
    };
    from_index(cx, idx)
}

/// Converts every rooted `LoweredGcVal` into a raw `ValRaw` inside an
/// `AutoAssertNoGc` scope after all GC allocations for the call have finished.
#[cfg(feature = "gc")]
pub(crate) fn write_gc_lowered_slots(
    store: &mut StoreOpaque,
    vals: &[LoweredGcVal],
    dst: &mut [MaybeUninit<ValRaw>],
) -> Result<()> {
    let mut no_gc = AutoAssertNoGc::new(store);
    for (val, slot) in vals.iter().zip(dst.iter_mut()) {
        let raw = match val {
            LoweredGcVal::Raw(r) => *r,
            LoweredGcVal::Any(r) => ValRaw::anyref(r._to_raw(&mut no_gc)?),
            LoweredGcVal::Extern(r) => ValRaw::externref(r._to_raw(&mut no_gc)?),
        };
        slot.write(raw);
    }
    Ok(())
}

/// Resolves a concrete [`StructType`] from a canonicalized [`WasmHeapType`].
#[cfg(feature = "gc")]
pub(crate) fn struct_type_from_heap(engine: &Engine, heap: &WasmHeapType) -> Result<StructType> {
    let idx = match heap {
        WasmHeapType::ConcreteStruct(idx) => idx.unwrap_engine_type_index(),
        other => bail!("expected concrete struct heap type, got {other}"),
    };
    StructType::from_shared_type_index(engine, idx)
        .ok_or_else(|| format_err!("missing registered struct type for {idx:?}"))
}

/// Resolves a concrete [`ArrayType`] from a canonicalized [`WasmHeapType`].
#[cfg(feature = "gc")]
pub(crate) fn array_type_from_heap(engine: &Engine, heap: &WasmHeapType) -> Result<ArrayType> {
    let idx = match heap {
        WasmHeapType::ConcreteArray(idx) => idx.unwrap_engine_type_index(),
        other => bail!("expected concrete array heap type, got {other}"),
    };
    ArrayType::from_shared_type_index(engine, idx)
        .ok_or_else(|| format_err!("missing registered array type for {idx:?}"))
}

/// Resolves the concrete [`StructType`] for variant case `disc` in the `rec`
/// group of `base_ty` (`[base, case_0, case_1, ...]`).
#[cfg(feature = "gc")]
pub(crate) fn gc_variant_case_struct_type(
    engine: &Engine,
    base_ty: &StructType,
    disc: u32,
) -> Result<StructType> {
    let indices = base_ty.registered_type().rec_group_shared_indices();
    let case_pos = usize::try_from(disc)?
        .checked_add(1)
        .ok_or_else(|| format_err!("variant discriminant overflow"))?;
    let idx = *indices
        .get(case_pos)
        .ok_or_else(|| format_err!("variant discriminant {disc} out of range"))?;
    StructType::from_shared_type_index(engine, idx)
        .ok_or_else(|| format_err!("variant case {disc} is not a struct type"))
}

/// Reads a single storage field/element directly from `gc_store.gc_object_data`
/// without requiring `&StoreOpaque` or rooting.
#[cfg(feature = "gc")]
pub(crate) fn gc_read_storage_val(
    gc_store: &GcStore,
    gc_ref: &VMGcRef,
    ty: &WasmStorageType,
    offset: u32,
) -> Result<GcStorageRead> {
    let data = gc_store.gc_object_data(gc_ref)?;
    Ok(match ty {
        WasmStorageType::I8 => GcStorageRead::I8(data.read_u8(offset)?),
        WasmStorageType::I16 => GcStorageRead::I16(data.read_u16(offset)?),
        WasmStorageType::Val(WasmValType::I32) => GcStorageRead::I32(data.read_i32(offset)?),
        WasmStorageType::Val(WasmValType::I64) => GcStorageRead::I64(data.read_i64(offset)?),
        WasmStorageType::Val(WasmValType::F32) => GcStorageRead::F32(data.read_u32(offset)?),
        WasmStorageType::Val(WasmValType::F64) => GcStorageRead::F64(data.read_u64(offset)?),
        WasmStorageType::Val(WasmValType::Ref(_)) => {
            let raw = data.read_u32(offset)?;
            GcStorageRead::Ref(VMGcRef::from_raw_u32(raw))
        }
        WasmStorageType::Val(WasmValType::V128) => {
            bail!("unexpected v128 in component GC storage")
        }
    })
}

/// Lifts a `list<u8>` (or `list<s8>` raw bytes) from a GC `(array i8)` via a
/// single `memcpy` without boxing `Val` elements, charging `fuel_per_elem` per
/// byte of host allocation.
#[cfg(feature = "gc")]
pub(crate) fn gc_lift_i8_array_bytes_with_elem_size<'a>(
    cx: &mut LiftContext<'a>,
    gc_ref: &VMGcRef,
    fuel_per_elem: usize,
) -> Result<&'a [u8]> {
    let gc_store = cx.gc_store()?;
    if gc_ref.is_i31() || !gc_store.kind(gc_ref)?.matches(VMGcKind::ArrayRef) {
        bail!("expected arrayref for byte array");
    }
    let arrayref = gc_ref
        .as_arrayref(&**gc_store.gc_heap.get())
        .ok_or_else(|| format_err!("expected arrayref"))?;
    let len = gc_store.array_len(arrayref)?;
    let ty_idx = gc_store
        .header(gc_ref)?
        .ty()
        .ok_or_else(|| format_err!("missing concrete array type"))?;
    let array_ty = ArrayType::from_shared_type_index(cx.engine(), ty_idx)
        .ok_or_else(|| format_err!("invalid array type index"))?;
    ensure!(
        matches!(
            array_ty.registered_type().unwrap_array().0.element_type,
            WasmStorageType::I8
        ),
        "expected `(array i8)`"
    );
    let layout = array_ty
        .registered_type()
        .layout()
        .ok_or_else(|| format_err!("missing array layout"))?
        .unwrap_array();
    let len_usize = usize::try_from(len)?;
    cx.consume_fuel_array(len_usize, fuel_per_elem)?;
    gc_store.gc_object_data(gc_ref)?.slice(layout.base_size, len)
}

/// Lifts a `list<u8>` (or `list<s8>` raw bytes) from a GC `(array i8)` via a
/// single `memcpy` without boxing `Val` elements.
#[cfg(feature = "gc")]
pub(crate) fn gc_lift_i8_array_bytes<'a>(
    cx: &mut LiftContext<'a>,
    gc_ref: &VMGcRef,
) -> Result<&'a [u8]> {
    gc_lift_i8_array_bytes_with_elem_size(cx, gc_ref, 1)
}

/// Lifts a `String` from a GC `(array i8)` or `(array i16)` according to
/// `cx.options().string_encoding`.
#[cfg(feature = "gc")]
pub(crate) fn gc_lift_string(cx: &mut LiftContext<'_>, gc_ref: &VMGcRef) -> Result<String> {
    let gc_store = cx.gc_store()?;
    if gc_ref.is_i31() || !gc_store.kind(gc_ref)?.matches(VMGcKind::ArrayRef) {
        bail!("expected arrayref for `string`");
    }
    let arrayref = gc_ref
        .as_arrayref(&**gc_store.gc_heap.get())
        .ok_or_else(|| format_err!("expected arrayref"))?;
    let len = gc_store.array_len(arrayref)?;
    let ty_idx = gc_store
        .header(gc_ref)?
        .ty()
        .ok_or_else(|| format_err!("missing concrete array type"))?;
    let array_ty = ArrayType::from_shared_type_index(cx.engine(), ty_idx)
        .ok_or_else(|| format_err!("invalid array type index"))?;
    let elem_ty = array_ty.registered_type().unwrap_array().0.element_type;
    let layout = array_ty
        .registered_type()
        .layout()
        .ok_or_else(|| format_err!("missing array layout"))?
        .unwrap_array();
    match (cx.options().string_encoding, elem_ty) {
        (StringEncoding::Utf8, WasmStorageType::I8) => {
            cx.consume_fuel(usize::try_from(len)?)?;
            let bytes = gc_store
                .gc_object_data(gc_ref)?
                .slice(layout.base_size, len)?;
            Ok(core::str::from_utf8(bytes)?.to_owned())
        }
        (StringEncoding::CompactUtf16, WasmStorageType::I8) => {
            cx.consume_fuel(usize::try_from(len)?)?;
            let bytes = gc_store
                .gc_object_data(gc_ref)?
                .slice(layout.base_size, len)?;
            Ok(encoding_rs::mem::decode_latin1(bytes).into_owned())
        }
        (StringEncoding::Utf16 | StringEncoding::CompactUtf16, WasmStorageType::I16) => {
            let byte_len = len.checked_mul(2).context("UTF-16 string length overflow")?;
            cx.consume_fuel(usize::try_from(byte_len)?)?;
            let bytes = gc_store
                .gc_object_data(gc_ref)?
                .slice(layout.base_size, byte_len)?;
            let (chunks, rest) = bytes.as_chunks::<2>();
            debug_assert!(rest.is_empty());
            core::char::decode_utf16(chunks.iter().map(|c| u16::from_le_bytes(*c)))
                .collect::<Result<String, _>>()
                .map_err(Into::into)
        }
        (encoding, elem) => bail!("invalid GC string array element `{elem}` for {encoding:?}"),
    }
}

/// Lowers `&[u8]` directly into a GC `(array i8)` using `ArrayRef::new_from_i8_slice`.
#[cfg(feature = "gc")]
pub(crate) fn gc_lower_u8_slice<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    engine: &Engine,
    target_heap: &WasmHeapType,
    bytes: &[u8],
) -> Result<Rooted<AnyRef>> {
    let array_ty = array_type_from_heap(engine, target_heap)?;
    let pre = ArrayRefPre::_new(scope.as_context_mut().0, array_ty);
    Ok(ArrayRef::new_from_i8_slice(&mut *scope, &pre, bytes)?.to_anyref())
}

/// Lowers `&str` into a GC `(array i8)` or `(array i16)` according to
/// `encoding` and `target_heap`.
#[cfg(feature = "gc")]
pub(crate) fn gc_lower_string<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    engine: &Engine,
    encoding: StringEncoding,
    target_heap: &WasmHeapType,
    s: &str,
) -> Result<Rooted<AnyRef>> {
    match encoding {
        StringEncoding::Utf8 => gc_lower_u8_slice(scope, engine, target_heap, s.as_bytes()),
        StringEncoding::Utf16 => {
            let array_ty = array_type_from_heap(engine, target_heap)?;
            gc_alloc_utf16_array(scope, array_ty, s)
        }
        StringEncoding::CompactUtf16 => {
            if s.chars().all(|c| u32::from(c) < 256) {
                let array_ty = match target_heap {
                    WasmHeapType::ConcreteArray(_) => array_type_from_heap(engine, target_heap)?,
                    WasmHeapType::Array => ArrayType::new(
                        engine,
                        FieldType::new(Mutability::Const, StorageType::I8),
                    ),
                    other => bail!("expected array heap type for string, got {other}"),
                };
                let latin1: Vec<u8> = s.chars().map(|c| c as u8).collect();
                let pre = ArrayRefPre::_new(scope.as_context_mut().0, array_ty);
                Ok(ArrayRef::new_from_i8_slice(&mut *scope, &pre, &latin1)?.to_anyref())
            } else {
                let array_ty = match target_heap {
                    WasmHeapType::ConcreteArray(_) => {
                        let ty = array_type_from_heap(engine, target_heap)?;
                        ensure!(
                            matches!(
                                ty.registered_type().unwrap_array().0.element_type,
                                WasmStorageType::I16
                            ),
                            "cannot lower non-Latin1 compact-utf16 string into non-i16 array"
                        );
                        ty
                    }
                    WasmHeapType::Array => ArrayType::new(
                        engine,
                        FieldType::new(Mutability::Const, StorageType::I16),
                    ),
                    other => bail!("expected array heap type for string, got {other}"),
                };
                gc_alloc_utf16_array(scope, array_ty, s)
            }
        }
    }
}

#[cfg(feature = "gc")]
fn gc_alloc_utf16_array<T: 'static>(
    scope: &mut RootScope<StoreContextMut<'_, T>>,
    array_ty: ArrayType,
    s: &str,
) -> Result<Rooted<AnyRef>> {
    let pre = ArrayRefPre::_new(scope.as_context_mut().0, array_ty);
    let elems: Vec<crate::Val> = s
        .encode_utf16()
        .map(|u| crate::Val::I32(i32::from(u)))
        .collect();
    Ok(ArrayRef::new_fixed(&mut *scope, &pre, &elems)?.to_anyref())
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_root_struct_ref(
    store: &mut StoreOpaque,
    raw: u32,
) -> Result<crate::OwnedRooted<StructRef>> {
    let gc_ref = VMGcRef::from_raw_u32(raw)
        .ok_or_else(|| crate::Error::from(crate::Trap::NullReference))?;
    let mut no_gc = AutoAssertNoGc::new(store);
    let gc_ref = no_gc.clone_gc_ref(&gc_ref);
    let is_struct = !gc_ref.is_i31()
        && no_gc
            .require_gc_store()?
            .kind(&gc_ref)?
            .matches(VMGcKind::StructRef);
    ensure!(is_struct, "expected structref");
    Ok(crate::OwnedRooted::new(&mut no_gc, gc_ref)?)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn root_gc_async_result_struct<T: 'static>(
    mut store: StoreContextMut<'_, T>,
    raw: ValRaw,
) -> Result<crate::OwnedRooted<StructRef>> {
    gc_root_struct_ref(store.as_context_mut().0, raw.get_anyref())
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_root_array_ref(
    store: &mut StoreOpaque,
    raw: u32,
) -> Result<crate::OwnedRooted<ArrayRef>> {
    let gc_ref = VMGcRef::from_raw_u32(raw)
        .ok_or_else(|| crate::Error::from(crate::Trap::NullReference))?;
    let mut no_gc = AutoAssertNoGc::new(store);
    let gc_ref = no_gc.clone_gc_ref(&gc_ref);
    let is_array = !gc_ref.is_i31()
        && no_gc
            .require_gc_store()?
            .kind(&gc_ref)?
            .matches(VMGcKind::ArrayRef);
    ensure!(is_array, "expected arrayref");
    Ok(crate::OwnedRooted::new(&mut no_gc, gc_ref)?)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_root_any_ref(
    store: &mut StoreOpaque,
    raw: u32,
) -> Result<Option<crate::OwnedRooted<AnyRef>>> {
    let Some(gc_ref) = VMGcRef::from_raw_u32(raw) else {
        return Ok(None);
    };
    let mut no_gc = AutoAssertNoGc::new(store);
    let gc_ref = no_gc.clone_gc_ref(&gc_ref);
    let is_any = gc_ref.is_i31()
        || no_gc
            .require_gc_store()?
            .kind(&gc_ref)?
            .matches(VMGcKind::AnyRef);
    ensure!(is_any, "expected anyref");
    Ok(Some(crate::OwnedRooted::new(&mut no_gc, gc_ref)?))
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_root_extern_ref(
    store: &mut StoreOpaque,
    raw: u32,
) -> Result<Option<crate::OwnedRooted<ExternRef>>> {
    let Some(gc_ref) = VMGcRef::from_raw_u32(raw) else {
        return Ok(None);
    };
    let mut no_gc = AutoAssertNoGc::new(store);
    let gc_ref = no_gc.clone_gc_ref(&gc_ref);
    let is_extern = !gc_ref.is_i31()
        && no_gc
            .require_gc_store()?
            .kind(&gc_ref)?
            .matches(VMGcKind::ExternRef);
    ensure!(is_extern, "expected externref");
    Ok(Some(crate::OwnedRooted::new(&mut no_gc, gc_ref)?))
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_read_array_elem(
    store: &StoreOpaque,
    array: &crate::OwnedRooted<ArrayRef>,
    index: u32,
) -> Result<GcStorageRead> {
    let layout = array.layout(store)?;
    let elem_ty = array._ty(store)?.registered_type().unwrap_array().0.element_type;
    let gc_ref = array.vm_gc_ref(store)?.unchecked_copy();
    let len = gc_ref.as_arrayref_unchecked().len(store)?;
    ensure!(
        index < len,
        "array element index {index} out of bounds for length {len}"
    );
    let offset = layout
        .base_size
        .checked_add(
            index
                .checked_mul(layout.elem_size)
                .ok_or_else(|| format_err!("array element offset overflow"))?,
        )
        .ok_or_else(|| format_err!("array byte offset overflow"))?;
    let gc_store = store.require_gc_store()?;
    gc_read_storage_val(gc_store, &gc_ref, &elem_ty, offset)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_write_array_elem_with<T: 'static>(
    cx: &mut LowerContext<'_, T>,
    array: &crate::OwnedRooted<ArrayRef>,
    index: u32,
    build: impl FnOnce(&mut GcLowerContext<'_, '_, T>, &WasmStorageType) -> Result<GcLowered>,
) -> Result<()> {
    cx.ensure_gc_store()?;
    let engine = cx.engine().clone();
    let encoding = cx.options().string_encoding;
    let types = cx.types;
    let instance = cx.instance_handle();
    let options = cx.options_index();
    let elem_ty = {
        let array_ty = array._ty(cx.store.0)?;
        let wasm_field = array_ty.registered_type().unwrap_array().0;
        ensure!(wasm_field.mutable, "stream array elements are not mutable");
        wasm_field.element_type
    };
    let scope = RootScope::new(cx.store.as_context_mut());
    let mut gcx = GcLowerContext {
        scope,
        engine,
        types,
        encoding,
        instance,
        options,
    };
    let lowered = build(&mut gcx, &elem_ty)?;
    let core_val = lowered.inner.to_core_val(&elem_ty)?;
    array.set(&mut gcx.scope, index, core_val)
}

#[cfg(all(feature = "gc", feature = "component-model-async"))]
pub(crate) fn gc_lower_string_to_raw<T: 'static>(
    cx: &mut LowerContext<'_, T>,
    target: &WasmStorageType,
    s: &str,
) -> Result<u32> {
    use crate::component::func::Lower;

    cx.ensure_gc_store()?;
    let engine = cx.engine().clone();
    let encoding = cx.options().string_encoding;
    let types = cx.types;
    let instance = cx.instance_handle();
    let options = cx.options_index();
    let scope = RootScope::new(cx.store.as_context_mut());
    let mut gcx = GcLowerContext {
        scope,
        engine,
        types,
        encoding,
        instance,
        options,
    };
    let lowered = s.gc_lower_storage(&mut gcx, InterfaceType::String, target)?;
    let mut no_gc = AutoAssertNoGc::new(gcx.scope.as_context_mut().0);
    match lowered.inner {
        LoweredGcVal::Any(r) => r._to_raw(&mut no_gc),
        _ => bail!("expected GC string anyref"),
    }
}

/// Advances `iter` to the next expected core Wasm slot type during GC-ABI lifting or lowering.
pub fn gc_next_core_ty<'a>(iter: &mut core::slice::Iter<'a, WasmValType>) -> Result<&'a WasmValType> {
    iter.next()
        .ok_or_else(|| format_err!("missing core Wasm type slot during GC lift/lower"))
}

#[cfg(all(test, feature = "gc", feature = "component-model"))]
mod tests {
    use super::*;
    use crate::component::{Component, Linker, Val};
    use crate::{AsContextMut, Config, Engine, Module, Store};
    use wasmtime_environ::component::MAX_FLAT_PARAMS;

    fn gc_test_engine() -> Result<Engine> {
        let mut cfg = Config::new();
        cfg.wasm_gc(true);
        cfg.wasm_function_references(true);
        cfg.wasm_component_model_gc(true);
        Engine::new(&cfg)
    }

    #[test]
    fn variant_ref_test_rejects_forged_base_and_wrong_case() -> Result<()> {
        let engine = gc_test_engine()?;
        let component = Component::new(
            &engine,
            r#"
            (component
              (type $v_def (variant (case "a" u32) (case "b" f32)))
              (export "v" (type $v_def))
              (core module $m
                (func (export "f") (result i32) i32.const 0)
              )
              (core instance $i (instantiate $m))
              (func (export "f") (result u32)
                (canon lift (core func $i "f") gc))
            )
            "#,
        )?;
        let core_module = Module::new(
            &engine,
            r#"
            (module
              (rec
                (type $base (sub (struct (field i8))))
                (type $c0 (sub final $base (struct (field i8) (field i32))))
                (type $c1 (sub final $base (struct (field i8) (field f32))))
              )
              (func (export "make-base") (result (ref null $base))
                i32.const 0
                struct.new $base)
              (func (export "make-c0-valid") (result (ref null $base))
                i32.const 0
                i32.const 42
                struct.new $c0)
              (func (export "make-c0-forged-disc1") (result (ref null $base))
                i32.const 1
                i32.const 42
                struct.new $c0)
            )
            "#,
        )?;

        let mut store = Store::new(&engine, ());
        let comp_inst = Linker::new(&engine).instantiate(&mut store, &component)?;
        let core_inst = crate::Instance::new(&mut store, &core_module, &[])?;

        let variant_ty = component
            .env_component()
            .export_items
            .values()
            .find_map(|item| match item {
                wasmtime_environ::component::Export::Type(
                    wasmtime_environ::component::TypeDef::Interface(ty),
                ) => Some(*ty),
                _ => None,
            })
            .expect("expected variant type export");
        let raw_base = {
            let f = core_inst.get_typed_func::<(), Option<Rooted<AnyRef>>>(&mut store, "make-base")?;
            let r = f.call(&mut store, ())?.unwrap();
            let mut no_gc = AutoAssertNoGc::new(store.as_context_mut().0);
            r._to_raw(&mut no_gc)?
        };
        let raw_c0_valid = {
            let f =
                core_inst.get_typed_func::<(), Option<Rooted<AnyRef>>>(&mut store, "make-c0-valid")?;
            let r = f.call(&mut store, ())?.unwrap();
            let mut no_gc = AutoAssertNoGc::new(store.as_context_mut().0);
            r._to_raw(&mut no_gc)?
        };
        let raw_c0_forged = {
            let f = core_inst
                .get_typed_func::<(), Option<Rooted<AnyRef>>>(&mut store, "make-c0-forged-disc1")?;
            let r = f.call(&mut store, ())?.unwrap();
            let mut no_gc = AutoAssertNoGc::new(store.as_context_mut().0);
            r._to_raw(&mut no_gc)?
        };

        let mut lift_cx = LiftContext::new(
            store.as_context_mut().0,
            OptionsIndex::from_u32(0),
            comp_inst,
        )?;

        // Valid case 0 struct succeeds in both read_variant and Val::lift_gc_variant.
        let (disc, payload) = GcLiftStorage::from_raw_anyref(ValRaw::anyref(raw_c0_valid))?
            .read_variant(&mut lift_cx)?;
        assert_eq!(disc, 0);
        assert!(payload.is_some());
        let lifted = Val::lift_gc_storage(
            &mut lift_cx,
            variant_ty,
            GcStorageRead::Ref(VMGcRef::from_raw_u32(raw_c0_valid)),
        )?;
        assert_eq!(
            lifted,
            Val::Variant("a".to_string(), Some(Box::new(Val::U32(42))))
        );

        // Forged base struct (not concrete case_0) must fail ref_test in both paths.
        assert!(
            GcLiftStorage::from_raw_anyref(ValRaw::anyref(raw_base))?
                .read_variant(&mut lift_cx)
                .is_err()
        );
        assert!(
            Val::lift_gc_storage(
                &mut lift_cx,
                variant_ty,
                GcStorageRead::Ref(VMGcRef::from_raw_u32(raw_base)),
            )
            .is_err()
        );

        // Forged wrong-case subtype (case_0 struct carrying disc=1) must fail ref_test.
        assert!(
            GcLiftStorage::from_raw_anyref(ValRaw::anyref(raw_c0_forged))?
                .read_variant(&mut lift_cx)
                .is_err()
        );
        assert!(
            Val::lift_gc_storage(
                &mut lift_cx,
                variant_ty,
                GcStorageRead::Ref(VMGcRef::from_raw_u32(raw_c0_forged)),
            )
            .is_err()
        );

        Ok(())
    }

    #[test]
    fn overflow_params_distinguishes_singleton_nested_big_record() -> Result<()> {
        let engine = gc_test_engine()?;
        let fields: String = (0..17).map(|i| format!("(field \"f{i}\" u32)")).collect();
        let core_fields = "(field i32)".repeat(17);
        let wat = format!(
            r#"
            (component
              (type $big17_def (record {fields}))
              (export $big17 "big17" (type $big17_def))
              (type $outer_def (record (field "inner" $big17)))
              (export $outer "outer" (type $outer_def))
              (core module $m
                (type $big_s (struct {core_fields}))
                (type $outer_s (struct (field (ref $big_s))))
                (type $params_s (struct (field (ref $outer_s))))
                (func (export "take-outer") (param (ref $params_s)))
              )
              (core instance $i (instantiate $m))
              (func (export "take-outer") (param "o" $outer)
                (canon lift (core func $i "take-outer") gc))
            )
            "#
        );
        let component = Component::new(&engine, &wat)?;
        let types = component.types();
        let func_idx = component
            .env_component()
            .export_items
            .values()
            .find_map(|item| match item {
                wasmtime_environ::component::Export::LiftedFunction { ty, .. } => Some(*ty),
                _ => None,
            })
            .expect("expected lifted function export");
        let outer_ty = types[types[func_idx].params].types[0];
        let options_core_ty = component.env_component().options[OptionsIndex::from_u32(0)].core_type;
        let core_params = types.module_types()[options_core_ty]
            .composite_type
            .inner
            .unwrap_func()
            .params();

        // The `#773` `$params_s` wrapper around 1-field `Outer { inner: BigRecord17 }` MUST be overflow.
        assert!(is_gc_overflow_params(
            types,
            &engine,
            &[outer_ty],
            core_params,
            MAX_FLAT_PARAMS
        ));

        // Passing the unwrapped `$outer_s` directly (1-level singleton struct) must NOT be misdetected as `$params`.
        let WasmValType::Ref(params_ref) = core_params[0] else {
            panic!("expected struct ref param");
        };
        let params_struct_ty = struct_type_from_heap(&engine, &params_ref.heap_type)?;
        let WasmStorageType::Val(outer_core_ty) =
            params_struct_ty.registered_type().unwrap_struct().fields[0].element_type
        else {
            panic!("expected val field0 on $params_s");
        };
        assert!(!is_gc_overflow_params(
            types,
            &engine,
            &[outer_ty],
            &[outer_core_ty],
            MAX_FLAT_PARAMS
        ));

        Ok(())
    }
}
