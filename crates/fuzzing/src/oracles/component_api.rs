//! This module generates test cases for the Wasmtime component model function APIs,
//! e.g. `wasmtime::component::func::Func` and `TypedFunc`.
//!
//! Each case includes a list of arbitrary interface types to use as parameters, plus another one to use as a
//! result, and a component which exports a function and imports a function.  The exported function forwards its
//! parameters to the imported one and forwards the result back to the caller.  This serves to exercise Wasmtime's
//! lifting and lowering code and verify the values remain intact during both processes.

use crate::block_on;
use crate::generators::{self, CompilerStrategy, InstanceAllocationStrategy};
use crate::oracles::log_wasm;
use arbitrary::{Arbitrary, Unstructured};
use std::any::Any;
use std::fmt::{Debug, Write as _};
use std::ops::ControlFlow;
use wasmtime::component::{
    self, Accessor, Component, ComponentNamedList, Lift, Linker, Lower, Val,
};
use wasmtime::{AsContextMut, Collector, Enabled, Engine, Result, Store, StoreContextMut};
use wasmtime_test_util::component_fuzz::{
    Declarations, EXPORT_FUNCTION, IMPORT_FUNCTION, LiftAbi, LowerAbi, MAX_TYPE_DEPTH,
    StringEncoding, TestCase, Type,
};

/// Minimum length of an arbitrary list value generated for a test case
const MIN_LIST_LENGTH: u32 = 0;

/// Maximum length of an arbitrary list value generated for a test case
const MAX_LIST_LENGTH: u32 = 10;

/// Maximum number of invocations of one fuzz case.
const MAX_ITERS: usize = 1_000;

/// Generate an arbitrary instance of the specified type.
fn arbitrary_val(
    ty: &component::Type,
    fuel: &mut u32,
    input: &mut Unstructured,
) -> arbitrary::Result<Val> {
    use component::Type;

    *fuel = fuel.saturating_sub(1);
    Ok(match ty {
        Type::Bool => Val::Bool(input.arbitrary()?),
        Type::S8 => Val::S8(input.arbitrary()?),
        Type::U8 => Val::U8(input.arbitrary()?),
        Type::S16 => Val::S16(input.arbitrary()?),
        Type::U16 => Val::U16(input.arbitrary()?),
        Type::S32 => Val::S32(input.arbitrary()?),
        Type::U32 => Val::U32(input.arbitrary()?),
        Type::S64 => Val::S64(input.arbitrary()?),
        Type::U64 => Val::U64(input.arbitrary()?),
        Type::Float32 => Val::Float32(input.arbitrary()?),
        Type::Float64 => Val::Float64(input.arbitrary()?),
        Type::Char => Val::Char(input.arbitrary()?),
        Type::String => {
            let string = if *fuel == 0 {
                String::new()
            } else {
                input.arbitrary()?
            };
            *fuel = fuel.saturating_sub(string.len() as u32);
            Val::String(string)
        }
        Type::List(list) => {
            let mut values = Vec::new();
            input.arbitrary_loop(Some(MIN_LIST_LENGTH), Some(MAX_LIST_LENGTH), |input| {
                if *fuel == 0 {
                    return Ok(ControlFlow::Break(()));
                }
                values.push(arbitrary_val(&list.ty(), fuel, input)?);

                Ok(ControlFlow::Continue(()))
            })?;

            Val::List(values)
        }
        Type::Record(record) => Val::Record(
            record
                .fields()
                .map(|field| {
                    Ok((
                        field.name.to_string(),
                        arbitrary_val(&field.ty, fuel, input)?,
                    ))
                })
                .collect::<arbitrary::Result<_>>()?,
        ),
        Type::Tuple(tuple) => Val::Tuple(
            tuple
                .types()
                .map(|ty| arbitrary_val(&ty, fuel, input))
                .collect::<arbitrary::Result<_>>()?,
        ),
        Type::Variant(variant) => {
            let cases = variant.cases().collect::<Vec<_>>();
            let case = input.choose(&cases)?;
            let payload = match &case.ty {
                Some(ty) => Some(Box::new(arbitrary_val(ty, fuel, input)?)),
                None => None,
            };
            Val::Variant(case.name.to_string(), payload)
        }
        Type::Enum(en) => {
            let names = en.names().collect::<Vec<_>>();
            let name = input.choose(&names)?;
            Val::Enum(name.to_string())
        }
        Type::Option(option) => {
            let discriminant = input.int_in_range(0..=1)?;
            Val::Option(match discriminant {
                0 => None,
                1 => Some(Box::new(arbitrary_val(&option.ty(), fuel, input)?)),
                _ => unreachable!(),
            })
        }
        Type::Result(result) => {
            let discriminant = input.int_in_range(0..=1)?;
            Val::Result(match discriminant {
                0 => Ok(match result.ok() {
                    Some(ty) => Some(Box::new(arbitrary_val(&ty, fuel, input)?)),
                    None => None,
                }),
                1 => Err(match result.err() {
                    Some(ty) => Some(Box::new(arbitrary_val(&ty, fuel, input)?)),
                    None => None,
                }),
                _ => unreachable!(),
            })
        }
        Type::Flags(flags) => Val::Flags(
            flags
                .names()
                .filter_map(|name| {
                    input
                        .arbitrary()
                        .map(|p| if p { Some(name.to_string()) } else { None })
                        .transpose()
                })
                .collect::<arbitrary::Result<_>>()?,
        ),
        Type::FixedLengthList(list) => Val::FixedLengthList(
            (0..list.len())
                .map(|_| arbitrary_val(&list.ty(), fuel, input))
                .collect::<arbitrary::Result<_>>()?,
        ),

        Type::Map(map) => {
            let mut pairs = Vec::new();
            input.arbitrary_loop(Some(MIN_LIST_LENGTH), Some(MAX_LIST_LENGTH), |input| {
                if *fuel == 0 {
                    return Ok(ControlFlow::Break(()));
                }
                let key = arbitrary_val(&map.key(), fuel, input)?;
                let value = arbitrary_val(&map.value(), fuel, input)?;
                pairs.push((key, value));
                Ok(ControlFlow::Continue(()))
            })?;
            Val::Map(pairs)
        }

        // Resources, futures, streams, and error contexts aren't fuzzed at this time.
        Type::Own(_) | Type::Borrow(_) | Type::Future(_) | Type::Stream(_) | Type::ErrorContext => {
            unreachable!()
        }
    })
}

