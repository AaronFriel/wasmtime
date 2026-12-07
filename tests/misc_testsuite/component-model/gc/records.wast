;;! component_model_gc = true
;;! gc = true

;; Tests for the component model `record` type under the GC data model, where a
;; record lowers to a `(ref null? (struct ...))` whose fields are the lowerings
;; of the record's field types.

;; Both sides use the GC data model.
(component
  (type $r (record (field "x" u32) (field "y" u32)))
  (component $A
    (import "r" (type $t (eq $r)))
    (core module $m
      (type $t (struct (field i32) (field i32)))
      (func (export "f") (param (ref null $t)) (result (ref null $t))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $t) (result $t)
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A (with "r" (type $r))))
  (alias export $a "f" (func $af))

  (core type $t (struct (field i32) (field i32)))
  (core type $sig (func (param (ref null $t)) (result (ref null $t))))
  (core func $l (canon lower (func $af) gc (core-type $sig)))

  (core module $m
    (type $t (struct (field i32) (field i32)))
    (import "" "f" (func $f (param (ref null $t)) (result (ref null $t))))
    (func (export "gx") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      struct.new $t
      call $f
      struct.get $t 0)
    (func (export "gy") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      struct.new $t
      call $f
      struct.get $t 1)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "gx") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "gx") gc))
  (func (export "gy") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "gy") gc))
)

(assert_return (invoke "gx" (u32.const 10) (u32.const 20)) (u32.const 10))
(assert_return (invoke "gy" (u32.const 10) (u32.const 20)) (u32.const 20))

;; Single-field record and mixed widths including packed i8/i16, bool, char, enum, and flags.
(component
  (type $color (enum "red" "green" "blue"))
  (type $perms (flags "read" "write"))

  (component $A
    (import "color" (type $c (eq $color)))
    (import "perms" (type $p (eq $perms)))
    (type $r_def (record
      (field "flag" bool)
      (field "byte" u8)
      (field "sbyte" s8)
      (field "short" u16)
      (field "sshort" s16)
      (field "big" u64)
      (field "flt" f64)
      (field "ch" char)
      (field "col" $c)
      (field "perms" $p)))
    (export $r "r" (type $r_def))
    (core module $m
      (type $t (struct
        (field i8)
        (field i8)
        (field i8)
        (field i16)
        (field i16)
        (field i64)
        (field f64)
        (field i32)
        (field i32)
        (field i32)))
      (func (export "f") (param (ref null $t)) (result (ref null $t))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $r) (result $r)
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A
    (with "color" (type $color))
    (with "perms" (type $perms))))
  (alias export $a "f" (func $af))

  (core type $t (struct
    (field i8)
    (field i8)
    (field i8)
    (field i16)
    (field i16)
    (field i64)
    (field f64)
    (field i32)
    (field i32)
    (field i32)))
  (core type $sig (func (param (ref null $t)) (result (ref null $t))))
  (core func $l (canon lower (func $af) gc (core-type $sig)))

  (core module $m
    (type $t (struct
      (field i8)
      (field i8)
      (field i8)
      (field i16)
      (field i16)
      (field i64)
      (field f64)
      (field i32)
      (field i32)
      (field i32)))
    (import "" "f" (func $f (param (ref null $t)) (result (ref null $t))))
    (func $call (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result (ref null $t))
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
      struct.new $t
      call $f)
    (func (export "get_bool") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get_u $t 0)
    (func (export "get_s8") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get_s $t 2)
    (func (export "get_u16") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get_u $t 3)
    (func (export "get_col") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get $t 8)
    (func (export "get_perms") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get $t 9)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "get-bool")
    (param "a" u32) (param "b" u32) (param "c" s32) (param "d" u32) (param "e" s32)
    (param "f" u64) (param "g" f64) (param "h" u32) (param "i" u32) (param "j" u32)
    (result u32)
    (canon lift (core func $i "get_bool") gc))
  (func (export "get-s8")
    (param "a" u32) (param "b" u32) (param "c" s32) (param "d" u32) (param "e" s32)
    (param "f" u64) (param "g" f64) (param "h" u32) (param "i" u32) (param "j" u32)
    (result s32)
    (canon lift (core func $i "get_s8") gc))
  (func (export "get-u16")
    (param "a" u32) (param "b" u32) (param "c" s32) (param "d" u32) (param "e" s32)
    (param "f" u64) (param "g" f64) (param "h" u32) (param "i" u32) (param "j" u32)
    (result u32)
    (canon lift (core func $i "get_u16") gc))
  (func (export "get-col")
    (param "a" u32) (param "b" u32) (param "c" s32) (param "d" u32) (param "e" s32)
    (param "f" u64) (param "g" f64) (param "h" u32) (param "i" u32) (param "j" u32)
    (result u32)
    (canon lift (core func $i "get_col") gc))
  (func (export "get-perms")
    (param "a" u32) (param "b" u32) (param "c" s32) (param "d" u32) (param "e" s32)
    (param "f" u64) (param "g" f64) (param "h" u32) (param "i" u32) (param "j" u32)
    (result u32)
    (canon lift (core func $i "get_perms") gc))
)

