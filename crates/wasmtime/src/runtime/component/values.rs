use crate::ValRaw;
use crate::component::ResourceAny;
use crate::component::concurrent::{self, ErrorContext, FutureAny, StreamAny};
use crate::component::func::{Lift, LiftContext, Lower, LowerContext, desc};
#[cfg(feature = "gc")]
use crate::component::func::{
    GcLiftStorage, GcStorageRead, LoweredGcVal, array_type_from_heap, gc_box_resource_handle,
    gc_flat_count_list, gc_lift_string, gc_lower_string, gc_lower_u8_slice, gc_read_storage_val,
    gc_resource_table_index, gc_variant_case_struct_type, is_gc_overflow_params,
    is_legacy_boxed_products, struct_type_from_heap, write_gc_lowered_slots,
};
#[cfg(all(feature = "gc", feature = "component-model-async"))]
use crate::component::func::{gc_async_table_instance, gc_box_async_handle};
use crate::prelude::*;
#[cfg(feature = "gc")]
use crate::runtime::vm::VMGcRef;
#[cfg(feature = "gc")]
use crate::{
    ArrayRef, ArrayRefPre, ArrayType, AsContextMut, Engine, RootScope, StoreContextMut, StructRef,
    StructRefPre,
};
use core::mem::MaybeUninit;
use core::slice::{Iter, IterMut};
use wasmtime_component_util::{DiscriminantSize, FlagsSize};
#[cfg(feature = "gc")]
use wasmtime_environ::component::StringEncoding;
#[cfg(feature = "gc")]
use wasmtime_environ::{VMGcKind, WasmStorageType, WasmValType};
use wasmtime_environ::component::{
    CanonicalAbiInfo, InterfaceType, TypeEnum, TypeFlags, TypeListIndex, TypeMap, TypeMapIndex,
    TypeOption, TypeResult, TypeVariant, VariantInfo,
};

/// Represents possible runtime values which a component function can either
/// consume or produce
///
/// This is a dynamic representation of possible values in the component model.
/// Note that this is not an efficient representation but is instead intended to
/// be a flexible and somewhat convenient representation. The most efficient
/// representation of component model types is to use the `bindgen!` macro to
/// generate native Rust types with specialized liftings and lowerings.
///
/// This type is used in conjunction with [`Func::call`] for example if the
/// signature of a component is not statically known ahead of time.
///
/// # Equality and `Val`
///
/// This type implements both the Rust `PartialEq` and `Eq` traits. This type
/// additionally contains values which are not necessarily easily equated,
/// however, such as floats (`Float32` and `Float64`), resources, and maps.
/// Equality does require that two values have the same type, and then these
/// cases are handled as:
///
/// * Floats are tested if they are "semantically the same" meaning all NaN
///   values are equal to all other NaN values. Additionally zero values must be
///   exactly the same, so positive zero is not equal to negative zero. The
///   primary use case at this time is fuzzing-related equality which this is
///   sufficient for.
///
/// * Resources are tested if their types and indices into the host table are
///   equal. This does not compare the underlying representation so borrows of
///   the same guest resource are not considered equal. This additionally
///   doesn't go further and test for equality in the guest itself (for example
///   two different heap allocations of `Box<u32>` can be equal in normal Rust
///   if they contain the same value, but will never be considered equal when
///   compared as `Val::Resource`s).
///
/// * Maps are compared entry-by-entry in order, so the same logical map with
///   entries in a different order, or with duplicate keys, compares unequal.
///
/// In general if a strict guarantee about equality is required here it's
/// recommended to "build your own" as this equality intended for fuzzing
/// Wasmtime may not be suitable for you.
///
/// # Component model types and `Val`
///
/// The `Val` type here does not contain enough information to say what the
/// component model type of a `Val` is. This is instead more of an AST of sorts.
/// For example the `Val::Enum` only carries information about a single
/// discriminant, not the entire enumeration or what it's a discriminant of.
///
/// This means that when a `Val` is passed to Wasmtime, for example as a
/// function parameter when calling a function or as a return value from an
/// host-defined imported function, then it must pass a type-check. Instances of
/// `Val` are type-checked against what's required by the component itself.
///
/// [`Func::call`]: crate::component::Func::call
///
/// # Ownership and handles
///
/// This type can contain handles to resources owned within a store, such as the
/// `Resource`, `Future`, and `Stream` variants. For all of these variants it's
/// required that when this `Val` is dropped that the corresponding resource in
/// the store is additionally dropped, lest the handle is leaked within the
/// store. This means that if you're receiving `Val`s you will need to be quite
/// careful when dropping them or letting them go out of scope to handle this
/// issue if it's applicable to your use case.
#[derive(Debug, Clone)]
#[expect(missing_docs, reason = "self-describing variants")]
pub enum Val {
    Bool(bool),
    S8(i8),
    U8(u8),
    S16(i16),
    U16(u16),
    S32(i32),
    U32(u32),
    S64(i64),
    U64(u64),
    Float32(f32),
    Float64(f64),
    Char(char),
    String(String),
    List(Vec<Val>),
    /// A map type represented as a list of key-value pairs.
    ///
    /// Entries are kept exactly as they appear in the canonical ABI list, in
    /// order and including duplicate keys. Per the component model, the last
    /// entry for a key is the one that defines its value when the list is
    /// interpreted as a map.
    Map(Vec<(Val, Val)>),
    Record(Vec<(String, Val)>),
    Tuple(Vec<Val>),
    Variant(String, Option<Box<Val>>),
    Enum(String),
    Option(Option<Box<Val>>),
    Result(Result<Option<Box<Val>>, Option<Box<Val>>>),
    Flags(Vec<String>),
    Resource(ResourceAny),
    Future(FutureAny),
    Stream(StreamAny),
    ErrorContext(ErrorContextAny),
    FixedLengthList(Vec<Val>),
}

impl Val {
    /// Lift a list of `gc`-ABI component values from flat core Wasm stack slots.
    #[cfg(feature = "gc")]
    pub(crate) fn lift_gc_slice(
        cx: &mut LiftContext<'_>,
        tys: &[InterfaceType],
        core_tys: &[WasmValType],
        src: &[ValRaw],
    ) -> Result<Vec<Val>> {
        let boxed_products = is_legacy_boxed_products(cx.types, cx.engine(), tys, core_tys);
        let mut core_iter = core_tys.iter();
        let mut src_iter = src.iter();
        let mut out = Vec::with_capacity(tys.len());
        for ty in tys {
            out.push(Self::lift_gc_flat(
                cx,
                *ty,
                &mut core_iter,
                &mut src_iter,
                boxed_products,
            )?);
        }
        ensure!(
            core_iter.next().is_none(),
            "unconsumed core Wasm result types during GC lift"
        );
        Ok(out)
    }

    /// Lift a single `gc`-ABI value from one `ValRaw` using its `gc_storage_type`
    /// core type (e.g. for `> MAX_FLAT_GC_RESULTS` overflow returns).
    #[cfg(feature = "gc")]
    pub(crate) fn lift_gc_single(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        core_ty: &WasmValType,
        raw: &ValRaw,
    ) -> Result<Val> {
        match core_ty {
            WasmValType::Ref(_) => {
                let gc_ref = VMGcRef::from_raw_u32(raw.get_anyref())
                    .ok_or_else(|| format_err!("null GC reference in component value"))?;
                Self::lift_gc_ref(cx, ty, &gc_ref)
            }
            _ => Self::lift_gc_flat(
                cx,
                ty,
                &mut core::slice::from_ref(core_ty).iter(),
                &mut core::slice::from_ref(raw).iter(),
                false,
            ),
        }
    }

    #[cfg(feature = "gc")]
    fn lift_gc_flat(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        core_tys: &mut Iter<'_, WasmValType>,
        src: &mut Iter<'_, ValRaw>,
        boxed_products: bool,
    ) -> Result<Val> {
        Ok(match ty {
            InterfaceType::Bool => {
                let _ = next_core_ty(core_tys)?;
                Val::Bool(next(src).get_i32() != 0)
            }
            InterfaceType::S8 => {
                let _ = next_core_ty(core_tys)?;
                Val::S8(next(src).get_i32() as i8)
            }
            InterfaceType::U8 => {
                let _ = next_core_ty(core_tys)?;
                Val::U8(next(src).get_u32() as u8)
            }
            InterfaceType::S16 => {
                let _ = next_core_ty(core_tys)?;
                Val::S16(next(src).get_i32() as i16)
            }
            InterfaceType::U16 => {
                let _ = next_core_ty(core_tys)?;
                Val::U16(next(src).get_u32() as u16)
            }
            InterfaceType::S32 => {
                let _ = next_core_ty(core_tys)?;
                Val::S32(next(src).get_i32())
            }
            InterfaceType::U32 => {
                let _ = next_core_ty(core_tys)?;
                Val::U32(next(src).get_u32())
            }
            InterfaceType::S64 => {
                let _ = next_core_ty(core_tys)?;
                Val::S64(next(src).get_i64())
            }
            InterfaceType::U64 => {
                let _ = next_core_ty(core_tys)?;
                Val::U64(next(src).get_u64())
            }
            InterfaceType::Float32 => {
                let _ = next_core_ty(core_tys)?;
                Val::Float32(f32::from_bits(next(src).get_f32()))
            }
            InterfaceType::Float64 => {
                let _ = next_core_ty(core_tys)?;
                Val::Float64(f64::from_bits(next(src).get_f64()))
            }
            InterfaceType::Char => {
                let _ = next_core_ty(core_tys)?;
                Val::Char(char::try_from(next(src).get_u32())?)
            }
            InterfaceType::Enum(i) => {
                let _ = next_core_ty(core_tys)?;
                let disc = next(src).get_u32();
                let ety = &cx.types[i];
                let name = ety
                    .names
                    .get_index(disc as usize)
                    .ok_or_else(|| format_err!("enum discriminant {disc} out of range"))?;
                cx.consume_fuel(name.len())?;
                Val::Enum(name.to_string())
            }
            InterfaceType::Flags(i) => {
                let _ = next_core_ty(core_tys)?;
                let bits = next(src).get_u32();
                let fty = &cx.types[i];
                ensure!(
                    fty.names.len() <= 32,
                    "GC ABI does not support flags with >32 labels"
                );
                let mut flags = Vec::new();
                push_flags(cx, fty, &mut flags, 0, bits)?;
                Val::Flags(flags)
            }
            InterfaceType::Record(i) if !boxed_products => {
                let field_count = cx.types[i].fields.len();
                cx.consume_fuel_array(field_count, size_of::<(String, Val)>())?;
                let mut fields = Vec::with_capacity(field_count);
                for idx in 0..field_count {
                    let (name_len, field_ty) = {
                        let f = &cx.types[i].fields[idx];
                        (f.name.len(), f.ty)
                    };
                    cx.consume_fuel(name_len)?;
                    let val = Self::lift_gc_flat(cx, field_ty, core_tys, src, false)?;
                    let name = cx.types[i].fields[idx].name.to_string();
                    fields.push((name, val));
                }
                Val::Record(fields)
            }
            InterfaceType::Tuple(i) if !boxed_products => {
                let tuple_len = cx.types[i].types.len();
                cx.consume_fuel_array(tuple_len, size_of::<Val>())?;
                let mut vals = Vec::with_capacity(tuple_len);
                for idx in 0..tuple_len {
                    let elem_ty = cx.types[i].types[idx];
                    vals.push(Self::lift_gc_flat(cx, elem_ty, core_tys, src, false)?);
                }
                Val::Tuple(vals)
            }
            InterfaceType::Record(_)
            | InterfaceType::Tuple(_)
            | InterfaceType::String
            | InterfaceType::List(_)
            | InterfaceType::FixedLengthList(_) => {
                let _ = next_core_ty(core_tys)?;
                let raw = next(src);
                let gc_ref = VMGcRef::from_raw_u32(raw.get_anyref())
                    .ok_or_else(|| format_err!("null GC reference for {}", desc(&ty)))?;
                Self::lift_gc_ref(cx, ty, &gc_ref)?
            }
            InterfaceType::Variant(_) | InterfaceType::Option(_) | InterfaceType::Result(_) => {
                let core_ty = next_core_ty(core_tys)?;
                let raw = next(src);
                match core_ty {
                    WasmValType::I32 => Self::lift_gc_payload_free_sum(cx, ty, raw.get_u32())?,
                    WasmValType::Ref(_) => {
                        let gc_ref = VMGcRef::from_raw_u32(raw.get_anyref())
                            .ok_or_else(|| format_err!("null GC reference for {}", desc(&ty)))?;
                        Self::lift_gc_ref(cx, ty, &gc_ref)?
                    }
                    other => bail!("unexpected core type `{other}` for {}", desc(&ty)),
                }
            }
            InterfaceType::Own(_) | InterfaceType::Borrow(_) => {
                let core_ty = next_core_ty(core_tys)?;
                let raw = next(src);
                match core_ty {
                    WasmValType::I32 => {
                        Val::Resource(ResourceAny::linear_lift_from_flat(cx, ty, raw)?)
                    }
                    WasmValType::Ref(_) => {
                        let storage = GcLiftStorage::from_flat_raw(&core_ty, *raw)?;
                        Val::Resource(ResourceAny::gc_lift_storage(cx, ty, storage)?)
                    }
                    other => bail!("unexpected core type `{other}` for resource"),
                }
            }
            InterfaceType::Future(_) => {
                let core_ty = next_core_ty(core_tys)?;
                let raw = next(src);
                match core_ty {
                    WasmValType::I32 => {
                        Val::Future(FutureAny::linear_lift_from_flat(cx, ty, raw)?)
                    }
                    #[cfg(feature = "component-model-async")]
                    WasmValType::Ref(_) => Val::Future(FutureAny::gc_lift_storage(
                        cx,
                        ty,
                        GcLiftStorage::from_flat_raw(&core_ty, *raw)?,
                    )?),
                    #[cfg(not(feature = "component-model-async"))]
                    WasmValType::Ref(_) => {
                        let _ = raw;
                        bail!("support for component-model-async disabled at compile time")
                    }
                    other => bail!("unexpected core type `{other}` for future"),
                }
            }
            InterfaceType::Stream(_) => {
                let core_ty = next_core_ty(core_tys)?;
                let raw = next(src);
                match core_ty {
                    WasmValType::I32 => {
                        Val::Stream(StreamAny::linear_lift_from_flat(cx, ty, raw)?)
                    }
                    #[cfg(feature = "component-model-async")]
                    WasmValType::Ref(_) => Val::Stream(StreamAny::gc_lift_storage(
                        cx,
                        ty,
                        GcLiftStorage::from_flat_raw(&core_ty, *raw)?,
                    )?),
                    #[cfg(not(feature = "component-model-async"))]
                    WasmValType::Ref(_) => {
                        let _ = raw;
                        bail!("support for component-model-async disabled at compile time")
                    }
                    other => bail!("unexpected core type `{other}` for stream"),
                }
            }
            InterfaceType::ErrorContext(_) => {
                let core_ty = next_core_ty(core_tys)?;
                let raw = next(src);
                match core_ty {
                    WasmValType::I32 => {
                        ErrorContext::linear_lift_from_flat(cx, ty, raw)?.into_val()
                    }
                    #[cfg(feature = "component-model-async")]
                    WasmValType::Ref(_) => ErrorContext::gc_lift_storage(
                        cx,
                        ty,
                        GcLiftStorage::from_flat_raw(&core_ty, *raw)?,
                    )?
                    .into_val(),
                    #[cfg(not(feature = "component-model-async"))]
                    WasmValType::Ref(_) => {
                        let _ = raw;
                        bail!("support for component-model-async disabled at compile time")
                    }
                    other => bail!("unexpected core type `{other}` for error-context"),
                }
            }
            InterfaceType::Map(_) => bail!("GC lifting for component `map` type is not yet implemented"),
        })
    }