fn store<T>(input: &mut Unstructured<'_>, val: T) -> arbitrary::Result<Store<T>> {
    store_with_gc(input, val, None, None)
}

fn store_with_gc<T>(
    input: &mut Unstructured<'_>,
    val: T,
    gc_zero_copy: Option<bool>,
    collector_override: Option<Collector>,
) -> arbitrary::Result<Store<T>> {
    crate::init_fuzzing();

    let mut config = input.arbitrary::<generators::Config>()?;
    config.enable_async(input)?;
    config.module_config.config.multi_value_enabled = true;
    config.module_config.config.bulk_memory_enabled = true;
    config.module_config.config.reference_types_enabled = true;
    config.module_config.config.max_memories = 2;
    config.module_config.component_model_async = true;
    config.module_config.component_model_async_stackful = true;
    config.module_config.component_model_map = true;
    if gc_zero_copy.is_some() {
        config.module_config.config.gc_enabled = true;
        config.module_config.function_references_enabled = true;
        config.module_config.component_model_gc = true;
        config.module_config.component_model_fixed_length_lists = true;
    }
    if config.wasmtime.compiler_strategy == CompilerStrategy::Winch {
        config.wasmtime.compiler_strategy = CompilerStrategy::CraneliftNative;
    }

    fn set_min<T>(a: &mut T, min: T)
    where
        T: Ord + Copy,
    {
        if *a < min {
            *a = min;
        }
    }

    fn set_opt_min<T>(a: &mut Option<T>, min: T)
    where
        T: Ord + Copy,
    {
        if let Some(a) = a {
            set_min(a, min);
        }
    }

    const MEMORY_NEEDED: usize = 100 << 20; // 100 MiB

    if let InstanceAllocationStrategy::Pooling(p) = &mut config.wasmtime.strategy {
        set_min(&mut p.total_component_instances, 5);
        set_min(&mut p.total_core_instances, 5);
        set_min(&mut p.total_memories, 2);
        set_min(&mut p.total_stacks, 4);
        set_min(&mut p.max_memories_per_component, 2);
        set_min(&mut p.max_memories_per_module, 2);
        set_min(&mut p.component_instance_size, 64 << 10);
        set_min(&mut p.core_instance_size, 64 << 10);
        p.memory_protection_keys = Enabled::No;
        p.max_memory_size = MEMORY_NEEDED;

        // The default reservation on 32-bit hosts is a bit too small, so ensure
        // that the default isn't used.
        if cfg!(target_pointer_width = "32") {
            config
                .wasmtime
                .memory_config
                .memory_reservation
                .get_or_insert(MEMORY_NEEDED as u64);
        }
    }
    set_opt_min(
        &mut config.wasmtime.memory_config.memory_reservation,
        MEMORY_NEEDED as u64,
    );
    if gc_zero_copy.is_some() {
        set_opt_min(
            &mut config.wasmtime.memory_config.gc_heap_reservation,
            MEMORY_NEEDED as u64,
        );
        set_opt_min(
            &mut config.wasmtime.memory_config.gc_heap_reservation_for_growth,
            MEMORY_NEEDED as u64,
        );
        config.wasmtime.memory_config.gc_heap_may_move = None;
    }

    // Re-enforce internal consistency after the adjustments above (e.g.
    // memory_reservation may have been bumped without a corresponding bump
    // to gc_heap_reservation).
    config.wasmtime.make_internally_consistent();

    let mut wasm_config = config.to_wasmtime();
    wasm_config.debug_adapter_modules(input.arbitrary()?);
    if let Some(zero_copy) = gc_zero_copy {
        wasm_config.wasm_component_model_gc_zero_copy(zero_copy);
    }
    if let Some(collector) = collector_override {
        wasm_config.collector(collector);
    }
    let engine = Engine::new(&wasm_config).unwrap();
    let mut store = Store::new(&engine, val);
    config.configure_store_epoch_and_fuel(&mut store);
    Ok(store)
}

