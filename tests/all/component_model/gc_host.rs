#![cfg(not(miri))]

use super::config;
use wasmtime::component::{
    Component, ComponentType, Lift, Linker, Lower, Resource, ResourceAny, ResourceType, Val,
};
use wasmtime::{AsContext, AsContextMut, Engine, Result, Store, StoreLimits, StoreLimitsBuilder, bail};

fn gc_engine() -> Result<Engine> {
    let mut cfg = config();
    cfg.wasm_gc(true);
    cfg.wasm_function_references(true);
    cfg.wasm_component_model_gc(true);
    cfg.wasm_component_model_async(true);
    cfg.wasm_component_model_more_async_builtins(true);
    cfg.wasm_component_model_async_stackful(true);
    cfg.wasm_component_model_error_context(true);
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

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Clone)]
#[component(variant)]
enum Shape {
    #[component(name = "empty")]
    Empty,
    #[component(name = "circle")]
    Circle(f32),
    #[component(name = "label")]
    Label(String),
}

#[derive(ComponentType, Lift, Lower, Debug, PartialEq, Clone)]
#[component(record)]
struct Big17 {
    f0: u32,
    f1: u32,
    f2: u32,
    f3: u32,
    f4: u32,
    f5: u32,
    f6: u32,
    f7: u32,
    f8: u32,
    f9: u32,
    f10: u32,
    f11: u32,
    f12: u32,
    f13: u32,
    f14: u32,
    f15: u32,
    f16: u16,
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
    (type $bytes (array i8))
    (type $utf16 (array i16))
    (type $point_s (struct (field f32) (field f32)))
    (type $outer_s (struct (field i8) (field (ref $point_s)) (field (ref $bytes))))
    (type $outer_list (array (ref $outer_s)))

    (func (export "scalars")
      (param i32 i32 i32 i32 i32 i32 i64 i64 f32 f64 i32 i32)
      (result i32 i32 i32 i32 i32 i32 i64 i64 f32 f64 i32 i32)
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
      local.get 11)

    (func (export "bad-char") (result i32)
      i32.const 0xD800)

    (func (export "tuple-roundtrip") (param i32 i64 f64) (result i32 i64 f64)
      local.get 0
      local.get 1
      local.get 2)

    (func (export "outer-roundtrip")
      (param i32 f32 f32 (ref $bytes))
      (result i32 f32 f32 (ref $bytes))
      local.get 0
      local.get 1
      local.get 2
      local.get 3)

    (func (export "bytes-roundtrip") (param (ref $bytes)) (result (ref $bytes))
      local.get 0)

    (func (export "outer-list-roundtrip") (param (ref $outer_list)) (result (ref $outer_list))
      local.get 0)

    (func (export "str-utf8") (param (ref $bytes)) (result (ref $bytes))
      local.get 0)

    (func (export "bad-utf8") (result (ref $bytes))
      i32.const 0xff
      array.new_fixed $bytes 1)

    (func (export "str-utf16") (param (ref $utf16)) (result (ref $utf16))
      local.get 0)

    (func (export "str-compact") (param (ref array)) (result (ref array))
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

  (func (export "outer-roundtrip") (param "o" $outer) (result $outer)
    (canon lift (core func $i "outer-roundtrip") gc))

  (func (export "bytes-roundtrip") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "bytes-roundtrip") gc))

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

    // Multi-scalar params + flattened 12-tuple result via Val.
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

    // Flattened tuple roundtrip via Val.
    let tup_fn = instance.get_func(&mut store, "tuple-roundtrip").unwrap();
    let tup_val = Val::Tuple(vec![
        Val::U8(0xFE),
        Val::U64(0x0123_4567_89AB_CDEF),
        Val::Float64(3.25),
    ]);
    let mut tup_out = [Val::Bool(false)];
    tup_fn.call(&mut store, std::slice::from_ref(&tup_val), &mut tup_out)?;
    assert_eq!(tup_out[0], tup_val);

    // Nested record roundtrip via Val and TypedFunc (flattened on top-level ABI).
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
    assert_eq!(
        outer_typed.call(&mut store, (expected_outer.clone(),))?.0,
        expected_outer
    );

    // List<u8> empty + populated.
    let bytes_fn = instance.get_func(&mut store, "bytes-roundtrip").unwrap();
    let mut out = [Val::Bool(false)];
    for data in [vec![], vec![Val::U8(1), Val::U8(2), Val::U8(255)]] {
        let list_val = Val::List(data);
        bytes_fn.call(&mut store, std::slice::from_ref(&list_val), &mut out)?;
        assert_eq!(out[0], list_val);
    }

    // List<record> roundtrip via Val (nested records boxed inside GC struct refs).
    let list_rec_fn = instance.get_func(&mut store, "outer-list-roundtrip").unwrap();
    let list_rec = Val::List(vec![outer_val.clone(), outer_val]);
    list_rec_fn.call(&mut store, std::slice::from_ref(&list_rec), &mut out)?;
    assert_eq!(out[0], list_rec);

    // Strings: utf8, utf16, compact-utf16 (`(ref array)` covering both Latin1 `(array i8)` and UTF-16 `(array i16)`).
    for (export, s) in [
        ("str-utf8", "hello 🦀 world"),
        ("str-utf16", "hello utf16 🚀"),
        ("str-compact", "latin1-ascii-only"),
        ("str-compact", "latin1 café"),
        ("str-compact", "non-latin1 Ω🦀"),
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

    // Invalid guest return values trap cleanly (fresh instance per trap because a trap clears may_enter).
    for trap_export in ["bad-char", "bad-utf8", "bad-color"] {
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

  (core func $lower_transform (canon lower (func $host_transform) gc))

  (core module $m
    (import "" "transform" (func $t (param f32 f32) (result f32 f32)))
    (func (export "run") (param f32 f32) (result f32 f32)
      local.get 0
      local.get 1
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
    let out = typed
        .call_async(&mut store, (Point { x: 2.0, y: 4.0 },))
        .await?;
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

  (core func $lower_pkt (canon lower (func $host_pkt) gc))
  (core func $lower_bytes (canon lower (func $host_bytes) gc))

  (core module $m
    (type $bytes (array i8))
    (import "" "roundtrip-packet" (func $hp (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))))
    (import "" "roundtrip-bytes" (func $hb (param (ref $bytes)) (result (ref $bytes))))

    (func (export "echo-pkt") (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))
      local.get 0
      local.get 1
      local.get 2
      call $hp)

    (func (export "echo-bytes") (param (ref $bytes)) (result (ref $bytes))
      local.get 0
      call $hb)

    (func (export "echo-bytes-direct") (param (ref $bytes)) (result (ref $bytes))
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
fn host_773_overflow_17_and_variants_options_results() -> Result<()> {
    let fields17: String = (0..16)
        .map(|i| format!("(field \"f{i}\" u32)"))
        .chain(std::iter::once("(field \"f16\" u16)".to_string()))
        .collect();
    let core_fields17 = format!("{}(field i16)", "(field i32)".repeat(16));
    let component_wat = format!(
        r#"
(component
  (type $big17_def (record {fields17}))
  (import "big17" (type $big17 (eq $big17_def)))
  (type $shape_def (variant (case "empty") (case "circle" f32) (case "label" string)))
  (import "shape" (type $shape (eq $shape_def)))
  (import "host-big17" (func $host_big17 (param "a" $big17) (param "extra" u32) (result $big17)))
  (import "host-shape" (func $host_shape (param "s" $shape) (result $shape)))

  (core func $lower_big17 (canon lower (func $host_big17) gc))
  (core func $lower_shape (canon lower (func $host_shape) gc))

  (core module $m
    (type $bytes (array i8))
    (type $s17 (struct {core_fields17}))
    (type $params2 (struct (field (ref $s17)) (field i32)))
    (rec
      (type $base (sub (struct (field i8))))
      (type $c0 (sub final $base (struct (field i8))))
      (type $c1 (sub final $base (struct (field i8) (field f32))))
      (type $c2 (sub final $base (struct (field i8) (field (ref $bytes)))))
    )
    (rec
      (type $opt_base (sub (struct (field i8))))
      (type $opt0 (sub final $opt_base (struct (field i8))))
      (type $opt1 (sub final $opt_base (struct (field i8) (field (ref $bytes)))))
    )
    (rec
      (type $res_base (sub (struct (field i8))))
      (type $res0 (sub final $res_base (struct (field i8) (field i32))))
      (type $res1 (sub final $res_base (struct (field i8) (field (ref $bytes)))))
    )

    (import "" "host-big17" (func $hb (param (ref $params2)) (result (ref $s17))))
    (import "" "host-shape" (func $hs (param (ref $base)) (result (ref $base))))

    (func (export "echo-big17") (param (ref $params2)) (result (ref $s17))
      local.get 0
      call $hb)

    (func (export "echo-shape") (param (ref $base)) (result (ref $base))
      local.get 0
      call $hs)

    (func (export "opt-str") (param (ref $opt_base)) (result (ref $opt_base))
      local.get 0)

    (func (export "res-u32") (param (ref $res_base)) (result (ref $res_base))
      local.get 0)

    (func (export "forged-base") (result (ref $base))
      i32.const 0
      struct.new $base)
  )
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "host-big17" (func $lower_big17))
        (export "host-shape" (func $lower_shape))))))

  (func (export "echo-big17") (param "a" $big17) (param "extra" u32) (result $big17)
    (canon lift (core func $i "echo-big17") gc))
  (func (export "echo-shape") (param "s" $shape) (result $shape)
    (canon lift (core func $i "echo-shape") gc))
  (func (export "opt-str") (param "o" (option string)) (result (option string))
    (canon lift (core func $i "opt-str") gc))
  (func (export "res-u32") (param "r" (result u32 (error string))) (result (result u32 (error string)))
    (canon lift (core func $i "res-u32") gc))
  (func (export "forged-base") (result $shape)
    (canon lift (core func $i "forged-base") gc))
)
"#
    );

    let engine = gc_engine()?;
    let component = Component::new(&engine, &component_wat)?;
    let mut linker = Linker::new(&engine);
    linker.root().func_wrap(
        "host-big17",
        |_store, (mut b, extra): (Big17, u32)| -> Result<(Big17,)> {
            b.f0 = b.f0.wrapping_add(extra);
            b.f16 = b.f16.wrapping_add(1);
            Ok((b,))
        },
    )?;
    linker.root().func_wrap(
        "host-shape",
        |_store, (s,): (Shape,)| -> Result<(Shape,)> {
            Ok((match s {
                Shape::Empty => Shape::Circle(1.0),
                Shape::Circle(r) => Shape::Circle(r * 2.0),
                Shape::Label(mut lbl) => {
                    lbl.push_str("!");
                    Shape::Label(lbl)
                }
            },))
        },
    )?;

    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;

    // >16 param + result overflow via TypedFunc & Val.
    let big17_typed =
        instance.get_typed_func::<(Big17, u32), (Big17,)>(&mut store, "echo-big17")?;
    let input_big = Big17 {
        f0: 10,
        f1: 1,
        f2: 2,
        f3: 3,
        f4: 4,
        f5: 5,
        f6: 6,
        f7: 7,
        f8: 8,
        f9: 9,
        f10: 10,
        f11: 11,
        f12: 12,
        f13: 13,
        f14: 14,
        f15: 15,
        f16: 99,
    };
    let (out_big,) = big17_typed.call(&mut store, (input_big.clone(), 5))?;
    assert_eq!(out_big.f0, 15);
    assert_eq!(out_big.f16, 100);

    // Payload-bearing variant via TypedFunc + Val.
    let shape_typed = instance.get_typed_func::<(Shape,), (Shape,)>(&mut store, "echo-shape")?;
    assert_eq!(shape_typed.call(&mut store, (Shape::Empty,))?.0, Shape::Circle(1.0));
    assert_eq!(shape_typed.call(&mut store, (Shape::Circle(2.5),))?.0, Shape::Circle(5.0));
    assert_eq!(
        shape_typed
            .call(&mut store, (Shape::Label("hi".to_string()),))?
            .0,
        Shape::Label("hi!".to_string())
    );

    // Option<String> & Result<u32, String> via TypedFunc and Val.
    let opt_typed =
        instance.get_typed_func::<(Option<String>,), (Option<String>,)>(&mut store, "opt-str")?;
    assert_eq!(opt_typed.call(&mut store, (None,))?.0, None);
    assert_eq!(
        opt_typed
            .call(&mut store, (Some("ok".to_string()),))?
            .0
            .as_deref(),
        Some("ok")
    );

    let res_typed = instance
        .get_typed_func::<(std::result::Result<u32, String>,), (std::result::Result<u32, String>,)>(
            &mut store,
            "res-u32",
        )?;
    assert_eq!(res_typed.call(&mut store, (Ok(7),))?.0, Ok(7));
    assert_eq!(
        res_typed.call(&mut store, (Err("boom".to_string()),))?.0,
        Err("boom".to_string())
    );

    // End-to-end forged base struct returned from core Wasm must fail ref.test in both Val and TypedFunc.
    let forged_inst_1 = linker.instantiate(&mut store, &component)?;
    let forged_val = forged_inst_1.get_func(&mut store, "forged-base").unwrap();
    let mut out = [Val::Bool(false)];
    assert!(forged_val.call(&mut store, &[], &mut out).is_err());

    let forged_inst_2 = linker.instantiate(&mut store, &component)?;
    let forged_typed = forged_inst_2.get_typed_func::<(), (Shape,)>(&mut store, "forged-base")?;
    assert!(forged_typed.call(&mut store, ()).is_err());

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
    (type $bytes (array i8))
    (func (export "echo-bytes") (param (ref $bytes)) (result (ref $bytes))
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

#[tokio::test]
async fn host_concurrent_async_gc_during_await() -> Result<()> {
    let component_wat = r#"
(component
  (type $packet_def (record (field "id" u32) (field "tag" string) (field "payload" (list u8))))
  (import "packet" (type $packet (eq $packet_def)))
  (import "async-work" (func $work async (param "p" $packet) (result $packet)))
  (import "fast-async" (func $fast async (param "p" $packet) (result $packet)))

  (core func $lower_work (canon lower (func $work) gc))
  (core func $lower_fast (canon lower (func $fast) async gc))

  (core module $m
    (type $bytes (array i8))
    (type $pkt_box (struct (field i32) (field (ref $bytes)) (field (ref $bytes))))
    (type $out_box (struct (field (mut (ref null $pkt_box)))))
    (import "" "async-work" (func $w (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))))
    (import "" "fast-async" (func $f (param i32 (ref $bytes) (ref $bytes) (ref $out_box)) (result i32 (ref null extern))))
    (import "" "task-return" (func $ret (param i32 (ref $bytes) (ref $bytes))))

    (func (export "process") (param i32 (ref $bytes) (ref $bytes))
      (local $live_tag (ref $bytes))
      (local $live_payload (ref $bytes))
      (local $out (ref $out_box))
      (local $pkt (ref $pkt_box))
      (local $status i32)
      (local $handle (ref null extern))

      ;; Keep live GC array references across the suspending host call.
      (local.set $live_tag (local.get 1))
      (local.set $live_payload (local.get 2))

      (local.get 0)
      (local.get 1)
      (local.get 2)
      (call $w)

      ;; Also invoke async-lowered host import with gc_async_results_type out-param.
      (local.set $out (struct.new $out_box (ref.null $pkt_box)))
      (local.get $out)
      (call $f)
      (local.set $handle)
      (local.set $status)
      (if (i32.ne (i32.and (local.get $status) (i32.const 0xf)) (i32.const 2))
        (then (unreachable)))
      (local.set $pkt (ref.as_non_null (struct.get $out_box 0 (local.get $out))))

      ;; Return values combining the post-await result and the surviving fiber-stack GC arrays.
      (struct.get $pkt_box 0 (local.get $pkt))
      (local.get $live_tag)
      (struct.get $pkt_box 2 (local.get $pkt))
      (call $ret))
  )

  (core func $task_return (canon task.return (result $packet) gc))
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "async-work" (func $lower_work))
        (export "fast-async" (func $lower_fast))
        (export "task-return" (func $task_return))))))

  (func (export "process") async (param "p" $packet) (result $packet)
    (canon lift (core func $i "process") async gc))
)
"#;

    let engine = gc_engine()?;
    let component = Component::new(&engine, component_wat)?;
    let mut linker = Linker::new(&engine);

    // Suspending concurrent host import that triggers full store GC mid-await while
    // guest fiber holds live GC arrays on its Wasm stack.
    linker.root().func_wrap_concurrent(
        "async-work",
        |accessor, (mut pkt,): (Packet,)| {
            Box::pin(async move {
                tokio::task::yield_now().await;
                accessor.with(|mut store| store.as_context_mut().gc(None))?;
                tokio::task::yield_now().await;
                pkt.id += 10;
                pkt.payload.push(0x99);
                Ok((pkt,))
            })
        },
    )?;

    // Immediately-returning async-lowered host import exercising `gc_async_results_type`
    // out-param struct write and `(Status::Returned, null)` return tuple.
    linker.root().func_wrap_concurrent(
        "fast-async",
        |_accessor, (mut pkt,): (Packet,)| {
            Box::pin(async move {
                pkt.id += 1;
                pkt.payload.push(0xAA);
                Ok((pkt,))
            })
        },
    )?;

    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate_async(&mut store, &component).await?;

    let input = Packet {
        id: 5,
        tag: "fiber-root".to_string(),
        payload: vec![1, 2, 3],
    };

    let process_typed = instance.get_typed_func::<(Packet,), (Packet,)>(&mut store, "process")?;
    let (out_typed,) = store
        .run_concurrent(async |accessor| {
            let call = process_typed.call_concurrent(accessor, (input.clone(),));
            let res = call.await?;
            accessor.with(|mut s| s.as_context_mut().gc(None))?;
            wasmtime::error::Ok(res)
        })
        .await??;
    assert_eq!(out_typed.id, 16);
    assert_eq!(out_typed.tag, "fiber-root");
    assert_eq!(out_typed.payload, vec![1, 2, 3, 0x99, 0xAA]);

    // Also verify dynamic `Func::call_concurrent` + `Val` under forced GC.
    let process_dyn = instance.get_func(&mut store, "process").unwrap();
    let val_in = Val::Record(vec![
        ("id".to_string(), Val::U32(100)),
        ("tag".to_string(), Val::String("dyn-fiber".to_string())),
        ("payload".to_string(), Val::List(vec![Val::U8(7)])),
    ]);
    let mut val_out = [Val::Bool(false)];
    store
        .run_concurrent(async |accessor| {
            process_dyn
                .call_concurrent(accessor, std::slice::from_ref(&val_in), &mut val_out)
                .await
        })
        .await??;
    assert_eq!(
        val_out[0],
        Val::Record(vec![
            ("id".to_string(), Val::U32(111)),
            ("tag".to_string(), Val::String("dyn-fiber".to_string())),
            (
                "payload".to_string(),
                Val::List(vec![Val::U8(7), Val::U8(0x99), Val::U8(0xAA)]),
            ),
        ])
    );

    Ok(())
}

