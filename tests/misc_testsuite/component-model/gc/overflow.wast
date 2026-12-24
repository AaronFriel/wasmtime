;;! component_model_gc = true
;;! gc = true

;; Tests for `#773` flat param/result overflow structs under GC ABI (`Slice E`):
;; - `<= 16` flat values stay flattened on the Wasm stack.
;; - `> 16` flat params box into a single `(ref $params_struct)` parameter with
;;   one field per component parameter (`gc_storage_type(param_i)`).
;; - `> 16` flat results box directly into `gc_storage_type(result)`.

;; 1. Exactly 16 flat tuple results stay unboxed; 17 flat params box into `$params`,
;;    and 17 flat record results box into `$r17`.
(component
  (type $r16 (record
    (field "f0" u32) (field "f1" u32) (field "f2" u32) (field "f3" u32)
    (field "f4" u32) (field "f5" u32) (field "f6" u32) (field "f7" u32)
    (field "f8" u32) (field "f9" u32) (field "f10" u32) (field "f11" u32)
    (field "f12" u32) (field "f13" u32) (field "f14" u32) (field "f15" u32)))
  (type $r17 (record
    (field "f0" u32) (field "f1" u32) (field "f2" u32) (field "f3" u32)
    (field "f4" u32) (field "f5" u32) (field "f6" u32) (field "f7" u32)
    (field "f8" u32) (field "f9" u32) (field "f10" u32) (field "f11" u32)
    (field "f12" u32) (field "f13" u32) (field "f14" u32) (field "f15" u32)
    (field "f16" u16)))

  (component $Callee
    (import "r16" (type $t16 (eq $r16)))
    (import "r17" (type $t17 (eq $r17)))
    (core module $m
      ;; When `(param "r" $t16) (param "extra" u16)` overflows 16 -> 17,
      ;; `$params` has 2 fields: `(field (ref $s16)) (field i16)`!
      (type $s16 (struct
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)))
      (type $params2 (struct (field (ref $s16)) (field i16)))
      (type $s17 (struct
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i16)))
      (type $params1 (struct (field (ref $s17))))

      (func (export "flat16") (param $p (ref $params1))
        (result i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)
        (local $r (ref $s17))
        (local.set $r (struct.get $params1 0 (local.get $p)))
        (struct.get $s17 0 (local.get $r))
        (struct.get $s17 1 (local.get $r))
        (struct.get $s17 2 (local.get $r))
        (struct.get $s17 3 (local.get $r))
        (struct.get $s17 4 (local.get $r))
        (struct.get $s17 5 (local.get $r))
        (struct.get $s17 6 (local.get $r))
        (struct.get $s17 7 (local.get $r))
        (struct.get $s17 8 (local.get $r))
        (struct.get $s17 9 (local.get $r))
        (struct.get $s17 10 (local.get $r))
        (struct.get $s17 11 (local.get $r))
        (struct.get $s17 12 (local.get $r))
        (struct.get $s17 13 (local.get $r))
        (struct.get $s17 14 (local.get $r))
        (struct.get $s17 15 (local.get $r)))

      (func (export "overflow17") (param $p (ref $params2)) (result (ref $s17))
        (local $r (ref $s16))
        (local.set $r (struct.get $params2 0 (local.get $p)))
        (struct.new $s17
          (struct.get $s16 0 (local.get $r))
          (struct.get $s16 1 (local.get $r))
          (struct.get $s16 2 (local.get $r))
          (struct.get $s16 3 (local.get $r))
          (struct.get $s16 4 (local.get $r))
          (struct.get $s16 5 (local.get $r))
          (struct.get $s16 6 (local.get $r))
          (struct.get $s16 7 (local.get $r))
          (struct.get $s16 8 (local.get $r))
          (struct.get $s16 9 (local.get $r))
          (struct.get $s16 10 (local.get $r))
          (struct.get $s16 11 (local.get $r))
          (struct.get $s16 12 (local.get $r))
          (struct.get $s16 13 (local.get $r))
          (struct.get $s16 14 (local.get $r))
          (struct.get $s16 15 (local.get $r))
          (struct.get_u $params2 1 (local.get $p))))
    )
    (core instance $i (instantiate $m))
    (func (export "flat16") (param "r" $t17) (result $t16)
      (canon lift (core func $i "flat16") gc))
    (func (export "overflow17") (param "r" $t16) (param "extra" u16) (result $t17)
      (canon lift (core func $i "overflow17") gc))
  )
  (instance $c (instantiate $Callee (with "r16" (type $r16)) (with "r17" (type $r17))))
  (alias export $c "flat16" (func $flat16))
  (alias export $c "overflow17" (func $overflow17))

  (core func $l_flat16 (canon lower (func $flat16) gc))
  (core func $l_overflow17 (canon lower (func $overflow17) gc))

  (core module $m
    (type $s16 (struct
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)))
    (type $params2 (struct (field (ref $s16)) (field i16)))
    (type $s17 (struct
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i16)))
    (type $params1 (struct (field (ref $s17))))

    (import "" "flat16" (func $flat16 (param (ref $params1))
      (result i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
    (import "" "overflow17" (func $overflow17 (param (ref $params2)) (result (ref $s17))))

    (func (export "test-overflow") (param $last i32) (result i32)
      (local $s (ref $s17))
      (local $0 i32) (local $1 i32) (local $2 i32) (local $3 i32)
      (local $4 i32) (local $5 i32) (local $6 i32) (local $7 i32)
      (local $8 i32) (local $9 i32) (local $10 i32) (local $11 i32)
      (local $12 i32) (local $13 i32) (local $14 i32) (local $15 i32)
      (local.set $s
        (call $overflow17
          (struct.new $params2
            (struct.new $s16
              (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 4)
              (i32.const 5) (i32.const 6) (i32.const 7) (i32.const 8)
              (i32.const 9) (i32.const 10) (i32.const 11) (i32.const 12)
              (i32.const 13) (i32.const 14) (i32.const 15) (i32.const 16))
            (local.get $last))))
      (call $flat16 (struct.new $params1 (local.get $s)))
      local.set $15 local.set $14 local.set $13 local.set $12
      local.set $11 local.set $10 local.set $9 local.set $8
      local.set $7 local.set $6 local.set $5 local.set $4
      local.set $3 local.set $2 local.set $1 local.set $0
      (i32.add
        (i32.add (local.get $0) (local.get $15))
        (struct.get_u $s17 16 (local.get $s))))
  )
  (core instance $i (instantiate $m
    (with "" (instance (export "flat16" (func $l_flat16)) (export "overflow17" (func $l_overflow17))))))

  (func (export "test-overflow") (param "last" u32) (result u32)
    (canon lift (core func $i "test-overflow") gc))
)

(assert_return (invoke "test-overflow" (u32.const 1000)) (u32.const 1017))

;; 2. LinearMemory <-> GC overflow (17 separate params -> boxed `$params`, boxed `$r17` -> retptr).
(component
  (type $r17 (record
    (field "f0" u32) (field "f1" u32) (field "f2" u32) (field "f3" u32)
    (field "f4" u32) (field "f5" u32) (field "f6" u32) (field "f7" u32)
    (field "f8" u32) (field "f9" u32) (field "f10" u32) (field "f11" u32)
    (field "f12" u32) (field "f13" u32) (field "f14" u32) (field "f15" u32)
    (field "f16" u32)))

  (component $GcCallee
    (import "r17" (type $t17 (eq $r17)))
    (core module $m
      (type $s17 (struct
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32) (field i32) (field i32) (field i32)
        (field i32)))
      (type $params1 (struct (field (ref $s17))))
      (func (export "id17") (param (ref $params1)) (result (ref $s17))
        (struct.get $params1 0 (local.get 0)))
    )
    (core instance $i (instantiate $m))
    (func (export "id17") (param "r" $t17) (result $t17)
      (canon lift (core func $i "id17") gc))
  )
  (instance $gc (instantiate $GcCallee (with "r17" (type $r17))))
  (alias export $gc "id17" (func $id17))

  (core module $mem (memory (export "m") 1))
  (core instance $mem_inst (instantiate $mem))
  (core func $l (canon lower (func $id17) (memory (core memory $mem_inst "m"))))

  (core module $m
    (import "mem" "m" (memory 1))
    (import "" "id17" (func $id17 (param i32 i32)))
    (func (export "lin-roundtrip") (param $a i32) (param $b i32) (result i32)
      ;; write 17 u32s at offset 0..68, retptr at offset 256
      (i32.store (i32.const 0) (local.get $a))
      (i32.store (i32.const 64) (local.get $b))
      (call $id17 (i32.const 0) (i32.const 256))
      (i32.add
        (i32.load (i32.const 256))
        (i32.load (i32.const 320))))
  )
  (core instance $i (instantiate $m
    (with "mem" (instance (export "m" (memory $mem_inst "m"))))
    (with "" (instance (export "id17" (func $l))))))
  (func (export "lin-roundtrip") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "lin-roundtrip") gc))
)

