#![cfg(not(miri))]

use std::fmt::Write;
use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Result, Store};
use wasmtime_test_util::component::config;

const INNER_LEN: usize = 1200;

#[test]
fn wide_nested_tuple_translation_is_outlined() -> Result<()> {
    let repeat = |s: &str| (0..INNER_LEN).map(|_| s).collect::<String>();
    let inner_tuple = repeat(" u32");
    let inner_fields = repeat(" (field i32)");

    // Every element but the last is a constant, so the value read back out of
    // the last one is the value passed in.
    let inner_operands = (0..INNER_LEN).fold(String::new(), |mut s, i| {
        if i == INNER_LEN - 1 {
            s.push_str("local.get 0\n      ");
        } else {
            write!(s, "i32.const {i}\n      ").unwrap();
        }
        s
    });
    let last = INNER_LEN - 1;

    let component = format!(
        r#"
(component
  (component $A
    (core module $m
      (type $inner (struct{inner_fields}))
      (type $outer (struct (field i32) (field (ref $inner))))
      (type $params (struct (field (ref $outer))))
      (func (export "f") (param (ref $params)) (result (ref $outer))
        (struct.get $params 0 (local.get 0)))
    )
    (core instance $i (instantiate $m))
    (func (export "f")
      (param "a" (tuple u32 (tuple{inner_tuple})))
      (result (tuple u32 (tuple{inner_tuple})))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

  (core module $m
    (type $inner (struct{inner_fields}))
    (type $outer (struct (field i32) (field (ref $inner))))
    (type $params (struct (field (ref $outer))))
    (import "" "f" (func $f (param (ref $params)) (result (ref $outer))))
    (func (export "g") (param i32) (result i32)
      i32.const 0
      {inner_operands}
      struct.new $inner
      struct.new $outer
      struct.new $params
      call $f
      struct.get $outer 1
      struct.get $inner {last})
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "g") (param "a" u32) (result u32)
    (canon lift (core func $i "g") gc))
)
        "#,
    );

    let mut config = config();
    config.wasm_gc(true);
    config.wasm_function_references(true);
    config.wasm_component_model_gc(true);
    let engine = Engine::new(&config)?;

    let component = Component::new(&engine, &component)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;
    let g = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "g")?;
    assert_eq!(g.call(&mut store, (42,))?, (42,));

    Ok(())
}

#[test]
fn wide_top_level_tuple_translation_is_outlined() -> Result<()> {
    let repeat = |s: &str| (0..INNER_LEN).map(|_| s).collect::<String>();
    let tuple = repeat(" u32");
    let fields = repeat(" (field i32)");

    let operands = (0..INNER_LEN).fold(String::new(), |mut s, i| {
        if i == INNER_LEN - 1 {
            s.push_str("local.get 0\n      ");
        } else {
            write!(s, "i32.const {i}\n      ").unwrap();
        }
        s
    });
    let last = INNER_LEN - 1;

    let component = format!(
        r#"
(component
  (component $A
    (core module $m
      (type $t (struct{fields}))
      (type $params (struct (field (ref $t)) (field (ref $t))))
      (func (export "f") (param (ref $params)) (result (ref $t))
        (struct.get $params 1 (local.get 0)))
    )
    (core instance $i (instantiate $m))
    (func (export "f")
      (param "a" (tuple{tuple})) (param "b" (tuple{tuple}))
      (result (tuple{tuple}))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

  (core module $m
    (type $t (struct{fields}))
    (type $params (struct (field (ref $t)) (field (ref $t))))
    (import "" "f"
      (func $f (param (ref $params)) (result (ref $t))))
    (func (export "g") (param i32) (result i32)
      {operands}
      struct.new $t
      {operands}
      struct.new $t
      struct.new $params
      call $f
      struct.get $t {last})
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "g") (param "a" u32) (result u32)
    (canon lift (core func $i "g") gc))
)
        "#,
    );

    let mut config = config();
    config.wasm_gc(true);
    config.wasm_function_references(true);
    config.wasm_component_model_gc(true);
    let engine = Engine::new(&config)?;

    let component = Component::new(&engine, &component)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;
    let g = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "g")?;
    assert_eq!(g.call(&mut store, (7,))?, (7,));

    Ok(())
}