;; Non-zero `bool` (2) is canonicalized to `1`; unused flag bits (0xff) masked to `3`.
(assert_return
  (invoke "get-bool"
    (u32.const 2) (u32.const 255) (s32.const -42) (u32.const 65535) (s32.const -300)
    (u64.const 99) (f64.const 2.5) (u32.const 97) (u32.const 1) (u32.const 255))
  (u32.const 1))
(assert_return
  (invoke "get-s8"
    (u32.const 0) (u32.const 255) (s32.const -42) (u32.const 65535) (s32.const -300)
    (u64.const 99) (f64.const 2.5) (u32.const 97) (u32.const 1) (u32.const 3))
  (s32.const -42))
(assert_return
  (invoke "get-u16"
    (u32.const 0) (u32.const 255) (s32.const -42) (u32.const 65535) (s32.const -300)
    (u64.const 99) (f64.const 2.5) (u32.const 97) (u32.const 2) (u32.const 3))
  (u32.const 65535))
(assert_return
  (invoke "get-col"
    (u32.const 0) (u32.const 0) (s32.const 0) (u32.const 0) (s32.const 0)
    (u64.const 0) (f64.const 0) (u32.const 97) (u32.const 2) (u32.const 3))
  (u32.const 2))
(assert_return
  (invoke "get-perms"
    (u32.const 0) (u32.const 0) (s32.const 0) (u32.const 0) (s32.const 0)
    (u64.const 0) (f64.const 0) (u32.const 97) (u32.const 0) (u32.const 255))
  (u32.const 3))

;; Invalid char and invalid enum discriminant inside GC record must trap.
(assert_trap
  (invoke "get-col"
    (u32.const 0) (u32.const 0) (s32.const 0) (u32.const 0) (s32.const 0)
    (u64.const 0) (f64.const 0) (u32.const 0xd800) (u32.const 0) (u32.const 0))
  "invalid `char` bit pattern")

(component
  (type $color (enum "red" "green" "blue"))
  (component $A
    (import "color" (type $c (eq $color)))
    (type $r_def (record (field "col" $c)))
    (export $r "r" (type $r_def))
    (core module $m
      (type $t (struct (field i32)))
      (func (export "f") (param (ref null $t)) (result (ref null $t)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $r) (result $r)
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A (with "color" (type $color))))
  (alias export $a "f" (func $af))
  (core type $t (struct (field i32)))
  (core type $sig (func (param (ref null $t)) (result (ref null $t))))
  (core func $l (canon lower (func $af) gc (core-type $sig)))
  (core module $m
    (type $t (struct (field i32)))
    (import "" "f" (func $f (param (ref null $t)) (result (ref null $t))))
    (func (export "bad-enum") (result i32)
      i32.const 3
      struct.new $t
      call $f
      struct.get $t 0)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))
  (func (export "bad-enum") (result u32)
    (canon lift (core func $i "bad-enum") gc))
)
(assert_trap (invoke "bad-enum") "discriminant")

