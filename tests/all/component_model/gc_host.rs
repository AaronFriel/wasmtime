#![cfg(not(miri))]

use super::config;
use wasmtime::component::{Component, ComponentType, Lift, Linker, Lower, Val};
use wasmtime::{AsContextMut, Engine, Result, Store, StoreLimits, StoreLimitsBuilder, bail};

fn gc_engine() -> Result<Engine> {
    let mut cfg = config();
    cfg.wasm_gc(true);
    cfg.wasm_function_references(true);
    cfg.wasm_component_model_gc(true);
    Engine::new(&cfg)
}

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Clone)]
#[component(record)]
struct Packet {
    id: u32,
    tag: String,
    payload: Vec<u8>,
}

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Clone)]
#[component(record)]
struct Point {
    x: f32,
    y: f32,
}

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Clone)]
#[component(record)]
struct Outer {
    flag: bool,
    point: Point,
    note: String,
}

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Eq, Clone, Copy)]
#[component(enum)]
#[repr(u8)]
#[allow(dead_code)]
enum Color {
    #[component(name = "red")]
    Red,
    #[component(name = "green")]
    Green,
    #[component(name = "blue")]
    Blue,
}

#[test]
fn host_val_roundtrip_scalars_tuples_records_lists_strings_flags_enum() -> Result<()> {
    let component_wat = r#"
(component
  (type $color_def (enum "red" "green" "blue"))
  (export $color "color" (type $color_def))
  (type $perms_def (flags "read" "write" "exec"))
  (export $perms "perms" (type $perms_def))
  (type $point_def (record (field "x" f32) (field "y" f32)))
  (export $point "point" (type $point_def))
  (type $outer_def (record (field "flag" bool) (field "point" $point) (field "note" string)))
  (export $outer "outer" (type $outer_def))

  (core module $m
    (type $bytes (array (mut i8)))
    (type $utf16 (array (mut i16)))
    (type $point_s (struct (field (mut f32)) (field (mut f32))))
    (type $outer_s (struct (field (mut i8)) (field (mut (ref null $point_s))) (field (mut (ref null $bytes)))))
    (type $outer_list (array (mut (ref null $outer_s))))

    (type $scalars_s
      (struct
        (field i8) (field i8) (field i16) (field i16)
        (field i32) (field i32) (field i64) (field i64)
        (field f32) (field f64) (field i8) (field i32)))

    (func (export "scalars")
      (param i32 i32 i32 i32 i32 i32 i64 i64 f32 f64 i32 i32)
      (result (ref null $scalars_s))
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      local.get 7
      local.get 8
      local.get 9
      local.get 10
      local.get 11
      struct.new $scalars_s)

    (func (export "bad-char") (result i32)
      i32.const 0xD800)

    (type $tup_s (struct (field i8) (field (mut i64)) (field f64)))
    (func (export "tuple-roundtrip") (param (ref null $tup_s)) (result (ref null $tup_s))
      local.get 0)

    (func (export "tuple-null") (result (ref null $tup_s))
      ref.null $tup_s)

    (func (export "outer-roundtrip") (param (ref null $outer_s)) (result (ref null $outer_s))
      local.get 0)

    (func (export "bytes-roundtrip") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0)

    (func (export "bytes-null") (result (ref null $bytes))
      ref.null $bytes)

    (func (export "outer-list-roundtrip") (param (ref null $outer_list)) (result (ref null $outer_list))
      local.get 0)

    (func (export "str-utf8") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0)

    (func (export "bad-utf8") (result (ref null $bytes))
      i32.const 0xff
      array.new_fixed $bytes 1)

    (func (export "str-utf16") (param (ref null $utf16)) (result (ref null $utf16))
      local.get 0)

    (func (export "str-compact") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0)

    (func (export "color-roundtrip") (param i32) (result i32)
      local.get 0)

    (func (export "bad-color") (result i32)
      i32.const 99)

    (func (export "perms-roundtrip") (param i32) (result i32)
      local.get 0)
  )
  (core instance $i (instantiate $m))

  (func (export "scalars")
    (param "a" u8) (param "b" s8) (param "c" u16) (param "d" s16)
    (param "e" u32) (param "f" s32) (param "g" u64) (param "h" s64)
    (param "i" f32) (param "j" f64) (param "k" bool) (param "l" char)
    (result
      (tuple u8 s8 u16 s16 u32 s32 u64 s64 f32 f64 bool char))
    (canon lift (core func $i "scalars") gc))

  (func (export "echo-u32") (param "x" u32) (result u32)
    (canon lift (core func $i "color-roundtrip") gc))

  (func (export "bad-char") (result char)
    (canon lift (core func $i "bad-char") gc))

  (func (export "tuple-roundtrip")
    (param "t" (tuple u8 u64 f64))
    (result (tuple u8 u64 f64))
    (canon lift (core func $i "tuple-roundtrip") gc))

  (func (export "tuple-null") (result (tuple u8 u64 f64))
    (canon lift (core func $i "tuple-null") gc))

  (func (export "outer-roundtrip") (param "o" $outer) (result $outer)
    (canon lift (core func $i "outer-roundtrip") gc))

  (func (export "bytes-roundtrip") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "bytes-roundtrip") gc))

  (func (export "bytes-null") (result (list u8))
    (canon lift (core func $i "bytes-null") gc))

  (func (export "outer-list-roundtrip") (param "l" (list $outer)) (result (list $outer))
    (canon lift (core func $i "outer-list-roundtrip") gc))

  (func (export "str-utf8") (param "s" string) (result string)
    (canon lift (core func $i "str-utf8") gc))

  (func (export "bad-utf8") (result string)
    (canon lift (core func $i "bad-utf8") gc))

  (func (export "str-utf16") (param "s" string) (result string)
    (canon lift (core func $i "str-utf16") string-encoding=utf16 gc))

  (func (export "str-compact") (param "s" string) (result string)
    (canon lift (core func $i "str-compact") string-encoding=latin1+utf16 gc))

  (func (export "color-roundtrip") (param "c" $color) (result $color)
    (canon lift (core func $i "color-roundtrip") gc))

  (func (export "bad-color") (result $color)
    (canon lift (core func $i "bad-color") gc))

  (func (export "perms-roundtrip") (param "p" $perms) (result $perms)
    (canon lift (core func $i "perms-roundtrip") gc))
)
"#;

    let engine = gc_engine()?;
    let component = Component::new(&engine, component_wat)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;

    // Multi-scalar params + boxed tuple result via Val + TypedFunc.
    let scalars_fn = instance.get_func(&mut store, "scalars").unwrap();
    let scalar_vals = [
        Val::U8(0xFE),
        Val::S8(-12),
        Val::U16(0xABCD),
        Val::S16(-1234),
        Val::U32(0xDEAD_BEEF),
        Val::S32(-987_654),
        Val::U64(0x0123_4567_89AB_CDEF),
        Val::S64(-1_000_000_000_000),
        Val::Float32(1.25),
        Val::Float64(-3.5),
        Val::Bool(true),
        Val::Char('🦀'),
    ];
    let mut scalar_out = [Val::Bool(false)];
    scalars_fn.call(&mut store, &scalar_vals, &mut scalar_out)?;
    assert_eq!(scalar_out[0], Val::Tuple(scalar_vals.to_vec()));

    let echo_u32 = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "echo-u32")?;
    assert_eq!(echo_u32.call(&mut store, (123_456,))?.0, 123_456);

    // Tuple roundtrip via Val.
    let tup_fn = instance.get_func(&mut store, "tuple-roundtrip").unwrap();
    let tup_val = Val::Tuple(vec![Val::U8(0xFE), Val::U64(0x0123_4567_89AB_CDEF), Val::Float64(3.25)]);
    let mut tup_out = [Val::Bool(false)];
    tup_fn.call(&mut store, std::slice::from_ref(&tup_val), &mut tup_out)?;
    assert_eq!(tup_out[0], tup_val);

    // Nested record roundtrip via Val and TypedFunc.
    let outer_fn = instance.get_func(&mut store, "outer-roundtrip").unwrap();
    let outer_val = Val::Record(vec![
        ("flag".to_string(), Val::Bool(true)),
        (
            "point".to_string(),
            Val::Record(vec![
                ("x".to_string(), Val::Float32(1.5)),
                ("y".to_string(), Val::Float32(-2.25)),
            ]),
        ),
        ("note".to_string(), Val::String("hello 🦀".to_string())),
    ]);
    let mut outer_out = [Val::Bool(false)];
    outer_fn.call(&mut store, std::slice::from_ref(&outer_val), &mut outer_out)?;
    assert_eq!(outer_out[0], outer_val);

    let outer_typed = outer_fn.typed::<(Outer,), (Outer,)>(&store)?;
    let expected_outer = Outer {
        flag: false,
        point: Point { x: 9.0, y: 12.5 },
        note: "zero linear memory".to_string(),
    };
    assert_eq!(outer_typed.call(&mut store, (expected_outer.clone(),))?.0, expected_outer);

    // List<u8> empty + populated.
    let bytes_fn = instance.get_func(&mut store, "bytes-roundtrip").unwrap();
    let mut out = [Val::Bool(false)];
    for data in [vec![], vec![Val::U8(1), Val::U8(2), Val::U8(255)]] {
        let list_val = Val::List(data);
        bytes_fn.call(&mut store, std::slice::from_ref(&list_val), &mut out)?;
        assert_eq!(out[0], list_val);
    }

    // List<record> roundtrip via Val.
    let list_rec_fn = instance.get_func(&mut store, "outer-list-roundtrip").unwrap();
    let list_rec = Val::List(vec![outer_val.clone(), outer_val]);
    list_rec_fn.call(&mut store, std::slice::from_ref(&list_rec), &mut out)?;
    assert_eq!(out[0], list_rec);

    // Strings: utf8, utf16, compact-utf16 (Latin1 incl. >0x7F).
    for (export, s) in [
        ("str-utf8", "hello 🦀 world"),
        ("str-utf16", "hello utf16 🚀"),
        ("str-compact", "latin1-ascii-only"),
        ("str-compact", "latin1 café"),
    ] {
        let f = instance.get_func(&mut store, export).unwrap();
        let v = Val::String(s.to_string());
        f.call(&mut store, std::slice::from_ref(&v), &mut out)?;
        assert_eq!(out[0], v, "mismatch for {export} on {s:?}");
    }

    // Enum roundtrip.
    let color_fn = instance.get_func(&mut store, "color-roundtrip").unwrap();
    color_fn.call(&mut store, &[Val::Enum("green".to_string())], &mut out)?;
    assert_eq!(out[0], Val::Enum("green".to_string()));
    let color_typed = color_fn.typed::<(Color,), (Color,)>(&store)?;
    assert_eq!(color_typed.call(&mut store, (Color::Blue,))?.0, Color::Blue);

    // Flags roundtrip.
    let perms_fn = instance.get_func(&mut store, "perms-roundtrip").unwrap();
    let perms_val = Val::Flags(vec!["read".to_string(), "exec".to_string()]);
    perms_fn.call(&mut store, std::slice::from_ref(&perms_val), &mut out)?;
    assert_eq!(out[0], perms_val);

    // Non-Latin1 compact-utf16 error check on a fresh instance (lowering errors
    // after entering the instance clear may_enter).
    let compact_err_inst = linker.instantiate(&mut store, &component)?;
    let str_compact = compact_err_inst.get_func(&mut store, "str-compact").unwrap();
    assert!(
        str_compact
            .call(
                &mut store,
                &[Val::String("non-latin1 Ω🦀".to_string())],
                &mut out,
            )
            .is_err(),
        "non-latin1 string must not silently truncate into transitional `(array i8)`"
    );

    // Invalid guest return values trap cleanly (fresh instance per trap because a trap clears may_enter).
    for trap_export in ["bad-char", "tuple-null", "bytes-null", "bad-utf8", "bad-color"] {
        let trap_inst = linker.instantiate(&mut store, &component)?;
        let trap_fn = trap_inst.get_func(&mut store, trap_export).unwrap();
        assert!(
            trap_fn.call(&mut store, &[], &mut out).is_err(),
            "expected `{trap_export}` to trap cleanly"
        );
    }

    Ok(())
}