/// Generate zero or more sets of arbitrary argument and result values and execute the test using those
/// values, asserting that they flow from host-to-guest and guest-to-host unchanged.
pub fn static_api_test<'a, P, R>(
    input: &mut Unstructured<'a>,
    declarations: &Declarations,
) -> arbitrary::Result<()>
where
    P: ComponentNamedList
        + Lift
        + Lower
        + Clone
        + PartialEq
        + Debug
        + Arbitrary<'a>
        + Send
        + Sync
        + 'static,
    R: ComponentNamedList
        + Lift
        + Lower
        + Clone
        + PartialEq
        + Debug
        + Arbitrary<'a>
        + Send
        + Sync
        + 'static,
{
    crate::init_fuzzing();

    let mut store = store::<Box<dyn Any + Send>>(input, Box::new(()))?;
    let engine = store.engine();
    let wat = declarations.make_component();
    let wat = wat.as_bytes();
    crate::oracles::log_wasm(wat);
    let component = Component::new(&engine, wat).unwrap();
    let mut linker = Linker::new(&engine);

    fn host_function<P, R>(
        cx: StoreContextMut<'_, Box<dyn Any + Send>>,
        params: P,
    ) -> wasmtime::Result<R>
    where
        P: Debug + PartialEq + 'static,
        R: Debug + Clone + 'static,
    {
        log::trace!("received parameters {params:?}");
        let data: &(P, R) = cx.data().downcast_ref().unwrap();
        let (expected_params, result) = data;
        assert_eq!(params, *expected_params);
        log::trace!("returning result {result:?}");
        Ok(result.clone())
    }

    if declarations.options.host_async {
        linker
            .root()
            .func_wrap_concurrent(IMPORT_FUNCTION, |a, params| {
                Box::pin(async move {
                    a.with(|mut cx| host_function::<P, R>(cx.as_context_mut(), params))
                })
            })
            .unwrap();
    } else {
        linker
            .root()
            .func_wrap(IMPORT_FUNCTION, |cx, params| {
                host_function::<P, R>(cx, params)
            })
            .unwrap();
    }

    block_on(async {
        let instance = linker
            .instantiate_async(&mut store, &component)
            .await
            .unwrap();
        let func = instance
            .get_typed_func::<P, R>(&mut store, EXPORT_FUNCTION)
            .unwrap();

        let mut iters = 0..MAX_ITERS;
        while iters.next().is_some() && input.arbitrary()? {
            let params = input.arbitrary::<P>()?;
            let result = input.arbitrary::<R>()?;
            *store.data_mut() = Box::new((params.clone(), result.clone()));
            log::trace!("passing in parameters {params:?}");
            let actual = if declarations.options.guest_caller_async {
                store
                    .run_concurrent(async |a| func.call_concurrent(a, params).await.unwrap())
                    .await
                    .unwrap()
            } else {
                func.call_async(&mut store, params).await.unwrap()
            };
            log::trace!("got result {actual:?}");
            assert_eq!(actual, result);
        }

        Ok(())
    })
}

