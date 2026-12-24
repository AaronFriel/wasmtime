;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; Tests for component model `result` types under the GC data model:
;; - payload-free `result` (base struct and two case subtypes)
;; - `result<u32>` (ok payload, unit err)
;; - `result<_, string>` (unit ok, err payload)
;; - `result<u32, string>` (both payloads, GC <-> GC and Linear <-> GC)
;; - invalid discriminant trap

(component
  (component $GcCallee
    (core module $m
      (type $u8 (array i8))
      (rec
        (type $r_unit (sub (struct (field i8))))
        (type $r_unit_0 (sub final $r_unit (struct (field i8))))
        (type $r_unit_1 (sub final $r_unit (struct (field i8)))))
      (type $arr_res0 (array (ref $r_unit)))
      (rec
        (type $r_ok (sub (struct (field i8))))
        (type $r_ok_0 (sub final $r_ok (struct (field i8) (field i32))))
        (type $r_ok_1 (sub final $r_ok (struct (field i8))))
      )
      (rec
        (type $r_err (sub (struct (field i8))))
        (type $r_err_0 (sub final $r_err (struct (field i8))))
        (type $r_err_1 (sub final $r_err (struct (field i8) (field (ref $u8)))))
      )
      (rec
        (type $r_both (sub (struct (field i8))))
        (type $r_both_0 (sub final $r_both (struct (field i8) (field i32))))
        (type $r_both_1 (sub final $r_both (struct (field i8) (field (ref $u8)))))
      )

      (func (export "echo-unit") (param (ref $r_unit)) (result (ref $r_unit)) local.get 0)
      (func (export "echo-unit-list") (param (ref $arr_res0)) (result (ref $arr_res0)) local.get 0)
      (func (export "echo-ok") (param (ref $r_ok)) (result (ref $r_ok)) local.get 0)
      (func (export "echo-err") (param (ref $r_err)) (result (ref $r_err)) local.get 0)
      (func (export "echo-both") (param (ref $r_both)) (result (ref $r_both)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-unit") (param "r" (result)) (result (result))
      (canon lift (core func $i "echo-unit") gc))
    (func (export "echo-unit-list") (param "xs" (list (result))) (result (list (result)))
      (canon lift (core func $i "echo-unit-list") gc))
    (func (export "echo-ok") (param "r" (result u32)) (result (result u32))
      (canon lift (core func $i "echo-ok") gc))
    (func (export "echo-err") (param "r" (result (error string))) (result (result (error string)))
      (canon lift (core func $i "echo-err") string-encoding=utf8 gc))
    (func (export "echo-both") (param "r" (result u32 (error string))) (result (result u32 (error string)))
      (canon lift (core func $i "echo-both") string-encoding=utf8 gc))
  )

  (component $LinCallee
    (core module $m
      (memory (export "mem") 1)
      (global $bump (mut i32) (i32.const 1024))
      (func (export "realloc") (param i32 i32 i32 i32) (result i32)
        (local $p i32)
        (local.set $p (i32.and (i32.add (global.get $bump) (i32.sub (local.get 2) (i32.const 1))) (i32.xor (i32.sub (local.get 2) (i32.const 1)) (i32.const -1))))
        (global.set $bump (i32.add (local.get $p) (local.get 3)))
        (local.get $p))
      (func (export "echo-both") (param i32 i32 i32) (result i32)
        (i32.store (i32.const 64) (local.get 0))
        (i32.store offset=4 (i32.const 64) (local.get 1))
        (i32.store offset=8 (i32.const 64) (local.get 2))
        (i32.const 64))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-both") (param "r" (result u32 (error string))) (result (result u32 (error string)))
      (canon lift (core func $i "echo-both") (memory (core memory $i "mem")) (realloc (core func $i "realloc")) string-encoding=utf8))
  )

  (instance $gc (instantiate $GcCallee))
  (instance $lin (instantiate $LinCallee))
  (alias export $gc "echo-unit" (func $gc_unit))
  (alias export $gc "echo-unit-list" (func $gc_unit_list))
  (alias export $gc "echo-ok" (func $gc_ok))
  (alias export $gc "echo-err" (func $gc_err))
  (alias export $gc "echo-both" (func $gc_both))
  (alias export $lin "echo-both" (func $lin_both))

  (core type $u8 (array i8))
  (core rec
    (type $r_unit (sub (struct (field i8))))
    (type $r_unit_0 (sub final $r_unit (struct (field i8))))
    (type $r_unit_1 (sub final $r_unit (struct (field i8)))))
  (core type $arr_res0 (array (ref $r_unit)))
  (core rec
    (type $r_ok (sub (struct (field i8))))
    (type $r_ok_0 (sub final $r_ok (struct (field i8) (field i32))))
    (type $r_ok_1 (sub final $r_ok (struct (field i8))))
  )
  (core rec
    (type $r_err (sub (struct (field i8))))
    (type $r_err_0 (sub final $r_err (struct (field i8))))
    (type $r_err_1 (sub final $r_err (struct (field i8) (field (ref $u8)))))
  )
  (core rec
    (type $r_both (sub (struct (field i8))))
    (type $r_both_0 (sub final $r_both (struct (field i8) (field i32))))
    (type $r_both_1 (sub final $r_both (struct (field i8) (field (ref $u8)))))
  )

  (core type $sig_unit (func (param (ref $r_unit)) (result (ref $r_unit))))
  (core type $sig_unit_list (func (param (ref $arr_res0)) (result (ref $arr_res0))))
  (core type $sig_ok (func (param (ref $r_ok)) (result (ref $r_ok))))
  (core type $sig_err (func (param (ref $r_err)) (result (ref $r_err))))
  (core type $sig_both (func (param (ref $r_both)) (result (ref $r_both))))

  (core func $l_unit (canon lower (func $gc_unit) gc (core-type $sig_unit)))
  (core func $l_unit_list (canon lower (func $gc_unit_list) gc (core-type $sig_unit_list)))
  (core func $l_ok (canon lower (func $gc_ok) gc (core-type $sig_ok)))
  (core func $l_err (canon lower (func $gc_err) string-encoding=utf8 gc (core-type $sig_err)))
  (core func $l_gc_both (canon lower (func $gc_both) string-encoding=utf8 gc (core-type $sig_both)))
  (core func $l_lin_both (canon lower (func $lin_both) string-encoding=utf8 gc (core-type $sig_both)))

  (core module $m
    (type $u8 (array i8))
    (rec
        (type $r_unit (sub (struct (field i8))))
        (type $r_unit_0 (sub final $r_unit (struct (field i8))))
        (type $r_unit_1 (sub final $r_unit (struct (field i8)))))
      (type $arr_res0 (array (ref $r_unit)))
    (rec
      (type $r_ok (sub (struct (field i8))))
      (type $r_ok_0 (sub final $r_ok (struct (field i8) (field i32))))
      (type $r_ok_1 (sub final $r_ok (struct (field i8))))
    )
    (rec
      (type $r_err (sub (struct (field i8))))
      (type $r_err_0 (sub final $r_err (struct (field i8))))
      (type $r_err_1 (sub final $r_err (struct (field i8) (field (ref $u8)))))
    )
    (rec
      (type $r_both (sub (struct (field i8))))
      (type $r_both_0 (sub final $r_both (struct (field i8) (field i32))))
      (type $r_both_1 (sub final $r_both (struct (field i8) (field (ref $u8)))))
    )

    (import "" "unit" (func $unit (param (ref $r_unit)) (result (ref $r_unit))))
    (import "" "unit_list" (func $unit_list (param (ref $arr_res0)) (result (ref $arr_res0))))
    (import "" "ok" (func $ok (param (ref $r_ok)) (result (ref $r_ok))))
    (import "" "err" (func $err (param (ref $r_err)) (result (ref $r_err))))
    (import "" "gc_both" (func $gc_both (param (ref $r_both)) (result (ref $r_both))))
    (import "" "lin_both" (func $lin_both (param (ref $r_both)) (result (ref $r_both))))

    (func (export "test-all") (result i32)
      (local $o1 (ref $r_ok))
      (local $o2 (ref $r_err))
      (local $o3 (ref $r_both))
      (local $ul (ref $arr_res0))
      (drop (ref.cast (ref $r_unit_0) (call $unit (struct.new $r_unit_0 (i32.const 0)))))
      (drop (ref.cast (ref $r_unit_1) (call $unit (struct.new $r_unit_1 (i32.const 1)))))
      (local.set $ul (call $unit_list (array.new_fixed $arr_res0 2
        (struct.new $r_unit_0 (i32.const 0)) (struct.new $r_unit_1 (i32.const 1)))))
      (drop (ref.cast (ref $r_unit_1) (array.get $arr_res0 (local.get $ul) (i32.const 1))))

      (local.set $o1 (call $ok (struct.new $r_ok_0 (i32.const 0) (i32.const 55))))
      (if (i32.ne (struct.get $r_ok_0 1 (ref.cast (ref $r_ok_0) (local.get $o1))) (i32.const 55)) (then (unreachable)))
      (local.set $o1 (call $ok (struct.new $r_ok_1 (i32.const 1))))
      (if (i32.ne (struct.get_u $r_ok 0 (local.get $o1)) (i32.const 1)) (then (unreachable)))

      (local.set $o2 (call $err (struct.new $r_err_0 (i32.const 0))))
      (if (i32.ne (struct.get_u $r_err 0 (local.get $o2)) (i32.const 0)) (then (unreachable)))
      (local.set $o2 (call $err (struct.new $r_err_1 (i32.const 1) (array.new_fixed $u8 1 (i32.const 0x21)))))
      (if (i32.ne (array.get_u $u8 (struct.get $r_err_1 1 (ref.cast (ref $r_err_1) (local.get $o2))) (i32.const 0)) (i32.const 0x21)) (then (unreachable)))

      ;; GC -> Linear -> GC both ok(17) and err("err")
      (local.set $o3 (call $lin_both (call $gc_both (struct.new $r_both_0 (i32.const 0) (i32.const 17)))))
      (if (i32.ne (struct.get $r_both_0 1 (ref.cast (ref $r_both_0) (local.get $o3))) (i32.const 17)) (then (unreachable)))
      (local.set $o3 (call $lin_both (struct.new $r_both_1 (i32.const 1) (array.new_fixed $u8 3 (i32.const 0x65) (i32.const 0x72) (i32.const 0x72)))))
      (array.get_u $u8 (struct.get $r_both_1 1 (ref.cast (ref $r_both_1) (local.get $o3))) (i32.const 0)))

    (func (export "bad-disc") (result i32)
      (drop (call $unit (struct.new $r_unit_0 (i32.const 2))))
      (i32.const 0))
  )

  (core instance $mi (instantiate $m
    (with "" (instance
      (export "unit" (func $l_unit))
      (export "unit_list" (func $l_unit_list))
      (export "ok" (func $l_ok))
      (export "err" (func $l_err))
      (export "gc_both" (func $l_gc_both))
      (export "lin_both" (func $l_lin_both))))))
  (func (export "test-all") (result s32) (canon lift (core func $mi "test-all") gc))
  (func (export "bad-disc") (result s32) (canon lift (core func $mi "bad-disc") gc))
)
(assert_return (invoke "test-all") (s32.const 0x65))
(assert_trap (invoke "bad-disc") "invalid variant discriminant")