#[tokio::test]
async fn host_val_async_and_linker_func_new_async() -> Result<()> {
    let component_wat = r#"
(component
  (type $point_def (record (field "x" f32) (field "y" f32)))
  (import "point" (type $point (eq $point_def)))
  (import "transform" (func $host_transform (param "p" $point) (result $point)))

  (core type $point_s (struct (field (mut f32)) (field (mut f32))))
  (core type $sig (func (param (ref null $point_s)) (result (ref null $point_s))))
  (core func $lower_transform (canon lower (func $host_transform) gc (core-type $sig)))

  (core module $m
    (type $point_s (struct (field (mut f32)) (field (mut f32))))
    (import "" "transform" (func $t (param (ref null $point_s)) (result (ref null $point_s))))
    (func (export "run") (param (ref null $point_s)) (result (ref null $point_s))
      local.get 0
      call $t)
  )
  (core instance $i (instantiate $m (with "" (instance (export "transform" (func $lower_transform))))))
  (func (export "run") (param "p" $point) (result $point)
    (canon lift (core func $i "run") gc))
)
"#;

    let engine = gc_engine()?;
    let component = Component::new(&engine, component_wat)?;
    let mut linker = Linker::new(&engine);
    linker.root().func_new_async("transform", |_store, _ty, params, results| {
        Box::new(async move {
            let Val::Record(fields) = &params[0] else {
                bail!("expected record");
            };
            let Val::Float32(x) = fields[0].1 else {
                bail!("expected x");
            };
            let Val::Float32(y) = fields[1].1 else {
                bail!("expected y");
            };
            results[0] = Val::Record(vec![
                ("x".to_string(), Val::Float32(x + 10.0)),
                ("y".to_string(), Val::Float32(y * 2.0)),
            ]);
            Ok(())
        })
    })?;

    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate_async(&mut store, &component).await?;
    let run = instance.get_func(&mut store, "run").unwrap();
    let input = Val::Record(vec![
        ("x".to_string(), Val::Float32(1.5)),
        ("y".to_string(), Val::Float32(3.5)),
    ]);
    let mut results = [Val::Bool(false)];
    run.call_async(&mut store, &[input], &mut results).await?;
    assert_eq!(
        results[0],
        Val::Record(vec![
            ("x".to_string(), Val::Float32(11.5)),
            ("y".to_string(), Val::Float32(7.0)),
        ])
    );

    // Also test TypedFunc::call_async.
    let typed = run.typed::<(Point,), (Point,)>(&store)?;
    let out = typed.call_async(&mut store, (Point { x: 2.0, y: 4.0 },)).await?;
    assert_eq!(out.0, Point { x: 12.0, y: 8.0 });

    Ok(())
}