#[test]
fn host_773_resources_own_and_borrow() -> Result<()> {
    struct HostRes;

    #[derive(Default)]
    struct ResState {
        host_drops: Vec<u32>,
        guest_drops: Vec<u32>,
    }

    let engine = gc_engine()?;
    let wat = r#"
        (component
          (import "host-res" (type $host-res (sub resource)))
          (import "read-host-borrow" (func $read-host-borrow (param "r" (borrow $host-res)) (result u32)))
          (import "make-host-own" (func $make-host-own (param "v" u32) (result (own $host-res))))
          (import "bounce-host-own" (func $bounce-host-own (param "r" (own $host-res)) (result (own $host-res))))
          (import "host-dtor-log" (func $host-dtor-log (param "rep" u32)))

          (core func $host-res-drop (canon gc.resource.drop $host-res))
          (core func $host-borrow-core (canon lower (func $read-host-borrow) gc))
          (core func $make-host-own-core (canon lower (func $make-host-own) gc))
          (core func $bounce-host-own-core (canon lower (func $bounce-host-own) gc))
          (core func $host-dtor-log-core (canon lower (func $host-dtor-log) gc))

          (core module $dtor_mod
            (import "env" "log" (func $log (param i32)))
            (func (export "dtor") (param $rep i32)
              (call $log (local.get $rep))
            )
          )
          (core instance $dtor_inst (instantiate $dtor_mod
            (with "env" (instance (export "log" (func $host-dtor-log-core))))
          ))
          (alias core export $dtor_inst "dtor" (core func $dtor_fn))
          (type $guest-res (resource (rep i32) (dtor (core func $dtor_fn))))
          (export $guest-res-exp "guest-res" (type $guest-res))

          (core func $g-new (canon gc.resource.new $guest-res))
          (core func $g-rep (canon gc.resource.rep $guest-res))
          (core func $g-drop (canon gc.resource.drop $guest-res))

          (core module $m
            (import "env" "host-res-drop" (func $hr_drop (param (ref extern))))
            (import "env" "host-borrow" (func $hb (param (ref extern)) (result i32)))
            (import "env" "make-host" (func $make_host (param i32) (result (ref extern))))
            (import "env" "bounce-host" (func $bounce_host (param (ref extern)) (result (ref extern))))
            (import "env" "g-new" (func $g_new (param i32) (result (ref extern))))
            (import "env" "g-rep" (func $g_rep (param (ref extern)) (result i32)))
            (import "env" "g-drop" (func $g_drop (param (ref extern))))

            (func (export "use-host-own-and-drop") (param $h (ref extern)) (result i32)
              (local $v i32)
              (local.set $v (call $hb (local.get $h)))
              (call $hr_drop (local.get $h))
              (local.get $v)
            )
            (func (export "pass-host-borrow") (param $h (ref extern)) (result i32)
              (local $v i32)
              (local.set $v (call $hb (local.get $h)))
              (call $hr_drop (local.get $h))
              (local.get $v)
            )
            (func (export "roundtrip-host-own") (param $h (ref extern)) (result (ref extern))
              (call $bounce_host (local.get $h))
            )
            (func (export "stale-host-trap") (param $h (ref extern)) (result (ref extern))
              (call $hr_drop (local.get $h))
              (call $bounce_host (local.get $h))
            )
            (func (export "stale-reused-slot-trap") (param $h (ref extern)) (result (ref extern))
              (local $h2 (ref extern))
              (call $hr_drop (local.get $h))
              (local.set $h2 (call $make_host (i32.const 888)))
              (call $bounce_host (local.get $h))
            )
            (func (export "make-guest") (param $v i32) (result (ref extern))
              (call $g_new (local.get $v))
            )
            ;; Local guest resource `borrow` uses `pass_rep_not_handle` (i32 rep).
            (func (export "read-guest-borrow") (param $rep i32) (result i32)
              (i32.add (local.get $rep) (i32.const 1000))
            )
            (func (export "roundtrip-guest") (param $r (ref extern)) (result (ref extern))
              (local $v i32)
              (local.set $v (call $g_rep (local.get $r)))
              (call $g_drop (local.get $r))
              (call $g_new (i32.add (local.get $v) (i32.const 1)))
            )
            (func (export "consume-guest-own") (param $r (ref extern)) (result i32)
              (local $v i32)
              (local.set $v (call $g_rep (local.get $r)))
              (call $g_drop (local.get $r))
              (local.get $v)
            )
          )
          (core instance $i (instantiate $m
            (with "env" (instance
              (export "host-res-drop" (func $host-res-drop))
              (export "host-borrow" (func $host-borrow-core))
              (export "make-host" (func $make-host-own-core))
              (export "bounce-host" (func $bounce-host-own-core))
              (export "g-new" (func $g-new))
              (export "g-rep" (func $g-rep))
              (export "g-drop" (func $g-drop))
            ))
          ))

          (func (export "use-host-own-and-drop") (param "h" (own $host-res)) (result u32)
            (canon lift (core func $i "use-host-own-and-drop") gc))
          (func (export "pass-host-borrow") (param "h" (borrow $host-res)) (result u32)
            (canon lift (core func $i "pass-host-borrow") gc))
          (func (export "roundtrip-host-own") (param "h" (own $host-res)) (result (own $host-res))
            (canon lift (core func $i "roundtrip-host-own") gc))
          (func (export "stale-host-trap") (param "h" (own $host-res)) (result (own $host-res))
            (canon lift (core func $i "stale-host-trap") gc))
          (func (export "stale-reused-slot-trap") (param "h" (own $host-res)) (result (own $host-res))
            (canon lift (core func $i "stale-reused-slot-trap") gc))
          (func (export "make-guest") (param "v" u32) (result (own $guest-res-exp))
            (canon lift (core func $i "make-guest") gc))
          (func (export "read-guest-borrow") (param "r" (borrow $guest-res-exp)) (result u32)
            (canon lift (core func $i "read-guest-borrow") gc))
          (func (export "roundtrip-guest") (param "r" (own $guest-res-exp)) (result (own $guest-res-exp))
            (canon lift (core func $i "roundtrip-guest") gc))
          (func (export "consume-guest-own") (param "r" (own $guest-res-exp)) (result u32)
            (canon lift (core func $i "consume-guest-own") gc))
        )
    "#;

    let component = Component::new(&engine, wat)?;
    let mut linker: Linker<ResState> = Linker::new(&engine);
    linker
        .root()
        .resource("host-res", ResourceType::host::<HostRes>(), |mut store, rep| {
            store.data_mut().host_drops.push(rep);
            Ok(())
        })?;
    linker.root().func_wrap(
        "read-host-borrow",
        |_store, (r,): (Resource<HostRes>,)| Ok((r.rep() * 2,)),
    )?;
    linker.root().func_wrap(
        "make-host-own",
        |_store, (v,): (u32,)| Ok((Resource::<HostRes>::new_own(v),)),
    )?;
    linker.root().func_new(
        "bounce-host-own",
        |_store, _ty, args, results| {
            let Val::Resource(r) = &args[0] else {
                bail!("expected Val::Resource");
            };
            results[0] = Val::Resource(*r);
            Ok(())
        },
    )?;
    linker.root().func_wrap(
        "host-dtor-log",
        |mut store, (rep,): (u32,)| {
            store.data_mut().guest_drops.push(rep);
            Ok(())
        },
    )?;

    let mut store = Store::new(&engine, ResState::default());
    let instance = linker.instantiate(&mut store, &component)?;

    // 1. Typed `Resource<HostRes>` borrow + own + roundtrip via host `func_new` + GC mid-lifetime.
    let pass_host_borrow =
        instance.get_typed_func::<(Resource<HostRes>,), (u32,)>(&mut store, "pass-host-borrow")?;
    let use_host_own_and_drop =
        instance.get_typed_func::<(Resource<HostRes>,), (u32,)>(&mut store, "use-host-own-and-drop")?;
    let roundtrip_host_own = instance
        .get_typed_func::<(Resource<HostRes>,), (Resource<HostRes>,)>(
            &mut store,
            "roundtrip-host-own",
        )?;

    let b = Resource::<HostRes>::new_borrow(42);
    assert_eq!(pass_host_borrow.call(&mut store, (b,))?, (84,));

    let own1 = Resource::<HostRes>::new_own(55);
    assert_eq!(use_host_own_and_drop.call(&mut store, (own1,))?, (110,));
    assert_eq!(store.data().host_drops, vec![55]);

    let own2 = Resource::<HostRes>::new_own(77);
    let (own2_back,) = roundtrip_host_own.call(&mut store, (own2,))?;
    store.gc(None)?;
    assert_eq!(own2_back.rep(), 77);
    assert_eq!(
        use_host_own_and_drop.call(&mut store, (own2_back,))?,
        (154,)
    );
    assert_eq!(store.data().host_drops, vec![55, 77]);

    // 2. Guest-defined `$guest-res` via `ResourceAny`, `Val::Resource`, `pass_rep_not_handle`, and `Func::call`.
    let make_guest =
        instance.get_typed_func::<(u32,), (ResourceAny,)>(&mut store, "make-guest")?;
    let read_guest_borrow =
        instance.get_typed_func::<(ResourceAny,), (u32,)>(&mut store, "read-guest-borrow")?;
    let roundtrip_guest = instance.get_func(&mut store, "roundtrip-guest").unwrap();
    let consume_guest_own =
        instance.get_typed_func::<(ResourceAny,), (u32,)>(&mut store, "consume-guest-own")?;

    let (g1,) = make_guest.call(&mut store, (123,))?;
    assert_eq!(read_guest_borrow.call(&mut store, (g1,))?, (1123,));
    store.gc(None)?;

    let mut bounced = [Val::Bool(false)];
    roundtrip_guest.call(&mut store, &[Val::Resource(g1)], &mut bounced)?;
    let Val::Resource(g1_bounced) = bounced[0] else {
        panic!("expected Val::Resource");
    };
    assert_eq!(consume_guest_own.call(&mut store, (g1_bounced,))?, (124,));
    assert_eq!(store.data().guest_drops, vec![123, 124]);

    // Also test host-side `ResourceAny::resource_drop`.
    let (g2,) = make_guest.call(&mut store, (456,))?;
    g2.resource_drop(&mut store)?;
    assert_eq!(store.data().guest_drops, vec![123, 124, 456]);

    // 3. Stale HandleRef dropped in guest before passing across host import traps cleanly.
    let stale_host_trap = instance
        .get_typed_func::<(Resource<HostRes>,), (Resource<HostRes>,)>(
            &mut store,
            "stale-host-trap",
        )?;
    let own3 = Resource::<HostRes>::new_own(99);
    let err = stale_host_trap.call(&mut store, (own3,)).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("unknown handle index"),
        "unexpected error for dropped handle: {msg}"
    );
    let mut store2 = Store::new(&engine, ResState::default());
    let instance2 = linker.instantiate(&mut store2, &component)?;
    let stale_reused_slot_trap = instance2
        .get_typed_func::<(Resource<HostRes>,), (Resource<HostRes>,)>(
            &mut store2,
            "stale-reused-slot-trap",
        )?;
    let own4 = Resource::<HostRes>::new_own(100);
    let err = stale_reused_slot_trap.call(&mut store2, (own4,)).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("stale or dropped resource handle"),
        "unexpected error for reused-slot stale handle: {msg}"
    );
    let _ = &store.as_context();

    Ok(())
}

