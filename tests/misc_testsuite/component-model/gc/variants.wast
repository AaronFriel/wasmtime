;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; Tests for component model `variant` under the GC data model:
;; - payload-free `variant` (scalar `i32` on stack, packed `i8` in structs/arrays)
;; - payload-bearing `variant` (`rec` group `[base, case_0, ...]` subtyping)
;; - GC <-> GC, Linear <-> GC, GC <-> Linear
;; - invalid discriminant and forged case subtype (`ref.cast`) traps

;; 1. Payload-free variant (top-level & packed in record), plus invalid discriminant trap.
(component
  (type $color' (variant (case "red") (case "green") (case "blue")))
  (export $color "color" (type $color'))

  (component $Callee
    (import "color" (type $c (eq $color)))
    (type $b' (record (field "c" $c) (field "v" u32)))
    (export $b "b" (type $b'))
    (core module $m
      (func (export "echo-color") (param i32) (result i32) local.get 0)
      (func (export "echo-box") (param i32 i32) (result i32 i32)
        local.get 0
        local.get 1)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-color") (param "c" $c) (result $c)
      (canon lift (core func $i "echo-color") gc))
    (func (export "echo-box") (param "b" $b) (result $b)
      (canon lift (core func $i "echo-box") gc))
  )

  (instance $cal (instantiate $Callee (with "color" (type $color))))
  (alias export $cal "echo-color" (func $echo_color))
  (alias export $cal "echo-box" (func $echo_box))

  (core type $sig_color (func (param i32) (result i32)))
  (core type $sig_box (func (param i32 i32) (result i32 i32)))
  (core func $l_color (canon lower (func $echo_color) gc (core-type $sig_color)))
  (core func $l_box (canon lower (func $echo_box) gc (core-type $sig_box)))

  ;; Packed i8 inside list<color>
  (component $ListCallee
    (import "color" (type $c (eq $color)))
    (core module $m
      (type $arr (array i8))
      (func (export "echo-list") (param (ref $arr)) (result (ref $arr)) local.get 0))
    (core instance $i (instantiate $m))
    (func (export "echo-list") (param "xs" (list $c)) (result (list $c))
      (canon lift (core func $i "echo-list") gc))
  )
  (instance $lc (instantiate $ListCallee (with "color" (type $color))))
  (alias export $lc "echo-list" (func $echo_list))
  (core type $arr_i8 (array i8))
  (core type $sig_list (func (param (ref $arr_i8)) (result (ref $arr_i8))))
  (core func $l_list (canon lower (func $echo_list) gc (core-type $sig_list)))

  (core module $m
    (type $arr_i8 (array i8))
    (import "" "color" (func $color (param i32) (result i32)))
    (import "" "box" (func $box (param i32 i32) (result i32 i32)))
    (import "" "list" (func $list (param (ref $arr_i8)) (result (ref $arr_i8))))

    (func (export "test-ok") (result i32)
      (local $xs (ref $arr_i8))
      (if (i32.ne (call $color (i32.const 2)) (i32.const 2)) (then (unreachable)))
      (call $box (i32.const 1) (i32.const 42))
      (if (i32.ne (i32.const 42)) (then (unreachable)))
      (if (i32.ne (i32.const 1)) (then (unreachable)))
      (local.set $xs (call $list (array.new_fixed $arr_i8 3 (i32.const 0) (i32.const 1) (i32.const 2))))
      (array.get_u $arr_i8 (local.get $xs) (i32.const 2)))

    (func (export "bad-disc") (result i32)
      (call $color (i32.const 3)))
  )
  (core instance $mi (instantiate $m
    (with "" (instance
      (export "color" (func $l_color))
      (export "box" (func $l_box))
      (export "list" (func $l_list))))))
  (func (export "test-ok") (result s32) (canon lift (core func $mi "test-ok") gc))
  (func (export "bad-disc") (result s32) (canon lift (core func $mi "bad-disc") gc))
)
(assert_return (invoke "test-ok") (s32.const 2))
(assert_trap (invoke "bad-disc") "invalid variant discriminant")

;; 2. Payload-bearing variant GC <-> GC and Linear <-> GC <-> Linear.
(component
  (type $val' (variant (case "empty") (case "num" s32) (case "text" string) (case "byte" u8)))
  (export $val "val" (type $val'))

  (component $GcCallee
    (import "val" (type $v (eq $val)))
    (core module $m
      (type $u8 (array i8))
      (rec
        (type $v (sub (struct (field i8))))
        (type $v0 (sub final $v (struct (field i8))))
        (type $v1 (sub final $v (struct (field i8) (field i32))))
        (type $v2 (sub final $v (struct (field i8) (field (ref $u8)))))
        (type $v3 (sub final $v (struct (field i8) (field i8))))
      )
      (func (export "echo") (param (ref $v)) (result (ref $v))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo") (param "v" $v) (result $v)
      (canon lift (core func $i "echo") string-encoding=utf8 gc))
  )

  (component $LinCallee
    (import "val" (type $v (eq $val)))
    (core module $m
      (memory (export "mem") 1)
      (global $bump (mut i32) (i32.const 1024))
      (func (export "realloc") (param i32 i32 i32 i32) (result i32)
        (local $p i32)
        (local.set $p (i32.and (i32.add (global.get $bump) (i32.sub (local.get 2) (i32.const 1))) (i32.xor (i32.sub (local.get 2) (i32.const 1)) (i32.const -1))))
        (global.set $bump (i32.add (local.get $p) (local.get 3)))
        (local.get $p))
      (func (export "echo") (param i32 i32 i32) (result i32)
        (i32.store (i32.const 64) (local.get 0))
        (i32.store offset=4 (i32.const 64) (local.get 1))
        (i32.store offset=8 (i32.const 64) (local.get 2))
        (i32.const 64))
    )
    (core instance $i (instantiate $m))
    (func (export "echo") (param "v" $v) (result $v)
      (canon lift (core func $i "echo") (memory (core memory $i "mem")) (realloc (core func $i "realloc")) string-encoding=utf8))
  )

  (instance $gc (instantiate $GcCallee (with "val" (type $val))))
  (instance $lin (instantiate $LinCallee (with "val" (type $val))))
  (alias export $gc "echo" (func $gc_echo))
  (alias export $lin "echo" (func $lin_echo))

  (core type $u8 (array i8))
  (core rec
    (type $v (sub (struct (field i8))))
    (type $v0 (sub final $v (struct (field i8))))
    (type $v1 (sub final $v (struct (field i8) (field i32))))
    (type $v2 (sub final $v (struct (field i8) (field (ref $u8)))))
    (type $v3 (sub final $v (struct (field i8) (field i8))))
  )
  (core type $sig (func (param (ref $v)) (result (ref $v))))
  (core func $l_gc (canon lower (func $gc_echo) string-encoding=utf8 gc (core-type $sig)))
  (core func $l_lin (canon lower (func $lin_echo) string-encoding=utf8 gc (core-type $sig)))

  (core module $lmem
    (memory (export "mem") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 1024)))
  (core instance $lm (instantiate $lmem))
  (core func $l_gc_from_lin (canon lower (func $gc_echo) (memory (core memory $lm "mem")) (realloc (core func $lm "realloc")) string-encoding=utf8))

  (core module $m
    (type $u8 (array i8))
    (rec
      (type $v (sub (struct (field i8))))
      (type $v0 (sub final $v (struct (field i8))))
      (type $v1 (sub final $v (struct (field i8) (field i32))))
      (type $v2 (sub final $v (struct (field i8) (field (ref $u8)))))
      (type $v3 (sub final $v (struct (field i8) (field i8))))
    )
    (import "" "gc" (func $gc (param (ref $v)) (result (ref $v))))
    (import "" "lin" (func $lin (param (ref $v)) (result (ref $v))))
    (import "" "gc_lin" (func $gc_lin (param i32 i32 i32 i32)))
    (import "" "mem" (memory 1))

    (func (export "test-gc-and-lin") (result i32)
      (local $out (ref $v))
      (local $s (ref $u8))
      ;; Case 0: empty
      (local.set $out (call $gc (struct.new $v0 (i32.const 0))))
      (if (i32.ne (struct.get_u $v 0 (local.get $out)) (i32.const 0)) (then (unreachable)))
      (drop (ref.cast (ref $v0) (local.get $out)))

      ;; Case 1: num(-77) -> GC -> Lin -> GC
      (local.set $out (call $lin (call $gc (struct.new $v1 (i32.const 1) (i32.const -77)))))
      (if (i32.ne (struct.get $v1 1 (ref.cast (ref $v1) (local.get $out))) (i32.const -77))
        (then (unreachable)))

      ;; Case 2: text("ok") -> Lin -> GC
      (local.set $out
        (call $lin
          (struct.new $v2
            (i32.const 2)
            (array.new_fixed $u8 2 (i32.const 0x6f) (i32.const 0x6b)))))
      (local.set $s (struct.get $v2 1 (ref.cast (ref $v2) (local.get $out))))
      (if (i32.ne (array.len (local.get $s)) (i32.const 2)) (then (unreachable)))
      (if (i32.ne (array.get_u $u8 (local.get $s) (i32.const 1)) (i32.const 0x6b)) (then (unreachable)))

      ;; Case 3: byte(200) GC<->GC
      (local.set $out (call $gc (struct.new $v3 (i32.const 3) (i32.const 200))))
      (if (i32.ne (struct.get_u $v3 1 (ref.cast (ref $v3) (local.get $out))) (i32.const 200))
        (then (unreachable)))

      ;; Linear caller -> GC callee
      (call $gc_lin (i32.const 1) (i32.const 99) (i32.const 0) (i32.const 2048))
      (if (i32.ne (i32.load (i32.const 2048)) (i32.const 1)) (then (unreachable)))
      (i32.load (i32.const 2052)))
  )
  (core instance $mi (instantiate $m
    (with "" (instance
      (export "gc" (func $l_gc))
      (export "lin" (func $l_lin))
      (export "gc_lin" (func $l_gc_from_lin))
      (export "mem" (memory $lm "mem"))))))
  (func (export "test-gc-and-lin") (result s32) (canon lift (core func $mi "test-gc-and-lin") gc))
)
(assert_return (invoke "test-gc-and-lin") (s32.const 99))

;; 3. Payload-bearing variant trap on mismatched subtype / forged base discriminant.
(component
  (type $v' (variant (case "a") (case "b" u32)))
  (export $v "v" (type $v'))
  (component $Callee
    (import "v" (type $vt (eq $v)))
    (core module $m
      (rec
        (type $base (sub (struct (field i8))))
        (type $c0 (sub final $base (struct (field i8))))
        (type $c1 (sub final $base (struct (field i8) (field i32))))
      )
      (func (export "take") (param (ref $base)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take") (param "v" $vt) (result s32)
      (canon lift (core func $i "take") gc))
  )
  (instance $c (instantiate $Callee (with "v" (type $v))))
  (alias export $c "take" (func $take))
  (core rec
    (type $base (sub (struct (field i8))))
    (type $c0 (sub final $base (struct (field i8))))
    (type $c1 (sub final $base (struct (field i8) (field i32))))
  )
  (core type $sig (func (param (ref $base)) (result i32)))
  (core func $l (canon lower (func $take) gc (core-type $sig)))
  (core module $m
    (rec
      (type $base (sub (struct (field i8))))
      (type $c0 (sub final $base (struct (field i8))))
      (type $c1 (sub final $base (struct (field i8) (field i32))))
    )
    (import "" "take" (func $take (param (ref $base)) (result i32)))
    (func (export "mismatched-case") (result i32)
      ;; Discriminant says case 0, runtime struct is $c1! Must fail ref.cast!
      (call $take (struct.new $c1 (i32.const 0) (i32.const 7)))))
  (core instance $mi (instantiate $m (with "" (instance (export "take" (func $l))))))
  (func (export "mismatched-case") (result s32) (canon lift (core func $mi "mismatched-case") gc))
)
(assert_trap (invoke "mismatched-case") "cast failure")