#[test]
fn wide_gc_outlining_flattened_record_and_scalar_fields() -> Result<()> {
    // Exhausts FACT's INITIAL_FUEL (100) via a wide record containing packed `char`,
    // `enum`, `flags`, and payload-free `variant` fields, plus a flattened GC record
    // parameter following them so outlining covers both scalar GC fields and flattened
    // GC `record`/`tuple` arguments.
    let n = 60;
    let mut rec_fields = String::new();
    let mut struct_fields = String::new();
    let mut struct_args = String::new();
    for i in 0..n {
        write!(rec_fields, "(field \"c{i}\" char) (field \"f{i}\" $f20) ").unwrap();
        struct_fields.push_str("(field i32) (field i32) ");
        write!(struct_args, "i32.const 97\ni32.const -1\n").unwrap();
    }

    let mut var_cases = String::new();
    let mut var_subtypes = String::new();
    for i in 0..40 {
        write!(var_cases, "(case \"c{i}\" char) ").unwrap();
        write!(var_subtypes, "(type $vc{i} (sub final $v (struct (field i8) (field i32)))) ").unwrap();
    }

    let component = format!(
        r#"
(component
  (component $A
    (type $f20' (flags
      "f0" "f1" "f2" "f3" "f4" "f5" "f6" "f7" "f8" "f9"
      "f10" "f11" "f12" "f13" "f14" "f15" "f16" "f17" "f18" "f19"))
    (export $f20 "f20" (type $f20'))
    (type $pair' (record (field "x" char) (field "y" $f20)))
    (export $pair "pair" (type $pair'))
    (type $big' (record {rec_fields}))
    (export $big "big" (type $big'))
    (type $var' (variant {var_cases}))
    (export $var "var" (type $var'))

    (core module $m
      (type $big (struct {struct_fields}))
      (type $pair (struct (field i32) (field i32)))
      (type $params (struct (field (ref $big)) (field (ref $pair))))
      (rec
        (type $v (sub (struct (field i8))))
        {var_subtypes}
      )
      (func (export "f") (param (ref $params)) (result i32)
        (struct.get $pair 1 (struct.get $params 1 (local.get 0))))
      (func (export "h") (param (ref $v) i32 i32) (result i32)
        (local.get 2))
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "big" $big) (param "pair" $pair) (result u32)
      (canon lift (core func $i "f") gc))
    (func (export "h") (param "v" $var) (param "pair" $pair) (result u32)
      (canon lift (core func $i "h") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f" (func $af))
  (alias export $a "h" (func $ah))

  (core func $lf (canon lower (func $af) gc))
  (core func $lh (canon lower (func $ah) gc))

  (core module $m
    (type $big (struct {struct_fields}))
    (type $pair (struct (field i32) (field i32)))
    (type $params (struct (field (ref $big)) (field (ref $pair))))
    (rec
      (type $v (sub (struct (field i8))))
      {var_subtypes}
    )
    (import "" "f" (func $f (param (ref $params)) (result i32)))
    (import "" "h" (func $h (param (ref $v) i32 i32) (result i32)))
    (func (export "g") (param i32) (result i32)
      {struct_args}
      struct.new $big
      i32.const 97
      local.get 0
      struct.new $pair
      struct.new $params
      call $f)
    (func (export "g-stack") (param i32) (result i32)
      (i32.const 0)
      (i32.const 97)
      (struct.new $vc0)
      (i32.const 97)
      (local.get 0)
      (call $h))
  )
  (core instance $i (instantiate $m (with "" (instance
    (export "f" (func $lf))
    (export "h" (func $lh))))))

  (func (export "g") (param "a" u32) (result u32)
    (canon lift (core func $i "g") gc))
  (func (export "g-stack") (param "a" u32) (result u32)
    (canon lift (core func $i "g-stack") gc))
)
        "#,
    );

    let mut config = config();
    config.wasm_gc(true);
    config.wasm_function_references(true);
    config.wasm_component_model_gc(true);
    let engine = Engine::new(&config)?;

    let component = Component::new(&engine, &component)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &component)?;
    let g = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "g")?;
    assert_eq!(g.call(&mut store, (0x1_0000_0000u64 as u32 | 0x5a,))?, (0x5a,));
    assert_eq!(g.call(&mut store, (0xffff_ffffu32,))?, (0xfffff,));
    let g_stack = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "g-stack")?;
    assert_eq!(g_stack.call(&mut store, (0xffff_ffffu32,))?, (0xfffff,));

    Ok(())
}