#[tokio::test]
async fn host_async_gc_callback_waitable_set_and_handle_ref() -> Result<()> {
    let component_wat = r#"
(component
  (import "suspend-work" (func $work async (param "s" string) (result string)))

  (core func $lower_work (canon lower (func $work) async gc))
  (core func $lin_ws_new (canon waitable-set.new))
  (core func $ws_new (canon gc.waitable-set.new))
  (core func $ws_poll (canon gc.waitable-set.poll))
  (core func $ws_drop (canon gc.waitable-set.drop))
  (core func $w_join (canon gc.waitable.join))
  (core func $subtask_drop (canon gc.subtask.drop))
  (core func $href_idx (canon gc.handle-ref.index))
  (core func $href_new (canon gc.handle-ref.new))
  (core func $href_get (canon gc.handle-ref.get))

  (core module $m
    (type $bytes (array i8))
    (type $out_box (struct (field (mut (ref null $bytes)))))
    (import "" "suspend-work" (func $work (param (ref $bytes) (ref $out_box)) (result i32 (ref null extern))))
    (import "" "task-return" (func $ret (param (ref $bytes) (ref $bytes))))
    (import "" "lin-ws-new" (func $lin_ws_new (result i32)))
    (import "" "ws-new" (func $ws_new (result (ref extern))))
    (import "" "ws-poll" (func $ws_poll (param (ref extern)) (result i32 i32 (ref null extern))))
    (import "" "ws-drop" (func $ws_drop (param (ref extern))))
    (import "" "w-join" (func $w_join (param (ref extern) (ref null extern))))
    (import "" "subtask-drop" (func $subtask_drop (param (ref extern))))
    (import "" "href-idx" (func $href_idx (param (ref extern)) (result i32)))
    (import "" "href-new" (func $href_new (param i32) (result (ref extern))))
    (import "" "href-get" (func $href_get (param i32) (result (ref null extern))))

    (global $g_ws (mut (ref null extern)) (ref.null extern))
    (global $g_subtask (mut (ref null extern)) (ref.null extern))
    (global $g_sub_idx (mut i32) (i32.const 0))
    (global $g_out (mut (ref null $out_box)) (ref.null $out_box))
    (global $g_saved (mut (ref null $bytes)) (ref.null $bytes))

    (func (export "run") (param $msg (ref $bytes)) (result i32 (ref null extern))
      (local $ws (ref extern))
      (local $ws_lin i32)
      (local $ws_ref1 (ref extern))
      (local $ws_ref2 (ref extern))
      (local $out (ref $out_box))
      (local $status i32)
      (local $subtask (ref null extern))
      (local $sub_nn (ref extern))
      (local $raw_idx i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))

      ;; `gc.handle-ref.get(0)` returns null.
      (if (i32.eqz (ref.is_null (call $href_get (i32.const 0))))
        (then (unreachable)))

      ;; `#773` uniqueness: linear waitable-set handle starts with no HandleRef (`get` -> null),
      ;; then `new` allocates a unique HandleRef that `get` returns (`bad-href-new-dup` tests dup trap).
      (local.set $ws_lin (call $lin_ws_new))
      (if (i32.eqz (ref.is_null (call $href_get (local.get $ws_lin))))
        (then (unreachable)))
      (local.set $ws_ref1 (call $href_new (local.get $ws_lin)))
      (local.set $ws_ref2 (ref.as_non_null (call $href_get (local.get $ws_lin))))
      (if (i32.ne (call $href_idx (local.get $ws_ref1)) (local.get $ws_lin))
        (then (unreachable)))
      (if (i32.ne (call $href_idx (local.get $ws_ref2)) (local.get $ws_lin))
        (then (unreachable)))
      (call $ws_drop (local.get $ws_ref1))

      (local.set $ws (call $ws_new))
      (local.set $out (struct.new $out_box (ref.null $bytes)))
      (global.set $g_ws (local.get $ws))
      (global.set $g_out (local.get $out))
      (global.set $g_saved (local.get $msg))

      ;; Call suspending async import -> expects packed `Status::Started | (subtaski << 4)` + HandleRef.
      (local.get $msg)
      (local.get $out)
      (call $work)
      (local.set $subtask)
      (local.set $status)
      (if (i32.ne (i32.and (local.get $status) (i32.const 0xf)) (i32.const 1))
        (then (unreachable)))
      (local.set $sub_nn (ref.as_non_null (local.get $subtask)))
      (global.set $g_subtask (local.get $sub_nn))

      ;; Verify packed `(status >> 4) == href_idx(subtask)` and `href_get` returns the handle.
      (local.set $raw_idx (call $href_idx (local.get $sub_nn)))
      (global.set $g_sub_idx (local.get $raw_idx))
      (if (i32.le_s (local.get $raw_idx) (i32.const 0))
        (then (unreachable)))
      (if (i32.ne (i32.shr_u (local.get $status) (i32.const 4)) (local.get $raw_idx))
        (then (unreachable)))
      (if (i32.ne (call $href_idx (ref.as_non_null (call $href_get (local.get $raw_idx)))) (local.get $raw_idx))
        (then (unreachable)))

      ;; Join subtask to waitable-set, verify poll sees EVENT_NONE (0), then return CallbackCode::Wait (2).
      (call $w_join (local.get $sub_nn) (local.get $ws))
      (call $ws_poll (local.get $ws))
      (local.set $ev_w)
      (local.set $ev_p1)
      (local.set $ev_code)
      (if (i32.ne (local.get $ev_code) (i32.const 0))
        (then (unreachable)))

      (i32.const 2)
      (local.get $ws)
    )

    (func (export "cb") (param $ev_code i32) (param $ev_p1 i32) (param $ev_w (ref null extern)) (result i32 (ref null extern))
      (local $sub (ref extern))
      (local $ws (ref extern))
      (local $from_host (ref $bytes))
      (local $saved (ref $bytes))

      ;; Expect EVENT_SUBTASK (1), Status::Returned (2), waitable idx == $g_sub_idx.
      (if (i32.ne (local.get $ev_code) (i32.const 1))
        (then (unreachable)))
      (if (i32.ne (local.get $ev_p1) (i32.const 2))
        (then (unreachable)))
      (local.set $sub (ref.as_non_null (local.get $ev_w)))
      (if (i32.ne (call $href_idx (local.get $sub)) (global.get $g_sub_idx))
        (then (unreachable)))

      ;; Detach, drop subtask, drop waitable-set.
      (call $w_join (local.get $sub) (ref.null extern))
      (call $subtask_drop (local.get $sub))
      (local.set $ws (ref.as_non_null (global.get $g_ws)))
      (call $ws_drop (local.get $ws))

      ;; Pass surviving global `$g_saved` and async out-struct string `$from_host` to task.return.
      (local.set $saved (ref.as_non_null (global.get $g_saved)))
      (local.set $from_host (ref.as_non_null (struct.get $out_box 0 (ref.as_non_null (global.get $g_out)))))
      (call $ret (local.get $saved) (local.get $from_host))
      (i32.const 0)
      (ref.null extern)
    )

    (func (export "bad-href-new")
      (drop (call $href_new (i32.const 0))))

    (func (export "bad-href-new-dup")
      (local $ws (ref extern))
      (local $idx i32)
      (local.set $ws (call $ws_new))
      (local.set $idx (call $href_idx (local.get $ws)))
      (drop (call $href_new (local.get $idx))))

    (func (export "bad-href-get-oob")
      (drop (call $href_get (i32.const 999))))
  )

  (core func $task_return (canon task.return (result (tuple string string)) gc))
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "suspend-work" (func $lower_work))
        (export "task-return" (func $task_return))
        (export "lin-ws-new" (func $lin_ws_new))
        (export "ws-new" (func $ws_new))
        (export "ws-poll" (func $ws_poll))
        (export "ws-drop" (func $ws_drop))
        (export "w-join" (func $w_join))
        (export "subtask-drop" (func $subtask_drop))
        (export "href-idx" (func $href_idx))
        (export "href-new" (func $href_new))
        (export "href-get" (func $href_get))))))

  (func (export "run") async (param "s" string) (result (tuple string string))
    (canon lift (core func $i "run") async (callback (core func $i "cb")) gc))
  (func (export "bad-href-new")
    (canon lift (core func $i "bad-href-new") gc))
  (func (export "bad-href-new-dup")
    (canon lift (core func $i "bad-href-new-dup") gc))
  (func (export "bad-href-get-oob")
    (canon lift (core func $i "bad-href-get-oob") gc))
)
"#;

    let engine = gc_engine()?;
    let component = Component::new(&engine, component_wat)?;
    let mut linker = Linker::new(&engine);

    linker.root().func_wrap_concurrent(
        "suspend-work",
        |accessor, (mut s,): (String,)| {
            Box::pin(async move {
                tokio::task::yield_now().await;
                accessor.with(|mut store| store.as_context_mut().gc(None))?;
                tokio::task::yield_now().await;
                accessor.with(|mut store| store.as_context_mut().gc(None))?;
                s.push_str(":ok");
                Ok((format!("->[{s}]"),))
            })
        },
    )?;

    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate_async(&mut store, &component).await?;
    let run = instance.get_typed_func::<(String,), ((String, String),)>(&mut store, "run")?;
    let ((saved_out, host_out),) = store
        .run_concurrent(async |accessor| {
            let res = run.call_concurrent(accessor, ("cb-gc".to_string(),)).await?;
            accessor.with(|mut s| s.as_context_mut().gc(None))?;
            wasmtime::error::Ok(res)
        })
        .await??;
    assert_eq!(saved_out, "cb-gc");
    assert_eq!(host_out, "->[cb-gc:ok]");

    // Verify `gc.handle-ref.new(0)` traps cleanly in a fresh store.
    let mut store2 = Store::new(&engine, ());
    let instance2 = linker.instantiate_async(&mut store2, &component).await?;
    let bad = instance2.get_typed_func::<(), ()>(&mut store2, "bad-href-new")?;
    let err = bad.call_async(&mut store2, ()).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("unknown handle index 0"),
        "unexpected error for bad handle-ref.new(0): {err:#}"
    );

    // Verify duplicate `gc.handle-ref.new(idx)` and out-of-bounds `gc.handle-ref.get(999)` trap cleanly.
    let mut store3 = Store::new(&engine, ());
    let instance3 = linker.instantiate_async(&mut store3, &component).await?;
    let bad_dup = instance3.get_typed_func::<(), ()>(&mut store3, "bad-href-new-dup")?;
    let err_dup = bad_dup.call_async(&mut store3, ()).await.unwrap_err();
    assert!(
        format!("{err_dup:#}").contains("already has a handle-ref"),
        "unexpected error for duplicate handle-ref.new: {err_dup:#}"
    );

    let mut store4 = Store::new(&engine, ());
    let instance4 = linker.instantiate_async(&mut store4, &component).await?;
    let bad_oob = instance4.get_typed_func::<(), ()>(&mut store4, "bad-href-get-oob")?;
    let err_oob = bad_oob.call_async(&mut store4, ()).await.unwrap_err();
    assert!(
        format!("{err_oob:#}").contains("out of bounds"),
        "unexpected error for OOB handle-ref.get: {err_oob:#}"
    );

    Ok(())
}

#[tokio::test]
async fn host_async_gc_streams_futures_and_error_context() -> Result<()> {
    use wasmtime::component::{
        Destination, DirectDestination, ErrorContext, FutureReader, StreamConsumer, StreamProducer,
        StreamReader, StreamResult, VecBuffer,
    };

    struct ChunkedByteProducer {
        chunks: Vec<Vec<u8>>,
        idx: usize,
    }

    impl StreamProducer<()> for ChunkedByteProducer {
        type Item = u8;
        type Buffer = VecBuffer<u8>;

        fn poll_produce<'a>(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            mut store: wasmtime::StoreContextMut<'_, ()>,
            destination: Destination<'a, Self::Item, Self::Buffer>,
            _finish: bool,
        ) -> std::task::Poll<Result<StreamResult>> {
            store.as_context_mut().gc(None)?;
            if self.idx >= self.chunks.len() {
                return std::task::Poll::Ready(Ok(StreamResult::Dropped));
            }
            let chunk = self.chunks[self.idx].clone();
            self.idx += 1;
            let mut direct: DirectDestination<'_, ()> = destination.as_direct(store, chunk.len());
            let rem = direct.remaining()?;
            let n = rem.len().min(chunk.len());
            rem[..n].copy_from_slice(&chunk[..n]);
            direct.mark_written(n);
            std::task::Poll::Ready(Ok(StreamResult::Completed))
        }
    }

    struct StringVecConsumer(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    impl StreamConsumer<()> for StringVecConsumer {
        type Item = String;

        fn poll_consume(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            mut store: wasmtime::StoreContextMut<'_, ()>,
            mut source: wasmtime::component::Source<'_, Self::Item>,
            _finish: bool,
        ) -> std::task::Poll<Result<StreamResult>> {
            let mut buf = Vec::with_capacity(source.remaining(store.as_context_mut())?);
            source.read(store.as_context_mut(), &mut buf)?;
            store.as_context_mut().gc(None)?;
            self.0.lock().unwrap().extend(buf);
            std::task::Poll::Ready(Ok(StreamResult::Completed))
        }
    }

    let reader_wat = r#"
(component
  (type $str_fut (future string))
  (type $str_stream (stream string))
  (core func $fut_read (canon future.read $str_fut async gc))
  (core func $fut_drop_r (canon gc.future.drop-readable $str_fut))
  (core func $str_read (canon stream.read $str_stream async gc))
  (core func $str_drop_r (canon gc.stream.drop-readable $str_stream))
  (core func $ws_new (canon gc.waitable-set.new))
  (core func $ws_wait (canon gc.waitable-set.wait))
  (core func $ws_drop (canon gc.waitable-set.drop))
  (core func $w_join (canon gc.waitable.join))

  (core module $rm
    (type $bytes (array i8))
    (type $str_mut_arr (array (mut (ref null $bytes))))
    (type $out_str (struct (field (mut (ref null $bytes)))))
    (import "" "s-read" (func $s_read (param (ref extern) (ref $str_mut_arr) i32 i32) (result i32)))
    (import "" "s-drop-r" (func $s_drop_r (param (ref extern))))
    (import "" "fut-read" (func $fut_read (param (ref extern) (ref $out_str)) (result i32)))
    (import "" "fut-drop-r" (func $fut_drop_r (param (ref extern))))
    (import "" "ws-new" (func $ws_new (result (ref extern))))
    (import "" "ws-wait" (func $ws_wait (param (ref extern)) (result i32 i32 (ref null extern))))
    (import "" "ws-drop" (func $ws_drop (param (ref extern))))
    (import "" "w-join" (func $w_join (param (ref extern) (ref null extern))))

    (func (export "read-both") (param $sr (ref extern)) (param $fr (ref extern)) (result (ref $bytes) (ref $bytes))
      (local $r_arr (ref $str_mut_arr))
      (local $out (ref $out_str))
      (local $rc i32)
      (local $ws (ref extern))
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local.set $ws (call $ws_new))
      (local.set $r_arr (array.new_default $str_mut_arr (i32.const 3)))
      (local.set $rc (call $s_read (local.get $sr) (local.get $r_arr) (i32.const 1) (i32.const 2)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sr) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 2))
            (then (unreachable)))
          (call $w_join (local.get $sr) (ref.null extern))))
      (call $s_drop_r (local.get $sr))

      (local.set $out (struct.new $out_str (ref.null $bytes)))
      (local.set $rc (call $fut_read (local.get $fr) (local.get $out)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $fr) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 4))
            (then (unreachable)))
          (call $w_join (local.get $fr) (ref.null extern))))
      (call $fut_drop_r (local.get $fr))
      (call $ws_drop (local.get $ws))

      (ref.as_non_null (struct.get $out_str 0 (local.get $out)))
      (ref.as_non_null (array.get $str_mut_arr (local.get $r_arr) (i32.const 2)))
    )
  )
  (core instance $ri
    (instantiate $rm
      (with "" (instance
        (export "s-read" (func $str_read))
        (export "s-drop-r" (func $str_drop_r))
        (export "fut-read" (func $fut_read))
        (export "fut-drop-r" (func $fut_drop_r))
        (export "ws-new" (func $ws_new))
        (export "ws-wait" (func $ws_wait))
        (export "ws-drop" (func $ws_drop))
        (export "w-join" (func $w_join))))))
  (func (export "read-both") async (param "sr" (stream string)) (param "fr" (future string)) (result (tuple string string))
    (canon lift (core func $ri "read-both") gc))
)
"#;

    let component_wat = r#"