    #[cfg(feature = "gc")]
    fn lift_gc_payload_free_sum(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        disc: u32,
    ) -> Result<Val> {
        match ty {
            InterfaceType::Variant(i) => {
                let vty = &cx.types[i];
                let (name, payload_ty) = vty
                    .cases
                    .get_index(disc as usize)
                    .ok_or_else(|| format_err!("variant discriminant {disc} out of range"))?;
                ensure!(
                    payload_ty.is_none(),
                    "expected payload-bearing GC variant ref for case `{name}`"
                );
                cx.consume_fuel(name.len())?;
                Ok(Val::Variant(name.to_string(), None))
            }
            InterfaceType::Result(i) => {
                let rty = &cx.types[i];
                match disc {
                    0 => {
                        ensure!(rty.ok.is_none(), "expected `ok` payload ref");
                        Ok(Val::Result(Ok(None)))
                    }
                    1 => {
                        ensure!(rty.err.is_none(), "expected `err` payload ref");
                        Ok(Val::Result(Err(None)))
                    }
                    _ => bail!("result discriminant {disc} out of range"),
                }
            }
            InterfaceType::Option(_) => bail!("option always has a payload in GC ABI"),
            other => bail!("expected sum type, found {}", desc(&other)),
        }
    }

    #[cfg(feature = "gc")]
    pub(crate) fn lift_gc_storage(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        val: GcStorageRead,
    ) -> Result<Val> {
        let as_u32 = |v: GcStorageRead| -> Result<u32> {
            match v {
                GcStorageRead::I8(b) => Ok(u32::from(b)),
                GcStorageRead::I16(s) => Ok(u32::from(s)),
                GcStorageRead::I32(w) => Ok(w as u32),
                other => bail!("expected integer GC storage value, got {other:?}"),
            }
        };
        Ok(match ty {
            InterfaceType::Bool => Val::Bool(as_u32(val)? != 0),
            InterfaceType::U8 => Val::U8(u8::try_from(as_u32(val)?)?),
            InterfaceType::S8 => Val::S8(as_u32(val)? as i8),
            InterfaceType::U16 => Val::U16(u16::try_from(as_u32(val)?)?),
            InterfaceType::S16 => Val::S16(as_u32(val)? as i16),
            InterfaceType::U32 => Val::U32(as_u32(val)?),
            InterfaceType::S32 => Val::S32(as_u32(val)? as i32),
            InterfaceType::U64 => match val {
                GcStorageRead::I64(v) => Val::U64(v as u64),
                other => bail!("expected i64 GC storage value, got {other:?}"),
            },
            InterfaceType::S64 => match val {
                GcStorageRead::I64(v) => Val::S64(v),
                other => bail!("expected i64 GC storage value, got {other:?}"),
            },
            InterfaceType::Float32 => match val {
                GcStorageRead::F32(bits) => Val::Float32(f32::from_bits(bits)),
                other => bail!("expected f32 GC storage value, got {other:?}"),
            },
            InterfaceType::Float64 => match val {
                GcStorageRead::F64(bits) => Val::Float64(f64::from_bits(bits)),
                other => bail!("expected f64 GC storage value, got {other:?}"),
            },
            InterfaceType::Char => Val::Char(char::try_from(as_u32(val)?)?),
            InterfaceType::Enum(i) => {
                let disc = as_u32(val)?;
                let name = cx.types[i]
                    .names
                    .get_index(disc as usize)
                    .ok_or_else(|| format_err!("enum discriminant {disc} out of range"))?;
                cx.consume_fuel(name.len())?;
                Val::Enum(name.to_string())
            }
            InterfaceType::Flags(i) => {
                let bits = as_u32(val)?;
                let fty = &cx.types[i];
                ensure!(
                    fty.names.len() <= 32,
                    "GC ABI does not support flags with >32 labels"
                );
                let mut flags = Vec::new();
                push_flags(cx, fty, &mut flags, 0, bits)?;
                Val::Flags(flags)
            }
            InterfaceType::Variant(_) | InterfaceType::Option(_) | InterfaceType::Result(_) => {
                match val {
                    GcStorageRead::I8(_) | GcStorageRead::I16(_) | GcStorageRead::I32(_) => {
                        Self::lift_gc_payload_free_sum(cx, ty, as_u32(val)?)?
                    }
                    GcStorageRead::Ref(opt_ref) => {
                        let gc_ref = opt_ref
                            .ok_or_else(|| format_err!("null GC reference for {}", desc(&ty)))?;
                        Self::lift_gc_ref(cx, ty, &gc_ref)?
                    }
                    other => bail!("unexpected GC storage value {other:?} for {}", desc(&ty)),
                }
            }
            InterfaceType::Record(_)
            | InterfaceType::Tuple(_)
            | InterfaceType::List(_)
            | InterfaceType::FixedLengthList(_)
            | InterfaceType::String => {
                let gc_ref = match val {
                    GcStorageRead::Ref(Some(r)) => r,
                    GcStorageRead::Ref(None) => bail!("null GC reference for {}", desc(&ty)),
                    other => bail!("expected GC ref for {}, got {other:?}", desc(&ty)),
                };
                Self::lift_gc_ref(cx, ty, &gc_ref)?
            }
            InterfaceType::Own(_) | InterfaceType::Borrow(_) => {
                Val::Resource(ResourceAny::gc_lift_storage(
                    cx,
                    ty,
                    GcLiftStorage::from_read(val),
                )?)
            }
            #[cfg(feature = "component-model-async")]
            InterfaceType::Future(_) => {
                Val::Future(FutureAny::gc_lift_storage(cx, ty, GcLiftStorage::from_read(val))?)
            }
            #[cfg(feature = "component-model-async")]
            InterfaceType::Stream(_) => {
                Val::Stream(StreamAny::gc_lift_storage(cx, ty, GcLiftStorage::from_read(val))?)
            }
            #[cfg(feature = "component-model-async")]
            InterfaceType::ErrorContext(_) => {
                ErrorContext::gc_lift_storage(cx, ty, GcLiftStorage::from_read(val))?.into_val()
            }
            #[cfg(not(feature = "component-model-async"))]
            InterfaceType::Future(_) | InterfaceType::Stream(_) | InterfaceType::ErrorContext(_) => {
                let _ = val;
                bail!("support for component-model-async disabled at compile time")
            }
            InterfaceType::Map(_) => {
                bail!("GC lifting for component `map` type is not yet implemented")
            }
        })
    }

    #[cfg(feature = "gc")]
    fn lift_gc_ref(cx: &mut LiftContext<'_>, ty: InterfaceType, gc_ref: &VMGcRef) -> Result<Val> {
        let gc_store = cx.gc_store()?;
        if gc_ref.is_i31() {
            bail!("unexpected i31ref for {}", desc(&ty));
        }
        match ty {
            InterfaceType::Record(i) => {
                ensure!(
                    gc_store.kind(gc_ref)?.matches(VMGcKind::StructRef),
                    "expected structref for record"
                );
                let ty_idx = gc_store
                    .header(gc_ref)?
                    .ty()
                    .ok_or_else(|| format_err!("missing concrete struct type"))?;
                let struct_ty =
                    crate::StructType::from_shared_type_index(cx.engine(), ty_idx)
                        .ok_or_else(|| format_err!("invalid struct type index"))?;
                let layout = struct_ty
                    .registered_type()
                    .layout()
                    .ok_or_else(|| format_err!("missing struct layout"))?
                    .unwrap_struct()
                    .clone();
                let wasm_fields = struct_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                let field_count = cx.types[i].fields.len();
                ensure!(
                    wasm_fields.len() == field_count,
                    "struct field count {} does not match record field count {field_count}",
                    wasm_fields.len()
                );
                cx.consume_fuel_array(field_count, size_of::<(String, Val)>())?;
                let mut fields = Vec::with_capacity(field_count);
                for idx in 0..field_count {
                    let (name_len, field_ty) = {
                        let f = &cx.types[i].fields[idx];
                        (f.name.len(), f.ty)
                    };
                    cx.consume_fuel(name_len)?;
                    let raw = gc_read_storage_val(
                        gc_store,
                        gc_ref,
                        &wasm_fields[idx].element_type,
                        layout.fields[idx].offset,
                    )?;
                    let val = Self::lift_gc_storage(cx, field_ty, raw)?;
                    let name = cx.types[i].fields[idx].name.to_string();
                    fields.push((name, val));
                }
                Ok(Val::Record(fields))
            }
            InterfaceType::Tuple(i) => {
                ensure!(
                    gc_store.kind(gc_ref)?.matches(VMGcKind::StructRef),
                    "expected structref for tuple"
                );
                let ty_idx = gc_store
                    .header(gc_ref)?
                    .ty()
                    .ok_or_else(|| format_err!("missing concrete struct type"))?;
                let struct_ty =
                    crate::StructType::from_shared_type_index(cx.engine(), ty_idx)
                        .ok_or_else(|| format_err!("invalid struct type index"))?;
                let layout = struct_ty
                    .registered_type()
                    .layout()
                    .ok_or_else(|| format_err!("missing struct layout"))?
                    .unwrap_struct()
                    .clone();
                let wasm_fields = struct_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                let tuple_len = cx.types[i].types.len();
                ensure!(
                    wasm_fields.len() == tuple_len,
                    "struct field count {} does not match tuple length {tuple_len}",
                    wasm_fields.len()
                );
                cx.consume_fuel_array(tuple_len, size_of::<Val>())?;
                let mut vals = Vec::with_capacity(tuple_len);
                for idx in 0..tuple_len {
                    let elem_ty = cx.types[i].types[idx];
                    let raw = gc_read_storage_val(
                        gc_store,
                        gc_ref,
                        &wasm_fields[idx].element_type,
                        layout.fields[idx].offset,
                    )?;
                    vals.push(Self::lift_gc_storage(cx, elem_ty, raw)?);
                }
                Ok(Val::Tuple(vals))
            }
            InterfaceType::List(i) => {
                let elem_ty = cx.types[i].element;
                let vals = Self::lift_gc_array_elems(cx, elem_ty, None, gc_ref)?;
                Ok(Val::List(vals))
            }
            InterfaceType::FixedLengthList(i) => {
                let elem_ty = cx.types[i].element;
                let expected_len = cx.types[i].size;
                let vals = Self::lift_gc_array_elems(cx, elem_ty, Some(expected_len), gc_ref)?;
                Ok(Val::FixedLengthList(vals))
            }
            InterfaceType::String => Ok(Val::String(gc_lift_string(cx, gc_ref)?)),
            InterfaceType::Variant(_) | InterfaceType::Option(_) | InterfaceType::Result(_) => {
                Self::lift_gc_variant(cx, ty, gc_ref)
            }
            other => bail!("unexpected GC heap ref for {}", desc(&other)),
        }
    }