;; GC-lowered caller calling a linear-memory-lifted callee (including packed s8/s16).
(component
  (type $r (record (field "a" s8) (field "b" u16) (field "c" bool)))
  (component $A
    (import "r" (type $t (eq $r)))
    (core module $m
      (memory (export "m") 1)
      (func (export "f0") (param i32 i32 i32) (result i32) local.get 0)
      (func (export "f1") (param i32 i32 i32) (result i32) local.get 1)
      (func (export "f2") (param i32 i32 i32) (result i32) local.get 2)
    )
    (core instance $i (instantiate $m))
    (func (export "f0") (param "a" $t) (result s32)
      (canon lift (core func $i "f0") (memory (core memory $i "m"))))
    (func (export "f1") (param "a" $t) (result u32)
      (canon lift (core func $i "f1") (memory (core memory $i "m"))))
    (func (export "f2") (param "a" $t) (result bool)
      (canon lift (core func $i "f2") (memory (core memory $i "m"))))
  )
  (instance $a (instantiate $A (with "r" (type $r))))
  (alias export $a "f0" (func $af0))
  (alias export $a "f1" (func $af1))
  (alias export $a "f2" (func $af2))

  (core type $t (struct (field i8) (field i16) (field i8)))
  (core type $sig (func (param (ref null $t)) (result i32)))
  (core func $l0 (canon lower (func $af0) gc (core-type $sig)))
  (core func $l1 (canon lower (func $af1) gc (core-type $sig)))
  (core func $l2 (canon lower (func $af2) gc (core-type $sig)))

  (core module $m
    (type $t (struct (field i8) (field i16) (field i8)))
    (import "" "f0" (func $f0 (param (ref null $t)) (result i32)))
    (import "" "f1" (func $f1 (param (ref null $t)) (result i32)))
    (import "" "f2" (func $f2 (param (ref null $t)) (result i32)))
    (func (export "g0") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 struct.new $t call $f0)
    (func (export "g1") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 struct.new $t call $f1)
    (func (export "g2") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 struct.new $t call $f2)
    (func (export "g_null") (result i32)
      ref.null $t
      call $f0)
  )
  (core instance $i (instantiate $m
    (with "" (instance (export "f0" (func $l0)) (export "f1" (func $l1)) (export "f2" (func $l2))))))

  (func (export "g0") (param "a" s32) (param "b" u32) (param "c" u32) (result s32)
    (canon lift (core func $i "g0") gc))
  (func (export "g1") (param "a" s32) (param "b" u32) (param "c" u32) (result u32)
    (canon lift (core func $i "g1") gc))
  (func (export "g2") (param "a" s32) (param "b" u32) (param "c" u32) (result bool)
    (canon lift (core func $i "g2") gc))
  (func (export "g-null") (result s32)
    (canon lift (core func $i "g_null") gc))
)

(assert_return (invoke "g0" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (s32.const -128))
(assert_return (invoke "g1" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (u32.const 0xffff))
(assert_return (invoke "g2" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (bool.const true))
(assert_trap (invoke "g-null") "null structure reference")

;; Linear-memory-lowered caller calling a GC-lifted callee, including nested records & tuples.
(component
  (type $inner (record (field "a" u32) (field "b" s16)))
  (component $A
    (import "inner" (type $in (eq $inner)))
    (type $outer_def (record (field "in" $in) (field "pair" (tuple u8 u32))))
    (export $out "outer" (type $outer_def))
    (core module $m
      (rec (type $inner (struct (field i32) (field i16))))
      (rec (type $pair (struct (field i8) (field i32))))
      (rec (type $outer (struct (field (ref null $inner)) (field (ref null $pair)))))
      (func (export "f") (param (ref null $outer)) (result (ref null $outer))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $out) (result $out)
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A
    (with "inner" (type $inner))))
  (alias export $a "f" (func $af))

  (core module $mem (memory (export "m") 1))
  (core instance $mem_inst (instantiate $mem))
  (core func $l (canon lower (func $af) (memory (core memory $mem_inst "m"))))

  (core module $m
    (import "mem" "m" (memory 1))
    (import "" "f" (func $f (param i32 i32 i32 i32 i32)))
    (func (export "g") (param i32 i32 i32 i32) (result i32)
      ;; retptr at offset 0 (needs 16 bytes)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 0
      call $f
      ;; return outer.in.b (at offset 4, s16)
      i32.const 4
      i32.load16_s)
    (func (export "g_pair0") (param i32 i32 i32 i32) (result i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 0
      call $f
      ;; return outer.pair.0 (at offset 8, u8)
      i32.const 8
      i32.load8_u)
  )
  (core instance $i (instantiate $m
    (with "mem" (instance (export "m" (memory $mem_inst "m"))))
    (with "" (instance (export "f" (func $l))))))

  (func (export "g") (param "a" u32) (param "b" s32) (param "c" u32) (param "d" u32) (result s32)
    (canon lift (core func $i "g") gc))
  (func (export "g-pair0") (param "a" u32) (param "b" s32) (param "c" u32) (param "d" u32) (result u32)
    (canon lift (core func $i "g_pair0") gc))
)

(assert_return (invoke "g" (u32.const 10) (s32.const -321) (u32.const 0xab) (u32.const 42)) (s32.const -321))
(assert_return (invoke "g-pair0" (u32.const 10) (s32.const -321) (u32.const 0xab) (u32.const 42)) (u32.const 0xab))

;; Empty record types are invalid in the component model.
(assert_invalid
  (component
    (type $empty (record))
  )
  "record type must have at least one field")