(component
  (type $str_fut (future string))
  (type $unit_fut (future))
  (type $u8_stream (stream u8))
  (type $str_stream (stream string))

  (import "roundtrip-ec" (func $host_ec async (param "e" error-context) (result error-context)))
  (import "consume-str-stream" (func $host_consume_s async (param "sr" (stream string)) (result u32)))
  (import "handoff-streams" (func $handoff async (param "sr" (stream string)) (param "fr" (future string))))

  (core func $lower_ec (canon lower (func $host_ec) gc))
  (core func $lower_consume_s (canon lower (func $host_consume_s) async gc))
  (core func $lower_handoff (canon lower (func $handoff) async gc))
  (core func $ws_new (canon gc.waitable-set.new))
  (core func $ws_wait (canon gc.waitable-set.wait))
  (core func $ws_drop (canon gc.waitable-set.drop))
  (core func $w_join (canon gc.waitable.join))
  (core func $subtask_drop (canon gc.subtask.drop))
  (core func $href_idx (canon gc.handle-ref.index))
  (core func $fut_new (canon gc.future.new $str_fut))
  (core func $fut_read (canon future.read $str_fut async gc))
  (core func $fut_write (canon future.write $str_fut async gc))
  (core func $fut_drop_r (canon gc.future.drop-readable $str_fut))
  (core func $fut_drop_w (canon gc.future.drop-writable $str_fut))
  (core func $ufut_read (canon future.read $unit_fut async gc))
  (core func $ufut_drop_r (canon gc.future.drop-readable $unit_fut))
  (core func $str_u8_read (canon stream.read $u8_stream async gc))
  (core func $str_u8_drop_r (canon gc.stream.drop-readable $u8_stream))
  (core func $str_s_new (canon gc.stream.new $str_stream))
  (core func $str_s_read (canon stream.read $str_stream async gc))
  (core func $str_s_write (canon stream.write $str_stream async gc))
  (core func $str_s_drop_r (canon gc.stream.drop-readable $str_stream))
  (core func $str_s_drop_w (canon gc.stream.drop-writable $str_stream))
  (core func $ec_new (canon error-context.new string-encoding=utf8 gc))
  (core func $ec_dbg (canon error-context.debug-message string-encoding=utf8 gc))
  (core func $ec_drop (canon gc.error-context.drop))

  (core module $m
    (type $bytes (array i8))
    (type $mut_bytes (array (mut i8)))
    (type $str_arr (array (ref $bytes)))
    (type $str_mut_arr (array (mut (ref null $bytes))))
    (type $out_str (struct (field (mut (ref null $bytes)))))
    (type $out_u32 (struct (field (mut i32))))

    (import "" "handoff-streams" (func $handoff (param (ref extern) (ref extern)) (result i32 (ref null extern))))
    (import "" "roundtrip-ec" (func $host_ec (param (ref extern)) (result (ref extern))))
    (import "" "consume-str-stream" (func $host_consume_s (param (ref extern) (ref $out_u32)) (result i32 (ref null extern))))
    (import "" "ws-new" (func $ws_new (result (ref extern))))
    (import "" "ws-wait" (func $ws_wait (param (ref extern)) (result i32 i32 (ref null extern))))
    (import "" "ws-drop" (func $ws_drop (param (ref extern))))
    (import "" "w-join" (func $w_join (param (ref extern) (ref null extern))))
    (import "" "subtask-drop" (func $subtask_drop (param (ref extern))))
    (import "" "href-idx" (func $href_idx (param (ref extern)) (result i32)))
    (import "" "fut-new" (func $fut_new (result (ref extern) (ref extern))))
    (import "" "fut-read" (func $fut_read (param (ref extern) (ref $out_str)) (result i32)))
    (import "" "fut-write" (func $fut_write (param (ref extern) (ref $bytes)) (result i32)))
    (import "" "fut-drop-r" (func $fut_drop_r (param (ref extern))))
    (import "" "fut-drop-w" (func $fut_drop_w (param (ref extern))))
    (import "" "ufut-read" (func $ufut_read (param (ref extern)) (result i32)))
    (import "" "ufut-drop-r" (func $ufut_drop_r (param (ref extern))))
    (import "" "u8-read" (func $u8_read (param (ref extern) (ref $mut_bytes) i32 i32) (result i32)))
    (import "" "u8-drop-r" (func $u8_drop_r (param (ref extern))))
    (import "" "s-new" (func $s_new (result (ref extern) (ref extern))))
    (import "" "s-read" (func $s_read (param (ref extern) (ref $str_mut_arr) i32 i32) (result i32)))
    (import "" "s-write" (func $s_write (param (ref extern) (ref $str_arr) i32 i32) (result i32)))
    (import "" "s-drop-r" (func $s_drop_r (param (ref extern))))
    (import "" "s-drop-w" (func $s_drop_w (param (ref extern))))
    (import "" "ec-new" (func $ec_new (param (ref $bytes)) (result (ref extern))))
    (import "" "ec-dbg" (func $ec_dbg (param (ref extern)) (result (ref $bytes))))
    (import "" "ec-drop" (func $ec_drop (param (ref extern))))

    (func (export "read-futures") (param $fr (ref extern)) (param $ufr (ref extern)) (result (ref $bytes))
      (local $out (ref $out_str))
      (local $rc i32)
      (local $ws (ref extern))
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local.set $ws (call $ws_new))
      (local.set $out (struct.new $out_str (ref.null $bytes)))
      (local.set $rc (call $fut_read (local.get $fr) (local.get $out)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $fr) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          ;; EVENT_FUTURE_READ == 4, Completed == 0
          (if (i32.ne (local.get $ev_code) (i32.const 4))
            (then (unreachable)))
          (if (i32.ne (i32.and (local.get $ev_p1) (i32.const 0xf)) (i32.const 0))
            (then (unreachable)))
          (call $w_join (local.get $fr) (ref.null extern)))
        (else
          (if (i32.ne (i32.and (local.get $rc) (i32.const 0xf)) (i32.const 0))
            (then (unreachable)))))
      (call $fut_drop_r (local.get $fr))

      (local.set $rc (call $ufut_read (local.get $ufr)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $ufr) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 4))
            (then (unreachable)))
          (call $w_join (local.get $ufr) (ref.null extern)))
        (else
          (if (i32.ne (i32.and (local.get $rc) (i32.const 0xf)) (i32.const 0))
            (then (unreachable)))))
      (call $ufut_drop_r (local.get $ufr))
      (call $ws_drop (local.get $ws))
      (ref.as_non_null (struct.get $out_str 0 (local.get $out)))
    )

    (func (export "write-both") (param $a (ref $bytes)) (param $b (ref $bytes))
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $fr (ref extern))
      (local $fw (ref extern))
      (local $w_arr (ref $str_arr))
      (local $ws (ref extern))
      (local $sub (ref extern))
      (local $sub_opt (ref null extern))
      (local $status i32)
      (local $rc i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))

      (call $s_new)
      (local.set $sw)
      (local.set $sr)
      (call $fut_new)
      (local.set $fw)
      (local.set $fr)
      (local.set $ws (call $ws_new))

      ;; Hand off reader halves to the second GC component via host channel.
      (local.get $sr)
      (local.get $fr)
      (call $handoff)
      (local.set $sub_opt)
      (local.set $status)
      (if (i32.eq (i32.and (local.get $status) (i32.const 0xf)) (i32.const 1))
        (then
          (local.set $sub (ref.as_non_null (local.get $sub_opt)))
          (call $w_join (local.get $sub) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 1))
            (then (unreachable)))
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))

      ;; Rendezvous cross-component `stream<string>` (`GcStream <-> GcStream`).
      (local.set $w_arr (array.new_fixed $str_arr 2 (local.get $a) (local.get $b)))
      (local.set $rc (call $s_write (local.get $sw) (local.get $w_arr) (i32.const 0) (i32.const 2)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sw) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 3))
            (then (unreachable)))
          (call $w_join (local.get $sw) (ref.null extern))))
      (call $s_drop_w (local.get $sw))

      ;; Rendezvous cross-component `future<string>` (`GcFutureWrite <-> GcFutureRead`).
      (local.set $rc (call $fut_write (local.get $fw) (local.get $a)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $fw) (local.get $ws))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 5))
            (then (unreachable)))
          (call $w_join (local.get $fw) (ref.null extern))))
      (call $fut_drop_w (local.get $fw))
      (call $ws_drop (local.get $ws))
    )

    (func (export "read-bytes-stream") (param $sr (ref extern)) (result (ref $bytes))
      (local $buf (ref $mut_bytes))
      (local $rc i32)
      (local $off i32)
      (local $n i32)
      (local $status i32)
      (local.set $buf (array.new_default $mut_bytes (i32.const 16)))
      (local.set $off (i32.const 0))
      (loop $rd
        (local.set $rc (call $u8_read (local.get $sr) (local.get $buf) (local.get $off) (i32.sub (i32.const 16) (local.get $off))))
        (local.set $status (i32.and (local.get $rc) (i32.const 0xf)))
        (local.set $n (i32.shr_u (local.get $rc) (i32.const 4)))
        (local.set $off (i32.add (local.get $off) (local.get $n)))
        (if (i32.eq (local.get $status) (i32.const 0))
          (then (br $rd))))
      (call $u8_drop_r (local.get $sr))
      (if (i32.ne (local.get $off) (i32.const 7))
        (then (unreachable)))
      (array.new_fixed $bytes 7
        (array.get_u $mut_bytes (local.get $buf) (i32.const 0))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 1))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 2))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 3))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 4))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 5))
        (array.get_u $mut_bytes (local.get $buf) (i32.const 6)))
    )

    ;; Guest writes stream<string> to host StreamConsumer<String>, waits for Event::StreamWrite,
    ;; drops writer, and returns count from host consumer!
    (func (export "send-string-stream") (param $a (ref $bytes)) (param $b (ref $bytes)) (result i32)
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $arr (ref $str_arr))
      (local $ws (ref extern))
      (local $out (ref $out_u32))
      (local $sub (ref extern))
      (local $sub_opt (ref null extern))
      (local $status i32)
      (local $rc i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local $saw_stream_write i32)
      (local $saw_subtask i32)

      (call $s_new)
      (local.set $sw)
      (local.set $sr)
      (local.set $ws (call $ws_new))
      (local.set $out (struct.new $out_u32 (i32.const 0)))
      (local.set $arr (array.new_fixed $str_arr 2 (local.get $a) (local.get $b)))

      ;; Start host consumer import (async lowered -> returns packed `Status::Started | (subtaski << 4)`).
      (local.get $sr)
      (local.get $out)
      (call $host_consume_s)
      (local.set $sub_opt)
      (local.set $status)
      (if (i32.ne (i32.and (local.get $status) (i32.const 0xf)) (i32.const 1))
        (then (unreachable)))
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (if (i32.ne (i32.shr_u (local.get $status) (i32.const 4)) (call $href_idx (local.get $sub)))
        (then (unreachable)))
      (call $w_join (local.get $sub) (local.get $ws))

      ;; Write 2 strings; blocks (-1) until host StreamConsumer reads them!
      (local.set $rc (call $s_write (local.get $sw) (local.get $arr) (i32.const 0) (i32.const 2)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sw) (local.get $ws))
          (loop $ev_loop
            (call $ws_wait (local.get $ws))
            (local.set $ev_w)
            (local.set $ev_p1)
            (local.set $ev_code)
            ;; EVENT_STREAM_WRITE == 3 -> verify waitable HandleRef idx, then drop writable end.
            (if (i32.eq (local.get $ev_code) (i32.const 3))
              (then
                (if (i32.ne
                      (call $href_idx (ref.as_non_null (local.get $ev_w)))
                      (call $href_idx (local.get $sw)))
                  (then (unreachable)))
                (call $w_join (local.get $sw) (ref.null extern))
                (call $s_drop_w (local.get $sw))
                (local.set $saw_stream_write (i32.const 1))))
            ;; EVENT_SUBTASK == 1 with Status::Returned == 2 -> verify subtask HandleRef idx.
            (if (i32.eq (local.get $ev_code) (i32.const 1))
              (then
                (if (i32.ne (local.get $ev_p1) (i32.const 2))
                  (then (unreachable)))
                (if (i32.ne
                      (call $href_idx (ref.as_non_null (local.get $ev_w)))
                      (call $href_idx (local.get $sub)))
                  (then (unreachable)))
                (call $w_join (local.get $sub) (ref.null extern))
                (call $subtask_drop (local.get $sub))
                (local.set $saw_subtask (i32.const 1))))
            (if (i32.or (i32.eqz (local.get $saw_stream_write)) (i32.eqz (local.get $saw_subtask)))
              (then (br $ev_loop)))))
        (else
          (call $s_drop_w (local.get $sw))
          (call $ws_wait (local.get $ws))
          (local.set $ev_w)
          (local.set $ev_p1)
          (local.set $ev_code)
          (if (i32.ne (local.get $ev_code) (i32.const 1))
            (then (unreachable)))
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))

      (call $ws_drop (local.get $ws))
      (struct.get $out_u32 0 (local.get $out))
    )

    (func (export "test-error-context") (param $msg (ref $bytes)) (result (ref $bytes))
      (local $ec1 (ref extern))
      (local $ec2 (ref extern))
      (local $out (ref $bytes))
      (local.set $ec1 (call $ec_new (local.get $msg)))
      (local.set $ec2 (call $host_ec (local.get $ec1)))
      (local.set $out (call $ec_dbg (local.get $ec2)))
      (call $ec_drop (local.get $ec1))
      (call $ec_drop (local.get $ec2))
      (local.get $out)
    )
  )

  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "handoff-streams" (func $lower_handoff))
        (export "roundtrip-ec" (func $lower_ec))
        (export "consume-str-stream" (func $lower_consume_s))
        (export "ws-new" (func $ws_new))
        (export "ws-wait" (func $ws_wait))
        (export "ws-drop" (func $ws_drop))
        (export "w-join" (func $w_join))
        (export "subtask-drop" (func $subtask_drop))
        (export "href-idx" (func $href_idx))
        (export "fut-new" (func $fut_new))
        (export "fut-read" (func $fut_read))
        (export "fut-write" (func $fut_write))
        (export "fut-drop-r" (func $fut_drop_r))
        (export "fut-drop-w" (func $fut_drop_w))
        (export "ufut-read" (func $ufut_read))
        (export "ufut-drop-r" (func $ufut_drop_r))
        (export "u8-read" (func $str_u8_read))
        (export "u8-drop-r" (func $str_u8_drop_r))
        (export "s-new" (func $str_s_new))
        (export "s-read" (func $str_s_read))
        (export "s-write" (func $str_s_write))
        (export "s-drop-r" (func $str_s_drop_r))
        (export "s-drop-w" (func $str_s_drop_w))
        (export "ec-new" (func $ec_new))
        (export "ec-dbg" (func $ec_dbg))
        (export "ec-drop" (func $ec_drop))))))

  (func (export "read-futures") async (param "fr" (future string)) (param "ufr" (future)) (result string)
    (canon lift (core func $i "read-futures") gc))
  (func (export "write-both") async (param "a" string) (param "b" string)
    (canon lift (core func $i "write-both") gc))
  (func (export "read-bytes-stream") async (param "sr" (stream u8)) (result (list u8))
    (canon lift (core func $i "read-bytes-stream") gc))
  (func (export "send-string-stream") async (param "a" string) (param "b" string) (result u32)
    (canon lift (core func $i "send-string-stream") gc))
  (func (export "test-error-context") async (param "msg" string) (result string)
    (canon lift (core func $i "test-error-context") gc))
)
"#;

    let engine = gc_engine()?;
    let reader_component = Component::new(&engine, reader_wat)?;
    let component = Component::new(&engine, component_wat)?;
    let (handoff_tx, handoff_rx) = tokio::sync::oneshot::channel();
    let handoff_tx = std::sync::Arc::new(std::sync::Mutex::new(Some(handoff_tx)));

    let mut linker = Linker::new(&engine);
    let tx_clone = handoff_tx.clone();
    linker.root().func_wrap_concurrent(
        "handoff-streams",
        move |accessor, (sr, fr): (StreamReader<String>, FutureReader<String>)| {
            let tx_clone = tx_clone.clone();
            Box::pin(async move {
                accessor.with(|mut s| s.as_context_mut().gc(None))?;
                if let Some(tx) = tx_clone.lock().unwrap().take() {
                    let _ = tx.send((sr, fr));
                }
                Ok(())
            })
        },
    )?;
    linker.root().func_wrap_concurrent(
        "roundtrip-ec",
        |accessor, (ec,): (ErrorContext,)| {
            Box::pin(async move {
                accessor.with(|mut s| s.as_context_mut().gc(None))?;
                Ok((ec,))
            })
        },
    )?;

    let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recv_for_import = received.clone();
    linker.root().func_wrap_concurrent(
        "consume-str-stream",
        move |accessor, (sr,): (StreamReader<String>,)| {
            let recv_for_import = recv_for_import.clone();
            Box::pin(async move {
                tokio::task::yield_now().await;
                accessor.with(|mut s| s.as_context_mut().gc(None))?;
                accessor.with(|mut s| sr.pipe(&mut s, StringVecConsumer(recv_for_import)))?;
                tokio::task::yield_now().await;
                Ok((2_u32,))
            })
        },
    )?;

    let mut store = Store::new(&engine, ());
    let reader_instance = linker.instantiate_async(&mut store, &reader_component).await?;
    let instance = linker.instantiate_async(&mut store, &component).await?;

    // 1. Host -> Guest future<string> + future<()> (with GC mid-produce).
    let read_futures = instance
        .get_typed_func::<(FutureReader<String>, FutureReader<()>), (String,)>(
            &mut store,
            "read-futures",
        )?;
    let fr = FutureReader::new(&mut store, async { wasmtime::error::Ok("fut-gc-ok".to_string()) })?;
    let ufr = FutureReader::new(&mut store, async { wasmtime::error::Ok(()) })?;
    let (fut_out,) = read_futures.call_async(&mut store, (fr, ufr)).await?;
    assert_eq!(fut_out, "fut-gc-ok");

    // 2. Guest <-> Guest cross-component `stream<string>` & `future<string>` with GC mid-transfer.
    let write_both = instance
        .get_typed_func::<(String, String), ()>(&mut store, "write-both")?;
    let read_both = reader_instance
        .get_typed_func::<(StreamReader<String>, FutureReader<String>), ((String, String),)>(&mut store, "read-both")?;
    let ((), ((g2g_s1, g2g_s2),)) = store
        .run_concurrent(async |accessor| {
            let writer_fut = write_both.call_concurrent(accessor, ("hello-".to_string(), "gc-stream".to_string()));
            let reader_fut = async {
                let (sr, fr) = handoff_rx.await.unwrap();
                accessor.with(|mut s| s.as_context_mut().gc(None))?;
                read_both.call_concurrent(accessor, (sr, fr)).await
            };
            futures::future::try_join(writer_fut, reader_fut).await
        })
        .await??;
    assert_eq!(g2g_s1, "hello-");
    assert_eq!(g2g_s2, "gc-stream");

    // 3. Host StreamProducer<u8> -> Guest DirectDestination i8_slice_mut with GC per chunk.
    let read_bytes_stream =
        instance.get_typed_func::<(StreamReader<u8>,), (Vec<u8>,)>(&mut store, "read-bytes-stream")?;
    let sr = StreamReader::new(
        &mut store,
        ChunkedByteProducer {
            chunks: vec![b"ab".to_vec(), b"cde".to_vec(), b"fg".to_vec()],
            idx: 0,
        },
    )?;
    let (bytes_out,) = read_bytes_stream.call_async(&mut store, (sr,)).await?;
    assert_eq!(bytes_out, b"abcdefg");

    // 4. Guest blocked gc.stream.write -> Host StreamConsumer<String> with GC mid-consume + waitable-set.wait.
    let send_string_stream = instance
        .get_typed_func::<(String, String), (u32,)>(&mut store, "send-string-stream")?;
    let (stream_cnt,) = send_string_stream
        .call_async(&mut store, ("one".to_string(), "two".to_string()))
        .await?;
    assert_eq!(stream_cnt, 2);
    assert_eq!(
        *received.lock().unwrap(),
        vec!["one".to_string(), "two".to_string()]
    );

    // 5. gc.error-context.{new,debug-message,drop} with GC across host roundtrip.
    let test_ec = instance.get_typed_func::<(String,), (String,)>(&mut store, "test-error-context")?;
    let (ec_out,) = test_ec
        .call_async(&mut store, ("gc-err-42".to_string(),))
        .await?;
    assert_eq!(ec_out, "gc-err-42");

    Ok(())
}

