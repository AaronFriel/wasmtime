;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; Tests for component model `option<T>` under the GC data model:
;; - `option<u32>`, packed `option<u8>`, `option<string>`, nested `option<option<s32>>`, `option<record>`
;; - inside `list<option<u32>>`
;; - GC <-> GC, Linear <-> GC, GC <-> Linear

(component
  (type $rec' (record (field "x" s16) (field "y" string)))
  (export $rec "rec" (type $rec'))

  (component $GcCallee
    (import "rec" (type $r (eq $rec)))
    (core module $m
      (type $u8 (array i8))
      (type $rec (struct (field i16) (field (ref $u8))))
      (rec
        (type $o32 (sub (struct (field i8))))
        (type $o32_0 (sub final $o32 (struct (field i8))))
        (type $o32_1 (sub final $o32 (struct (field i8) (field i32))))
      )
      (rec
        (type $ou8 (sub (struct (field i8))))
        (type $ou8_0 (sub final $ou8 (struct (field i8))))
        (type $ou8_1 (sub final $ou8 (struct (field i8) (field i8))))
      )
      (rec
        (type $ostr (sub (struct (field i8))))
        (type $ostr_0 (sub final $ostr (struct (field i8))))
        (type $ostr_1 (sub final $ostr (struct (field i8) (field (ref $u8)))))
      )
      (rec
        (type $orec (sub (struct (field i8))))
        (type $orec_0 (sub final $orec (struct (field i8))))
        (type $orec_1 (sub final $orec (struct (field i8) (field (ref $rec)))))
      )
      (type $arr_o32 (array (ref $o32)))

      (func (export "echo-u32") (param (ref $o32)) (result (ref $o32)) local.get 0)
      (func (export "echo-u8") (param (ref $ou8)) (result (ref $ou8)) local.get 0)
      (func (export "echo-str") (param (ref $ostr)) (result (ref $ostr)) local.get 0)
      (func (export "echo-rec") (param (ref $orec)) (result (ref $orec)) local.get 0)
      (func (export "echo-list") (param (ref $arr_o32)) (result (ref $arr_o32)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-u32") (param "v" (option u32)) (result (option u32))
      (canon lift (core func $i "echo-u32") gc))
    (func (export "echo-u8") (param "v" (option u8)) (result (option u8))
      (canon lift (core func $i "echo-u8") gc))
    (func (export "echo-str") (param "v" (option string)) (result (option string))
      (canon lift (core func $i "echo-str") string-encoding=utf8 gc))
    (func (export "echo-rec") (param "v" (option $r)) (result (option $r))
      (canon lift (core func $i "echo-rec") string-encoding=utf8 gc))
    (func (export "echo-list") (param "v" (list (option u32))) (result (list (option u32)))
      (canon lift (core func $i "echo-list") gc))
  )

  (component $LinCallee
    (core module $m
      (memory (export "mem") 1)
      (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 1024))
      (func (export "echo-u32") (param i32 i32) (result i32)
        (i32.store (i32.const 64) (local.get 0))
        (i32.store offset=4 (i32.const 64) (local.get 1))
        (i32.const 64))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-u32") (param "v" (option u32)) (result (option u32))
      (canon lift (core func $i "echo-u32") (memory (core memory $i "mem")) (realloc (core func $i "realloc"))))
  )

  (instance $gc (instantiate $GcCallee (with "rec" (type $rec))))
  (instance $lin (instantiate $LinCallee))
  (alias export $gc "echo-u32" (func $gc_u32))
  (alias export $gc "echo-u8" (func $gc_u8))
  (alias export $gc "echo-str" (func $gc_str))
  (alias export $gc "echo-rec" (func $gc_rec))
  (alias export $gc "echo-list" (func $gc_list))
  (alias export $lin "echo-u32" (func $lin_u32))

  (core type $u8 (array i8))
  (core type $rec (struct (field i16) (field (ref $u8))))
  (core rec
    (type $o32 (sub (struct (field i8))))
    (type $o32_0 (sub final $o32 (struct (field i8))))
    (type $o32_1 (sub final $o32 (struct (field i8) (field i32))))
  )
  (core rec
    (type $ou8 (sub (struct (field i8))))
    (type $ou8_0 (sub final $ou8 (struct (field i8))))
    (type $ou8_1 (sub final $ou8 (struct (field i8) (field i8))))
  )
  (core rec
    (type $ostr (sub (struct (field i8))))
    (type $ostr_0 (sub final $ostr (struct (field i8))))
    (type $ostr_1 (sub final $ostr (struct (field i8) (field (ref $u8)))))
  )
  (core rec
    (type $orec (sub (struct (field i8))))
    (type $orec_0 (sub final $orec (struct (field i8))))
    (type $orec_1 (sub final $orec (struct (field i8) (field (ref $rec)))))
  )
  (core type $arr_o32 (array (ref $o32)))

  (core type $sig_u32 (func (param (ref $o32)) (result (ref $o32))))
  (core type $sig_u8 (func (param (ref $ou8)) (result (ref $ou8))))
  (core type $sig_str (func (param (ref $ostr)) (result (ref $ostr))))
  (core type $sig_rec (func (param (ref $orec)) (result (ref $orec))))
  (core type $sig_list (func (param (ref $arr_o32)) (result (ref $arr_o32))))

  (core func $l_gc_u32 (canon lower (func $gc_u32) gc (core-type $sig_u32)))
  (core func $l_lin_u32 (canon lower (func $lin_u32) gc (core-type $sig_u32)))
  (core func $l_gc_u8 (canon lower (func $gc_u8) gc (core-type $sig_u8)))
  (core func $l_gc_str (canon lower (func $gc_str) string-encoding=utf8 gc (core-type $sig_str)))
  (core func $l_gc_rec (canon lower (func $gc_rec) string-encoding=utf8 gc (core-type $sig_rec)))
  (core func $l_gc_list (canon lower (func $gc_list) gc (core-type $sig_list)))

  (core module $lmem
    (memory (export "mem") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 0)))
  (core instance $lm (instantiate $lmem))
  (core func $l_gc_from_lin (canon lower (func $gc_u32) (memory (core memory $lm "mem")) (realloc (core func $lm "realloc"))))

  (core module $m
    (type $u8 (array i8))
    (type $rec (struct (field i16) (field (ref $u8))))
    (rec
      (type $o32 (sub (struct (field i8))))
      (type $o32_0 (sub final $o32 (struct (field i8))))
      (type $o32_1 (sub final $o32 (struct (field i8) (field i32))))
    )
    (rec
      (type $ou8 (sub (struct (field i8))))
      (type $ou8_0 (sub final $ou8 (struct (field i8))))
      (type $ou8_1 (sub final $ou8 (struct (field i8) (field i8))))
    )
    (rec
      (type $ostr (sub (struct (field i8))))
      (type $ostr_0 (sub final $ostr (struct (field i8))))
      (type $ostr_1 (sub final $ostr (struct (field i8) (field (ref $u8)))))
    )
    (rec
      (type $orec (sub (struct (field i8))))
      (type $orec_0 (sub final $orec (struct (field i8))))
      (type $orec_1 (sub final $orec (struct (field i8) (field (ref $rec)))))
    )
    (type $arr_o32 (array (ref $o32)))

    (import "" "gc_u32" (func $gc_u32 (param (ref $o32)) (result (ref $o32))))
    (import "" "lin_u32" (func $lin_u32 (param (ref $o32)) (result (ref $o32))))
    (import "" "gc_u8" (func $gc_u8 (param (ref $ou8)) (result (ref $ou8))))
    (import "" "gc_str" (func $gc_str (param (ref $ostr)) (result (ref $ostr))))
    (import "" "gc_rec" (func $gc_rec (param (ref $orec)) (result (ref $orec))))
    (import "" "gc_list" (func $gc_list (param (ref $arr_o32)) (result (ref $arr_o32))))
    (import "" "gc_from_lin" (func $gc_from_lin (param i32 i32 i32)))
    (import "" "mem" (memory 1))

    (func (export "test-all") (result i32)
      (local $o32_out (ref $o32))
      (local $ou8_out (ref $ou8))
      (local $ostr_out (ref $ostr))
      (local $orec_out (ref $orec))
      (local $arr_out (ref $arr_o32))

      ;; None -> Lin -> GC
      (local.set $o32_out (call $lin_u32 (call $gc_u32 (struct.new $o32_0 (i32.const 0)))))
      (if (i32.ne (struct.get_u $o32 0 (local.get $o32_out)) (i32.const 0)) (then (unreachable)))

      ;; Some(1234) -> GC -> Lin -> GC
      (local.set $o32_out (call $lin_u32 (call $gc_u32 (struct.new $o32_1 (i32.const 1) (i32.const 1234)))))
      (if (i32.ne (struct.get $o32_1 1 (ref.cast (ref $o32_1) (local.get $o32_out))) (i32.const 1234)) (then (unreachable)))

      ;; Packed u8(250)
      (local.set $ou8_out (call $gc_u8 (struct.new $ou8_1 (i32.const 1) (i32.const 250))))
      (if (i32.ne (struct.get_u $ou8_1 1 (ref.cast (ref $ou8_1) (local.get $ou8_out))) (i32.const 250)) (then (unreachable)))

      ;; option<string>
      (local.set $ostr_out
        (call $gc_str
          (struct.new $ostr_1 (i32.const 1) (array.new_fixed $u8 2 (i32.const 0x68) (i32.const 0x69)))))
      (if (i32.ne (array.get_u $u8 (struct.get $ostr_1 1 (ref.cast (ref $ostr_1) (local.get $ostr_out))) (i32.const 1)) (i32.const 0x69))
        (then (unreachable)))

      ;; option<record>
      (local.set $orec_out
        (call $gc_rec
          (struct.new $orec_1
            (i32.const 1)
            (struct.new $rec (i32.const -5) (array.new_fixed $u8 1 (i32.const 0x7a))))))
      (if (i32.ne
            (struct.get_s $rec 0 (struct.get $orec_1 1 (ref.cast (ref $orec_1) (local.get $orec_out))))
            (i32.const -5))
        (then (unreachable)))

      ;; list<option<u32>>
      (local.set $arr_out
        (call $gc_list
          (array.new_fixed $arr_o32 2
            (struct.new $o32_0 (i32.const 0))
            (struct.new $o32_1 (i32.const 1) (i32.const 77)))))
      (if (i32.ne (struct.get $o32_1 1 (ref.cast (ref $o32_1) (array.get $arr_o32 (local.get $arr_out) (i32.const 1)))) (i32.const 77))
        (then (unreachable)))

      ;; Linear caller -> GC callee Some(88)
      (call $gc_from_lin (i32.const 1) (i32.const 88) (i32.const 256))
      (i32.load (i32.const 260)))
  )

  (core instance $mi (instantiate $m
    (with "" (instance
      (export "gc_u32" (func $l_gc_u32))
      (export "lin_u32" (func $l_lin_u32))
      (export "gc_u8" (func $l_gc_u8))
      (export "gc_str" (func $l_gc_str))
      (export "gc_rec" (func $l_gc_rec))
      (export "gc_list" (func $l_gc_list))
      (export "gc_from_lin" (func $l_gc_from_lin))
      (export "mem" (memory $lm "mem"))))))
  (func (export "test-all") (result s32) (canon lift (core func $mi "test-all") gc))
)
(assert_return (invoke "test-all") (s32.const 88))