#[test]
fn host_typed_and_linker_fast_bytes_and_gc_during_call() -> Result<()> {
    let component_wat = r#"
(component
  (type $packet_def (record (field "id" u32) (field "tag" string) (field "payload" (list u8))))
  (import "packet" (type $packet (eq $packet_def)))
  (import "roundtrip-packet" (func $host_pkt (param "p" $packet) (result $packet)))
  (import "roundtrip-bytes" (func $host_bytes (param "b" (list u8)) (result (list u8))))

  (core type $bytes (array (mut i8)))
  (core type $pkt_s (struct (field (mut i32)) (field (mut (ref null $bytes))) (field (mut (ref null $bytes)))))
  (core type $pkt_sig (func (param (ref null $pkt_s)) (result (ref null $pkt_s))))
  (core type $bytes_sig (func (param (ref null $bytes)) (result (ref null $bytes))))

  (core func $lower_pkt (canon lower (func $host_pkt) gc (core-type $pkt_sig)))
  (core func $lower_bytes (canon lower (func $host_bytes) gc (core-type $bytes_sig)))

  (core module $m
    (type $bytes (array (mut i8)))
    (type $pkt_s (struct (field (mut i32)) (field (mut (ref null $bytes))) (field (mut (ref null $bytes)))))
    (import "" "roundtrip-packet" (func $hp (param (ref null $pkt_s)) (result (ref null $pkt_s))))
    (import "" "roundtrip-bytes" (func $hb (param (ref null $bytes)) (result (ref null $bytes))))

    (func (export "echo-pkt") (param (ref null $pkt_s)) (result (ref null $pkt_s))
      local.get 0
      call $hp)

    (func (export "echo-bytes") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0
      call $hb)

    (func (export "echo-bytes-direct") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0)
  )
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "roundtrip-packet" (func $lower_pkt))
        (export "roundtrip-bytes" (func $lower_bytes))))))

  (func (export "echo-pkt") (param "p" $packet) (result $packet)
    (canon lift (core func $i "echo-pkt") gc))
  (func (export "echo-bytes") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "echo-bytes") gc))
  (func (export "echo-bytes-direct") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "echo-bytes-direct") gc))
)
"#;

    let engine = gc_engine()?;
    let component = Component::new(&engine, component_wat)?;
    let mut linker = Linker::new(&engine);

    // Trigger `store.gc(None)` directly inside the host import callback while
    // GC arrays and structs are live across host<->guest boundaries.
    linker.root().func_wrap(
        "roundtrip-packet",
        |mut caller, (mut pkt,): (Packet,)| -> Result<(Packet,)> {
            caller.as_context_mut().gc(None)?;
            pkt.id = pkt.id.wrapping_add(1);
            pkt.tag.push_str("+gc");
            Ok((pkt,))
        },
    )?;

    linker.root().func_new("roundtrip-bytes", |mut store, _ty, params, results| {
        store.as_context_mut().gc(None)?;
        results[0] = params[0].clone();
        Ok(())
    })?;

    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;

    let echo_pkt = instance.get_typed_func::<(Packet,), (Packet,)>(&mut store, "echo-pkt")?;
    let payload_5m: Vec<u8> = (0..(5 * 1024 * 1024)).map(|i| (i & 0xff) as u8).collect();
    let input_pkt = Packet {
        id: 41,
        tag: "fast".to_string(),
        payload: payload_5m.clone(),
    };
    let (out_pkt,) = echo_pkt.call(&mut store, (input_pkt,))?;
    assert_eq!(out_pkt.id, 42);
    assert_eq!(out_pkt.tag, "fast+gc");
    assert_eq!(out_pkt.payload, payload_5m);

    // Direct Vec<u8> fast path (5 MiB) without enclosing struct.
    let echo_bytes_direct =
        instance.get_typed_func::<(&[u8],), (Vec<u8>,)>(&mut store, "echo-bytes-direct")?;
    let (out_bytes,) = echo_bytes_direct.call(&mut store, (&payload_5m[..],))?;
    assert_eq!(out_bytes, payload_5m);

    // Dynamic Linker::func_new (`Val::List`) with 1 MiB (within 128 MiB Val hostcall fuel).
    let echo_bytes = instance.get_typed_func::<(&[u8],), (Vec<u8>,)>(&mut store, "echo-bytes")?;
    let payload_1m = &payload_5m[..(1024 * 1024)];
    let (out_bytes_dyn,) = echo_bytes.call(&mut store, (payload_1m,))?;
    assert_eq!(&out_bytes_dyn[..], payload_1m);

    Ok(())
}