/// Regression test for `#71` bug 1: a pure CM+GC component that drops an imported
/// host resource solely via `canon gc.resource.drop` (`(externref) -> ()`) and
/// declares no `(i32) -> ()` core function type must still compile
/// `FuncKey::ResourceDropTrampoline` and run the host destructor without
/// dereferencing a null `VMFuncRef::wasm_call`.
#[test]
fn host_gc_resource_drop_calls_host_destructor() -> Result<()> {
    struct HostRes;
    let engine = gc_engine()?;
    let wat = r#"
        (component
          (import "host-res" (type $host-res (sub resource)))
          (core func $host-res-drop (canon gc.resource.drop $host-res))
          (core module $m
            (import "env" "drop" (func $drop (param (ref extern))))
            (func (export "drop-it") (param $h (ref extern))
              (call $drop (local.get $h)))
          )
          (core instance $i (instantiate $m
            (with "env" (instance (export "drop" (func $host-res-drop))))
          ))
          (func (export "drop-it") (param "h" (own $host-res))
            (canon lift (core func $i "drop-it") gc))
        )
    "#;
    let component = Component::new(&engine, wat)?;
    let mut linker: Linker<Vec<u32>> = Linker::new(&engine);
    linker
        .root()
        .resource("host-res", ResourceType::host::<HostRes>(), |mut store, rep| {
            store.data_mut().push(rep);
            Ok(())
        })?;
    let mut store = Store::new(&engine, Vec::new());
    let instance = linker.instantiate(&mut store, &component)?;
    let drop_it = instance.get_typed_func::<(Resource<HostRes>,), ()>(&mut store, "drop-it")?;
    drop_it.call(&mut store, (Resource::new_own(1234),))?;
    assert_eq!(*store.data(), vec![1234]);
    Ok(())
}

/// Regression test for Codex #7 (`futures_and_streams.rs`): GC stream conversion
/// (`Source::read` and `Instance::copy`) must charge `hostcall_fuel` BEFORE
/// allocating temporary buffers, process packed `u8`/`s8` streams via stack
/// chunks, and preserve `hostcall_fuel` accounting across chunk boundaries.
#[tokio::test]
async fn host_gc_stream_fuel_enforced_before_alloc() -> Result<()> {
    struct ChunkConsumerU8(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl wasmtime::component::StreamConsumer<()> for ChunkConsumerU8 {
        type Item = u8;
        fn poll_consume(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            mut store: wasmtime::StoreContextMut<'_, ()>,
            mut source: wasmtime::component::Source<'_, Self::Item>,
            finish: bool,
        ) -> std::task::Poll<Result<wasmtime::component::StreamResult>> {
            let rem = source.remaining(store.as_context_mut())?;
            let mut buf = Vec::with_capacity(rem);
            source.read(store.as_context_mut(), &mut buf)?;
            self.0.lock().unwrap().extend_from_slice(&buf);
            std::task::Poll::Ready(Ok(if finish {
                wasmtime::component::StreamResult::Dropped
            } else {
                wasmtime::component::StreamResult::Completed
            }))
        }
    }

    struct ChunkConsumerStr(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl wasmtime::component::StreamConsumer<()> for ChunkConsumerStr {
        type Item = String;
        fn poll_consume(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            mut store: wasmtime::StoreContextMut<'_, ()>,
            mut source: wasmtime::component::Source<'_, Self::Item>,
            finish: bool,
        ) -> std::task::Poll<Result<wasmtime::component::StreamResult>> {
            let rem = source.remaining(store.as_context_mut())?;
            let mut vec = Vec::with_capacity(rem);
            source.read(store.as_context_mut(), &mut vec)?;
            self.0
                .fetch_add(vec.len(), std::sync::atomic::Ordering::Relaxed);
            std::task::Poll::Ready(Ok(if finish {
                wasmtime::component::StreamResult::Dropped
            } else {
                wasmtime::component::StreamResult::Completed
            }))
        }
    }

    let writer_wat = r#"
(component
  (type $u8_stream (stream u8))
  (type $str_stream (stream string))
  (import "consume-u8" (func $host_consume_u8 async (param "sr" $u8_stream)))
  (import "consume-str" (func $host_consume_str async (param "sr" $str_stream)))
  (import "relay-u8" (func $relay_u8 async (param "sr" $u8_stream) (result u32)))

  (core func $lower_u8 (canon lower (func $host_consume_u8) async gc))
  (core func $lower_str (canon lower (func $host_consume_str) async gc))
  (core func $lower_relay (canon lower (func $relay_u8) async gc))
  (core func $ws_new (canon gc.waitable-set.new))
  (core func $ws_wait (canon gc.waitable-set.wait))
  (core func $ws_drop (canon gc.waitable-set.drop))
  (core func $w_join (canon gc.waitable.join))
  (core func $subtask_drop (canon gc.subtask.drop))
  (core func $u8_new (canon gc.stream.new $u8_stream))
  (core func $u8_write (canon stream.write $u8_stream async gc))
  (core func $u8_drop_w (canon gc.stream.drop-writable $u8_stream))
  (core func $str_new (canon gc.stream.new $str_stream))
  (core func $str_write (canon stream.write $str_stream async gc))
  (core func $str_drop_w (canon gc.stream.drop-writable $str_stream))

  (core module $m
    (type $bytes (array i8))
    (type $str_arr (array (ref $bytes)))
    (type $out_u32 (struct (field (mut i32))))

    (import "" "consume-u8" (func $host_u8 (param (ref extern)) (result i32 (ref null extern))))
    (import "" "consume-str" (func $host_str (param (ref extern)) (result i32 (ref null extern))))
    (import "" "relay-u8" (func $relay_u8 (param (ref extern) (ref $out_u32)) (result i32 (ref null extern))))
    (import "" "ws-new" (func $ws_new (result (ref extern))))
    (import "" "ws-wait" (func $ws_wait (param (ref extern)) (result i32 i32 (ref null extern))))
    (import "" "ws-drop" (func $ws_drop (param (ref extern))))
    (import "" "w-join" (func $w_join (param (ref extern) (ref null extern))))
    (import "" "subtask-drop" (func $subtask_drop (param (ref extern))))
    (import "" "u8-new" (func $u8_new (result (ref extern) (ref extern))))
    (import "" "u8-write" (func $u8_write (param (ref extern) (ref $bytes) i32 i32) (result i32)))
    (import "" "u8-drop-w" (func $u8_drop_w (param (ref extern))))
    (import "" "str-new" (func $str_new (result (ref extern) (ref extern))))
    (import "" "str-write" (func $str_write (param (ref extern) (ref $str_arr) i32 i32) (result i32)))
    (import "" "str-drop-w" (func $str_drop_w (param (ref extern))))

    (func $wait_two (param $ws (ref extern)) (param $w1 (ref extern)) (param $w2 (ref extern))
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local $done i32)
      (call $w_join (local.get $w1) (local.get $ws))
      (call $w_join (local.get $w2) (local.get $ws))
      (loop $lp
        (call $ws_wait (local.get $ws))
        (local.set $ev_w)
        (local.set $ev_p1)
        (local.set $ev_code)
        (if (i32.eq (local.get $ev_code) (i32.const 3))
          (then
            (call $w_join (local.get $w1) (ref.null extern))
            (call $u8_drop_w (local.get $w1))
            (local.set $done (i32.or (local.get $done) (i32.const 1)))))
        (if (i32.eq (local.get $ev_code) (i32.const 1))
          (then
            (call $w_join (local.get $w2) (ref.null extern))
            (call $subtask_drop (local.get $w2))
            (local.set $done (i32.or (local.get $done) (i32.const 2)))))
        (if (i32.ne (local.get $done) (i32.const 3))
          (then (br $lp)))))

    (func $make_bytes (param $n i32) (result (ref $bytes))
      (array.new $bytes (i32.const 77) (local.get $n)))

    (func (export "send-host-u8") (param $n i32)
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $ws (ref extern))
      (local $sub (ref extern))
      (local $status i32)
      (local $sub_opt (ref null extern))
      (local $rc i32)
      (call $u8_new)
      (local.set $sw)
      (local.set $sr)
      (local.set $ws (call $ws_new))
      (local.get $sr)
      (call $host_u8)
      (local.set $sub_opt)
      (local.set $status)
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (local.set $rc (call $u8_write (local.get $sw) (call $make_bytes (local.get $n)) (i32.const 0) (local.get $n)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then (call $wait_two (local.get $ws) (local.get $sw) (local.get $sub)))
        (else
          (call $u8_drop_w (local.get $sw))
          (call $w_join (local.get $sub) (local.get $ws))
          (drop (call $ws_wait (local.get $ws)))
          (drop)
          (drop)
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))
      (call $ws_drop (local.get $ws)))

    (func (export "send-relay-u8") (param $n i32) (result i32)
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $ws (ref extern))
      (local $out (ref $out_u32))
      (local $sub (ref extern))
      (local $sub_opt (ref null extern))
      (local $status i32)
      (local $rc i32)
      (call $u8_new)
      (local.set $sw)
      (local.set $sr)
      (local.set $ws (call $ws_new))
      (local.set $out (struct.new $out_u32 (i32.const 0)))
      (local.get $sr)
      (local.get $out)
      (call $relay_u8)
      (local.set $sub_opt)
      (local.set $status)
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (local.set $rc (call $u8_write (local.get $sw) (call $make_bytes (local.get $n)) (i32.const 0) (local.get $n)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then (call $wait_two (local.get $ws) (local.get $sw) (local.get $sub)))
        (else
          (call $u8_drop_w (local.get $sw))
          (call $w_join (local.get $sub) (local.get $ws))
          (drop (call $ws_wait (local.get $ws)))
          (drop)
          (drop)
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))
      (call $ws_drop (local.get $ws))
      (struct.get $out_u32 0 (local.get $out)))

    (func (export "send-host-str") (param $n i32)
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $ws (ref extern))
      (local $arr (ref $str_arr))
      (local $s (ref $bytes))
      (local $sub (ref extern))
      (local $sub_opt (ref null extern))
      (local $status i32)
      (local $rc i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local $done i32)
      (call $str_new)
      (local.set $sw)
      (local.set $sr)
      (local.set $ws (call $ws_new))
      (local.set $s (array.new_fixed $bytes 2 (i32.const 111) (i32.const 107)))
      (local.set $arr (array.new $str_arr (local.get $s) (local.get $n)))
      (local.get $sr)
      (call $host_str)
      (local.set $sub_opt)
      (local.set $status)
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (local.set $rc (call $str_write (local.get $sw) (local.get $arr) (i32.const 0) (local.get $n)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sw) (local.get $ws))
          (call $w_join (local.get $sub) (local.get $ws))
          (loop $lp
            (call $ws_wait (local.get $ws))
            (local.set $ev_w)
            (local.set $ev_p1)
            (local.set $ev_code)
            (if (i32.eq (local.get $ev_code) (i32.const 3))
              (then
                (call $w_join (local.get $sw) (ref.null extern))
                (call $str_drop_w (local.get $sw))
                (local.set $done (i32.or (local.get $done) (i32.const 1)))))
            (if (i32.eq (local.get $ev_code) (i32.const 1))
              (then
                (call $w_join (local.get $sub) (ref.null extern))
                (call $subtask_drop (local.get $sub))
                (local.set $done (i32.or (local.get $done) (i32.const 2)))))
            (if (i32.ne (local.get $done) (i32.const 3))
              (then (br $lp)))))
        (else
          (call $str_drop_w (local.get $sw))
          (call $w_join (local.get $sub) (local.get $ws))
          (drop (call $ws_wait (local.get $ws)))
          (drop)
          (drop)
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))
      (call $ws_drop (local.get $ws)))
  )
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "consume-u8" (func $lower_u8))
        (export "consume-str" (func $lower_str))
        (export "relay-u8" (func $lower_relay))
        (export "ws-new" (func $ws_new))
        (export "ws-wait" (func $ws_wait))
        (export "ws-drop" (func $ws_drop))
        (export "w-join" (func $w_join))
        (export "subtask-drop" (func $subtask_drop))
        (export "u8-new" (func $u8_new))
        (export "u8-write" (func $u8_write))
        (export "u8-drop-w" (func $u8_drop_w))
        (export "str-new" (func $str_new))
        (export "str-write" (func $str_write))
        (export "str-drop-w" (func $str_drop_w))))))
  (func (export "send-host-u8") async (param "n" u32)
    (canon lift (core func $i "send-host-u8") gc))
  (func (export "send-relay-u8") async (param "n" u32) (result u32)
    (canon lift (core func $i "send-relay-u8") gc))
  (func (export "send-host-str") async (param "n" u32)
    (canon lift (core func $i "send-host-str") gc))
)
"#;

    let linear_reader_wat = r#"