    #[cfg(feature = "gc")]
    fn lift_gc_array_elems(
        cx: &mut LiftContext<'_>,
        elem_ty: InterfaceType,
        expected_len: Option<u32>,
        gc_ref: &VMGcRef,
    ) -> Result<Vec<Val>> {
        let gc_store = cx.gc_store()?;
        ensure!(
            gc_store.kind(gc_ref)?.matches(VMGcKind::ArrayRef),
            "expected arrayref for list"
        );
        let arrayref = gc_ref
            .as_arrayref(&**gc_store.gc_heap.get())
            .ok_or_else(|| format_err!("expected arrayref for list"))?;
        let len = gc_store.array_len(arrayref)?;
        if let Some(expected) = expected_len {
            ensure!(
                len == expected,
                "expected fixed-length list of length {expected}, got {len}"
            );
        }
        let ty_idx = gc_store
            .header(gc_ref)?
            .ty()
            .ok_or_else(|| format_err!("missing concrete array type"))?;
        let array_ty = ArrayType::from_shared_type_index(cx.engine(), ty_idx)
            .ok_or_else(|| format_err!("invalid array type index"))?;
        let elem_storage_ty = array_ty.registered_type().unwrap_array().0.element_type;
        let layout = array_ty
            .registered_type()
            .layout()
            .ok_or_else(|| format_err!("missing array layout"))?
            .unwrap_array()
            .clone();

        if matches!(elem_ty, InterfaceType::U8 | InterfaceType::S8)
            && elem_storage_ty == WasmStorageType::I8
        {
            let bytes = crate::component::func::gc_lift_i8_array_bytes_with_elem_size(
                cx,
                gc_ref,
                size_of::<Val>(),
            )?;
            return Ok(if matches!(elem_ty, InterfaceType::U8) {
                bytes.iter().copied().map(Val::U8).collect()
            } else {
                bytes.iter().copied().map(|b| Val::S8(b as i8)).collect()
            });
        }

        cx.consume_fuel_array(usize::try_from(len)?, size_of::<Val>())?;
        let mut vals = Vec::with_capacity(usize::try_from(len)?);
        for idx in 0..len {
            let offset = layout
                .elem_offset(idx)
                .ok_or_else(|| format_err!("array element offset overflow"))?;
            let raw = gc_read_storage_val(gc_store, gc_ref, &elem_storage_ty, offset)?;
            vals.push(Self::lift_gc_storage(cx, elem_ty, raw)?);
        }
        Ok(vals)
    }

    #[cfg(feature = "gc")]
    fn lift_gc_variant(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        gc_ref: &VMGcRef,
    ) -> Result<Val> {
        let gc_store = cx.gc_store()?;
        ensure!(
            gc_store.kind(gc_ref)?.matches(VMGcKind::StructRef),
            "expected structref for {}",
            desc(&ty)
        );
        let ty_idx = gc_store
            .header(gc_ref)?
            .ty()
            .ok_or_else(|| format_err!("missing concrete struct type"))?;
        let actual_ty = crate::StructType::from_shared_type_index(cx.engine(), ty_idx)
            .ok_or_else(|| format_err!("invalid struct type index"))?;
        let actual_fields = actual_ty.registered_type().unwrap_struct().fields.clone();
        ensure!(
            !actual_fields.is_empty(),
            "variant GC struct must have discriminant field"
        );
        let actual_layout = actual_ty
            .registered_type()
            .layout()
            .ok_or_else(|| format_err!("missing variant struct layout"))?
            .unwrap_struct()
            .clone();
        let disc_read = gc_read_storage_val(
            gc_store,
            gc_ref,
            &actual_fields[0].element_type,
            actual_layout.fields[0].offset,
        )?;
        let disc = match disc_read {
            GcStorageRead::I8(b) => u32::from(b),
            GcStorageRead::I16(s) => u32::from(s),
            GcStorageRead::I32(w) => w as u32,
            other => bail!("invalid discriminant storage {other:?}"),
        };
        let indices = actual_ty.registered_type().rec_group_shared_indices();
        let expected_idx = usize::try_from(disc)
            .ok()
            .and_then(|d| d.checked_add(1))
            .and_then(|idx| indices.get(idx))
            .ok_or_else(|| format_err!("variant discriminant {disc} out of range for GC rec group"))?;
        ensure!(
            *expected_idx == ty_idx,
            "GC variant ref_test failed: runtime type {ty_idx:?} != expected case {disc} type {expected_idx:?}"
        );
        let payload_ty = match ty {
            InterfaceType::Variant(i) => *cx.types[i]
                .cases
                .get_index(disc as usize)
                .ok_or_else(|| format_err!("variant discriminant {disc} out of range"))?
                .1,
            InterfaceType::Option(i) => match disc {
                0 => None,
                1 => Some(cx.types[i].ty),
                _ => bail!("option discriminant {disc} out of range"),
            },
            InterfaceType::Result(i) => match disc {
                0 => cx.types[i].ok,
                1 => cx.types[i].err,
                _ => bail!("result discriminant {disc} out of range"),
            },
            _ => unreachable!(),
        };
        let payload = match payload_ty {
            Some(pty) => {
                ensure!(
                    actual_fields.len() == 2,
                    "expected 2 fields in variant case struct for disc {disc}, got {}",
                    actual_fields.len()
                );
                cx.consume_fuel(size_of::<Val>())?;
                let raw = gc_read_storage_val(
                    gc_store,
                    gc_ref,
                    &actual_fields[1].element_type,
                    actual_layout.fields[1].offset,
                )?;
                Some(Box::new(Self::lift_gc_storage(cx, pty, raw)?))
            }
            None => None,
        };
        Ok(match ty {
            InterfaceType::Variant(i) => {
                let (name, _) = cx.types[i].cases.get_index(disc as usize).unwrap();
                cx.consume_fuel(name.len())?;
                Val::Variant(name.to_string(), payload)
            }
            InterfaceType::Option(_) => Val::Option(payload),
            InterfaceType::Result(_) => {
                if disc == 0 {
                    Val::Result(Ok(payload))
                } else {
                    Val::Result(Err(payload))
                }
            }
            _ => unreachable!(),
        })
    }

