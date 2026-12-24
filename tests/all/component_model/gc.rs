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

#[test]
fn zero_copy_gc_passthrough_ab_toggle() -> Result<()> {
    let mut ov_rec_fields = String::new();
    let mut ov_struct_fields = String::new();
    let mut ov_struct_args = String::new();
    for i in 0..17 {
        write!(ov_rec_fields, "(field \"f{i}\" u32) ").unwrap();
        ov_struct_fields.push_str("(field i32) ");
        write!(ov_struct_args, "(i32.const {i}) ").unwrap();
    }

    let component = format!(
        r#"
(component
  (type $f20' (flags
    "f0" "f1" "f2" "f3" "f4" "f5" "f6" "f7" "f8" "f9"
    "f10" "f11" "f12" "f13" "f14" "f15" "f16" "f17" "f18" "f19"))
  (export $f20 "f20" (type $f20'))

  (component $Callee
    (import "f20" (type $f (eq $f20)))
    (type $pair' (record (field "a" u32) (field "b" u64)))
    (export $pair "pair" (type $pair'))
    (type $box' (record (field "tag" u32) (field "p" $pair)))
    (export $box "box" (type $box'))
    (type $ov' (record {ov_rec_fields}))
    (export $ov "ov" (type $ov'))
    (type $var' (variant (case "none") (case "some" u32)))
    (export $var "var" (type $var'))

    (core module $m
      (type $u8_arr (array i8))
      (type $f32_arr (array f32))
      (type $c_arr (array i32))
      (type $pair (struct (field i32) (field i64)))
      (type $box (struct (field i32) (field (ref $pair))))
      (type $box_arr (array (ref $box)))
      (type $pair_arr (array (ref $pair)))
      (type $ov (struct {ov_struct_fields}))
      (type $ov_params (struct (field (ref $ov))))
      (rec
        (type $v (sub (struct (field i8))))
        (type $v0 (sub final $v (struct (field i8))))
        (type $v1 (sub final $v (struct (field i8) (field i32))))
      )

      (func (export "echo-bytes") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-boxes") (param (ref $box_arr)) (result (ref $box_arr))
        local.get 0)
      (func (export "echo-pairs") (param (ref $pair_arr)) (result (ref $pair_arr))
        local.get 0)
      (func (export "echo-ov") (param (ref $ov_params)) (result (ref $ov))
        (struct.get $ov_params 0 (local.get 0)))
      (func (export "echo-bools") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-chars") (param (ref $c_arr)) (result i32)
        (i32.const 1))
      (func (export "echo-str") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-var") (param (ref $v)) (result (ref $v))
        local.get 0)
      (func (export "echo-fixed4") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-f32s") (param (ref $f32_arr)) (result (ref $f32_arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-bytes") (param "x" (list u8)) (result (list u8))
      (canon lift (core func $i "echo-bytes") gc))
    (func (export "echo-boxes") (param "x" (list $box)) (result (list $box))
      (canon lift (core func $i "echo-boxes") gc))
    (func (export "echo-pairs") (param "x" (list $pair)) (result (list $pair))
      (canon lift (core func $i "echo-pairs") gc))
    (func (export "echo-ov") (param "x" $ov) (result $ov)
      (canon lift (core func $i "echo-ov") gc))
    (func (export "echo-bools") (param "x" (list bool)) (result (list bool))
      (canon lift (core func $i "echo-bools") gc))
    (func (export "echo-chars") (param "x" (list char)) (result u32)
      (canon lift (core func $i "echo-chars") gc))
    (func (export "echo-str") (param "x" string) (result string)
      (canon lift (core func $i "echo-str") string-encoding=utf8 gc))
    (func (export "echo-var") (param "x" $var) (result $var)
      (canon lift (core func $i "echo-var") gc))
    (func (export "echo-fixed4") (param "x" (list u8 4)) (result (list u8 4))
      (canon lift (core func $i "echo-fixed4") gc))
    (func (export "echo-f32s") (param "x" (list f32)) (result (list f32))
      (canon lift (core func $i "echo-f32s") gc))
  )

  (instance $cal (instantiate $Callee (with "f20" (type $f20))))
  (alias export $cal "echo-bytes" (func $echo_bytes))
  (alias export $cal "echo-boxes" (func $echo_boxes))
  (alias export $cal "echo-pairs" (func $echo_pairs))
  (alias export $cal "echo-ov" (func $echo_ov))
  (alias export $cal "echo-bools" (func $echo_bools))
  (alias export $cal "echo-chars" (func $echo_chars))
  (alias export $cal "echo-str" (func $echo_str))
  (alias export $cal "echo-var" (func $echo_var))
  (alias export $cal "echo-fixed4" (func $echo_fixed4))
  (alias export $cal "echo-f32s" (func $echo_f32s))

  (core type $u8_arr (array i8))
  (core type $f32_arr (array f32))
  (core type $c_arr (array i32))
  (core type $c_pair (struct (field i32) (field i64)))
  (core type $c_box (struct (field i32) (field (ref $c_pair))))
  (core type $c_box_arr (array (ref $c_box)))
  (core type $c_pair_arr (array (ref $c_pair)))
  (core type $c_ov (struct {ov_struct_fields}))
  (core type $c_ov_params (struct (field (ref $c_ov))))
  (core rec
    (type $v (sub (struct (field i8))))
    (type $v0 (sub final $v (struct (field i8))))
    (type $v1 (sub final $v (struct (field i8) (field i32))))
  )

  (core type $sig_bytes (func (param (ref $u8_arr)) (result (ref $u8_arr))))
  (core type $sig_f32s (func (param (ref $f32_arr)) (result (ref $f32_arr))))
  (core type $sig_boxes (func (param (ref $c_box_arr)) (result (ref $c_box_arr))))
  (core type $sig_pairs (func (param (ref $c_pair_arr)) (result (ref $c_pair_arr))))
  (core type $sig_ov (func (param (ref $c_ov_params)) (result (ref $c_ov))))
  (core type $sig_chars (func (param (ref $c_arr)) (result i32)))
  (core type $sig_var (func (param (ref $v)) (result (ref $v))))

  (core func $l_bytes (canon lower (func $echo_bytes) gc (core-type $sig_bytes)))
  (core func $l_boxes (canon lower (func $echo_boxes) gc (core-type $sig_boxes)))
  (core func $l_pairs (canon lower (func $echo_pairs) gc (core-type $sig_pairs)))
  (core func $l_ov (canon lower (func $echo_ov) gc (core-type $sig_ov)))
  (core func $l_bools (canon lower (func $echo_bools) gc (core-type $sig_bytes)))
  (core func $l_chars (canon lower (func $echo_chars) gc (core-type $sig_chars)))
  (core func $l_str (canon lower (func $echo_str) string-encoding=utf8 gc (core-type $sig_bytes)))
  (core func $l_var (canon lower (func $echo_var) gc (core-type $sig_var)))
  (core func $l_fixed4 (canon lower (func $echo_fixed4) gc (core-type $sig_bytes)))
  (core func $l_f32s (canon lower (func $echo_f32s) gc (core-type $sig_f32s)))

  (core module $m
    (type $u8_arr (array i8))
    (type $f32_arr (array f32))
    (type $c_arr (array i32))
    (type $c_pair (struct (field i32) (field i64)))
    (type $c_box (struct (field i32) (field (ref $c_pair))))
    (type $c_box_arr (array (ref $c_box)))
    (type $c_pair_arr (array (ref $c_pair)))
    (type $c_ov (struct {ov_struct_fields}))
    (type $c_ov_params (struct (field (ref $c_ov))))
    (rec
      (type $v (sub (struct (field i8))))
      (type $v0 (sub final $v (struct (field i8))))
      (type $v1 (sub final $v (struct (field i8) (field i32))))
    )
    (import "" "bytes" (func $bytes (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "boxes" (func $boxes (param (ref $c_box_arr)) (result (ref $c_box_arr))))
    (import "" "pairs" (func $pairs (param (ref $c_pair_arr)) (result (ref $c_pair_arr))))
    (import "" "ov" (func $ov (param (ref $c_ov_params)) (result (ref $c_ov))))
    (import "" "bools" (func $bools (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "chars" (func $chars (param (ref $c_arr)) (result i32)))
    (import "" "str" (func $str (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "var" (func $var (param (ref $v)) (result (ref $v))))
    (import "" "fixed4" (func $fixed4 (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "f32s" (func $f32s (param (ref $f32_arr)) (result (ref $f32_arr))))

    (func (export "eq-bytes") (result i32)
      (local $in (ref $u8_arr))
      (local.set $in (array.new_fixed $u8_arr 4 (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 4)))
      (ref.eq (local.get $in) (call $bytes (local.get $in))))

    (func (export "eq-nested-pair") (result i32)
      (local $p (ref $c_pair))
      (local $out (ref $c_box_arr))
      (local.set $p (struct.new $c_pair (i32.const 7) (i64.const 99)))
      (local.set $out (call $boxes (array.new_fixed $c_box_arr 1 (struct.new $c_box (i32.const 1) (local.get $p)))))
      (ref.eq (local.get $p) (struct.get $c_box 1 (array.get $c_box_arr (local.get $out) (i32.const 0)))))

    (func (export "eq-pairs") (result i32)
      (local $in (ref $c_pair_arr))
      (local.set $in (array.new_fixed $c_pair_arr 1 (struct.new $c_pair (i32.const 3) (i64.const 4))))
      (ref.eq (local.get $in) (call $pairs (local.get $in))))

    (func (export "eq-ov") (result i32)
      (local $in (ref $c_ov))
      (local.set $in (struct.new $c_ov {ov_struct_args}))
      (ref.eq (local.get $in) (call $ov (struct.new $c_ov_params (local.get $in)))))

    (func (export "eq-non-eligible") (result i32)
      (local $b (ref $u8_arr))
      (local $s (ref $u8_arr))
      (local $vr (ref $v))
      (local $f4 (ref $u8_arr))
      (local $bo (ref $u8_arr))
      (local $fs (ref $f32_arr))
      (local $fso (ref $f32_arr))
      (local.set $b (array.new_fixed $u8_arr 2 (i32.const 0) (i32.const 255)))
      (local.set $bo (call $bools (local.get $b)))
      ;; Canonicalization 255 -> 1 must always run even under zero_copy=true.
      (if (i32.ne (array.get_u $u8_arr (local.get $bo) (i32.const 1)) (i32.const 1))
        (then (unreachable)))
      ;; `list<f32>` must still copy (`ref.eq == 0`) even under `zero_copy=true`.
      (local.set $fs (array.new_fixed $f32_arr 1 (f32.reinterpret_i32 (i32.const 0x7fc0_0001))))
      (local.set $fso (call $f32s (local.get $fs)))
      (if (i32.ne (i32.reinterpret_f32 (array.get $f32_arr (local.get $fso) (i32.const 0))) (i32.const 0x7fc0_0001))
        (then (unreachable)))
      (local.set $s (array.new_fixed $u8_arr 2 (i32.const 0x6f) (i32.const 0x6b)))
      (local.set $vr (struct.new $v1 (i32.const 1) (i32.const 42)))
      (local.set $f4 (array.new_fixed $u8_arr 4 (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 4)))
      (i32.or
        (i32.or (ref.eq (local.get $b) (local.get $bo))
                (ref.eq (local.get $s) (call $str (local.get $s))))
        (i32.or
          (i32.or (ref.eq (local.get $vr) (call $var (local.get $vr)))
                  (ref.eq (local.get $f4) (call $fixed4 (local.get $f4))))
          (ref.eq (local.get $fs) (local.get $fso)))))

    (func (export "bad-char") (result i32)
      (call $chars (array.new_fixed $c_arr 1 (i32.const 0xd800))))
  )

  (core instance $mi (instantiate $m
    (with "" (instance
      (export "bytes" (func $l_bytes))
      (export "boxes" (func $l_boxes))
      (export "pairs" (func $l_pairs))
      (export "ov" (func $l_ov))
      (export "bools" (func $l_bools))
      (export "chars" (func $l_chars))
      (export "str" (func $l_str))
      (export "var" (func $l_var))
      (export "fixed4" (func $l_fixed4))
      (export "f32s" (func $l_f32s))))))

  (func (export "eq-bytes") (result s32) (canon lift (core func $mi "eq-bytes") gc))
  (func (export "eq-nested-pair") (result s32) (canon lift (core func $mi "eq-nested-pair") gc))
  (func (export "eq-pairs") (result s32) (canon lift (core func $mi "eq-pairs") gc))
  (func (export "eq-ov") (result s32) (canon lift (core func $mi "eq-ov") gc))
  (func (export "eq-non-eligible") (result s32) (canon lift (core func $mi "eq-non-eligible") gc))
  (func (export "bad-char") (result s32) (canon lift (core func $mi "bad-char") gc))
)
"#
    );

    for zero_copy in [false, true] {
        let mut config = config();
        config.wasm_gc(true);
        config.wasm_function_references(true);
        config.wasm_component_model_gc(true);
        config.wasm_component_model_fixed_length_lists(true);
        config.wasm_component_model_gc_zero_copy(zero_copy);
        let engine = Engine::new(&config)?;
        let parsed = Component::new(&engine, &component)?;
        let linker = Linker::new(&engine);
        let mut store = Store::new(&engine, ());
        let instance = linker.instantiate(&mut store, &parsed)?;

        let expected = i32::from(zero_copy);
        for name in ["eq-bytes", "eq-nested-pair", "eq-pairs", "eq-ov"] {
            let f = instance.get_typed_func::<(), (i32,)>(&mut store, name)?;
            assert_eq!(f.call(&mut store, ())?, (expected,), "zero_copy={zero_copy} fn={name}");
        }
        // Validated types ALWAYS copy (`ref.eq == 0`) regardless of toggle.
        let non_elig = instance.get_typed_func::<(), (i32,)>(&mut store, "eq-non-eligible")?;
        assert_eq!(non_elig.call(&mut store, ())?, (0,), "zero_copy={zero_copy} fn=eq-non-eligible");
        let bad_char = instance.get_typed_func::<(), (i32,)>(&mut store, "bad-char")?;
        let err = bad_char.call(&mut store, ()).unwrap_err();
        assert!(
            format!("{err:?}").contains("invalid `char` bit pattern"),
            "unexpected error for bad-char: {err:?}"
        );
    }

    Ok(())
}

#[test]
#[ignore]
fn bench_cm_gc_zero_copy_ab() -> Result<()> {
    let mut rec_fields = String::new();
    let mut struct_fields = String::new();
    let mut struct_args = String::new();
    for i in 0..20 {
        write!(rec_fields, "(field \"f{i}\" u64) ").unwrap();
        struct_fields.push_str("(field i64) ");
        write!(struct_args, "(i64.const {i}) ").unwrap();
    }

    let component = format!(
        r#"
(component
  (component $Callee
    (type $rec20' (record {rec_fields}))
    (export $rec20 "rec20" (type $rec20'))
    (core module $m
      (type $u8_arr (array i8))
      (type $rec20 (struct {struct_fields}))
      (type $rec20_params (struct (field (ref $rec20))))
      (func (export "echo-bytes") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-rec") (param (ref $rec20_params)) (result (ref $rec20))
        (struct.get $rec20_params 0 (local.get 0)))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-bytes") (param "x" (list u8)) (result (list u8))
      (canon lift (core func $i "echo-bytes") gc))
    (func (export "echo-rec") (param "x" $rec20) (result $rec20)
      (canon lift (core func $i "echo-rec") gc))
  )

  (instance $cal (instantiate $Callee))
  (alias export $cal "echo-bytes" (func $echo_bytes))
  (alias export $cal "echo-rec" (func $echo_rec))

  (core type $u8_arr (array i8))
  (core type $c_rec20 (struct {struct_fields}))
  (core type $c_rec20_params (struct (field (ref $c_rec20))))
  (core type $sig_bytes (func (param (ref $u8_arr)) (result (ref $u8_arr))))
  (core type $sig_rec (func (param (ref $c_rec20_params)) (result (ref $c_rec20))))
  (core func $l_bytes (canon lower (func $echo_bytes) gc (core-type $sig_bytes)))
  (core func $l_rec (canon lower (func $echo_rec) gc (core-type $sig_rec)))

  (core module $m
    (type $u8_arr (array i8))
    (type $c_rec20 (struct {struct_fields}))
    (type $c_rec20_params (struct (field (ref $c_rec20))))
    (import "" "bytes" (func $bytes (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "rec" (func $rec (param (ref $c_rec20_params)) (result (ref $c_rec20))))
    (global $buf (mut (ref null $u8_arr)) (ref.null $u8_arr))
    (global $rec_g (mut (ref null $c_rec20)) (ref.null $c_rec20))

    (func (export "init-bytes") (param $len i32)
      (global.set $buf (array.new_default $u8_arr (local.get $len)))
      (global.set $rec_g (struct.new $c_rec20 {struct_args})))

    (func (export "bench-bytes") (param $iters i32) (result i32)
      (local $in (ref $u8_arr))
      (local $i i32)
      (local $acc i32)
      (local.set $in (ref.as_non_null (global.get $buf)))
      (loop $l
        (if (i32.lt_u (local.get $i) (local.get $iters))
          (then
            (local.set $acc
              (i32.add (local.get $acc)
                (array.len (call $bytes (local.get $in)))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $l))))
      (local.get $acc))

    (func (export "bench-rec") (param $iters i32) (result i64)
      (local $in (ref $c_rec20))
      (local $i i32)
      (local $acc i64)
      (local.set $in (ref.as_non_null (global.get $rec_g)))
      (loop $l
        (if (i32.lt_u (local.get $i) (local.get $iters))
          (then
            (local.set $acc
              (i64.add (local.get $acc)
                (struct.get $c_rec20 0 (call $rec (struct.new $c_rec20_params (local.get $in))))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $l))))
      (local.get $acc))
  )
  (core instance $mi (instantiate $m
    (with "" (instance
      (export "bytes" (func $l_bytes))
      (export "rec" (func $l_rec))))))
  (func (export "init-bytes") (param "len" u32) (canon lift (core func $mi "init-bytes") gc))
  (func (export "bench-bytes") (param "iters" u32) (result u32) (canon lift (core func $mi "bench-bytes") gc))
  (func (export "bench-rec") (param "iters" u32) (result u64) (canon lift (core func $mi "bench-rec") gc))
)
"#
    );

    let sizes: &[(usize, u32, usize)] = &[
        (100, 2000, 31),
        (64 * 1024, 20, 31),
        (1024 * 1024, 5, 25),
        (5 * 1024 * 1024, 2, 17),
    ];

    eprintln!("E-GC-1 benchmark (release): list<u8> and overflow record (160B, 20x u64)");
    for zero_copy in [false, true] {
        let mut config = config();
        config.wasm_gc(true);
        config.wasm_function_references(true);
        config.wasm_component_model_gc(true);
        config.wasm_component_model_gc_zero_copy(zero_copy);
        let engine = Engine::new(&config)?;
        let parsed = Component::new(&engine, &component)?;
        let linker = Linker::new(&engine);

        for &(bytes, batch_iters, samples) in sizes {
            let mut store = Store::new(&engine, ());
            let instance = linker.instantiate(&mut store, &parsed)?;
            let init = instance.get_typed_func::<(u32,), ()>(&mut store, "init-bytes")?;
            let bench_bytes = instance.get_typed_func::<(u32,), (u32,)>(&mut store, "bench-bytes")?;
            init.call(&mut store, (bytes as u32,))?;
            // Warm up 1 call so initial GC slab setup is excluded from timing.
            let _ = bench_bytes.call(&mut store, (1,))?;
            let _ = store.gc(None);

            // Measure heap growth across one uncollected batch.
            let mut measure_store = Store::new(&engine, ());
            let m_inst = linker.instantiate(&mut measure_store, &parsed)?;
            let m_init = m_inst.get_typed_func::<(u32,), ()>(&mut measure_store, "init-bytes")?;
            let m_bench = m_inst.get_typed_func::<(u32,), (u32,)>(&mut measure_store, "bench-bytes")?;
            m_init.call(&mut measure_store, (bytes as u32,))?;
            let heap_before = measure_store.gc_heap_capacity();
            let _ = m_bench.call(&mut measure_store, (batch_iters,))?;
            let heap_delta = measure_store.gc_heap_capacity().saturating_sub(heap_before);

            let mut per_call_ns = Vec::with_capacity(samples);
            for _ in 0..samples {
                let t0 = std::time::Instant::now();
                let (sum,) = bench_bytes.call(&mut store, (batch_iters,))?;
                let elapsed = t0.elapsed().as_nanos() as f64;
                assert_eq!(sum, (bytes as u32).wrapping_mul(batch_iters));
                per_call_ns.push(elapsed / f64::from(batch_iters));
                let _ = store.gc(None);
            }
            per_call_ns.sort_by(|a, b| a.total_cmp(b));
            let p50 = per_call_ns[samples / 2];
            let p95 = per_call_ns[((samples - 1) * 95) / 100];
            eprintln!(
                "zero_copy={zero_copy:<5} size={bytes:>7}B batch={batch_iters:>4} heap_delta={heap_delta:>8}B p50={p50:>10.1}ns p95={p95:>10.1}ns",
            );
        }

        // Also measure 160B (20 x u64) overflow record struct.
        let mut store = Store::new(&engine, ());
        let instance = linker.instantiate(&mut store, &parsed)?;
        let init = instance.get_typed_func::<(u32,), ()>(&mut store, "init-bytes")?;
        let bench_rec = instance.get_typed_func::<(u32,), (u64,)>(&mut store, "bench-rec")?;
        init.call(&mut store, (16,))?;
        let _ = bench_rec.call(&mut store, (1,))?;
        let heap_before = store.gc_heap_capacity();
        let _ = bench_rec.call(&mut store, (2000,))?;
        let heap_delta = store.gc_heap_capacity().saturating_sub(heap_before);
        let _ = store.gc(None);

        let mut rec_ns = Vec::with_capacity(31);
        for _ in 0..31 {
            let t0 = std::time::Instant::now();
            let (v,) = bench_rec.call(&mut store, (2000,))?;
            let elapsed = t0.elapsed().as_nanos() as f64;
            assert_eq!(v, 0);
            rec_ns.push(elapsed / 2000.0);
            let _ = store.gc(None);
        }
        rec_ns.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "zero_copy={zero_copy:<5} record160B batch=2000 heap_delta={heap_delta:>8}B p50={:>10.1}ns p95={:>10.1}ns",
            rec_ns[15],
            rec_ns[(30 * 95) / 100]
        );
    }

    Ok(())
}

#[test]
fn codex8_nested_list_zero_copy_runs_inner_len_check() -> Result<()> {
    let mut box_rec_fields = String::new();
    let mut box_struct_fields = String::new();
    let mut box_struct_args = String::new();
    for i in 0..16 {
        write!(box_rec_fields, "(field \"f{i}\" u32) ").unwrap();
        box_struct_fields.push_str("(field i32) ");
        write!(box_struct_args, "(i32.const {i}) ").unwrap();
    }
    write!(box_rec_fields, "(field \"buf\" (list u8))").unwrap();
    box_struct_fields.push_str("(field (ref $u8_arr))");

    let component = format!(
        r#"
(component
  (component $Callee
    (type $wrap' (record {box_rec_fields}))
    (export $wrap "wrap" (type $wrap'))
    (core module $m
      (type $u8_arr (array i8))
      (type $u8_arr2 (array (ref $u8_arr)))
      (type $wrap (struct {box_struct_fields}))
      (type $wrap_params (struct (field (ref $wrap))))
      (func (export "echo-nested") (param (ref $u8_arr2)) (result (ref $u8_arr2))
        local.get 0)
      (func (export "echo-wrap") (param (ref $wrap_params)) (result (ref $wrap))
        (struct.get $wrap_params 0 (local.get 0)))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-nested") (param "x" (list (list u8))) (result (list (list u8)))
      (canon lift (core func $i "echo-nested") gc))
    (func (export "echo-wrap") (param "x" $wrap) (result $wrap)
      (canon lift (core func $i "echo-wrap") gc))
  )

  (instance $cal (instantiate $Callee))

  (component $Caller
    (type $wrap' (record {box_rec_fields}))
    (import "wrap" (type $wrap (eq $wrap')))
    (import "echo-nested" (func $echo_nested (param "x" (list (list u8))) (result (list (list u8)))))
    (import "echo-wrap" (func $echo_wrap (param "x" $wrap) (result $wrap)))

    (core module $m
      (type $u8_arr (array i8))
      (type $u8_arr2 (array (ref $u8_arr)))
      (type $wrap (struct {box_struct_fields}))
      (type $wrap_params (struct (field (ref $wrap))))
      (import "" "echo-nested" (func $echo_nested (param (ref $u8_arr2)) (result (ref $u8_arr2))))
      (import "" "echo-wrap" (func $echo_wrap (param (ref $wrap_params)) (result (ref $wrap))))

      (func (export "check-nested") (result i32)
        (local $inner (ref $u8_arr))
        (local $outer (ref $u8_arr2))
        (local $out_outer (ref $u8_arr2))
        (local $out_inner (ref $u8_arr))
        (local.set $inner (array.new_fixed $u8_arr 3 (i32.const 7) (i32.const 8) (i32.const 9)))
        (local.set $outer (array.new_fixed $u8_arr2 1 (local.get $inner)))
        (local.set $out_outer (call $echo_nested (local.get $outer)))
        (local.set $out_inner (array.get $u8_arr2 (local.get $out_outer) (i32.const 0)))
        (if (i32.ne (array.get_u $u8_arr (local.get $out_inner) (i32.const 1)) (i32.const 8))
          (then (unreachable)))
        ;; bit 0: outer ref.eq, bit 1: inner ref.eq
        (i32.or
          (ref.eq (local.get $outer) (local.get $out_outer))
          (i32.shl (ref.eq (local.get $inner) (local.get $out_inner)) (i32.const 1))))

      (func (export "check-wrap") (result i32)
        (local $buf (ref $u8_arr))
        (local $w (ref $wrap))
        (local $out (ref $wrap))
        (local $out_buf (ref $u8_arr))
        (local.set $buf (array.new_fixed $u8_arr 2 (i32.const 11) (i32.const 22)))
        (local.set $w (struct.new $wrap {box_struct_args} (local.get $buf)))
        (local.set $out (call $echo_wrap (struct.new $wrap_params (local.get $w))))
        (if (i32.ne (struct.get $wrap 0 (local.get $out)) (i32.const 0))
          (then (unreachable)))
        (local.set $out_buf (struct.get $wrap 16 (local.get $out)))
        (if (i32.ne (array.get_u $u8_arr (local.get $out_buf) (i32.const 1)) (i32.const 22))
          (then (unreachable)))
        ;; bit 0: outer struct ref.eq, bit 1: inner buf ref.eq
        (i32.or
          (ref.eq (local.get $w) (local.get $out))
          (i32.shl (ref.eq (local.get $buf) (local.get $out_buf)) (i32.const 1))))
    )

    (core func $l_nested (canon lower (func $echo_nested) gc))
    (core func $l_wrap (canon lower (func $echo_wrap) gc))
    (core instance $mi (instantiate $m
      (with "" (instance
        (export "echo-nested" (func $l_nested))
        (export "echo-wrap" (func $l_wrap))))))
    (func (export "check-nested") (result s32) (canon lift (core func $mi "check-nested") gc))
    (func (export "check-wrap") (result s32) (canon lift (core func $mi "check-wrap") gc))
  )

  (instance $caller (instantiate $Caller
    (with "wrap" (type $cal "wrap"))
    (with "echo-nested" (func $cal "echo-nested"))
    (with "echo-wrap" (func $cal "echo-wrap"))))
  (export "check-nested" (func $caller "check-nested"))
  (export "check-wrap" (func $caller "check-wrap"))
)
"#
    );

    for zero_copy in [false, true] {
        let mut config = config();
        config.wasm_gc(true);
        config.wasm_function_references(true);
        config.wasm_component_model_gc(true);
        config.wasm_component_model_gc_zero_copy(zero_copy);
        let engine = Engine::new(&config)?;
        let parsed = Component::new(&engine, &component)?;
        let linker = Linker::new(&engine);
        let mut store = Store::new(&engine, ());
        let instance = linker.instantiate(&mut store, &parsed)?;

        let check_nested = instance.get_typed_func::<(), (i32,)>(&mut store, "check-nested")?;
        let check_wrap = instance.get_typed_func::<(), (i32,)>(&mut store, "check-wrap")?;
        // Under zero_copy=true, outer `list<list<u8>>` and outer boxed `record { ..., buf: list<u8> }`
        // must STILL walk their elements/fields (`bit 0 == 0`) so inner `MAX_LIST_BYTE_LENGTH`
        // checks run, while the inner `list<u8>` itself preserves identity (`bit 1 == 1`).
        let expected = if zero_copy { 0b10 } else { 0b00 };
        assert_eq!(check_nested.call(&mut store, ())?, (expected,));
        assert_eq!(check_wrap.call(&mut store, ())?, (expected,));
    }
    Ok(())
}

#[test]
fn r4_bulk_memcpy_gc_list_copy_roundtrip() -> Result<()> {
    let component = r#"
(component
  (component $Callee
    (core module $m
      (type $u8_arr (array i8))
      (type $u32_arr (array i32))
      (type $f64_arr (array f64))
      (func (export "u8s") (param (ref $u8_arr)) (result (ref $u8_arr)) local.get 0)
      (func (export "u32s") (param (ref $u32_arr)) (result (ref $u32_arr)) local.get 0)
      (func (export "f64s") (param (ref $f64_arr)) (result (ref $f64_arr)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "u8s") (param "x" (list u8)) (result (list u8)) (canon lift (core func $i "u8s") gc))
    (func (export "u32s") (param "x" (list u32)) (result (list u32)) (canon lift (core func $i "u32s") gc))
    (func (export "f64s") (param "x" (list f64)) (result (list f64)) (canon lift (core func $i "f64s") gc))
  )
  (instance $cal (instantiate $Callee))
  (component $Caller
    (import "u8s" (func $u8s (param "x" (list u8)) (result (list u8))))
    (import "u32s" (func $u32s (param "x" (list u32)) (result (list u32))))
    (import "f64s" (func $f64s (param "x" (list f64)) (result (list f64))))
    (core module $m
      (type $u8_arr (array i8))
      (type $u32_arr (array i32))
      (type $f64_arr (array f64))
      (import "" "u8s" (func $u8s (param (ref $u8_arr)) (result (ref $u8_arr))))
      (import "" "u32s" (func $u32s (param (ref $u32_arr)) (result (ref $u32_arr))))
      (import "" "f64s" (func $f64s (param (ref $f64_arr)) (result (ref $f64_arr))))
      (func (export "run") (result i32)
        (local $in8 (ref $u8_arr))
        (local $out8 (ref $u8_arr))
        (local $empty8 (ref $u8_arr))
        (local $out_empty8 (ref $u8_arr))
        (local $in32 (ref $u32_arr))
        (local $out32 (ref $u32_arr))
        (local $in64 (ref $f64_arr))
        (local $out64 (ref $f64_arr))

        (local.set $in8 (array.new_fixed $u8_arr 5 (i32.const 10) (i32.const 20) (i32.const 30) (i32.const 40) (i32.const 255)))
        (local.set $out8 (call $u8s (local.get $in8)))
        (if (ref.eq (local.get $in8) (local.get $out8)) (then (return (i32.const 1))))
        (if (i32.ne (array.get_u $u8_arr (local.get $out8) (i32.const 0)) (i32.const 10)) (then (return (i32.const 2))))
        (if (i32.ne (array.get_u $u8_arr (local.get $out8) (i32.const 4)) (i32.const 255)) (then (return (i32.const 3))))

        (local.set $empty8 (array.new_fixed $u8_arr 0))
        (local.set $out_empty8 (call $u8s (local.get $empty8)))
        (if (i32.ne (array.len (local.get $out_empty8)) (i32.const 0)) (then (return (i32.const 4))))

        (local.set $in32 (array.new_fixed $u32_arr 3 (i32.const 0x11223344) (i32.const -1) (i32.const 0x76543210)))
        (local.set $out32 (call $u32s (local.get $in32)))
        (if (ref.eq (local.get $in32) (local.get $out32)) (then (return (i32.const 5))))
        (if (i32.ne (array.get $u32_arr (local.get $out32) (i32.const 0)) (i32.const 0x11223344)) (then (return (i32.const 6))))
        (if (i32.ne (array.get $u32_arr (local.get $out32) (i32.const 1)) (i32.const -1)) (then (return (i32.const 7))))
        (if (i32.ne (array.get $u32_arr (local.get $out32) (i32.const 2)) (i32.const 0x76543210)) (then (return (i32.const 8))))

        (local.set $in64 (array.new_fixed $f64_arr 2 (f64.const 1.5) (f64.const -2.25)))
        (local.set $out64 (call $f64s (local.get $in64)))
        (if (ref.eq (local.get $in64) (local.get $out64)) (then (return (i32.const 9))))
        (if (f64.ne (array.get $f64_arr (local.get $out64) (i32.const 0)) (f64.const 1.5)) (then (return (i32.const 10))))
        (if (f64.ne (array.get $f64_arr (local.get $out64) (i32.const 1)) (f64.const -2.25)) (then (return (i32.const 11))))

        (i32.const 0))
    )
    (core func $l_u8s (canon lower (func $u8s) gc))
    (core func $l_u32s (canon lower (func $u32s) gc))
    (core func $l_f64s (canon lower (func $f64s) gc))
    (core instance $mi (instantiate $m
      (with "" (instance
        (export "u8s" (func $l_u8s))
        (export "u32s" (func $l_u32s))
        (export "f64s" (func $l_f64s))))))
    (func (export "run") (result s32) (canon lift (core func $mi "run") gc))
  )
  (instance $caller (instantiate $Caller
    (with "u8s" (func $cal "u8s"))
    (with "u32s" (func $cal "u32s"))
    (with "f64s" (func $cal "f64s"))))
  (export "run" (func $caller "run"))
)
"#;

    let mut config = config();
    config.wasm_gc(true);
    config.wasm_function_references(true);
    config.wasm_component_model_gc(true);
    config.wasm_component_model_gc_zero_copy(false);
    let engine = Engine::new(&config)?;
    let parsed = Component::new(&engine, component)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &parsed)?;
    let run = instance.get_typed_func::<(), (i32,)>(&mut store, "run")?;
    assert_eq!(run.call(&mut store, ())?, (0,));
    Ok(())
}

#[test]
fn r6_guest_async_gc_adapter_returns_clean_error_no_panic() -> Result<()> {
    let component = r#"
(component
  (component $Callee
    (core module $m
      (func (export "f") (param i32))
    )
    (core instance $i (instantiate $m))
    (func (export "f") async (param "x" u32) (result u32)
      (canon lift (core func $i "f") async))
  )
  (instance $cal (instantiate $Callee))
  (component $Caller
    (import "f" (func $f async (param "x" u32) (result u32)))
    (core module $m
      (import "" "f" (func $f (param i32) (result i32)))
      (func (export "call") (result i32)
        (call $f (i32.const 7)))
    )
    (core func $lf (canon lower (func $f) gc))
    (core instance $mi (instantiate $m (with "" (instance (export "f" (func $lf))))))
    (func (export "call") (result u32) (canon lift (core func $mi "call") gc))
  )
  (instance $caller (instantiate $Caller (with "f" (func $cal "f"))))
  (export "call" (func $caller "call"))
)
"#;

    let mut config = config();
    config.wasm_gc(true);
    config.wasm_function_references(true);
    config.wasm_component_model_gc(true);
    config.wasm_component_model_async(true);
    config.wasm_component_model_async_stackful(true);
    let engine = Engine::new(&config)?;
    let err = match Component::new(&engine, component) {
        Ok(_) => panic!("expected clean error for async+GC guest-to-guest adapter"),
        Err(e) => e,
    };
    let msg = format!("{err:?}");
    assert!(
        msg.contains("CM+GC") && msg.contains("async"),
        "unexpected error for async+GC composition: {msg}"
    );
    Ok(())
}

#[test]
fn outlined_scalar_list_in_variant_no_panic() -> Result<()> {
    // Regression test for soak-discovered FACT outlining panic: when deep/wide
    // variant dispatch exhausts `Compiler::fuel` inside `translate_gc_list`,
    // `Source::Array` and `Destination::Array` outlining with an unregistered
    // `scratch_array` (`work_arr_ty`) must resolve the scalar `ValType` directly
    // instead of indexing `CoreTypes::module_types`.
    let mut var_cases = String::new();
    let mut var_subtypes = String::new();
    let mut branches = String::new();
    for i in 0..70 {
        write!(var_cases, "(case \"c{i}\" (list u8)) ").unwrap();
        write!(
            var_subtypes,
            "(type $vc{i} (sub final $v (struct (field i8) (field (ref $u8_arr))))) "
        )
        .unwrap();
        write!(
            branches,
            "(if (i32.eq (struct.get_u $v 0 (local.get 0)) (i32.const {i}))\n          (then (return (struct.get $vc{i} 1 (ref.cast (ref $vc{i}) (local.get 0)))))) "
        )
        .unwrap();
    }

    let component = format!(
        r#"
(component
  (component $Callee
    (type $var' (variant {var_cases}))
    (export $var "var" (type $var'))
    (core module $m
      (type $u8_arr (array i8))
      (rec
        (type $v (sub (struct (field i8))))
        {var_subtypes}
      )
      (func (export "f") (param (ref $v)) (result (ref $u8_arr))
        {branches}
        (unreachable))
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "v" $var) (result (list u8))
      (canon lift (core func $i "f") gc))
  )
  (instance $cal (instantiate $Callee))
  (alias export $cal "f" (func $cf))
  (core func $lf (canon lower (func $cf) gc))
  (core module $caller_m
    (type $u8_arr (array i8))
    (rec
      (type $v (sub (struct (field i8))))
      {var_subtypes}
    )
    (import "" "f" (func $f (param (ref $v)) (result (ref $u8_arr))))
    (func (export "run") (param i32) (result i32)
      (local $arr (ref $u8_arr))
      (local.set $arr
        (call $f
          (struct.new $vc69
            (i32.const 69)
            (array.new_fixed $u8_arr 3 (i32.const 11) (i32.const 22) (local.get 0)))))
      (i32.add
        (i32.mul (array.len (local.get $arr)) (i32.const 100))
        (array.get_u $u8_arr (local.get $arr) (i32.const 2))))
  )
  (core instance $ci (instantiate $caller_m (with "" (instance (export "f" (func $lf))))))
  (func (export "run") (param "x" u8) (result u32)
    (canon lift (core func $ci "run") gc))
)
"#
    );

    for collector in [
        wasmtime::Collector::DeferredReferenceCounting,
        wasmtime::Collector::Copying,
    ] {
        let mut cfg = config();
        cfg.collector(collector);
        cfg.wasm_gc(true);
        cfg.wasm_function_references(true);
        cfg.wasm_component_model_gc(true);
        cfg.wasm_component_model_gc_zero_copy(false);
        let engine = Engine::new(&cfg)?;
        let parsed = Component::new(&engine, &component)?;
        let linker = Linker::new(&engine);
        let mut store = Store::new(&engine, ());
        let instance = linker.instantiate(&mut store, &parsed)?;
        let run = instance.get_typed_func::<(u8,), (u32,)>(&mut store, "run")?;
        assert_eq!(run.call(&mut store, (42,))?, (342,));
    }
    Ok(())
}

#[test]
fn compact_utf16_gc_string_transcode_and_non_canonical_trap() -> Result<()> {
    let component = r#"
(component
  (component $Callee
    (core module $m
      (type $utf8 (array i8))
      (func (export "echo-utf8") (param (ref $utf8)) (result (ref $utf8))
        (local.get 0))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-utf8") (param "s" string) (result string)
      (canon lift (core func $i "echo-utf8") string-encoding=utf8 gc))
  )
  (instance $cal (instantiate $Callee))
  (alias export $cal "echo-utf8" (func $cf))
  (core func $lf (canon lower (func $cf) string-encoding=latin1+utf16 gc))
  (core module $caller_m
    (type $i8_canon (array i8))
    (type $i16_canon (array i16))
    (type $bad_mut (array (mut i8)))
    (import "" "echo" (func $echo (param (ref array)) (result (ref array))))
    (func (export "test-surrogate") (result i32)
      (local $in (ref $i16_canon))
      (local $out (ref array))
      ;; "A\u{10000}" -> U+0041, 0xD800, 0xDC00
      (local.set $in
        (array.new_fixed $i16_canon 3 (i32.const 0x41) (i32.const 0xd800) (i32.const 0xdc00)))
      (local.set $out (call $echo (local.get $in)))
      (if (i32.eqz (ref.test (ref $i16_canon) (local.get $out)))
        (then (return (i32.const 1))))
      (if (i32.ne (array.len (local.get $out)) (i32.const 3))
        (then (return (i32.const 2))))
      (array.get_u $i16_canon (ref.cast (ref $i16_canon) (local.get $out)) (i32.const 2)))
    (func (export "test-bad-type") (result i32)
      (drop (call $echo (array.new_fixed $bad_mut 1 (i32.const 65))))
      (i32.const 0))
  )
  (core instance $ci (instantiate $caller_m (with "" (instance (export "echo" (func $lf))))))
  (func (export "test-surrogate") (result u32)
    (canon lift (core func $ci "test-surrogate") gc))
  (func (export "test-bad-type") (result u32)
    (canon lift (core func $ci "test-bad-type") gc))
)
"#;

    let mut cfg = config();
    cfg.wasm_gc(true);
    cfg.wasm_function_references(true);
    cfg.wasm_component_model_gc(true);
    let engine = Engine::new(&cfg)?;
    let parsed = Component::new(&engine, component)?;
    let linker = Linker::new(&engine);
    let mut store = Store::new(&engine, ());
    let instance = linker.instantiate(&mut store, &parsed)?;

    let ok = instance.get_typed_func::<(), (u32,)>(&mut store, "test-surrogate")?;
    assert_eq!(ok.call(&mut store, ())?, (0xdc00,));

    let bad = instance.get_typed_func::<(), (u32,)>(&mut store, "test-bad-type")?;
    let err = bad
        .call(&mut store, ())
        .expect_err("non-canonical mutable array must trap for compact-utf16 string");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("string") || msg.contains("singleton-rec-group") || msg.contains("array"),
        "unexpected error message: {msg}"
    );
    Ok(())
}