(component
  (type $u8_stream (stream u8))
  (core module $m
    (import "" "mem" (memory 1))
    (import "" "s-read" (func $s_read (param i32 i32 i32) (result i32)))
    (import "" "s-drop-r" (func $s_drop_r (param i32)))
    (import "" "ws-new" (func $ws_new (result i32)))
    (import "" "ws-wait" (func $ws_wait (param i32 i32) (result i32)))
    (import "" "ws-drop" (func $ws_drop (param i32)))
    (import "" "w-join" (func $w_join (param i32 i32)))

    (func (export "relay") (param $sr i32) (result i32)
      (local $rc i32)
      (local $n i32)
      (local $ws i32)
      (local $i i32)
      (local $acc i32)
      (local.set $ws (call $ws_new))
      (local.set $rc (call $s_read (local.get $sr) (i32.const 1024) (i32.const 5000)))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sr) (local.get $ws))
          (drop (call $ws_wait (local.get $ws) (i32.const 0)))
          (local.set $rc (i32.load (i32.const 4)))
          (call $w_join (local.get $sr) (i32.const 0))))
      (call $s_drop_r (local.get $sr))
      (call $ws_drop (local.get $ws))
      (local.set $n (i32.shr_u (local.get $rc) (i32.const 4)))
      ;; Compute weighted checksum over the transferred bytes to catch non-uniform mismatches.
      (loop $chk
        (if (i32.lt_u (local.get $i) (local.get $n))
          (then
            (local.set $acc
              (i32.add (local.get $acc)
                (i32.load8_u (i32.add (i32.const 1024) (local.get $i)))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $chk))))
      (local.get $acc))
  )
  (core module $mem_holder (memory (export "mem") 1))
  (core instance $mh (instantiate $mem_holder))
  (alias core export $mh "mem" (core memory $mem_ref))
  (core func $s_read (canon stream.read $u8_stream (memory $mem_ref) async))
  (core func $s_drop_r (canon stream.drop-readable $u8_stream))
  (core func $ws_new (canon waitable-set.new))
  (core func $ws_wait (canon waitable-set.wait (memory $mem_ref)))
  (core func $ws_drop (canon waitable-set.drop))
  (core func $w_join (canon waitable.join))
  (core instance $mem (instantiate $m
    (with "" (instance
      (export "mem" (memory $mem_ref))
      (export "s-read" (func $s_read))
      (export "s-drop-r" (func $s_drop_r))
      (export "ws-new" (func $ws_new))
      (export "ws-wait" (func $ws_wait))
      (export "ws-drop" (func $ws_drop))
      (export "w-join" (func $w_join))))))
  (func (export "relay") async (param "sr" $u8_stream) (result u32)
    (canon lift (core func $mem "relay")))
)
"#;

    let (relay_tx, mut relay_rx) = tokio::sync::mpsc::unbounded_channel();
    let engine = gc_engine()?;
    let writer = Component::new(&engine, writer_wat)?;
    let reader = Component::new(&engine, linear_reader_wat)?;

    let u8_out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let str_cnt = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut linker = Linker::new(&engine);
    let u8_out_clone = u8_out.clone();
    linker.root().func_wrap_concurrent(
        "consume-u8",
        move |accessor, (sr,): (wasmtime::component::StreamReader<u8>,)| {
            let u8_out_clone = u8_out_clone.clone();
            Box::pin(async move {
                tokio::task::yield_now().await;
                accessor.with(|mut s| sr.pipe(&mut s, ChunkConsumerU8(u8_out_clone)))?;
                tokio::task::yield_now().await;
                Ok(())
            })
        },
    )?;
    let str_cnt_clone = str_cnt.clone();
    linker.root().func_wrap_concurrent(
        "consume-str",
        move |accessor, (sr,): (wasmtime::component::StreamReader<String>,)| {
            let str_cnt_clone = str_cnt_clone.clone();
            Box::pin(async move {
                tokio::task::yield_now().await;
                accessor.with(|mut s| sr.pipe(&mut s, ChunkConsumerStr(str_cnt_clone)))?;
                tokio::task::yield_now().await;
                Ok(())
            })
        },
    )?;
    linker.root().func_wrap_concurrent(
        "relay-u8",
        move |_accessor, (sr,): (wasmtime::component::StreamReader<u8>,)| {
            let relay_tx = relay_tx.clone();
            Box::pin(async move {
                let (done_tx, done_rx) = tokio::sync::oneshot::channel();
                relay_tx.send((sr, done_tx)).unwrap();
                done_rx.await.unwrap()
            })
        },
    )?;

    // 1. Happy path across >4096-byte and >1024-item chunk boundaries.
    let mut store = Store::new(&engine, ());
    let reader_inst = Linker::new(&engine)
        .instantiate_async(&mut store, &reader)
        .await?;
    let writer_inst = linker.instantiate_async(&mut store, &writer).await?;
    let send_host_u8 = writer_inst.get_typed_func::<(u32,), ()>(&mut store, "send-host-u8")?;
    let send_host_str = writer_inst.get_typed_func::<(u32,), ()>(&mut store, "send-host-str")?;
    let send_relay_u8 =
        writer_inst.get_typed_func::<(u32,), (u32,)>(&mut store, "send-relay-u8")?;
    let reader_relay = reader_inst
        .get_typed_func::<(wasmtime::component::StreamReader<u8>,), (u32,)>(&mut store, "relay")?;

    send_host_u8.call_async(&mut store, (5000,)).await?;
    let expected = vec![77u8; 5000];
    assert_eq!(*u8_out.lock().unwrap(), expected);

    send_host_str.call_async(&mut store, (1200,)).await?;
    assert_eq!(str_cnt.load(std::sync::atomic::Ordering::Relaxed), 1200);

    let (relay_sum,) = store
        .run_concurrent(async |accessor| {
            let writer_fut = send_relay_u8.call_concurrent(accessor, (5000,));
            let relay_fut = async {
                let (sr, done_tx) = relay_rx.recv().await.unwrap();
                let res = reader_relay.call_concurrent(accessor, (sr,)).await;
                let _ = done_tx.send(res);
                wasmtime::error::Ok(())
            };
            let (w_res, _) = futures::future::try_join(writer_fut, relay_fut).await?;
            wasmtime::error::Ok(w_res)
        })
        .await??;
    let expected_sum: u32 = expected.iter().map(|&b| u32::from(b)).sum();
    assert_eq!(relay_sum, expected_sum);

    // 2. Hostcall fuel exhaustion must trap BEFORE allocating/transferring stream chunks:
    //    (a) GcStream<u8> -> host StreamConsumer with fuel = 64 on 5000 bytes.
    u8_out.lock().unwrap().clear();
    let mut store_low_u8 = Store::new(&engine, ());
    store_low_u8.set_hostcall_fuel(64);
    let inst_low_u8 = linker.instantiate_async(&mut store_low_u8, &writer).await?;
    let err = inst_low_u8
        .get_typed_func::<(u32,), ()>(&mut store_low_u8, "send-host-u8")?
        .call_async(&mut store_low_u8, (5000,))
        .await
        .expect_err("expected HostcallFuelExhausted on host u8 stream read");
    assert_eq!(
        err.downcast_ref::<wasmtime::Trap>(),
        Some(&wasmtime::Trap::HostcallFuelExhausted)
    );
    assert!(u8_out.lock().unwrap().is_empty());

    //    (b) GcStream<String> -> host StreamConsumer with fuel = 64 on 1200 strings.
    str_cnt.store(0, std::sync::atomic::Ordering::Relaxed);
    let mut store_low_str = Store::new(&engine, ());
    store_low_str.set_hostcall_fuel(64);
    let inst_low_str = linker.instantiate_async(&mut store_low_str, &writer).await?;
    let err = inst_low_str
        .get_typed_func::<(u32,), ()>(&mut store_low_str, "send-host-str")?
        .call_async(&mut store_low_str, (1200,))
        .await
        .expect_err("expected HostcallFuelExhausted on host string stream read");
    assert_eq!(
        err.downcast_ref::<wasmtime::Trap>(),
        Some(&wasmtime::Trap::HostcallFuelExhausted)
    );
    assert_eq!(str_cnt.load(std::sync::atomic::Ordering::Relaxed), 0);

    //    (c) GcStream<u8> -> Linear<u8> via Instance::copy with fuel = 64 on 5000 bytes.
    let mut store_low_relay = Store::new(&engine, ());
    store_low_relay.set_hostcall_fuel(64);
    let reader_low = Linker::new(&engine)
        .instantiate_async(&mut store_low_relay, &reader)
        .await?;
    let writer_low = linker.instantiate_async(&mut store_low_relay, &writer).await?;
    let send_low_relay =
        writer_low.get_typed_func::<(u32,), (u32,)>(&mut store_low_relay, "send-relay-u8")?;
    let reader_low_relay = reader_low
        .get_typed_func::<(wasmtime::component::StreamReader<u8>,), (u32,)>(
            &mut store_low_relay,
            "relay",
        )?;
    let err = store_low_relay
        .run_concurrent(async |accessor| {
            let writer_fut = send_low_relay.call_concurrent(accessor, (5000,));
            let relay_fut = async {
                let (sr, done_tx) = relay_rx.recv().await.unwrap();
                let res = reader_low_relay.call_concurrent(accessor, (sr,)).await;
                let _ = done_tx.send(res);
                wasmtime::error::Ok(())
            };
            futures::future::try_join(writer_fut, relay_fut).await
        })
        .await
        .and_then(|r| r.map(|_| ()))
        .expect_err("expected HostcallFuelExhausted on GcStream->Linear u8 copy");
    assert_eq!(
        err.downcast_ref::<wasmtime::Trap>(),
        Some(&wasmtime::Trap::HostcallFuelExhausted)
    );

    Ok(())
}