    /// Lower a slice of `gc`-ABI values into `dst` (flat or `#773` overflow
    /// tuple struct), keeping every allocation rooted in one `RootScope`.
    #[cfg(feature = "gc")]
    pub(crate) fn lower_gc_params<T: 'static>(
        cx: &mut LowerContext<'_, T>,
        tys: &[InterfaceType],
        vals: &[Val],
        dst: &mut [MaybeUninit<ValRaw>],
    ) -> Result<()> {
        ensure!(
            tys.len() == vals.len(),
            "expected {} argument(s), got {}",
            tys.len(),
            vals.len()
        );
        cx.ensure_gc_store()?;
        let core_params: Vec<WasmValType> = cx.core_func_type().params().to_vec();
        let engine = cx.engine().clone();
        let encoding = cx.options().string_encoding;
        let types = cx.types;
        let instance = cx.instance_handle();
        let options = cx.options_index();

        let boxed_products = is_legacy_boxed_products(types, &engine, tys, &core_params);
        let is_overflow_tuple = is_gc_overflow_params(
            types,
            &engine,
            tys,
            &core_params,
            wasmtime_environ::component::MAX_FLAT_PARAMS,
        );

        let mut scope = RootScope::new(cx.store.as_context_mut());
        let lowered = {
            let mut gcx = GcValLowerCtx {
                scope: &mut scope,
                engine: &engine,
                types,
                encoding,
                instance,
                options,
            };
            if is_overflow_tuple {
                let WasmValType::Ref(r) = core_params[0] else {
                    bail!("expected struct ref for GC overflow params");
                };
                let struct_ty = struct_type_from_heap(&engine, &r.heap_type)?;
                let wasm_fields = struct_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                ensure!(
                    wasm_fields.len() == vals.len(),
                    "overflow params struct field count {} != {}",
                    wasm_fields.len(),
                    vals.len()
                );
                let mut field_vals = Vec::with_capacity(vals.len());
                for ((val, ty), wf) in vals.iter().zip(tys.iter()).zip(wasm_fields.iter()) {
                    let lv = val.lower_gc_storage(&mut gcx, *ty, &wf.element_type)?;
                    field_vals.push(lv.to_core_val(&wf.element_type)?);
                }
                let pre = StructRefPre::_new(gcx.scope.as_context_mut().0, struct_ty);
                let s = StructRef::new(&mut *gcx.scope, &pre, &field_vals)?;
                vec![LoweredGcVal::Any(s.to_anyref())]
            } else {
                let mut core_iter = core_params.iter();
                let mut out = Vec::with_capacity(core_params.len());
                for (val, ty) in vals.iter().zip(tys.iter()) {
                    val.lower_gc_flat(&mut gcx, *ty, &mut core_iter, boxed_products, &mut out)?;
                }
                ensure!(
                    core_iter.next().is_none(),
                    "unconsumed core param types during GC lower"
                );
                out
            }
        };
        write_gc_lowered_slots(scope.as_context_mut().0, &lowered, dst)
    }

    /// Lower a slice of `gc`-ABI results into `dst` (flat or `> 16` single-ref
    /// overflow), keeping every allocation rooted in one `RootScope`.
    #[cfg(feature = "gc")]
    pub(crate) fn lower_gc_results<T: 'static>(
        cx: &mut LowerContext<'_, T>,
        tys: &[InterfaceType],
        vals: &[Val],
        core_results: &[WasmValType],
        dst: &mut [MaybeUninit<ValRaw>],
    ) -> Result<()> {
        ensure!(
            tys.len() == vals.len(),
            "expected {} result(s), got {}",
            tys.len(),
            vals.len()
        );
        cx.ensure_gc_store()?;
        let engine = cx.engine().clone();
        let encoding = cx.options().string_encoding;
        let types = cx.types;
        let instance = cx.instance_handle();
        let options = cx.options_index();
        let is_overflow = gc_flat_count_list(
            types,
            tys,
            crate::component::func::MAX_FLAT_GC_RESULTS,
        )
        .is_none();
        let boxed_products =
            !is_overflow && is_legacy_boxed_products(types, &engine, tys, core_results);

        let mut scope = RootScope::new(cx.store.as_context_mut());
        let lowered = {
            let mut gcx = GcValLowerCtx {
                scope: &mut scope,
                engine: &engine,
                types,
                encoding,
                instance,
                options,
            };
            if is_overflow {
                ensure!(
                    vals.len() == 1 && core_results.len() == 1,
                    "GC overflow result must be a single value"
                );
                let storage_ty = WasmStorageType::Val(core_results[0]);
                vec![vals[0].lower_gc_storage(&mut gcx, tys[0], &storage_ty)?]
            } else {
                let mut core_iter = core_results.iter();
                let mut out = Vec::with_capacity(core_results.len());
                for (val, ty) in vals.iter().zip(tys.iter()) {
                    val.lower_gc_flat(&mut gcx, *ty, &mut core_iter, boxed_products, &mut out)?;
                }
                ensure!(
                    core_iter.next().is_none(),
                    "unconsumed core result types during GC lower"
                );
                out
            }
        };
        write_gc_lowered_slots(scope.as_context_mut().0, &lowered, dst)
    }

    #[cfg(feature = "gc")]
    fn lower_gc_flat<T: 'static>(
        &self,
        gcx: &mut GcValLowerCtx<'_, '_, T>,
        ty: InterfaceType,
        core_tys: &mut Iter<'_, WasmValType>,
        boxed_products: bool,
        out: &mut Vec<LoweredGcVal>,
    ) -> Result<()> {
        match (ty, self) {
            (InterfaceType::Record(i), Val::Record(values)) if !boxed_products => {
                let rty = &gcx.types[i];
                if rty.fields.len() != values.len() {
                    bail!(
                        "expected {} fields, got {}",
                        rty.fields.len(),
                        values.len()
                    );
                }
                for ((name, value), field) in values.iter().zip(rty.fields.iter()) {
                    if **name != *field.name {
                        bail!("expected field `{}`, got `{name}`", field.name);
                    }
                    value.lower_gc_flat(gcx, field.ty, core_tys, false, out)?;
                }
                Ok(())
            }
            (InterfaceType::Tuple(i), Val::Tuple(values)) if !boxed_products => {
                let tty = &gcx.types[i];
                if tty.types.len() != values.len() {
                    bail!("expected {} types, got {}", tty.types.len(), values.len());
                }
                for (value, fty) in values.iter().zip(tty.types.iter()) {
                    value.lower_gc_flat(gcx, *fty, core_tys, false, out)?;
                }
                Ok(())
            }
            _ => {
                let core_ty = *next_core_ty(core_tys)?;
                let storage_ty = WasmStorageType::Val(core_ty);
                out.push(self.lower_gc_storage(gcx, ty, &storage_ty)?);
                Ok(())
            }
        }
    }

    #[cfg(feature = "gc")]
    pub(crate) fn lower_gc_storage<T: 'static>(
        &self,
        gcx: &mut GcValLowerCtx<'_, '_, T>,
        ty: InterfaceType,
        target: &WasmStorageType,
    ) -> Result<LoweredGcVal> {
        Ok(match (ty, self) {
            (InterfaceType::Bool, Val::Bool(v)) => LoweredGcVal::Raw(ValRaw::i32(*v as i32)),
            (InterfaceType::S8, Val::S8(v)) => LoweredGcVal::Raw(ValRaw::i32(i32::from(*v))),
            (InterfaceType::U8, Val::U8(v)) => LoweredGcVal::Raw(ValRaw::u32(u32::from(*v))),
            (InterfaceType::S16, Val::S16(v)) => LoweredGcVal::Raw(ValRaw::i32(i32::from(*v))),
            (InterfaceType::U16, Val::U16(v)) => LoweredGcVal::Raw(ValRaw::u32(u32::from(*v))),
            (InterfaceType::S32, Val::S32(v)) => LoweredGcVal::Raw(ValRaw::i32(*v)),
            (InterfaceType::U32, Val::U32(v)) => LoweredGcVal::Raw(ValRaw::u32(*v)),
            (InterfaceType::S64, Val::S64(v)) => LoweredGcVal::Raw(ValRaw::i64(*v)),
            (InterfaceType::U64, Val::U64(v)) => LoweredGcVal::Raw(ValRaw::u64(*v)),
            (InterfaceType::Float32, Val::Float32(v)) => {
                LoweredGcVal::Raw(ValRaw::f32(v.to_bits()))
            }
            (InterfaceType::Float64, Val::Float64(v)) => {
                LoweredGcVal::Raw(ValRaw::f64(v.to_bits()))
            }
            (InterfaceType::Char, Val::Char(v)) => LoweredGcVal::Raw(ValRaw::u32(u32::from(*v))),
            (InterfaceType::Enum(i), Val::Enum(name)) => {
                let disc = get_enum_discriminant(&gcx.types[i], name)?;
                LoweredGcVal::Raw(ValRaw::u32(disc))
            }
            (InterfaceType::Flags(i), Val::Flags(flags)) => {
                let fty = &gcx.types[i];
                ensure!(
                    fty.names.len() <= 32,
                    "GC ABI does not support flags with >32 labels"
                );
                let storage = flags_to_storage(fty, flags)?;
                let bits = storage.first().copied().unwrap_or(0);
                LoweredGcVal::Raw(ValRaw::u32(bits))
            }
            (InterfaceType::String, Val::String(s)) => {
                let WasmStorageType::Val(WasmValType::Ref(r)) = target else {
                    bail!("expected ref target for GC string, got `{target}`");
                };
                LoweredGcVal::Any(gc_lower_string(
                    gcx.scope,
                    gcx.engine,
                    gcx.encoding,
                    &r.heap_type,
                    s,
                )?)
            }
            (InterfaceType::Record(i), Val::Record(values)) => {
                let WasmStorageType::Val(WasmValType::Ref(r)) = target else {
                    bail!("expected struct ref target for record, got `{target}`");
                };
                let rty = &gcx.types[i];
                if rty.fields.len() != values.len() {
                    bail!(
                        "expected {} fields, got {}",
                        rty.fields.len(),
                        values.len()
                    );
                }
                let struct_ty = struct_type_from_heap(gcx.engine, &r.heap_type)?;
                let wasm_fields = struct_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                ensure!(
                    wasm_fields.len() == values.len(),
                    "struct field count {} != {}",
                    wasm_fields.len(),
                    values.len()
                );
                let mut core_fields = Vec::with_capacity(values.len());
                for (((name, val), field), wf) in values
                    .iter()
                    .zip(rty.fields.iter())
                    .zip(wasm_fields.iter())
                {
                    if **name != *field.name {
                        bail!("expected field `{}`, got `{name}`", field.name);
                    }
                    let lv = val.lower_gc_storage(gcx, field.ty, &wf.element_type)?;
                    core_fields.push(lv.to_core_val(&wf.element_type)?);
                }
                let pre = StructRefPre::_new(gcx.scope.as_context_mut().0, struct_ty);
                LoweredGcVal::Any(StructRef::new(&mut *gcx.scope, &pre, &core_fields)?.to_anyref())
            }
            (InterfaceType::Tuple(i), Val::Tuple(values)) => {
                let WasmStorageType::Val(WasmValType::Ref(r)) = target else {
                    bail!("expected struct ref target for tuple, got `{target}`");
                };
                let tty = &gcx.types[i];
                if tty.types.len() != values.len() {
                    bail!("expected {} types, got {}", tty.types.len(), values.len());
                }
                let struct_ty = struct_type_from_heap(gcx.engine, &r.heap_type)?;
                let wasm_fields = struct_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                ensure!(
                    wasm_fields.len() == values.len(),
                    "struct field count {} != {}",
                    wasm_fields.len(),
                    values.len()
                );
                let mut core_fields = Vec::with_capacity(values.len());
                for ((val, fty), wf) in values
                    .iter()
                    .zip(tty.types.iter())
                    .zip(wasm_fields.iter())
                {
                    let lv = val.lower_gc_storage(gcx, *fty, &wf.element_type)?;
                    core_fields.push(lv.to_core_val(&wf.element_type)?);
                }
                let pre = StructRefPre::_new(gcx.scope.as_context_mut().0, struct_ty);
                LoweredGcVal::Any(StructRef::new(&mut *gcx.scope, &pre, &core_fields)?.to_anyref())
            }
            (InterfaceType::List(i), Val::List(values)) => {
                let elem_ty = gcx.types[i].element;
                Self::lower_gc_array(gcx, elem_ty, values, target)?
            }
            (InterfaceType::FixedLengthList(i), Val::FixedLengthList(values)) => {
                let fty = &gcx.types[i];
                if fty.size as usize != values.len() {
                    bail!("expected vec of size {}, got {}", fty.size, values.len());
                }
                Self::lower_gc_array(gcx, fty.element, values, target)?
            }
            (InterfaceType::Variant(i), Val::Variant(name, payload)) => {
                let gv = GenericVariant::variant(&gcx.types[i], name, payload)?;
                Self::lower_gc_variant(gcx, gv.discriminant, gv.payload, target)?
            }
            (InterfaceType::Option(i), Val::Option(payload)) => {
                let gv = GenericVariant::option(&gcx.types[i], payload);
                Self::lower_gc_variant(gcx, gv.discriminant, gv.payload, target)?
            }
            (InterfaceType::Result(i), Val::Result(r)) => {
                let gv = GenericVariant::result(&gcx.types[i], r)?;
                Self::lower_gc_variant(gcx, gv.discriminant, gv.payload, target)?
            }
            (InterfaceType::Own(_) | InterfaceType::Borrow(_), Val::Resource(res)) => {
                match target {
                    WasmStorageType::Val(WasmValType::I32) => {
                        let mut lower =
                            LowerContext::new_without_realloc(gcx.scope.as_context_mut(), gcx.options, gcx.instance);
                        let mut slot = MaybeUninit::uninit();
                        res.linear_lower_to_flat(&mut lower, ty, &mut slot)?;
                        LoweredGcVal::Raw(unsafe { slot.assume_init() })
                    }
                    WasmStorageType::Val(WasmValType::Ref(_)) => {
                        let table_ty = gc_resource_table_index(ty)?;
                        let mut lower = LowerContext::new_without_realloc(
                            gcx.scope.as_context_mut(),
                            gcx.options,
                            gcx.instance,
                        );
                        let idx = res.lower_to_index(&mut lower, ty)?;
                        gc_box_resource_handle(gcx.scope, gcx.instance, table_ty, idx)?
                    }
                    other => bail!("unexpected target `{other}` for resource"),
                }
            }
            (InterfaceType::Future(_), Val::Future(f)) => match target {
                WasmStorageType::Val(WasmValType::I32) => {
                    let mut lower =
                        LowerContext::new_without_realloc(gcx.scope.as_context_mut(), gcx.options, gcx.instance);
                    let mut slot = MaybeUninit::uninit();
                    f.linear_lower_to_flat(&mut lower, ty, &mut slot)?;
                    LoweredGcVal::Raw(unsafe { slot.assume_init() })
                }
                #[cfg(feature = "component-model-async")]
                WasmStorageType::Val(WasmValType::Ref(_)) => {
                    let runtime_instance = gc_async_table_instance(gcx.types, ty)?;
                    let mut lower = LowerContext::new_without_realloc(
                        gcx.scope.as_context_mut(),
                        gcx.options,
                        gcx.instance,
                    );
                    let idx = f.lower_to_index(&mut lower, ty)?;
                    gc_box_async_handle(gcx.scope, gcx.instance, runtime_instance, idx)?
                }
                #[cfg(not(feature = "component-model-async"))]
                WasmStorageType::Val(WasmValType::Ref(_)) => {
                    let _ = f;
                    bail!("support for component-model-async disabled at compile time")
                }
                other => bail!("unexpected target `{other}` for future"),
            },
            (InterfaceType::Stream(_), Val::Stream(s)) => match target {
                WasmStorageType::Val(WasmValType::I32) => {
                    let mut lower =
                        LowerContext::new_without_realloc(gcx.scope.as_context_mut(), gcx.options, gcx.instance);
                    let mut slot = MaybeUninit::uninit();
                    s.linear_lower_to_flat(&mut lower, ty, &mut slot)?;
                    LoweredGcVal::Raw(unsafe { slot.assume_init() })
                }
                #[cfg(feature = "component-model-async")]
                WasmStorageType::Val(WasmValType::Ref(_)) => {
                    let runtime_instance = gc_async_table_instance(gcx.types, ty)?;
                    let mut lower = LowerContext::new_without_realloc(
                        gcx.scope.as_context_mut(),
                        gcx.options,
                        gcx.instance,
                    );
                    let idx = s.lower_to_index(&mut lower, ty)?;
                    gc_box_async_handle(gcx.scope, gcx.instance, runtime_instance, idx)?
                }
                #[cfg(not(feature = "component-model-async"))]
                WasmStorageType::Val(WasmValType::Ref(_)) => {
                    let _ = s;
                    bail!("support for component-model-async disabled at compile time")
                }
                other => bail!("unexpected target `{other}` for stream"),
            },
            (InterfaceType::ErrorContext(_), Val::ErrorContext(ErrorContextAny(rep))) => {
                match target {
                    WasmStorageType::Val(WasmValType::I32) => {
                        let mut lower = LowerContext::new_without_realloc(
                            gcx.scope.as_context_mut(),
                            gcx.options,
                            gcx.instance,
                        );
                        let idx = concurrent::lower_error_context_to_index(*rep, &mut lower, ty)?;
                        LoweredGcVal::Raw(ValRaw::u32(idx))
                    }
                    #[cfg(feature = "component-model-async")]
                    WasmStorageType::Val(WasmValType::Ref(_)) => {
                        let runtime_instance = gc_async_table_instance(gcx.types, ty)?;
                        let mut lower = LowerContext::new_without_realloc(
                            gcx.scope.as_context_mut(),
                            gcx.options,
                            gcx.instance,
                        );
                        let idx = concurrent::lower_error_context_to_index(*rep, &mut lower, ty)?;
                        gc_box_async_handle(gcx.scope, gcx.instance, runtime_instance, idx)?
                    }
                    #[cfg(not(feature = "component-model-async"))]
                    WasmStorageType::Val(WasmValType::Ref(_)) => {
                        let _ = rep;
                        bail!("support for component-model-async disabled at compile time")
                    }
                    other => bail!("unexpected target `{other}` for error-context"),
                }
            }
            (InterfaceType::Map(_), Val::Map(_)) => {
                bail!("GC lowering for component `map` type is not yet implemented")
            }
            _ => return unexpected(ty, self),
        })
    }

    #[cfg(feature = "gc")]
    fn lower_gc_array<T: 'static>(
        gcx: &mut GcValLowerCtx<'_, '_, T>,
        elem_ty: InterfaceType,
        values: &[Val],
        target: &WasmStorageType,
    ) -> Result<LoweredGcVal> {
        let WasmStorageType::Val(WasmValType::Ref(r)) = target else {
            bail!("expected array ref target for list, got `{target}`");
        };
        let array_ty = array_type_from_heap(gcx.engine, &r.heap_type)?;
        let elem_storage_ty = array_ty.registered_type().unwrap_array().0.element_type;

        if matches!(elem_ty, InterfaceType::U8 | InterfaceType::S8)
            && elem_storage_ty == WasmStorageType::I8
        {
            let mut bytes = Vec::with_capacity(values.len());
            for val in values {
                match (elem_ty, val) {
                    (InterfaceType::U8, Val::U8(b)) => bytes.push(*b),
                    (InterfaceType::S8, Val::S8(b)) => bytes.push(*b as u8),
                    _ => return unexpected(elem_ty, val),
                }
            }
            return Ok(LoweredGcVal::Any(gc_lower_u8_slice(
                gcx.scope,
                gcx.engine,
                &r.heap_type,
                &bytes,
            )?));
        }

        let mut elems = Vec::with_capacity(values.len());
        for val in values {
            let lv = val.lower_gc_storage(gcx, elem_ty, &elem_storage_ty)?;
            elems.push(lv.to_core_val(&elem_storage_ty)?);
        }
        let pre = ArrayRefPre::_new(gcx.scope.as_context_mut().0, array_ty);
        Ok(LoweredGcVal::Any(
            ArrayRef::new_fixed(&mut *gcx.scope, &pre, &elems)?.to_anyref(),
        ))
    }

    #[cfg(feature = "gc")]
    fn lower_gc_variant<T: 'static>(
        gcx: &mut GcValLowerCtx<'_, '_, T>,
        disc: u32,
        payload: Option<(&Val, InterfaceType)>,
        target: &WasmStorageType,
    ) -> Result<LoweredGcVal> {
        match target {
            WasmStorageType::I8 | WasmStorageType::I16 | WasmStorageType::Val(WasmValType::I32) => {
                ensure!(
                    payload.is_none(),
                    "unexpected payload for scalar-lowered variant"
                );
                Ok(LoweredGcVal::Raw(ValRaw::u32(disc)))
            }
            WasmStorageType::Val(WasmValType::Ref(r)) => {
                let base_ty = struct_type_from_heap(gcx.engine, &r.heap_type)?;
                if base_ty.registered_type().rec_group_shared_indices().len() <= 1
                    && base_ty.fields().len() == 0
                {
                    bail!("variant GC representation requires component-model#773 wasm-tools");
                }
                let case_ty = gc_variant_case_struct_type(gcx.engine, &base_ty, disc)?;
                let wasm_fields = case_ty
                    .registered_type()
                    .unwrap_struct()
                    .fields
                    .clone();
                let mut fields = Vec::with_capacity(wasm_fields.len());
                fields.push(crate::Val::I32(disc as i32));
                if let Some((pval, pty)) = payload {
                    ensure!(
                        wasm_fields.len() == 2,
                        "expected payload field in variant case struct {disc}"
                    );
                    let lv = pval.lower_gc_storage(gcx, pty, &wasm_fields[1].element_type)?;
                    fields.push(lv.to_core_val(&wasm_fields[1].element_type)?);
                }
                let pre = StructRefPre::_new(gcx.scope.as_context_mut().0, case_ty);
                Ok(LoweredGcVal::Any(
                    StructRef::new(&mut *gcx.scope, &pre, &fields)?.to_anyref(),
                ))
            }
            other => bail!("unexpected target `{other}` for variant"),
        }
    }

    /// Deserialize a value of this type from core Wasm stack values.
    pub(crate) fn lift(
        cx: &mut LiftContext<'_>,
        ty: InterfaceType,
        src: &mut Iter<'_, ValRaw>,
    ) -> Result<Val> {
        Ok(match ty {
            InterfaceType::Bool => Val::Bool(bool::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::S8 => Val::S8(i8::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::U8 => Val::U8(u8::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::S16 => Val::S16(i16::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::U16 => Val::U16(u16::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::S32 => Val::S32(i32::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::U32 => Val::U32(u32::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::S64 => Val::S64(i64::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::U64 => Val::U64(u64::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::Float32 => Val::Float32(f32::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::Float64 => Val::Float64(f64::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::Char => Val::Char(char::linear_lift_from_flat(cx, ty, next(src))?),
            InterfaceType::Own(_) | InterfaceType::Borrow(_) => {
                Val::Resource(ResourceAny::linear_lift_from_flat(cx, ty, next(src))?)
            }
            InterfaceType::String => Val::String(<_>::linear_lift_from_flat(
                cx,
                ty,
                &[*next(src), *next(src)],
            )?),
            InterfaceType::List(i) => {
                let (ptr, len) = lift_flat_pointer_pair(cx, src)?;
                load_list(cx, i, ptr, len)?
            }
            InterfaceType::Map(i) => {
                let (ptr, len) = lift_flat_pointer_pair(cx, src)?;
                load_map(cx, i, ptr, len)?
            }
            InterfaceType::Record(i) => {
                let fields = &cx.types[i].fields;
                cx.consume_fuel_array(fields.len(), size_of::<(String, Val)>())?;
                let fields = fields.iter().map(|field| {
                    let val = Self::lift(cx, field.ty, src)?;
                    cx.consume_fuel(field.name.len())?;
                    Ok((field.name.to_string(), val))
                });
                Val::Record(fields.try_collect::<TryVec<_>, Error>()?.into())
            }
            InterfaceType::Tuple(i) => {
                let types = &cx.types[i].types;
                cx.consume_fuel_array(types.len(), size_of::<Val>())?;
                let vals = types.iter().map(|ty| Self::lift(cx, *ty, src));
                Val::Tuple(vals.try_collect::<TryVec<_>, Error>()?.into())
            }
            InterfaceType::Variant(i) => {
                let vty = &cx.types[i];
                let (discriminant, value) = lift_variant(
                    cx,
                    cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap(),
                    vty.cases.values().copied(),
                    src,
                )?;

                let (k, _) = vty.cases.get_index(discriminant as usize).unwrap();
                cx.consume_fuel(k.len())?;
                Val::Variant(k.to_string(), value)
            }
            InterfaceType::Enum(i) => {
                let ety = &cx.types[i];
                let (discriminant, _) = lift_variant(
                    cx,
                    cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap(),
                    ety.names.iter().map(|_| None),
                    src,
                )?;

                let name = &ety.names[discriminant as usize];
                cx.consume_fuel(name.len())?;
                Val::Enum(name.to_string())
            }
            InterfaceType::Option(i) => {
                let (_discriminant, value) = lift_variant(
                    cx,
                    cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap(),
                    [None, Some(cx.types[i].ty)].into_iter(),
                    src,
                )?;

                Val::Option(value)
            }
            InterfaceType::Result(i) => {
                let result_ty = &cx.types[i];
                let (discriminant, value) = lift_variant(
                    cx,
                    cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap(),
                    [result_ty.ok, result_ty.err].into_iter(),
                    src,
                )?;

                Val::Result(if discriminant == 0 {
                    Ok(value)
                } else {
                    Err(value)
                })
            }
            InterfaceType::Flags(i) => {
                let u32_count = cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap();
                let ty = &cx.types[i];
                let mut flags = Vec::new();
                for i in 0..u32::try_from(u32_count).unwrap() {
                    let bits = u32::linear_lift_from_flat(cx, InterfaceType::U32, next(src))?;
                    push_flags(cx, ty, &mut flags, i * 32, bits)?;
                }

                Val::Flags(flags)
            }
            InterfaceType::Future(_) => {
                Val::Future(FutureAny::linear_lift_from_flat(cx, ty, next(src))?)
            }
            InterfaceType::Stream(_) => {
                Val::Stream(StreamAny::linear_lift_from_flat(cx, ty, next(src))?)
            }
            InterfaceType::ErrorContext(_) => {
                ErrorContext::linear_lift_from_flat(cx, ty, next(src))?.into_val()
            }
            InterfaceType::FixedLengthList(i) => {
                let number_elements = usize::try_from(cx.types[i].size)?;
                cx.consume_fuel_array(number_elements, size_of::<Val>())?;
                let vals = (0..number_elements).map(|_| Self::lift(cx, cx.types[i].element, src));
                Val::FixedLengthList(vals.try_collect::<TryVec<_>, Error>()?.into())
            }
        })
    }

    /// Deserialize a value of this type from the heap.
    pub(crate) fn load(cx: &mut LiftContext<'_>, ty: InterfaceType, bytes: &[u8]) -> Result<Val> {
        Ok(match ty {
            InterfaceType::Bool => Val::Bool(bool::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::S8 => Val::S8(i8::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::U8 => Val::U8(u8::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::S16 => Val::S16(i16::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::U16 => Val::U16(u16::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::S32 => Val::S32(i32::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::U32 => Val::U32(u32::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::S64 => Val::S64(i64::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::U64 => Val::U64(u64::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::Float32 => Val::Float32(f32::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::Float64 => Val::Float64(f64::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::Char => Val::Char(char::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::String => Val::String(<_>::linear_lift_from_memory(cx, ty, bytes)?),
            InterfaceType::Own(_) | InterfaceType::Borrow(_) => {
                Val::Resource(ResourceAny::linear_lift_from_memory(cx, ty, bytes)?)
            }
            InterfaceType::List(i) => {
                let (ptr, len) = load_flat_pointer_pair(bytes);
                load_list(cx, i, ptr, len)?
            }
            InterfaceType::Map(i) => {
                let (ptr, len) = load_flat_pointer_pair(bytes);
                load_map(cx, i, ptr, len)?
            }

            InterfaceType::Record(i) => {
                let mut offset = 0;
                let fields = cx.types[i].fields.iter();
                cx.consume_fuel_array(fields.len(), size_of::<(String, Val)>())?;
                let fields = fields.map(|field| -> Result<(String, Val)> {
                    cx.consume_fuel(field.name.len())?;
                    let abi = cx.types.canonical_abi(&field.ty);
                    let offset = abi.next_field32(&mut offset);
                    let offset = usize::try_from(offset).unwrap();
                    let size = usize::try_from(abi.size32).unwrap();
                    Ok((
                        field.name.to_string(),
                        Val::load(cx, field.ty, &bytes[offset..][..size])?,
                    ))
                });
                Val::Record(fields.try_collect::<TryVec<_>, Error>()?.into())
            }
            InterfaceType::Tuple(i) => {
                let types = cx.types[i].types.iter().copied();
                cx.consume_fuel_array(types.len(), size_of::<Val>())?;
                let mut offset = 0;
                let vals = types.map(|ty| {
                    let abi = cx.types.canonical_abi(&ty);
                    let offset = abi.next_field32(&mut offset);
                    let offset = usize::try_from(offset).unwrap();
                    let size = usize::try_from(abi.size32).unwrap();
                    Val::load(cx, ty, &bytes[offset..][..size])
                });
                Val::Tuple(vals.try_collect::<TryVec<_>, Error>()?.into())
            }
            InterfaceType::Variant(i) => {
                let ty = &cx.types[i];
                let (discriminant, value) =
                    load_variant(cx, &ty.info, ty.cases.values().copied(), bytes)?;

                let (k, _) = ty.cases.get_index(discriminant as usize).unwrap();
                cx.consume_fuel(k.len())?;
                Val::Variant(k.to_string(), value)
            }
            InterfaceType::Enum(i) => {
                let ty = &cx.types[i];
                let (discriminant, _) =
                    load_variant(cx, &ty.info, ty.names.iter().map(|_| None), bytes)?;

                let name = &ty.names[discriminant as usize];
                cx.consume_fuel(name.len())?;
                Val::Enum(name.to_string())
            }
            InterfaceType::Option(i) => {
                let ty = &cx.types[i];
                let (_discriminant, value) =
                    load_variant(cx, &ty.info, [None, Some(ty.ty)].into_iter(), bytes)?;

                Val::Option(value)
            }
            InterfaceType::Result(i) => {
                let ty = &cx.types[i];
                let (discriminant, value) =
                    load_variant(cx, &ty.info, [ty.ok, ty.err].into_iter(), bytes)?;

                Val::Result(if discriminant == 0 {
                    Ok(value)
                } else {
                    Err(value)
                })
            }
            InterfaceType::Flags(i) => {
                let ty = &cx.types[i];
                let mut flags = Vec::new();
                match FlagsSize::from_count(ty.names.len()) {
                    FlagsSize::Size0 => {}
                    FlagsSize::Size1 => {
                        let bits = u8::linear_lift_from_memory(cx, InterfaceType::U8, bytes)?;
                        push_flags(cx, ty, &mut flags, 0, u32::from(bits))?;
                    }
                    FlagsSize::Size2 => {
                        let bits = u16::linear_lift_from_memory(cx, InterfaceType::U16, bytes)?;
                        push_flags(cx, ty, &mut flags, 0, u32::from(bits))?;
                    }
                    FlagsSize::Size4Plus(n) => {
                        for i in 0..n {
                            let bits = u32::linear_lift_from_memory(
                                cx,
                                InterfaceType::U32,
                                &bytes[usize::from(i) * 4..][..4],
                            )?;
                            push_flags(cx, ty, &mut flags, u32::from(i) * 32, bits)?;
                        }
                    }
                }
                Val::Flags(flags)
            }
            InterfaceType::Future(_) => FutureAny::linear_lift_from_memory(cx, ty, bytes)?.into(),
            InterfaceType::Stream(_) => StreamAny::linear_lift_from_memory(cx, ty, bytes)?.into(),
            InterfaceType::ErrorContext(_) => {
                ErrorContext::linear_lift_from_memory(cx, ty, bytes)?.into_val()
            }
            InterfaceType::FixedLengthList(i) => {
                let element_type = cx.types[i].element;
                let abi = cx.types.canonical_abi(&element_type);
                let element_size = usize::try_from(abi.size32)?;
                let number_elements = usize::try_from(cx.types[i].size)?;

                match number_elements.checked_mul(element_size) {
                    Some(total_size) if total_size <= bytes.len() => {
                        cx.consume_fuel_array(number_elements, size_of::<Val>())?;
                        let vals = (0..number_elements).map(|n| {
                            // the match already checked that the whole array fits into usize
                            let offset = element_size.wrapping_mul(n);
                            Val::load(cx, element_type, &bytes[offset..][..element_size])
                        });
                        Val::FixedLengthList(vals.try_collect::<TryVec<_>, Error>()?.into())
                    }
                    _ => bail!("fixed length list out of bounds of memory"),
                }
            }
        })
    }

    /// Serialize this value as core Wasm stack values.
    pub(crate) fn lower<T>(
        &self,
        cx: &mut LowerContext<'_, T>,
        ty: InterfaceType,
        dst: &mut IterMut<'_, MaybeUninit<ValRaw>>,
    ) -> Result<()> {
        match (ty, self) {
            (InterfaceType::Bool, Val::Bool(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Bool, _) => unexpected(ty, self),
            (InterfaceType::S8, Val::S8(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::S8, _) => unexpected(ty, self),
            (InterfaceType::U8, Val::U8(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::U8, _) => unexpected(ty, self),
            (InterfaceType::S16, Val::S16(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::S16, _) => unexpected(ty, self),
            (InterfaceType::U16, Val::U16(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::U16, _) => unexpected(ty, self),
            (InterfaceType::S32, Val::S32(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::S32, _) => unexpected(ty, self),
            (InterfaceType::U32, Val::U32(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::U32, _) => unexpected(ty, self),
            (InterfaceType::S64, Val::S64(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::S64, _) => unexpected(ty, self),
            (InterfaceType::U64, Val::U64(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::U64, _) => unexpected(ty, self),
            (InterfaceType::Float32, Val::Float32(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Float32, _) => unexpected(ty, self),
            (InterfaceType::Float64, Val::Float64(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Float64, _) => unexpected(ty, self),
            (InterfaceType::Char, Val::Char(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Char, _) => unexpected(ty, self),
            // NB: `lower` on `ResourceAny` does its own type-checking, so skip
            // looking at it here.
            (InterfaceType::Borrow(_) | InterfaceType::Own(_), Val::Resource(value)) => {
                value.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Borrow(_) | InterfaceType::Own(_), _) => unexpected(ty, self),
            (InterfaceType::String, Val::String(value)) => {
                let my_dst = &mut MaybeUninit::<[ValRaw; 2]>::uninit();
                value.linear_lower_to_flat(cx, ty, my_dst)?;
                let my_dst = unsafe { my_dst.assume_init() };
                next_mut(dst).write(my_dst[0]);
                next_mut(dst).write(my_dst[1]);
                Ok(())
            }
            (InterfaceType::String, _) => unexpected(ty, self),
            (InterfaceType::List(ty), Val::List(values)) => {
                let ty = &cx.types[ty];
                let (ptr, len) = lower_list(cx, ty.element, values)?;
                next_mut(dst).write(ValRaw::i64(ptr as i64));
                next_mut(dst).write(ValRaw::i64(len as i64));
                Ok(())
            }
            (InterfaceType::List(_), _) => unexpected(ty, self),
            (InterfaceType::Map(ty), Val::Map(pairs)) => {
                let map_ty = &cx.types[ty];
                let (ptr, len) = lower_map(cx, map_ty, pairs)?;
                next_mut(dst).write(ValRaw::i64(ptr as i64));
                next_mut(dst).write(ValRaw::i64(len as i64));
                Ok(())
            }
            (InterfaceType::Map(_), _) => unexpected(ty, self),
            (InterfaceType::Record(ty), Val::Record(values)) => {
                let ty = &cx.types[ty];
                if ty.fields.len() != values.len() {
                    bail!("expected {} fields, got {}", ty.fields.len(), values.len());
                }
                for ((name, value), field) in values.iter().zip(ty.fields.iter()) {
                    if **name != *field.name {
                        bail!("expected field `{}`, got `{name}`", field.name);
                    }
                    value.lower(cx, field.ty, dst)?;
                }
                Ok(())
            }
            (InterfaceType::Record(_), _) => unexpected(ty, self),
            (InterfaceType::Tuple(ty), Val::Tuple(values)) => {
                let ty = &cx.types[ty];
                if ty.types.len() != values.len() {
                    bail!("expected {} types, got {}", ty.types.len(), values.len());
                }
                for (value, ty) in values.iter().zip(ty.types.iter()) {
                    value.lower(cx, *ty, dst)?;
                }
                Ok(())
            }
            (InterfaceType::Tuple(_), _) => unexpected(ty, self),
            (InterfaceType::Variant(ty), Val::Variant(n, v)) => {
                GenericVariant::variant(&cx.types[ty], n, v)?.lower(cx, dst)
            }
            (InterfaceType::Variant(_), _) => unexpected(ty, self),
            (InterfaceType::Option(ty), Val::Option(v)) => {
                GenericVariant::option(&cx.types[ty], v).lower(cx, dst)
            }
            (InterfaceType::Option(_), _) => unexpected(ty, self),
            (InterfaceType::Result(ty), Val::Result(v)) => {
                GenericVariant::result(&cx.types[ty], v)?.lower(cx, dst)
            }
            (InterfaceType::Result(_), _) => unexpected(ty, self),
            (InterfaceType::Enum(ty), Val::Enum(discriminant)) => {
                let discriminant = get_enum_discriminant(&cx.types[ty], discriminant)?;
                next_mut(dst).write(ValRaw::u32(discriminant));
                Ok(())
            }
            (InterfaceType::Enum(_), _) => unexpected(ty, self),
            (InterfaceType::Flags(ty), Val::Flags(value)) => {
                let ty = &cx.types[ty];
                let storage = flags_to_storage(ty, value)?;
                for value in storage {
                    next_mut(dst).write(ValRaw::u32(value));
                }
                Ok(())
            }
            (InterfaceType::Flags(_), _) => unexpected(ty, self),
            (InterfaceType::Future(_), Val::Future(f)) => {
                f.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Future(_), _) => unexpected(ty, self),
            (InterfaceType::Stream(_), Val::Stream(s)) => {
                s.linear_lower_to_flat(cx, ty, next_mut(dst))
            }
            (InterfaceType::Stream(_), _) => unexpected(ty, self),
            (InterfaceType::ErrorContext(_), Val::ErrorContext(ErrorContextAny(rep))) => {
                concurrent::lower_error_context_to_index(*rep, cx, ty)?.linear_lower_to_flat(
                    cx,
                    InterfaceType::U32,
                    next_mut(dst),
                )
            }
            (InterfaceType::ErrorContext(_), _) => unexpected(ty, self),
            (InterfaceType::FixedLengthList(ty), Val::FixedLengthList(values)) => {
                let ty = &cx.types[ty];
                if ty.size as usize != values.len() {
                    bail!("expected vec of size {}, got {}", ty.size, values.len());
                }
                for value in values {
                    value.lower(cx, ty.element, dst)?;
                }
                Ok(())
            }
            (InterfaceType::FixedLengthList(_), _) => unexpected(ty, self),
        }
    }

    /// Serialize this value to the heap at the specified memory location.
    pub(crate) fn store<T>(
        &self,
        cx: &mut LowerContext<'_, T>,
        ty: InterfaceType,
        offset: usize,
    ) -> Result<()> {
        debug_assert!(offset % usize::try_from(cx.types.canonical_abi(&ty).align32)? == 0);

        match (ty, self) {
            (InterfaceType::Bool, Val::Bool(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::Bool, _) => unexpected(ty, self),
            (InterfaceType::U8, Val::U8(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::U8, _) => unexpected(ty, self),
            (InterfaceType::S8, Val::S8(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::S8, _) => unexpected(ty, self),
            (InterfaceType::U16, Val::U16(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::U16, _) => unexpected(ty, self),
            (InterfaceType::S16, Val::S16(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::S16, _) => unexpected(ty, self),
            (InterfaceType::U32, Val::U32(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::U32, _) => unexpected(ty, self),
            (InterfaceType::S32, Val::S32(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::S32, _) => unexpected(ty, self),
            (InterfaceType::U64, Val::U64(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::U64, _) => unexpected(ty, self),
            (InterfaceType::S64, Val::S64(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::S64, _) => unexpected(ty, self),
            (InterfaceType::Float32, Val::Float32(value)) => {
                value.linear_lower_to_memory(cx, ty, offset)
            }
            (InterfaceType::Float32, _) => unexpected(ty, self),
            (InterfaceType::Float64, Val::Float64(value)) => {
                value.linear_lower_to_memory(cx, ty, offset)
            }
            (InterfaceType::Float64, _) => unexpected(ty, self),
            (InterfaceType::Char, Val::Char(value)) => value.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::Char, _) => unexpected(ty, self),
            (InterfaceType::String, Val::String(value)) => {
                value.linear_lower_to_memory(cx, ty, offset)
            }
            (InterfaceType::String, _) => unexpected(ty, self),

            // NB: resources do type-checking when they lower.
            (InterfaceType::Borrow(_) | InterfaceType::Own(_), Val::Resource(value)) => {
                value.linear_lower_to_memory(cx, ty, offset)
            }
            (InterfaceType::Borrow(_) | InterfaceType::Own(_), _) => unexpected(ty, self),
            (InterfaceType::List(ty), Val::List(values)) => {
                let ty = &cx.types[ty];
                let (ptr, len) = lower_list(cx, ty.element, values)?;
                // FIXME(#4311): needs memory64 handling
                *cx.get(offset + 0) = u32::try_from(ptr).unwrap().to_le_bytes();
                *cx.get(offset + 4) = u32::try_from(len).unwrap().to_le_bytes();
                Ok(())
            }
            (InterfaceType::List(_), _) => unexpected(ty, self),
            (InterfaceType::Map(ty_idx), Val::Map(values)) => {
                let map_ty = &cx.types[ty_idx];
                let (ptr, len) = lower_map(cx, map_ty, values)?;
                // FIXME(#4311): needs memory64 handling
                *cx.get(offset + 0) = u32::try_from(ptr).unwrap().to_le_bytes();
                *cx.get(offset + 4) = u32::try_from(len).unwrap().to_le_bytes();
                Ok(())
            }
            (InterfaceType::Map(_), _) => unexpected(ty, self),
            (InterfaceType::Record(ty), Val::Record(values)) => {
                let ty = &cx.types[ty];
                if ty.fields.len() != values.len() {
                    bail!("expected {} fields, got {}", ty.fields.len(), values.len());
                }
                let mut offset = offset;
                for ((name, value), field) in values.iter().zip(ty.fields.iter()) {
                    if **name != *field.name {
                        bail!("expected field `{}`, got `{name}`", field.name);
                    }
                    value.store(
                        cx,
                        field.ty,
                        cx.types
                            .canonical_abi(&field.ty)
                            .next_field32_size(&mut offset),
                    )?;
                }
                Ok(())
            }
            (InterfaceType::Record(_), _) => unexpected(ty, self),
            (InterfaceType::Tuple(ty), Val::Tuple(values)) => {
                let ty = &cx.types[ty];
                if ty.types.len() != values.len() {
                    bail!("expected {} types, got {}", ty.types.len(), values.len());
                }
                let mut offset = offset;
                for (value, ty) in values.iter().zip(ty.types.iter()) {
                    value.store(
                        cx,
                        *ty,
                        cx.types.canonical_abi(ty).next_field32_size(&mut offset),
                    )?;
                }
                Ok(())
            }
            (InterfaceType::Tuple(_), _) => unexpected(ty, self),

            (InterfaceType::Variant(ty), Val::Variant(n, v)) => {
                GenericVariant::variant(&cx.types[ty], n, v)?.store(cx, offset)
            }
            (InterfaceType::Variant(_), _) => unexpected(ty, self),
            (InterfaceType::Enum(ty), Val::Enum(v)) => {
                GenericVariant::enum_(&cx.types[ty], v)?.store(cx, offset)
            }
            (InterfaceType::Enum(_), _) => unexpected(ty, self),
            (InterfaceType::Option(ty), Val::Option(v)) => {
                GenericVariant::option(&cx.types[ty], v).store(cx, offset)
            }
            (InterfaceType::Option(_), _) => unexpected(ty, self),
            (InterfaceType::Result(ty), Val::Result(v)) => {
                GenericVariant::result(&cx.types[ty], v)?.store(cx, offset)
            }
            (InterfaceType::Result(_), _) => unexpected(ty, self),

            (InterfaceType::Flags(ty), Val::Flags(flags)) => {
                let ty = &cx.types[ty];
                let storage = flags_to_storage(ty, flags)?;
                match FlagsSize::from_count(ty.names.len()) {
                    FlagsSize::Size0 => {}
                    FlagsSize::Size1 => u8::try_from(storage[0]).unwrap().linear_lower_to_memory(
                        cx,
                        InterfaceType::U8,
                        offset,
                    )?,
                    FlagsSize::Size2 => u16::try_from(storage[0]).unwrap().linear_lower_to_memory(
                        cx,
                        InterfaceType::U16,
                        offset,
                    )?,
                    FlagsSize::Size4Plus(_) => {
                        let mut offset = offset;
                        for value in storage {
                            value.linear_lower_to_memory(cx, InterfaceType::U32, offset)?;
                            offset += 4;
                        }
                    }
                }
                Ok(())
            }
            (InterfaceType::Flags(_), _) => unexpected(ty, self),
            (InterfaceType::Future(_), Val::Future(f)) => f.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::Future(_), _) => unexpected(ty, self),
            (InterfaceType::Stream(_), Val::Stream(s)) => s.linear_lower_to_memory(cx, ty, offset),
            (InterfaceType::Stream(_), _) => unexpected(ty, self),
            (InterfaceType::ErrorContext(_), Val::ErrorContext(ErrorContextAny(rep))) => {
                concurrent::lower_error_context_to_index(*rep, cx, ty)?.linear_lower_to_memory(
                    cx,
                    InterfaceType::U32,
                    offset,
                )
            }
            (InterfaceType::ErrorContext(_), _) => unexpected(ty, self),
            (InterfaceType::FixedLengthList(ty), Val::FixedLengthList(values)) => {
                let ty = &cx.types[ty];
                if ty.size as usize != values.len() {
                    bail!("expected {} types, got {}", ty.size, values.len());
                }
                let elemsize = cx.types.canonical_abi(&ty.element).size32 as usize;
                for (n, value) in values.iter().enumerate() {
                    value.store(cx, ty.element, offset + elemsize * n)?;
                }
                Ok(())
            }
            (InterfaceType::FixedLengthList(_), _) => unexpected(ty, self),
        }
    }

    pub(crate) fn desc(&self) -> &'static str {
        match self {
            Val::Bool(_) => "bool",
            Val::U8(_) => "u8",
            Val::S8(_) => "s8",
            Val::U16(_) => "u16",
            Val::S16(_) => "s16",
            Val::U32(_) => "u32",
            Val::S32(_) => "s32",
            Val::U64(_) => "u64",
            Val::S64(_) => "s64",
            Val::Float32(_) => "f32",
            Val::Float64(_) => "f64",
            Val::Char(_) => "char",
            Val::List(_) => "list",
            Val::Map(_) => "map",
            Val::String(_) => "string",
            Val::Record(_) => "record",
            Val::Enum(_) => "enum",
            Val::Variant(..) => "variant",
            Val::Tuple(_) => "tuple",
            Val::Option(_) => "option",
            Val::Result(_) => "result",
            Val::Resource(_) => "resource",
            Val::Flags(_) => "flags",
            Val::Future(_) => "future",
            Val::Stream(_) => "stream",
            Val::ErrorContext(_) => "error-context",
            Val::FixedLengthList(_) => "list<_, N>",
        }
    }

    /// Deserialize a [`Val`] from its [`crate::component::wasm_wave`] encoding. Deserialization
    /// requires a target [`crate::component::Type`].
    #[cfg(feature = "wave")]
    pub fn from_wave(ty: &crate::component::Type, s: &str) -> Result<Self> {
        Ok(wasm_wave::from_str(ty, s)?)
    }

    /// Serialize a [`Val`] to its [`crate::component::wasm_wave`] encoding.
    #[cfg(feature = "wave")]
    pub fn to_wave(&self) -> Result<String> {
        Ok(wasm_wave::to_string(self)?)
    }
}

impl PartialEq for Val {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            // IEEE 754 equality considers NaN inequal to NaN and negative zero
            // equal to positive zero, however we do the opposite here, because
            // this logic is used by testing and fuzzing, which want to know
            // whether two values are semantically the same, rather than
            // numerically equal.
            (Self::Float32(l), Self::Float32(r)) => {
                (*l != 0.0 && l == r)
                    || (*l == 0.0 && l.to_bits() == r.to_bits())
                    || (l.is_nan() && r.is_nan())
            }
            (Self::Float32(_), _) => false,
            (Self::Float64(l), Self::Float64(r)) => {
                (*l != 0.0 && l == r)
                    || (*l == 0.0 && l.to_bits() == r.to_bits())
                    || (l.is_nan() && r.is_nan())
            }
            (Self::Float64(_), _) => false,

            (Self::Bool(l), Self::Bool(r)) => l == r,
            (Self::Bool(_), _) => false,
            (Self::S8(l), Self::S8(r)) => l == r,
            (Self::S8(_), _) => false,
            (Self::U8(l), Self::U8(r)) => l == r,
            (Self::U8(_), _) => false,
            (Self::S16(l), Self::S16(r)) => l == r,
            (Self::S16(_), _) => false,
            (Self::U16(l), Self::U16(r)) => l == r,
            (Self::U16(_), _) => false,
            (Self::S32(l), Self::S32(r)) => l == r,
            (Self::S32(_), _) => false,
            (Self::U32(l), Self::U32(r)) => l == r,
            (Self::U32(_), _) => false,
            (Self::S64(l), Self::S64(r)) => l == r,
            (Self::S64(_), _) => false,
            (Self::U64(l), Self::U64(r)) => l == r,
            (Self::U64(_), _) => false,
            (Self::Char(l), Self::Char(r)) => l == r,
            (Self::Char(_), _) => false,
            (Self::String(l), Self::String(r)) => l == r,
            (Self::String(_), _) => false,
            (Self::List(l), Self::List(r)) => l == r,
            (Self::List(_), _) => false,
            (Self::Map(l), Self::Map(r)) => l == r,
            (Self::Map(_), _) => false,
            (Self::Record(l), Self::Record(r)) => l == r,
            (Self::Record(_), _) => false,
            (Self::Tuple(l), Self::Tuple(r)) => l == r,
            (Self::Tuple(_), _) => false,
            (Self::Variant(ln, lv), Self::Variant(rn, rv)) => ln == rn && lv == rv,
            (Self::Variant(..), _) => false,
            (Self::Enum(l), Self::Enum(r)) => l == r,
            (Self::Enum(_), _) => false,
            (Self::Option(l), Self::Option(r)) => l == r,
            (Self::Option(_), _) => false,
            (Self::Result(l), Self::Result(r)) => l == r,
            (Self::Result(_), _) => false,
            (Self::Flags(l), Self::Flags(r)) => l == r,
            (Self::Flags(_), _) => false,
            (Self::Resource(l), Self::Resource(r)) => l == r,
            (Self::Resource(_), _) => false,
            (Self::Future(l), Self::Future(r)) => l == r,
            (Self::Future(_), _) => false,
            (Self::Stream(l), Self::Stream(r)) => l == r,
            (Self::Stream(_), _) => false,
            (Self::ErrorContext(l), Self::ErrorContext(r)) => l == r,
            (Self::ErrorContext(_), _) => false,
            (Self::FixedLengthList(l), Self::FixedLengthList(r)) => l == r,
            (Self::FixedLengthList(_), _) => false,
        }
    }
}

impl Eq for Val {}

struct GenericVariant<'a> {
    discriminant: u32,
    payload: Option<(&'a Val, InterfaceType)>,
    abi: &'a CanonicalAbiInfo,
    info: &'a VariantInfo,
}

impl GenericVariant<'_> {
    fn result<'a>(
        ty: &'a TypeResult,
        r: &'a Result<Option<Box<Val>>, Option<Box<Val>>>,
    ) -> Result<GenericVariant<'a>> {
        let (discriminant, payload) = match r {
            Ok(val) => {
                let payload = match (val, ty.ok) {
                    (Some(val), Some(ty)) => Some((&**val, ty)),
                    (None, None) => None,
                    (Some(_), None) => {
                        bail!("payload provided to `ok` but not expected");
                    }
                    (None, Some(_)) => {
                        bail!("payload expected to `ok` but not provided");
                    }
                };
                (0, payload)
            }
            Err(val) => {
                let payload = match (val, ty.err) {
                    (Some(val), Some(ty)) => Some((&**val, ty)),
                    (None, None) => None,
                    (Some(_), None) => {
                        bail!("payload provided to `err` but not expected");
                    }
                    (None, Some(_)) => {
                        bail!("payload expected to `err` but not provided");
                    }
                };
                (1, payload)
            }
        };
        Ok(GenericVariant {
            discriminant,
            payload,
            abi: &ty.abi,
            info: &ty.info,
        })
    }

    fn option<'a>(ty: &'a TypeOption, r: &'a Option<Box<Val>>) -> GenericVariant<'a> {
        let (discriminant, payload) = match r {
            None => (0, None),
            Some(val) => (1, Some((&**val, ty.ty))),
        };
        GenericVariant {
            discriminant,
            payload,
            abi: &ty.abi,
            info: &ty.info,
        }
    }

    fn enum_<'a>(ty: &'a TypeEnum, discriminant: &str) -> Result<GenericVariant<'a>> {
        let discriminant = get_enum_discriminant(ty, discriminant)?;

        Ok(GenericVariant {
            discriminant,
            payload: None,
            abi: &ty.abi,
            info: &ty.info,
        })
    }

    fn variant<'a>(
        ty: &'a TypeVariant,
        discriminant_name: &str,
        payload: &'a Option<Box<Val>>,
    ) -> Result<GenericVariant<'a>> {
        let (discriminant, payload_ty) = get_variant_discriminant(ty, discriminant_name)?;

        let payload = match (payload, payload_ty) {
            (Some(val), Some(ty)) => Some((&**val, *ty)),
            (None, None) => None,
            (Some(_), None) => bail!("did not expect a payload for case `{discriminant_name}`"),
            (None, Some(_)) => bail!("expected a payload for case `{discriminant_name}`"),
        };

        Ok(GenericVariant {
            discriminant,
            payload,
            abi: &ty.abi,
            info: &ty.info,
        })
    }

    fn lower<T>(
        &self,
        cx: &mut LowerContext<'_, T>,
        dst: &mut IterMut<'_, MaybeUninit<ValRaw>>,
    ) -> Result<()> {
        next_mut(dst).write(ValRaw::u32(self.discriminant));

        // For the remaining lowered representation of this variant that
        // the payload didn't write we write out zeros here to ensure
        // the entire variant is written.
        let value_flat = match self.payload {
            Some((value, ty)) => {
                value.lower(cx, ty, dst)?;
                cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap()
            }
            None => 0,
        };
        let variant_flat = self.abi.flat_count(usize::MAX).unwrap();
        for _ in (1 + value_flat)..variant_flat {
            next_mut(dst).write(ValRaw::u64(0));
        }
        Ok(())
    }

    fn store<T>(&self, cx: &mut LowerContext<'_, T>, offset: usize) -> Result<()> {
        match self.info.size {
            DiscriminantSize::Size1 => u8::try_from(self.discriminant)
                .unwrap()
                .linear_lower_to_memory(cx, InterfaceType::U8, offset)?,
            DiscriminantSize::Size2 => u16::try_from(self.discriminant)
                .unwrap()
                .linear_lower_to_memory(cx, InterfaceType::U16, offset)?,
            DiscriminantSize::Size4 => {
                self.discriminant
                    .linear_lower_to_memory(cx, InterfaceType::U32, offset)?
            }
        }

        if let Some((value, ty)) = self.payload {
            let offset = offset + usize::try_from(self.info.payload_offset32).unwrap();
            value.store(cx, ty, offset)?;
        }

        Ok(())
    }
}

fn lift_flat_pointer_pair(
    cx: &mut LiftContext<'_>,
    src: &mut Iter<'_, ValRaw>,
) -> Result<(usize, usize)> {
    // FIXME(#4311): needs memory64 treatment
    let ptr = u32::linear_lift_from_flat(cx, InterfaceType::U32, next(src))? as usize;
    let len = u32::linear_lift_from_flat(cx, InterfaceType::U32, next(src))? as usize;
    Ok((ptr, len))
}

fn load_flat_pointer_pair(bytes: &[u8]) -> (usize, usize) {
    let ptr = u32::from_le_bytes(*bytes[..4].as_array().unwrap()) as usize;
    let len = u32::from_le_bytes(*bytes[4..].as_array().unwrap()) as usize;
    (ptr, len)
}

fn load_list(cx: &mut LiftContext<'_>, ty: TypeListIndex, ptr: usize, len: usize) -> Result<Val> {
    let elem = cx.types[ty].element;
    let abi = cx.types.canonical_abi(&elem);
    let element_size = usize::try_from(abi.size32).unwrap();
    let element_alignment = abi.align32;

    match len
        .checked_mul(element_size)
        .and_then(|len| ptr.checked_add(len))
    {
        Some(n) if n <= cx.memory().len() => cx.consume_fuel_array(len, size_of::<Val>())?,
        _ => bail!("list pointer/length out of bounds of memory"),
    }
    if ptr % usize::try_from(element_alignment)? != 0 {
        bail!("list pointer is not aligned")
    }

    let vals = (0..len).map(|index| {
        Val::load(
            cx,
            elem,
            &cx.memory()[ptr + (index * element_size)..][..element_size],
        )
    });
    Ok(Val::List(vals.try_collect::<TryVec<_>, Error>()?.into()))
}

fn load_map(cx: &mut LiftContext<'_>, ty: TypeMapIndex, ptr: usize, len: usize) -> Result<Val> {
    // Maps are stored as list<tuple<k, v>> in canonical ABI
    let map_ty = &cx.types[ty];
    let key_ty = map_ty.key;
    let value_ty = map_ty.value;

    let key_abi = cx.types.canonical_abi(&key_ty);
    let value_abi = cx.types.canonical_abi(&value_ty);
    let key_size = usize::try_from(key_abi.size32).unwrap();
    let value_size = usize::try_from(value_abi.size32).unwrap();
    let value_offset = usize::try_from(map_ty.value_offset32).unwrap();
    let tuple_alignment = map_ty.entry_abi.align32;
    let tuple_size = usize::try_from(map_ty.entry_abi.size32).unwrap();

    // Bounds check
    match len
        .checked_mul(tuple_size)
        .and_then(|len| ptr.checked_add(len))
    {
        Some(n) if n <= cx.memory().len() => cx.consume_fuel_array(len, size_of::<(Val, Val)>())?,
        _ => bail!("map pointer/length out of bounds of memory"),
    }
    if ptr % usize::try_from(tuple_alignment)? != 0 {
        bail!("map pointer is not aligned")
    }

    // Load each tuple (key, value) into a Vec
    let mut map = Vec::with_capacity(len);
    for index in 0..len {
        let tuple_ptr = ptr + (index * tuple_size);
        let key = Val::load(cx, key_ty, &cx.memory()[tuple_ptr..][..key_size])?;
        let value = Val::load(
            cx,
            value_ty,
            &cx.memory()[tuple_ptr + value_offset..][..value_size],
        )?;
        map.push((key, value));
    }

    Ok(Val::Map(map))
}

fn load_variant(
    cx: &mut LiftContext<'_>,
    info: &VariantInfo,
    mut types: impl ExactSizeIterator<Item = Option<InterfaceType>>,
    bytes: &[u8],
) -> Result<(u32, Option<Box<Val>>)> {
    let discriminant = match info.size {
        DiscriminantSize::Size1 => u32::from(u8::linear_lift_from_memory(
            cx,
            InterfaceType::U8,
            &bytes[..1],
        )?),
        DiscriminantSize::Size2 => u32::from(u16::linear_lift_from_memory(
            cx,
            InterfaceType::U16,
            &bytes[..2],
        )?),
        DiscriminantSize::Size4 => {
            u32::linear_lift_from_memory(cx, InterfaceType::U32, &bytes[..4])?
        }
    };
    let len = types.len();
    let case_ty = types
        .nth(discriminant as usize)
        .ok_or_else(|| format_err!("discriminant {discriminant} out of range [0..{len})"))?;
    let value = match case_ty {
        Some(case_ty) => {
            cx.consume_fuel(size_of::<Val>())?;
            let payload_offset = usize::try_from(info.payload_offset32).unwrap();
            let case_abi = cx.types.canonical_abi(&case_ty);
            let case_size = usize::try_from(case_abi.size32).unwrap();
            Some(Box::new(Val::load(
                cx,
                case_ty,
                &bytes[payload_offset..][..case_size],
            )?))
        }
        None => None,
    };
    Ok((discriminant, value))
}

fn lift_variant(
    cx: &mut LiftContext<'_>,
    flatten_count: usize,
    mut types: impl ExactSizeIterator<Item = Option<InterfaceType>>,
    src: &mut Iter<'_, ValRaw>,
) -> Result<(u32, Option<Box<Val>>)> {
    let len = types.len();
    let discriminant = next(src).get_u32();
    let ty = types
        .nth(discriminant as usize)
        .ok_or_else(|| format_err!("discriminant {discriminant} out of range [0..{len})"))?;
    let (value, value_flat) = match ty {
        Some(ty) => {
            cx.consume_fuel(size_of::<Val>())?;
            (
                Some(Box::new(Val::lift(cx, ty, src)?)),
                cx.types.canonical_abi(&ty).flat_count(usize::MAX).unwrap(),
            )
        }
        None => (None, 0),
    };
    for _ in (1 + value_flat)..flatten_count {
        next(src);
    }
    Ok((discriminant, value))
}

/// Lower a list with the specified element type and values.
fn lower_list<T>(
    cx: &mut LowerContext<'_, T>,
    element_type: InterfaceType,
    items: &[Val],
) -> Result<(usize, usize)> {
    let abi = cx.types.canonical_abi(&element_type);
    let elt_size = usize::try_from(abi.size32)?;
    let elt_align = abi.align32;
    let size = items
        .len()
        .checked_mul(elt_size)
        .ok_or_else(|| crate::format_err!("size overflow copying a list"))?;
    let ptr = cx.realloc(0, 0, elt_align, size)?;
    let mut element_ptr = ptr;
    for item in items {
        item.store(cx, element_type, element_ptr)?;
        element_ptr += elt_size;
    }
    Ok((ptr, items.len()))
}

/// Lower a map as list<tuple<k, v>> with the specified key and value types.
fn lower_map<T>(
    cx: &mut LowerContext<'_, T>,
    map_ty: &TypeMap,
    pairs: &[(Val, Val)],
) -> Result<(usize, usize)> {
    let key_type = map_ty.key;
    let value_type = map_ty.value;
    let value_offset = usize::try_from(map_ty.value_offset32).unwrap();
    let tuple_align = map_ty.entry_abi.align32;
    let tuple_size = usize::try_from(map_ty.entry_abi.size32).unwrap();

    let size = pairs
        .len()
        .checked_mul(tuple_size)
        .ok_or_else(|| crate::format_err!("size overflow copying a map"))?;
    let ptr = cx.realloc(0, 0, tuple_align, size)?;

    let mut tuple_ptr = ptr;
    for (key, value) in pairs {
        // Store key at tuple_ptr
        key.store(cx, key_type, tuple_ptr)?;
        // Store value at tuple_ptr + value_offset (properly aligned)
        value.store(cx, value_type, tuple_ptr + value_offset)?;
        tuple_ptr += tuple_size;
    }

    Ok((ptr, pairs.len()))
}

fn push_flags(
    cx: &mut LiftContext<'_>,
    ty: &TypeFlags,
    flags: &mut Vec<String>,
    mut offset: u32,
    mut bits: u32,
) -> Result<()> {
    let capacity = flags.capacity();
    while bits > 0 && usize::try_from(offset).unwrap() < ty.names.len() {
        if bits & 1 != 0 {
            let name = &ty.names[offset as usize];
            cx.consume_fuel(name.len())?;
            flags.push(name.to_string());
        }
        bits >>= 1;
        offset += 1;
    }
    cx.consume_fuel_array(flags.capacity() - capacity, size_of::<String>())?;
    Ok(())
}

fn flags_to_storage(ty: &TypeFlags, flags: &[String]) -> Result<Vec<u32>> {
    let mut storage = match FlagsSize::from_count(ty.names.len()) {
        FlagsSize::Size0 => Vec::new(),
        FlagsSize::Size1 | FlagsSize::Size2 => vec![0],
        FlagsSize::Size4Plus(n) => vec![0; n.into()],
    };

    for flag in flags {
        let bit = ty
            .names
            .get_index_of(flag.as_str())
            .ok_or_else(|| crate::format_err!("unknown flag: `{flag}`"))?;
        storage[bit / 32] |= 1 << (bit % 32);
    }
    Ok(storage)
}

fn get_enum_discriminant(ty: &TypeEnum, n: &str) -> Result<u32> {
    ty.names
        .get_index_of(n)
        .ok_or_else(|| crate::format_err!("enum variant name `{n}` is not valid"))
        .map(|i| i.try_into().unwrap())
}

fn get_variant_discriminant<'a>(
    ty: &'a TypeVariant,
    name: &str,
) -> Result<(u32, &'a Option<InterfaceType>)> {
    let (i, _, ty) = ty
        .cases
        .get_full(name)
        .ok_or_else(|| crate::format_err!("unknown variant case: `{name}`"))?;
    Ok((i.try_into().unwrap(), ty))
}

#[cfg(feature = "gc")]
pub(crate) struct GcValLowerCtx<'a, 'b, T: 'static> {
    pub(crate) scope: &'a mut RootScope<StoreContextMut<'b, T>>,
    pub(crate) engine: &'a Engine,
    pub(crate) types: &'a wasmtime_environ::component::ComponentTypes,
    pub(crate) encoding: StringEncoding,
    pub(crate) instance: crate::component::Instance,
    pub(crate) options: wasmtime_environ::component::OptionsIndex,
}

#[cfg(feature = "gc")]
fn next_core_ty<'a>(iter: &mut Iter<'a, WasmValType>) -> Result<&'a WasmValType> {
    iter.next()
        .ok_or_else(|| format_err!("missing core Wasm type slot during GC lift/lower"))
}

fn next<'a>(src: &mut Iter<'a, ValRaw>) -> &'a ValRaw {
    src.next().unwrap()
}

fn next_mut<'a>(dst: &mut IterMut<'a, MaybeUninit<ValRaw>>) -> &'a mut MaybeUninit<ValRaw> {
    dst.next().unwrap()
}

#[cold]
fn unexpected<T>(ty: InterfaceType, val: &Val) -> Result<T> {
    bail!(
        "type mismatch: expected {}, found {}",
        desc(&ty),
        val.desc()
    )
}

/// Represents a component model `error-context`.
///
/// Note that this type is not usable at this time as its implementation has not
/// been filled out. There are no operations on this and there's additionally no
/// ability to "drop" or deallocate this index.
//
// FIXME(#11161) this needs to be filled out implementation-wise
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorContextAny(pub(crate) u32);

impl From<bool> for Val {
    fn from(b: bool) -> Self {
        Val::Bool(b)
    }
}

impl From<u8> for Val {
    fn from(u: u8) -> Self {
        Val::U8(u)
    }
}

impl From<i8> for Val {
    fn from(i: i8) -> Self {
        Val::S8(i)
    }
}

impl From<u16> for Val {
    fn from(u: u16) -> Self {
        Val::U16(u)
    }
}

impl From<i16> for Val {
    fn from(i: i16) -> Self {
        Val::S16(i)
    }
}

impl From<u32> for Val {
    fn from(u: u32) -> Self {
        Val::U32(u)
    }
}

impl From<i32> for Val {
    fn from(i: i32) -> Self {
        Val::S32(i)
    }
}

impl From<u64> for Val {
    fn from(u: u64) -> Self {
        Val::U64(u)
    }
}

impl From<i64> for Val {
    fn from(i: i64) -> Self {
        Val::S64(i)
    }
}

impl From<char> for Val {
    fn from(i: char) -> Self {
        Val::Char(i)
    }
}

impl From<String> for Val {
    fn from(i: String) -> Self {
        Val::String(i)
    }
}

impl From<ResourceAny> for Val {
    fn from(i: ResourceAny) -> Self {
        Val::Resource(i)
    }
}

impl From<FutureAny> for Val {
    fn from(i: FutureAny) -> Self {
        Val::Future(i)
    }
}

impl From<StreamAny> for Val {
    fn from(i: StreamAny) -> Self {
        Val::Stream(i)
    }
}