/// Generate and execute a `crate::generators::component_types::TestCase` using the specified `input` to create
/// arbitrary types and values.
pub fn dynamic_component_api_target(input: &mut arbitrary::Unstructured) -> arbitrary::Result<()> {
    crate::init_fuzzing();

    if input.arbitrary()? {
        return gc_component_api_target(input);
    }

    let mut types = Vec::new();
    let mut type_fuel = 500;

    for _ in 0..5 {
        types.push(Type::generate(input, MAX_TYPE_DEPTH, &mut type_fuel)?);
    }

    let case = TestCase::generate(&types, input)?;

    let mut store = store(input, (Vec::new(), None))?;
    let engine = store.engine();
    let wat = case.declarations().make_component();
    let wat = wat.as_bytes();
    log_wasm(wat);
    let component = Component::new(&engine, wat).unwrap();
    let mut linker = Linker::new(&engine);

    fn host_function(
        mut cx: StoreContextMut<'_, (Vec<Val>, Option<Vec<Val>>)>,
        params: &[Val],
        results: &mut [Val],
    ) -> Result<()> {
        log::trace!("received params {params:?}");
        let (expected_args, expected_results) = cx.data_mut();
        assert_eq!(params.len(), expected_args.len());
        for (expected, actual) in expected_args.iter().zip(params) {
            assert_eq!(expected, actual);
        }
        results.clone_from_slice(&expected_results.take().unwrap());
        log::trace!("returning results {results:?}");
        Ok(())
    }

    if case.options.host_async {
        linker
            .root()
            .func_new_concurrent(IMPORT_FUNCTION, {
                move |cx: &Accessor<_, _>, _, params: &[Val], results: &mut [Val]| {
                    Box::pin(async move {
                        cx.with(|mut store| host_function(store.as_context_mut(), params, results))
                    })
                }
            })
            .unwrap();
    } else {
        linker
            .root()
            .func_new(IMPORT_FUNCTION, {
                move |cx, _, params, results| host_function(cx, params, results)
            })
            .unwrap();
    }

    block_on(async {
        let instance = linker
            .instantiate_async(&mut store, &component)
            .await
            .unwrap();
        let func = instance.get_func(&mut store, EXPORT_FUNCTION).unwrap();
        let ty = func.ty(&store);

        let mut iters = 0..MAX_ITERS;
        while iters.next().is_some() && input.arbitrary()? {
            let mut fuel = 10_000;
            let params = ty
                .params()
                .map(|(_, ty)| arbitrary_val(&ty, &mut fuel, input))
                .collect::<arbitrary::Result<Vec<_>>>()?;
            let results = ty
                .results()
                .map(|ty| arbitrary_val(&ty, &mut fuel, input))
                .collect::<arbitrary::Result<Vec<_>>>()?;

            *store.data_mut() = (params.clone(), Some(results.clone()));

            log::trace!("passing params {params:?}");
            let mut actual = vec![Val::Bool(false); results.len()];
            if case.options.guest_caller_async {
                store
                    .run_concurrent(async |a| {
                        func.call_concurrent(a, &params, &mut actual).await.unwrap();
                    })
                    .await
                    .unwrap();
            } else {
                func.call_async(&mut store, &params, &mut actual)
                    .await
                    .unwrap();
            }
            log::trace!("received results {actual:?}");
            assert_eq!(actual, results);
        }
        Ok(())
    })
}

#[derive(Copy, Clone, Debug, Arbitrary)]
enum GcFuzzMode {
    GcToGc,
    GcToLinear,
    LinearToGc,
}

fn contains_unsupported_gc_type(ty: &Type) -> bool {
    match ty {
        Type::Map(_, _) => true,
        Type::List(elem) | Type::Option(elem) => contains_unsupported_gc_type(elem),
        Type::Record(fields) => fields.iter().any(contains_unsupported_gc_type),
        Type::Tuple(fields) => fields.iter().any(contains_unsupported_gc_type),
        Type::Variant(cases) => cases
            .iter()
            .filter_map(|c| c.as_ref())
            .any(contains_unsupported_gc_type),
        Type::Result { ok, err } => {
            ok.as_deref().is_some_and(contains_unsupported_gc_type)
                || err.as_deref().is_some_and(contains_unsupported_gc_type)
        }
        _ => false,
    }
}

struct GcCoreTypeBuilder {
    defs: Vec<String>,
}

impl GcCoreTypeBuilder {
    fn new() -> Self {
        Self { defs: Vec::new() }
    }