#[test]
fn host_gc_string_rejects_non_canonical_arrays() -> Result<()> {
    let engine = gc_engine()?;

    // 1. Negative cases: mutable, non-final, subtype-with-supertype, and
    //    multi-entry rec-group GC string arrays must all be rejected by
    //    `gc_lift_string` (whether via TypedFunc<String> or dynamic Val::String).
    //    Note: subtyping lets the core module satisfy `(array i8)` canonical types
    //    or use `compact-utf16` `(array null)` while forging a non-canonical subtype!
    let bad_components = [
        (
            "non-final array in latin1+utf16",
            r#"
(component
  (core module $m
    (type $s (sub (array i8)))
    (func (export "bad") (result (ref $s))
      (array.new_fixed $s 2 (i32.const 104) (i32.const 105)))
  )
  (core instance $i (instantiate $m))
  (func (export "bad") (result string)
    (canon lift (core func $i "bad") string-encoding=latin1+utf16 gc))
)
"#,
        ),
        (
            "mutable array in latin1+utf16",
            r#"
(component
  (core module $m
    (type $s (array (mut i8)))
    (func (export "bad") (result (ref $s))
      (array.new_fixed $s 2 (i32.const 104) (i32.const 105)))
  )
  (core instance $i (instantiate $m))
  (func (export "bad") (result string)
    (canon lift (core func $i "bad") string-encoding=latin1+utf16 gc))
)
"#,
        ),
        (
            "array with supertype in latin1+utf16",
            r#"
(component
  (core module $m
    (type $base (sub (array i8)))
    (type $s (sub final $base (array i8)))
    (func (export "bad") (result (ref $s))
      (array.new_fixed $s 2 (i32.const 104) (i32.const 105)))
  )
  (core instance $i (instantiate $m))
  (func (export "bad") (result string)
    (canon lift (core func $i "bad") string-encoding=latin1+utf16 gc))
)
"#,
        ),
        (
            "non-singleton rec group array in latin1+utf16",
            r#"
(component
  (core module $m
    (rec
      (type $s (array i16))
      (type $other (struct))
    )
    (func (export "bad") (result (ref $s))
      (array.new_fixed $s 2 (i32.const 104) (i32.const 105)))
  )
  (core instance $i (instantiate $m))
  (func (export "bad") (result string)
    (canon lift (core func $i "bad") string-encoding=latin1+utf16 gc))
)
"#,
        ),
        (
            "canonical (array i32) rejected under latin1+utf16",
            r#"
(component
  (core module $m
    (type $s32 (array i32))
    (func (export "bad") (result (ref $s32))
      (array.new_fixed $s32 2 (i32.const 104) (i32.const 105)))
  )
  (core instance $i (instantiate $m))
  (func (export "bad") (result string)
    (canon lift (core func $i "bad") string-encoding=latin1+utf16 gc))
)
"#,
        ),
    ];

    for (label, wat) in bad_components {
        let component = Component::new(&engine, wat)?;
        let mut store = Store::new(&engine, ());
        let instance = Linker::new(&engine).instantiate(&mut store, &component)?;
        let typed = instance.get_typed_func::<(), (String,)>(&mut store, "bad")?;
        let err = typed
            .call(&mut store, ())
            .expect_err(&format!("TypedFunc `{label}` must reject non-canonical GC string"));
        assert!(
            format!("{err:#}").contains("GC array")
                || format!("{err:#}").contains("invalid GC string"),
            "{label}: unexpected error: {err:#}"
        );

        let mut store2 = Store::new(&engine, ());
        let instance2 = Linker::new(&engine).instantiate(&mut store2, &component)?;
        let dyn_fn = instance2.get_func(&mut store2, "bad").unwrap();
        let mut results = [Val::Bool(false)];
        let err = dyn_fn
            .call(&mut store2, &[], &mut results)
            .expect_err(&format!("Val `{label}` must reject non-canonical GC string"));
        assert!(
            format!("{err:#}").contains("GC array")
                || format!("{err:#}").contains("invalid GC string"),
            "{label}: unexpected dynamic error: {err:#}"
        );
    }

    // 2. Positive check: canonical final immutable singleton-rec-group `(array i8)` &
    //    `(array i16)` under `latin1+utf16` succeed cleanly.
    let good_wat = r#"
(component
  (core module $m
    (type $s8 (array i8))
    (type $s16 (array i16))
    (func (export "compact-latin1") (result (ref $s8))
      (array.new_fixed $s8 3 (i32.const 97) (i32.const 233) (i32.const 98)))
    (func (export "compact-utf16") (result (ref $s16))
      (array.new_fixed $s16 2 (i32.const 97) (i32.const 0x2603)))
  )
  (core instance $i (instantiate $m))
  (func (export "compact-latin1") (result string)
    (canon lift (core func $i "compact-latin1") string-encoding=latin1+utf16 gc))
  (func (export "compact-utf16") (result string)
    (canon lift (core func $i "compact-utf16") string-encoding=latin1+utf16 gc))
)
"#;
    let good_comp = Component::new(&engine, good_wat)?;
    let mut store = Store::new(&engine, ());
    let inst = Linker::new(&engine).instantiate(&mut store, &good_comp)?;
    let (s8,) = inst
        .get_typed_func::<(), (String,)>(&mut store, "compact-latin1")?
        .call(&mut store, ())?;
    assert_eq!(s8, "a\u{e9}b");
    let (s16,) = inst
        .get_typed_func::<(), (String,)>(&mut store, "compact-utf16")?
        .call(&mut store, ())?;
    assert_eq!(s16, "a\u{2603}");

    Ok(())
}

fn gc_engine_for_collector(collector: wasmtime::Collector) -> Result<Engine> {
    let mut cfg = config();
    cfg.collector(collector);
    #[cfg(gc_zeal)]
    cfg.gc_zeal_alloc_counter(Some(std::num::NonZeroU32::new(1).unwrap()))?;
    cfg.wasm_gc(true);
    cfg.wasm_function_references(true);
    cfg.wasm_component_model_gc(true);
    cfg.wasm_component_model_async(true);
    cfg.wasm_component_model_more_async_builtins(true);
    cfg.wasm_component_model_async_stackful(true);
    cfg.wasm_component_model_error_context(true);
    Engine::new(&cfg)
}

#[tokio::test]
async fn host_copying_gc_and_gc_zeal_stress() -> Result<()> {
    for collector in [
        wasmtime::Collector::Copying,
        wasmtime::Collector::DeferredReferenceCounting,
    ] {
        let engine = gc_engine_for_collector(collector)?;

        // 1. Sync + TypedFunc Vec<u8> + Val + Resource<T>/ResourceAny + HandleRef relocation
        let sync_wat = r#"
(component
  (type $packet_def (record (field "id" u32) (field "tag" string) (field "payload" (list u8))))
  (import "packet" (type $packet (eq $packet_def)))
  (import "host-res" (type $host_res (sub resource)))
  (import "roundtrip-packet" (func $host_pkt (param "p" $packet) (result $packet)))

  (type $guest_res (resource (rep i32)))
  (core func $host_res_drop (canon gc.resource.drop $host_res))
  (core func $res_new (canon gc.resource.new $guest_res))
  (core func $res_rep (canon gc.resource.rep $guest_res))
  (core func $res_drop (canon gc.resource.drop $guest_res))
  (core func $lower_pkt (canon lower (func $host_pkt) gc))

  (core module $m
    (type $bytes (array i8))
    (import "" "roundtrip-packet" (func $hp (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))))
    (import "" "host-res-drop" (func $dhr (param (ref extern))))
    (import "" "res-new" (func $rnew (param i32) (result (ref extern))))
    (import "" "res-rep" (func $rrep (param (ref extern)) (result i32)))
    (import "" "res-drop" (func $rdrop (param (ref extern))))

    (func (export "echo-pkt") (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))
      local.get 0
      local.get 1
      local.get 2
      call $hp)

    (func (export "echo-bytes") (param (ref $bytes)) (result (ref $bytes))
      local.get 0)

    (func (export "make-guest") (param i32) (result (ref extern))
      local.get 0
      call $rnew)

    (func (export "read-guest") (param $rep i32) (result i32)
      local.get $rep)

    (func (export "consume-guest") (param (ref extern)) (result i32)
      (local $r i32)
      local.get 0
      call $rrep
      local.set $r
      local.get 0
      call $rdrop
      local.get $r)

    (func (export "bounce-host-own") (param (ref extern))
      local.get 0
      call $dhr)
  )
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "roundtrip-packet" (func $lower_pkt))
        (export "host-res-drop" (func $host_res_drop))
        (export "res-new" (func $res_new))
        (export "res-rep" (func $res_rep))
        (export "res-drop" (func $res_drop))))))

  (export $guest_res_exp "guest-res" (type $guest_res))
  (func (export "echo-pkt") (param "p" $packet) (result $packet)
    (canon lift (core func $i "echo-pkt") gc))
  (func (export "echo-bytes") (param "b" (list u8)) (result (list u8))
    (canon lift (core func $i "echo-bytes") gc))
  (func (export "make-guest") (param "x" u32) (result (own $guest_res_exp))
    (canon lift (core func $i "make-guest") gc))
  (func (export "read-guest") (param "r" (borrow $guest_res_exp)) (result u32)
    (canon lift (core func $i "read-guest") gc))
  (func (export "consume-guest") (param "r" (own $guest_res_exp)) (result u32)
    (canon lift (core func $i "consume-guest") gc))
  (func (export "bounce-host-own") (param "r" (own $host_res))
    (canon lift (core func $i "bounce-host-own") gc))
)
"#;
        struct CopyHostRes;
        let sync_comp = Component::new(&engine, sync_wat)?;
        let mut sync_linker = Linker::<Vec<u32>>::new(&engine);
        sync_linker
            .root()
            .resource("host-res", ResourceType::host::<CopyHostRes>(), |mut store, rep| {
                store.data_mut().push(rep);
                Ok(())
            })?;
        sync_linker.root().func_wrap(
            "roundtrip-packet",
            |mut caller, (mut pkt,): (Packet,)| -> Result<(Packet,)> {
                caller.as_context_mut().gc(None)?;
                caller.as_context_mut().gc(None)?;
                pkt.id = pkt.id.wrapping_add(1);
                pkt.tag.push_str("+copy");
                pkt.payload.push(0xFE);
                Ok((pkt,))
            },
        )?;

        let mut store = Store::new(&engine, Vec::new());
        let inst = sync_linker.instantiate_async(&mut store, &sync_comp).await?;
        let echo_pkt = inst.get_typed_func::<(Packet,), (Packet,)>(&mut store, "echo-pkt")?;
        let payload: Vec<u8> = (0..4096u32).map(|i| (i & 0xff) as u8).collect();
        let (out_pkt,) = echo_pkt
            .call_async(
                &mut store,
                (Packet {
                    id: 7,
                    tag: "stress".to_string(),
                    payload: payload.clone(),
                },),
            )
            .await?;
        assert_eq!(out_pkt.id, 8);
        assert_eq!(out_pkt.tag, "stress+copy");
        assert_eq!(&out_pkt.payload[..4096], &payload[..]);
        assert_eq!(out_pkt.payload[4096], 0xFE);

        // Dynamic Val call + TypedFunc Vec<u8> with forced GC between calls
        let echo_dyn = inst.get_func(&mut store, "echo-bytes").unwrap();
        let mut dyn_out = [Val::Bool(false)];
        echo_dyn
            .call_async(
                &mut store,
                &[Val::List(vec![Val::U8(1), Val::U8(2), Val::U8(3)])],
                &mut dyn_out,
            )
            .await?;
        store.gc(None)?;
        assert_eq!(
            dyn_out[0],
            Val::List(vec![Val::U8(1), Val::U8(2), Val::U8(3)])
        );

        let echo_bytes = inst.get_typed_func::<(&[u8],), (Vec<u8>,)>(&mut store, "echo-bytes")?;
        let (b_out,) = echo_bytes.call_async(&mut store, (&payload[..],)).await?;
        assert_eq!(b_out, payload);

        // ResourceAny + HandleRef surviving multiple Copying GC relocations
        let make_guest = inst.get_typed_func::<(u32,), (ResourceAny,)>(&mut store, "make-guest")?;
        let read_guest = inst.get_typed_func::<(ResourceAny,), (u32,)>(&mut store, "read-guest")?;
        let consume_guest =
            inst.get_typed_func::<(ResourceAny,), (u32,)>(&mut store, "consume-guest")?;
        let (g,) = make_guest.call_async(&mut store, (999,)).await?;
        store.gc(None)?;
        store.gc(None)?;
        assert_eq!(read_guest.call_async(&mut store, (g,)).await?, (999,));
        store.gc(None)?;
        assert_eq!(consume_guest.call_async(&mut store, (g,)).await?, (999,));

        let bounce_host = inst
            .get_typed_func::<(Resource<CopyHostRes>,), ()>(&mut store, "bounce-host-own")?;
        bounce_host
            .call_async(&mut store, (Resource::<CopyHostRes>::new_own(321),))
            .await?;
        store.gc(None)?;
        assert_eq!(*store.data(), vec![321]);

        // 2. Async + Stream + Future + fiber stack roots under Copying GC + forced GC mid-await
        struct CopyStreamConsumer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl wasmtime::component::StreamConsumer<()> for CopyStreamConsumer {
            type Item = u8;
            fn poll_consume(
                self: std::pin::Pin<&mut Self>,
                _cx: &mut std::task::Context<'_>,
                mut store: wasmtime::StoreContextMut<'_, ()>,
                mut source: wasmtime::component::Source<'_, Self::Item>,
                _finish: bool,
            ) -> std::task::Poll<Result<wasmtime::component::StreamResult>> {
                store.as_context_mut().gc(None)?;
                let mut buf = Vec::with_capacity(source.remaining(store.as_context_mut())?);
                source.read(store.as_context_mut(), &mut buf)?;
                store.as_context_mut().gc(None)?;
                self.0.lock().unwrap().extend(buf);
                std::task::Poll::Ready(Ok(wasmtime::component::StreamResult::Completed))
            }
        }

        struct CopyFutureConsumer(std::sync::Arc<std::sync::Mutex<Option<Packet>>>);
        impl wasmtime::component::FutureConsumer<()> for CopyFutureConsumer {
            type Item = Packet;
            fn poll_consume(
                self: std::pin::Pin<&mut Self>,
                _cx: &mut std::task::Context<'_>,
                mut store: wasmtime::StoreContextMut<'_, ()>,
                mut source: wasmtime::component::Source<'_, Self::Item>,
                _finish: bool,
            ) -> std::task::Poll<Result<()>> {
                store.as_context_mut().gc(None)?;
                let mut item = None;
                source.read(store.as_context_mut(), &mut item)?;
                store.as_context_mut().gc(None)?;
                *self.0.lock().unwrap() = item;
                std::task::Poll::Ready(Ok(()))
            }
        }

        let async_wat = r#"