#[test]
fn host_gc_resource_limiter_oom() -> Result<()> {
    struct LimiterState {
        limits: StoreLimits,
    }

    let component_wat = r#"
(component
  (core module $m
    (type $bytes (array (mut i8)))
    (func (export "echo-bytes") (param (ref null $bytes)) (result (ref null $bytes))
      local.get 0)
  )
  (core instance $i (instantiate $m))
  (func (export "echo-bytes") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "echo-bytes") gc))
)
"#;

    let mut cfg = config();
    cfg.wasm_gc(true);
    cfg.wasm_function_references(true);
    cfg.wasm_component_model_gc(true);
    cfg.memory_reservation(0);
    let engine = Engine::new(&cfg)?;
    let component = Component::new(&engine, component_wat)?;
    let linker = Linker::new(&engine);

    let limits = StoreLimitsBuilder::new()
        .memory_size(256 * 1024)
        .build();
    let mut store = Store::new(&engine, LimiterState { limits });
    store.limiter(|s| &mut s.limits);

    let instance = linker.instantiate(&mut store, &component)?;
    let echo_bytes = instance.get_typed_func::<(&[u8],), (Vec<u8>,)>(&mut store, "echo-bytes")?;

    // Small payload succeeds within the 256 KiB cap.
    let small = vec![0xABu8; 1024];
    let (got,) = echo_bytes.call(&mut store, (&small[..],))?;
    assert_eq!(got, small);

    // Oversized payload cleanly fails (does not panic or abort) under the limiter.
    let huge = vec![0xCDu8; 2 * 1024 * 1024];
    let err = echo_bytes
        .call(&mut store, (&huge[..],))
        .expect_err("2 MiB GC array lowering should fail under 256 KiB memory limiter");
    let msg = format!("{err:?}");
    assert!(!msg.is_empty());

    Ok(())
}