    fn alloc_def(&mut self, body: impl FnOnce(&str) -> String) -> String {
        let name = format!("$gcty_{}", self.defs.len());
        let def = body(&name);
        self.defs.push(def);
        name
    }

    fn disc_storage(case_count: usize) -> &'static str {
        if case_count <= 256 {
            "i8"
        } else if case_count <= 65536 {
            "i16"
        } else {
            "i32"
        }
    }

    fn storage_unpack(storage: &str) -> String {
        match storage {
            "i8" | "i16" | "i32" => "i32".to_string(),
            "i64" => "i64".to_string(),
            "f32" => "f32".to_string(),
            "f64" => "f64".to_string(),
            other => other.to_string(),
        }
    }

    fn storage_type(&mut self, ty: &Type, enc: StringEncoding) -> String {
        match ty {
            Type::Bool | Type::S8 | Type::U8 => "i8".to_string(),
            Type::S16 | Type::U16 => "i16".to_string(),
            Type::S32 | Type::U32 | Type::Char => "i32".to_string(),
            Type::S64 | Type::U64 => "i64".to_string(),
            Type::Float32 => "f32".to_string(),
            Type::Float64 => "f64".to_string(),
            Type::Enum(n) => Self::disc_storage(*n as usize).to_string(),
            Type::Flags(n) => {
                if *n <= 8 {
                    "i8".to_string()
                } else if *n <= 16 {
                    "i16".to_string()
                } else {
                    "i32".to_string()
                }
            }
            Type::String => match enc {
                StringEncoding::Utf8 => {
                    let name = self.alloc_def(|n| format!("(type {n} (array i8))"));
                    format!("(ref {name})")
                }
                StringEncoding::Utf16 => {
                    let name = self.alloc_def(|n| format!("(type {n} (array i16))"));
                    format!("(ref {name})")
                }
                StringEncoding::Latin1OrUtf16 => "(ref array)".to_string(),
            },
            Type::List(elem) => {
                let elem_storage = self.storage_type(elem, enc);
                let name = self.alloc_def(|n| format!("(type {n} (array {elem_storage}))"));
                format!("(ref {name})")
            }
            Type::Record(fields) => self.product_storage(fields.iter(), enc),
            Type::Tuple(fields) => self.product_storage(fields.iter(), enc),
            Type::Variant(cases) => {
                let case_opts: Vec<_> = cases.iter().map(|c| c.as_ref()).collect();
                self.variant_storage(&case_opts, enc)
            }
            Type::Option(inner) => self.variant_storage(&[None, Some(inner)], enc),
            Type::Result { ok, err } => {
                self.variant_storage(&[ok.as_deref(), err.as_deref()], enc)
            }
            Type::Map(_, _) => unreachable!("maps are filtered out before GC component synthesis"),
        }
    }

    fn product_storage<'a>(
        &mut self,
        fields: impl Iterator<Item = &'a Type>,
        enc: StringEncoding,
    ) -> String {
        let mut field_wat = String::new();
        for f in fields {
            let st = self.storage_type(f, enc);
            write!(field_wat, " (field {st})").unwrap();
        }
        let name = self.alloc_def(|n| format!("(type {n} (struct{field_wat}))"));
        format!("(ref {name})")
    }

    fn variant_storage(&mut self, cases: &[Option<&Type>], enc: StringEncoding) -> String {
        let disc = Self::disc_storage(cases.len());
        if cases.iter().all(|c| c.is_none()) {
            return disc.to_string();
        }
        let payload_storages: Vec<Option<String>> = cases
            .iter()
            .map(|c| c.map(|ty| self.storage_type(ty, enc)))
            .collect();
        let idx = self.defs.len();
        let base = format!("$gcv_base_{idx}");
        let mut rec = format!("(rec\n  (type {base} (sub (struct (field {disc}))))");
        for (i, payload) in payload_storages.into_iter().enumerate() {
            let case_name = format!("$gcv_{idx}_{i}");
            match payload {
                Some(p) => {
                    write!(
                        rec,
                        "\n  (type {case_name} (sub final {base} (struct (field {disc}) (field {p}))))"
                    )
                    .unwrap();
                }
                None => {
                    write!(
                        rec,
                        "\n  (type {case_name} (sub final {base} (struct (field {disc}))))"
                    )
                    .unwrap();
                }
            }
        }
        rec.push(')');
        self.defs.push(rec);
        format!("(ref {base})")
    }

    fn flatten_gc(&mut self, ty: &Type, enc: StringEncoding, out: &mut Vec<String>) -> bool {
        match ty {
            Type::Record(fields) => fields.iter().all(|f| self.flatten_gc(f, enc, out)),
            Type::Tuple(fields) => fields.iter().all(|f| self.flatten_gc(f, enc, out)),
            other => {
                if out.len() >= 16 {
                    return false;
                }
                let st = self.storage_type(other, enc);
                out.push(Self::storage_unpack(&st));
                true
            }
        }
    }

    fn build_gc_subcomponent(
        name: &str,
        declarations: &Declarations,
        case: &TestCase<'_>,
        enc: StringEncoding,
    ) -> String {
        let mut builder = Self::new();
        let mut flat_params = Vec::new();
        let mut boxed_params = false;
        for p in &case.params {
            if !builder.flatten_gc(p, enc, &mut flat_params) {
                boxed_params = true;
                break;
            }
        }
        if boxed_params {
            let box_ty = builder.product_storage(case.params.iter().copied(), enc);
            flat_params = vec![box_ty];
        }

        let flat_results = match case.result {
            None => Vec::new(),
            Some(r) => {
                let mut v = Vec::new();
                if !builder.flatten_gc(r, enc, &mut v) {
                    let st = builder.storage_type(r, enc);
                    v = vec![Self::storage_unpack(&st)];
                }
                v
            }
        };

        let mut param_wat = String::new();
        let mut get_wat = String::new();
        for (i, ty) in flat_params.iter().enumerate() {
            write!(param_wat, " (param {ty})").unwrap();
            write!(get_wat, " (local.get {i})").unwrap();
        }
        let mut result_wat = String::new();
        for ty in &flat_results {
            write!(result_wat, " (result {ty})").unwrap();
        }

        let types_wat = builder.defs.join("\n        ");
        let Declarations {
            types,
            params,
            results,
            ..
        } = declarations;

        format!(
            r#"
(component ${name}
    {types}
    (type $sig (func {params} {results}))
    (import "{IMPORT_FUNCTION}" (func $f (type $sig)))
    (core func $f_lower (canon lower (func $f) string-encoding={enc} gc))
    (core module $m
        {types_wat}
        (import "" "{IMPORT_FUNCTION}" (func $f {param_wat} {result_wat}))
        (func (export "{EXPORT_FUNCTION}") {param_wat} {result_wat}
            {get_wat}
            (call $f))
    )
    (core instance $i (instantiate $m
        (with "" (instance (export "{IMPORT_FUNCTION}" (func $f_lower))))))
    (func (export "{EXPORT_FUNCTION}") (type $sig)
        (canon lift (core func $i "{EXPORT_FUNCTION}") string-encoding={enc} gc))
)
"#
        )
    }
}