(component
  (type $packet_def (record (field "id" u32) (field "tag" string) (field "payload" (list u8))))
  (import "packet" (type $packet (eq $packet_def)))
  (import "async-step" (func $step async (param "p" $packet) (result $packet)))

  (type $s_u8 (stream u8))
  (type $f_pkt (future $packet))
  (import "consume-stream" (func $cstream async (param "s" $s_u8)))
  (import "consume-future" (func $cfuture async (param "f" $f_pkt)))

  (core func $s_new (canon gc.stream.new $s_u8))
  (core func $s_write (canon stream.write $s_u8 async gc))
  (core func $s_drop_w (canon gc.stream.drop-writable $s_u8))
  (core func $f_new (canon gc.future.new $f_pkt))
  (core func $f_write (canon future.write $f_pkt async gc))
  (core func $f_drop_w (canon gc.future.drop-writable $f_pkt))
  (core func $ws_new (canon gc.waitable-set.new))
  (core func $ws_wait (canon gc.waitable-set.wait))
  (core func $ws_drop (canon gc.waitable-set.drop))
  (core func $w_join (canon gc.waitable.join))
  (core func $subtask_drop (canon gc.subtask.drop))
  (core func $lower_step (canon lower (func $step) gc))
  (core func $lower_cstream (canon lower (func $cstream) async gc))
  (core func $lower_cfuture (canon lower (func $cfuture) async gc))

  (core module $m
    (type $bytes (array i8))
    (type $pkt_box (struct (field i32) (field (ref $bytes)) (field (ref $bytes))))
    (import "" "async-step" (func $astep (param i32 (ref $bytes) (ref $bytes)) (result i32 (ref $bytes) (ref $bytes))))
    (import "" "consume-stream" (func $lcstream (param (ref extern)) (result i32 (ref null extern))))
    (import "" "consume-future" (func $lcfuture (param (ref extern)) (result i32 (ref null extern))))
    (import "" "task-return" (func $tret (param i32 (ref $bytes) (ref $bytes))))
    (import "" "task-return-empty" (func $tret_empty))
    (import "" "s-new" (func $snew (result (ref extern) (ref extern))))
    (import "" "s-write" (func $swrite (param (ref extern) (ref $bytes) i32 i32) (result i32)))
    (import "" "s-drop-w" (func $sdropw (param (ref extern))))
    (import "" "f-new" (func $fnew (result (ref extern) (ref extern))))
    (import "" "f-write" (func $fwrite (param (ref extern) (ref $pkt_box)) (result i32)))
    (import "" "f-drop-w" (func $fdropw (param (ref extern))))
    (import "" "ws-new" (func $ws_new (result (ref extern))))
    (import "" "ws-wait" (func $ws_wait (param (ref extern)) (result i32 i32 (ref null extern))))
    (import "" "ws-drop" (func $ws_drop (param (ref extern))))
    (import "" "w-join" (func $w_join (param (ref extern) (ref null extern))))
    (import "" "subtask-drop" (func $subtask_drop (param (ref extern))))

    (func (export "run-async") (param i32 (ref $bytes) (ref $bytes))
      (local $live_payload (ref $bytes))
      local.get 2
      local.set $live_payload
      local.get 0
      local.get 1
      local.get 2
      call $astep
      drop
      drop
      drop
      local.get 0
      local.get 1
      local.get $live_payload
      call $tret)

    (func (export "send-stream") (param $data (ref $bytes))
      (local $sr (ref extern))
      (local $sw (ref extern))
      (local $ws (ref extern))
      (local $sub (ref extern))
      (local $status i32)
      (local $sub_opt (ref null extern))
      (local $rc i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local $done i32)
      (call $snew)
      (local.set $sw)
      (local.set $sr)
      (local.set $ws (call $ws_new))
      (local.get $sr)
      (call $lcstream)
      (local.set $sub_opt)
      (local.set $status)
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (local.set $rc (call $swrite (local.get $sw) (local.get $data) (i32.const 0) (array.len (local.get $data))))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $sw) (local.get $ws))
          (call $w_join (local.get $sub) (local.get $ws))
          (loop $lp
            (call $ws_wait (local.get $ws))
            (local.set $ev_w)
            (local.set $ev_p1)
            (local.set $ev_code)
            (if (i32.eq (local.get $ev_code) (i32.const 3))
              (then
                (call $w_join (local.get $sw) (ref.null extern))
                (call $sdropw (local.get $sw))
                (local.set $done (i32.or (local.get $done) (i32.const 1)))))
            (if (i32.eq (local.get $ev_code) (i32.const 1))
              (then
                (call $w_join (local.get $sub) (ref.null extern))
                (call $subtask_drop (local.get $sub))
                (local.set $done (i32.or (local.get $done) (i32.const 2)))))
            (if (i32.ne (local.get $done) (i32.const 3))
              (then (br $lp)))))
        (else
          (call $sdropw (local.get $sw))
          (call $w_join (local.get $sub) (local.get $ws))
          (drop (call $ws_wait (local.get $ws)))
          (drop)
          (drop)
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))
      (call $ws_drop (local.get $ws))
      (call $tret_empty))

    (func (export "send-future") (param i32 (ref $bytes) (ref $bytes))
      (local $fr (ref extern))
      (local $fw (ref extern))
      (local $ws (ref extern))
      (local $sub (ref extern))
      (local $status i32)
      (local $sub_opt (ref null extern))
      (local $rc i32)
      (local $ev_code i32)
      (local $ev_p1 i32)
      (local $ev_w (ref null extern))
      (local $done i32)
      (call $fnew)
      (local.set $fw)
      (local.set $fr)
      (local.set $ws (call $ws_new))
      (local.get $fr)
      (call $lcfuture)
      (local.set $sub_opt)
      (local.set $status)
      (local.set $sub (ref.as_non_null (local.get $sub_opt)))
      (local.set $rc (call $fwrite (local.get $fw) (struct.new $pkt_box (local.get 0) (local.get 1) (local.get 2))))
      (if (i32.eq (local.get $rc) (i32.const -1))
        (then
          (call $w_join (local.get $fw) (local.get $ws))
          (call $w_join (local.get $sub) (local.get $ws))
          (loop $lp
            (call $ws_wait (local.get $ws))
            (local.set $ev_w)
            (local.set $ev_p1)
            (local.set $ev_code)
            (if (i32.eq (local.get $ev_code) (i32.const 5))
              (then
                (call $w_join (local.get $fw) (ref.null extern))
                (call $fdropw (local.get $fw))
                (local.set $done (i32.or (local.get $done) (i32.const 1)))))
            (if (i32.eq (local.get $ev_code) (i32.const 1))
              (then
                (call $w_join (local.get $sub) (ref.null extern))
                (call $subtask_drop (local.get $sub))
                (local.set $done (i32.or (local.get $done) (i32.const 2)))))
            (if (i32.ne (local.get $done) (i32.const 3))
              (then (br $lp)))))
        (else
          (call $fdropw (local.get $fw))
          (call $w_join (local.get $sub) (local.get $ws))
          (drop (call $ws_wait (local.get $ws)))
          (drop)
          (drop)
          (call $w_join (local.get $sub) (ref.null extern))
          (call $subtask_drop (local.get $sub))))
      (call $ws_drop (local.get $ws))
      (call $tret_empty))
  )
  (core func $task_return (canon task.return (result $packet) gc))
  (core func $task_return_empty (canon task.return gc))
  (core instance $i
    (instantiate $m
      (with "" (instance
        (export "async-step" (func $lower_step))
        (export "consume-stream" (func $lower_cstream))
        (export "consume-future" (func $lower_cfuture))
        (export "task-return" (func $task_return))
        (export "task-return-empty" (func $task_return_empty))
        (export "s-new" (func $s_new))
        (export "s-write" (func $s_write))
        (export "s-drop-w" (func $s_drop_w))
        (export "f-new" (func $f_new))
        (export "f-write" (func $f_write))
        (export "f-drop-w" (func $f_drop_w))
        (export "ws-new" (func $ws_new))
        (export "ws-wait" (func $ws_wait))
        (export "ws-drop" (func $ws_drop))
        (export "w-join" (func $w_join))
        (export "subtask-drop" (func $subtask_drop))))))

  (func (export "run-async") async (param "p" $packet) (result $packet)
    (canon lift (core func $i "run-async") async gc))
  (func (export "send-stream") async (param "b" (list u8))
    (canon lift (core func $i "send-stream") async gc))
  (func (export "send-future") async (param "p" $packet)
    (canon lift (core func $i "send-future") async gc))
)
"#;
        let async_comp = Component::new(&engine, async_wat)?;
        let mut alinker = Linker::new(&engine);
        let got_stream = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let got_future = std::sync::Arc::new(std::sync::Mutex::new(None));
        alinker.root().func_wrap_concurrent(
            "async-step",
            |accessor, (mut pkt,): (Packet,)| {
                Box::pin(async move {
                    tokio::task::yield_now().await;
                    accessor.with(|mut s| s.as_context_mut().gc(None))?;
                    tokio::task::yield_now().await;
                    accessor.with(|mut s| s.as_context_mut().gc(None))?;
                    pkt.id += 1;
                    Ok((pkt,))
                })
            },
        )?;
        let got_stream_c = got_stream.clone();
        alinker.root().func_wrap_concurrent(
            "consume-stream",
            move |accessor, (sr,): (wasmtime::component::StreamReader<u8>,)| {
                let got_stream_c = got_stream_c.clone();
                Box::pin(async move {
                    tokio::task::yield_now().await;
                    accessor.with(|mut s| s.as_context_mut().gc(None))?;
                    accessor.with(|mut s| sr.pipe(&mut s, CopyStreamConsumer(got_stream_c)))?;
                    tokio::task::yield_now().await;
                    Ok(())
                })
            },
        )?;
        let got_future_c = got_future.clone();
        alinker.root().func_wrap_concurrent(
            "consume-future",
            move |accessor, (fr,): (wasmtime::component::FutureReader<Packet>,)| {
                let got_future_c = got_future_c.clone();
                Box::pin(async move {
                    tokio::task::yield_now().await;
                    accessor.with(|mut s| s.as_context_mut().gc(None))?;
                    accessor.with(|mut s| fr.pipe(&mut s, CopyFutureConsumer(got_future_c)))?;
                    tokio::task::yield_now().await;
                    Ok(())
                })
            },
        )?;

        let mut astore = Store::new(&engine, ());
        let ainst = alinker.instantiate_async(&mut astore, &async_comp).await?;
        let run_async = ainst.get_typed_func::<(Packet,), (Packet,)>(&mut astore, "run-async")?;
        let send_stream = ainst.get_typed_func::<(Vec<u8>,), ()>(&mut astore, "send-stream")?;
        let send_future = ainst.get_typed_func::<(Packet,), ()>(&mut astore, "send-future")?;

        let stream_bytes: Vec<u8> = (0..5000u32).map(|i| (i & 0xff) as u8).collect();
        let fut_in = Packet {
            id: 77,
            tag: "fut".to_string(),
            payload: vec![5, 6, 7],
        };
        let (pkt_out,) = run_async
            .call_async(
                &mut astore,
                (Packet {
                    id: 10,
                    tag: "fiber".to_string(),
                    payload: vec![11, 22, 33, 44],
                },),
            )
            .await?;
        send_stream
            .call_async(&mut astore, (stream_bytes.clone(),))
            .await?;
        send_future.call_async(&mut astore, (fut_in.clone(),)).await?;

        assert_eq!(pkt_out.payload, vec![11, 22, 33, 44]);
        assert_eq!(*got_stream.lock().unwrap(), stream_bytes);
        assert_eq!(*got_future.lock().unwrap(), Some(fut_in));
    }
    Ok(())
}

#[test]
fn array_new_array_under_each_collector() -> Result<()> {
    let wast = include_str!("../../misc_testsuite/component-model/gc/array-new-array.wast");
    for collector in [
        wasmtime::Collector::DeferredReferenceCounting,
        wasmtime::Collector::Copying,
        wasmtime::Collector::Null,
    ] {
        let engine = gc_engine_for_collector(collector)?;
        wasmtime_wast::WastContext::new(&engine, wasmtime_wast::Async::No, |_| {})
            .run_wast("array-new-array.wast", wast.as_bytes())
            .map_err(|e| e.context(format!("under {collector:?}")))?;
    }
    Ok(())
}

/// A heap too small for what is made in all, so that the builtin's own
/// allocation has to collect first, and references it copied have to survive
/// that and a collection the host asks for.
#[test]
fn array_new_array_collects_in_a_small_heap() -> Result<()> {
    let component = r#"
(component
  (core type $box (struct (field i32)))
  (core type $mref (array (mut (ref null $box))))
  (core type $iref (array (ref null $box)))
  (core type $m8 (array (mut i8)))
  (core type $i8 (array i8))
  (core func $fref (canon array.new-array $iref $mref))
  (core func $f8 (canon array.new-array $i8 $m8))

  (core module $m
    (type $box (struct (field i32)))
    (type $mref (array (mut (ref null $box))))
    (type $iref (array (ref null $box)))
    (type $m8 (array (mut i8)))
    (type $i8 (array i8))
    (import "" "fref" (func $fref (param (ref null $mref) i32 i32) (result (ref $iref))))
    (import "" "f8" (func $f8 (param (ref null $m8) i32 i32) (result (ref $i8))))
    (global $kept (mut (ref null $iref)) (ref.null $iref))

    (func (export "keep")
      (local $src (ref null $mref))
      (local.set $src (array.new_default $mref (i32.const 2)))
      (array.set $mref (local.get $src) (i32.const 0) (struct.new $box (i32.const 40)))
      (array.set $mref (local.get $src) (i32.const 1) (struct.new $box (i32.const 2)))
      (global.set $kept (call $fref (local.get $src) (i32.const 0) (i32.const 2))))

    ;; Only the builtin allocates in this loop.
    (func (export "churn") (param $times i32) (result i32)
      (local $src (ref null $m8))
      (local $sum i32)
      (local.set $src (array.new $m8 (i32.const 1) (i32.const 4096)))
      (loop $next
        (local.set $sum (i32.add (local.get $sum)
          (array.get_u $i8 (call $f8 (local.get $src) (i32.const 0) (i32.const 4096)) (i32.const 4095))))
        (local.set $times (i32.sub (local.get $times) (i32.const 1)))
        (br_if $next (local.get $times)))
      (local.get $sum))

    (func (export "past-the-end")
      (drop (call $f8 (array.new $m8 (i32.const 0) (i32.const 4)) (i32.const 1) (i32.const 4))))

    (func (export "sum") (result i32)
      (i32.add
        (struct.get $box 0 (array.get $iref (global.get $kept) (i32.const 0)))
        (struct.get $box 0 (array.get $iref (global.get $kept) (i32.const 1))))))

  (core instance $i (instantiate $m
    (with "" (instance (export "fref" (func $fref)) (export "f8" (func $f8))))))
  (func (export "keep") (canon lift (core func $i "keep") gc))
  (func (export "past-the-end") (canon lift (core func $i "past-the-end") gc))
  (func (export "churn") (param "times" u32) (result u32)
    (canon lift (core func $i "churn") gc))
  (func (export "sum") (result u32) (canon lift (core func $i "sum") gc))
)
"#;
    for collector in [
        wasmtime::Collector::DeferredReferenceCounting,
        wasmtime::Collector::Copying,
    ] {
        let engine = gc_engine_for_collector(collector)?;
        let component = Component::new(&engine, component)?;
        let limits = StoreLimitsBuilder::new().memory_size(256 << 10).build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|l: &mut StoreLimits| l);
        let instance = Linker::new(&engine).instantiate(&mut store, &component)?;
        let keep = instance.get_typed_func::<(), ()>(&mut store, "keep")?;
        let churn = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "churn")?;
        let sum = instance.get_typed_func::<(), (u32,)>(&mut store, "sum")?;
        keep.call(&mut store, ())?;
        // 40 MiB made in a heap of at most 256 KiB.
        assert_eq!(churn.call(&mut store, (10_000,))?.0, 10_000);
        store.gc(None)?;
        assert_eq!(sum.call(&mut store, ())?.0, 42);

        // The builtin's trap ends what asked and nothing else: a second store of
        // the same engine, and component, keeps running.
        let mut other = Store::new(&engine, StoreLimitsBuilder::new().build());
        other.limiter(|l: &mut StoreLimits| l);
        let second = Linker::new(&engine).instantiate(&mut other, &component)?;
        let past = second.get_typed_func::<(), ()>(&mut other, "past-the-end")?;
        let trap = past.call(&mut other, ()).unwrap_err();
        assert_eq!(trap.downcast::<wasmtime::Trap>()?, wasmtime::Trap::ArrayOutOfBounds);
        assert_eq!(sum.call(&mut store, ())?.0, 42);
    }
    Ok(())
}