(assert_return (invoke "lin-roundtrip" (u32.const 77) (u32.const 88)) (u32.const 165))

;; 3. GC caller -> Linear callee with >16 params and >16-field return.
(component
  (type $r17' (record
    (field "f0" u32) (field "f1" u32) (field "f2" u32) (field "f3" u32)
    (field "f4" u32) (field "f5" u32) (field "f6" u32) (field "f7" u32)
    (field "f8" u32) (field "f9" u32) (field "f10" u32) (field "f11" u32)
    (field "f12" u32) (field "f13" u32) (field "f14" u32) (field "f15" u32)
    (field "f16" u32)))
  (export $r17 "r17" (type $r17'))

  (component $LinCallee
    (import "r17" (type $t17 (eq $r17)))
    (core module $m
      (memory (export "m") 1)
      (func (export "realloc") (param i32 i32 i32 i32) (result i32)
        (i32.const 1024))
      (func (export "id17") (param i32) (result i32)
        (local.get 0)))
    (core instance $i (instantiate $m))
    (func (export "id17") (param "r" $t17) (result $t17)
      (canon lift (core func $i "id17") (memory (core memory $i "m")) (realloc (core func $i "realloc")))))

  (instance $lin (instantiate $LinCallee (with "r17" (type $r17))))
  (alias export $lin "id17" (func $id17))

  (core type $s17 (struct
    (field i32) (field i32) (field i32) (field i32)
    (field i32) (field i32) (field i32) (field i32)
    (field i32) (field i32) (field i32) (field i32)
    (field i32) (field i32) (field i32) (field i32)
    (field i32)))
  (core type $params1 (struct (field (ref $s17))))
  (core type $sig (func (param (ref $params1)) (result (ref $s17))))
  (core func $l (canon lower (func $id17) gc (core-type $sig)))

  (core module $m
    (type $s17 (struct
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32) (field i32) (field i32) (field i32)
      (field i32)))
    (type $params1 (struct (field (ref $s17))))
    (import "" "id17" (func $id17 (param (ref $params1)) (result (ref $s17))))
    (func (export "gc-to-lin-roundtrip") (param i32 i32) (result i32)
      (local $out (ref $s17))
      (local.set $out
        (call $id17
          (struct.new $params1
            (struct.new $s17
              (local.get 0)
              (i32.const 1) (i32.const 2) (i32.const 3)
              (i32.const 4) (i32.const 5) (i32.const 6) (i32.const 7)
              (i32.const 8) (i32.const 9) (i32.const 10) (i32.const 11)
              (i32.const 12) (i32.const 13) (i32.const 14) (i32.const 15)
              (local.get 1)))))
      (i32.add
        (struct.get $s17 0 (local.get $out))
        (struct.get $s17 16 (local.get $out)))))
  (core instance $i (instantiate $m (with "" (instance (export "id17" (func $l))))))
  (func (export "gc-to-lin-roundtrip") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "gc-to-lin-roundtrip") gc))
)
(assert_return (invoke "gc-to-lin-roundtrip" (u32.const 31) (u32.const 44)) (u32.const 75))