fn build_linear_subcomponent(name: &str, module_body: &str, declarations: &Declarations, enc: StringEncoding) -> String {
    let Declarations {
        types,
        params,
        results,
        ..
    } = declarations;
    format!(
        r#"
(component ${name}
    {types}
    (type $sig (func {params} {results}))
    (import "{IMPORT_FUNCTION}" (func $f (type $sig)))
    (core instance $libc (instantiate $libc))
    (core func $f_lower (canon lower
        (func $f)
        (memory (core memory $libc "memory"))
        (realloc (core func $libc "realloc"))
        string-encoding={enc}
    ))
    (core module $m
        (memory (import "libc" "memory") 1)
        (func $realloc (import "libc" "realloc") (param i32 i32 i32 i32) (result i32))
        {module_body}
    )
    (core instance $i (instantiate $m
        (with "libc" (instance $libc))
        (with "host" (instance (export "{IMPORT_FUNCTION}" (func $f_lower))))))
    (func (export "{EXPORT_FUNCTION}") (type $sig)
        (canon lift
            (core func $i "{EXPORT_FUNCTION}")
            (memory (core memory $libc "memory"))
            (realloc (core func $libc "realloc"))
            string-encoding={enc}))
)
"#
    )
}

fn build_gc_fuzz_component(
    declarations: &Declarations,
    case: &TestCase<'_>,
    mode: GcFuzzMode,
) -> String {
    let Declarations {
        types,
        type_instantiation_args,
        params,
        results,
        caller_module,
        callee_module,
        options,
    } = declarations;

    let libc = r#"
    (core module $libc
        (memory (export "memory") 1)
        (global $bump (mut i32) (i32.const 65536))
        (func (export "realloc") (param $old i32) (param $old_sz i32) (param $align i32) (param $new_sz i32) (result i32)
            (local $ptr i32)
            (local $end i32)
            (local $pages i32)
            (if (i32.eqz (local.get $new_sz)) (then (return (i32.const 0))))
            (local.set $ptr (i32.and
                (i32.add (global.get $bump) (i32.sub (local.get $align) (i32.const 1)))
                (i32.xor (i32.sub (local.get $align) (i32.const 1)) (i32.const -1))))
            (local.set $end (i32.add (local.get $ptr) (local.get $new_sz)))
            (if (i32.gt_u (local.get $end) (i32.shl (memory.size) (i32.const 16)))
                (then
                    (local.set $pages (i32.shr_u
                        (i32.add (i32.sub (local.get $end) (i32.shl (memory.size) (i32.const 16))) (i32.const 65535))
                        (i32.const 16)))
                    (if (i32.eq (memory.grow (local.get $pages)) (i32.const -1)) (then (unreachable)))))
            (if (local.get $old_sz)
                (then (memory.copy
                    (local.get $ptr)
                    (local.get $old)
                    (if (result i32) (i32.lt_u (local.get $old_sz) (local.get $new_sz))
                        (then (local.get $old_sz))
                        (else (local.get $new_sz))))))
            (global.set $bump (local.get $end))
            (local.get $ptr))
    )
    "#;

    let (c1, c2, need_libc) = match mode {
        GcFuzzMode::GcToGc => (
            GcCoreTypeBuilder::build_gc_subcomponent("callee", declarations, case, options.callee_encoding),
            GcCoreTypeBuilder::build_gc_subcomponent("caller", declarations, case, options.caller_encoding),
            false,
        ),
        GcFuzzMode::GcToLinear => (
            build_linear_subcomponent("callee", callee_module, declarations, options.callee_encoding),
            GcCoreTypeBuilder::build_gc_subcomponent("caller", declarations, case, options.caller_encoding),
            true,
        ),
        GcFuzzMode::LinearToGc => (
            GcCoreTypeBuilder::build_gc_subcomponent("callee", declarations, case, options.callee_encoding),
            build_linear_subcomponent("caller", caller_module, declarations, options.caller_encoding),
            true,
        ),
    };
    let libc_def = if need_libc { libc } else { "" };

    format!(
        r#"
(component
    {libc_def}
    {types}
    (type $host_sig (func {params} {results}))
    (import "{IMPORT_FUNCTION}" (func $f (type $host_sig)))
    {c1}
    {c2}
    (instance $c1 (instantiate $callee
        {type_instantiation_args}
        (with "{IMPORT_FUNCTION}" (func $f))))
    (instance $c2 (instantiate $caller
        {type_instantiation_args}
        (with "{IMPORT_FUNCTION}" (func $c1 "{EXPORT_FUNCTION}"))))
    (export "{EXPORT_FUNCTION}" (func $c2 "{EXPORT_FUNCTION}"))
)
"#
    )
}

