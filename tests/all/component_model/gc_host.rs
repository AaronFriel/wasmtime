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