/// Fuzz CM+GC component lifting/lowering (`Host <-> GC`, `GC <-> GC`, and mixed
/// `Linear <-> GC`) with `cm_gc_zero_copy` toggled cleanly across arbitrary types.
pub fn gc_component_api_target(input: &mut arbitrary::Unstructured) -> arbitrary::Result<()> {
    gc_component_api_target_with(input, None).map(|_| ())
}

fn gc_component_api_target_with(
    input: &mut arbitrary::Unstructured,
    collector_override: Option<Collector>,
) -> arbitrary::Result<(GcFuzzMode, bool, u64)> {
    crate::init_fuzzing();

    let mut types = Vec::new();
    let mut type_fuel = 500;
    for _ in 0..5 {
        let ty = Type::generate(input, MAX_TYPE_DEPTH, &mut type_fuel)?;
        if !contains_unsupported_gc_type(&ty) {
            types.push(ty);
        }
    }

    let mut case = TestCase::generate(&types, input)?;
    case.options.guest_caller_async = false;
    case.options.guest_callee_async = false;
    case.options.host_async = false;
    case.options.caller_lift_abi = LiftAbi::Sync;
    case.options.callee_lift_abi = LiftAbi::Sync;
    case.options.caller_lower_abi = LowerAbi::Sync;
    case.options.callee_lower_abi = LowerAbi::Sync;

    let zero_copy = input.arbitrary()?;
    let mode: GcFuzzMode = input.arbitrary()?;
    let mut store = store_with_gc(input, (Vec::new(), None), Some(zero_copy), collector_override)?;
    let engine = store.engine();
    let declarations = case.declarations();
    let wat = build_gc_fuzz_component(&declarations, &case, mode);
    log_wasm(wat.as_bytes());
    let component = Component::new(&engine, wat.as_bytes()).unwrap();
    let mut linker = Linker::new(&engine);
    linker
        .root()
        .func_new(
            IMPORT_FUNCTION,
            |mut cx: StoreContextMut<'_, (Vec<Val>, Option<Vec<Val>>)>, _, params, results| {
                log::trace!("gc received params {params:?}");
                let (expected_args, expected_results) = cx.data_mut();
                assert_eq!(params.len(), expected_args.len());
                for (expected, actual) in expected_args.iter().zip(params) {
                    assert_eq!(expected, actual);
                }
                results.clone_from_slice(&expected_results.take().unwrap());
                Ok(())
            },
        )
        .unwrap();

    let calls = block_on(async {
        let instance = linker.instantiate_async(&mut store, &component).await.unwrap();
        let func = instance.get_func(&mut store, EXPORT_FUNCTION).unwrap();
        let ty = func.ty(&store);

        let mut calls = 0u64;
        for iter in 0..MAX_ITERS {
            if iter > 0 && !input.arbitrary()? {
                break;
            }
            let mut fuel = 10_000;
            let params = ty
                .params()
                .map(|(_, ty)| arbitrary_val(&ty, &mut fuel, input))
                .collect::<arbitrary::Result<Vec<_>>>()?;
            let results = ty
                .results()
                .map(|ty| arbitrary_val(&ty, &mut fuel, input))
                .collect::<arbitrary::Result<Vec<_>>>()?;

            *store.data_mut() = (params.clone(), Some(results.clone()));
            let mut actual = vec![Val::Bool(false); results.len()];
            func.call_async(&mut store, &params, &mut actual)
                .await
                .unwrap();
            assert_eq!(actual, results);
            calls += 1;
        }
        Ok(calls)
    })?;
    Ok((mode, zero_copy, calls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::test_n_times;
    use wasmtime_test_util::component_fuzz::{TestCase, Type};

    #[test]
    fn dynamic_component_api_smoke_test() {
        test_n_times(50, |(), u| super::dynamic_component_api_target(u));
    }

    #[test]
    fn gc_component_api_smoke_test() {
        test_n_times(50, |(), u| super::gc_component_api_target(u));
    }

    #[test]
    #[ignore]
    fn gc_component_api_soak_test() {
        use rand::prelude::*;

        let mut rng = SmallRng::seed_from_u64(0x1068_2026);
        let mut buf = vec![0u8; 4096];
        let mut cases = 0u32;
        let mut total_calls = 0u64;
        let mut mode_counts = [0u32; 3];
        let mut zc_counts = [0u32; 2];
        let mut collector_counts = [0u32; 3];

        while cases < 3000 {
            rng.fill_bytes(&mut buf);
            let mut u = Unstructured::new(&buf);
            let collector_slot = cases % 3;
            let collector = match collector_slot {
                0 => Collector::DeferredReferenceCounting,
                1 => Collector::Copying,
                _ => Collector::Null,
            };
            if let Ok((mode, zc, calls)) =
                super::gc_component_api_target_with(&mut u, Some(collector))
            {
                cases += 1;
                total_calls += calls;
                match mode {
                    GcFuzzMode::GcToGc => mode_counts[0] += 1,
                    GcFuzzMode::GcToLinear => mode_counts[1] += 1,
                    GcFuzzMode::LinearToGc => mode_counts[2] += 1,
                }
                zc_counts[usize::from(zc)] += 1;
                collector_counts[collector_slot as usize] += 1;
            }
        }
        eprintln!(
            "gc_component_api_soak_test: cases={cases} calls={total_calls} modes(gc2gc/gc2lin/lin2gc)={mode_counts:?} zero_copy(false/true)={zc_counts:?} collectors(drc/copying/null)={collector_counts:?}"
        );
    }

    #[test]
    fn static_api_smoke_test() {
        test_n_times(10, |(), u| {
            let mut case = TestCase::generate(&[], u)?;
            case.params = vec![&Type::S32, &Type::Bool, &Type::String];
            case.result = Some(&Type::String);

            let declarations = case.declarations();
            static_api_test::<(i32, bool, String), (String,)>(u, &declarations)
        });
    }
}
