;;! component_model_gc = true
;;! gc = true

;; Tests for the component model `tuple` type under the `#773` GC data model:
;; - Top-level tuples flatten field-by-field (`<= 16` flat values).
;; - Nested tuples inside `list<...>` or overflow structs lower to immutable
;;   `final` `(ref (struct ...))` types with packed storage fields (`i8`/`i16`).

;; 1. Both sides use the GC data model (flattened `(tuple u32 u32)`).
(component
  (component $A
    (core module $m
      (func (export "f") (param i32 i32) (result i32 i32)
        local.get 0
        local.get 1)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" (tuple u32 u32)) (result (tuple u32 u32))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

  (core module $m
    (import "" "f" (func $f (param i32 i32) (result i32 i32)))
    (func (export "g") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      call $f
      drop)
    (func (export "h") (param i32 i32) (result i32)
      (local $x i32)
      (local $y i32)
      local.get 0
      local.get 1
      call $f
      local.set $y
      local.set $x
      local.get $y)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "g") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "g") gc))
  (func (export "h") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "h") gc))
)

(assert_return (invoke "g" (u32.const 1) (u32.const 2)) (u32.const 1))
(assert_return (invoke "h" (u32.const 1) (u32.const 2)) (u32.const 2))

;; 2. Single-element tuple & mixed-width tuple.
(component
  (component $A
    (core module $m
      (func (export "f1") (param i32) (result i32) local.get 0)
      (func (export "f3") (param i32 i64 f64) (result i32 i64 f64)
        local.get 0 local.get 1 local.get 2)
    )
    (core instance $i (instantiate $m))
    (func (export "f1") (param "a" (tuple u32)) (result (tuple u32))
      (canon lift (core func $i "f1") gc))
    (func (export "f3") (param "a" (tuple u8 u64 f64)) (result (tuple u8 u64 f64))
      (canon lift (core func $i "f3") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f1" (func $af1))
  (alias export $a "f3" (func $af3))

  (core func $l1 (canon lower (func $af1) gc))
  (core func $l3 (canon lower (func $af3) gc))

  (core module $m
    (import "" "f1" (func $f1 (param i32) (result i32)))
    (import "" "f3" (func $f3 (param i32 i64 f64) (result i32 i64 f64)))
    (func (export "g1") (param i32) (result i32)
      local.get 0
      call $f1)
    (func (export "g") (param i32 i64 f64) (result i32)
      (local $r0 i32) (local $r1 i64) (local $r2 f64)
      local.get 0 local.get 1 local.get 2
      call $f3
      local.set $r2 local.set $r1 local.set $r0
      local.get $r0)
    (func (export "h") (param i32 i64 f64) (result i64)
      (local $r0 i32) (local $r1 i64) (local $r2 f64)
      local.get 0 local.get 1 local.get 2
      call $f3
      local.set $r2 local.set $r1 local.set $r0
      local.get $r1)
    (func (export "i") (param i32 i64 f64) (result f64)
      (local $r0 i32) (local $r1 i64) (local $r2 f64)
      local.get 0 local.get 1 local.get 2
      call $f3
      local.set $r2 local.set $r1 local.set $r0
      local.get $r2)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f1" (func $l1)) (export "f3" (func $l3))))))

  (func (export "g1") (param "a" u32) (result u32) (canon lift (core func $i "g1") gc))
  (func (export "g") (param "a" u32) (param "b" u64) (param "c" f64) (result u32)
    (canon lift (core func $i "g") gc))
  (func (export "h") (param "a" u32) (param "b" u64) (param "c" f64) (result u64)
    (canon lift (core func $i "h") gc))
  (func (export "i") (param "a" u32) (param "b" u64) (param "c" f64) (result f64)
    (canon lift (core func $i "i") gc))
)

(assert_return (invoke "g1" (u32.const 42)) (u32.const 42))
(assert_return (invoke "g" (u32.const 0xff) (u64.const 0) (f64.const 0)) (u32.const 0xff))
(assert_return
  (invoke "h" (u32.const 0) (u64.const 0xfedcba9876543210) (f64.const 0))
  (u64.const 0xfedcba9876543210))
(assert_return (invoke "i" (u32.const 0) (u64.const 0) (f64.const 1.5)) (f64.const 1.5))
(assert_return
  (invoke "i" (u32.const 0) (u64.const 0) (f64.const nan:0x4000000000000))
  (f64.const nan:0x4000000000000))

;; 3. Three levels of nesting boxed in `(list ...)` with a non-nullable
;;    innermost reference field and packed scalar fields at the bottom,
;;    plus GC <-> LinearMemory interop on nested tuples.
(component
  (component $A
    (core module $m
      (type $c (struct (field i8) (field i16)))
      (type $b (struct (field (ref $c))))
      (type $a (struct (field (ref $b))))
      (type $arr (array (ref $a)))
      (func (export "f") (param (ref $arr)) (result (ref $arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f")
      (param "a" (list (tuple (tuple (tuple s8 u16)))))
      (result (list (tuple (tuple (tuple s8 u16)))))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

  (core module $m
    (type $c (struct (field i8) (field i16)))
    (type $b (struct (field (ref $c))))
    (type $a (struct (field (ref $b))))
    (type $arr (array (ref $a)))
    (import "" "f" (func $f (param (ref $arr)) (result (ref $arr))))
    (func (export "g") (param i32 i32) (result i32)
      (local $out (ref $a))
      (local.set $out
        (array.get $arr
          (call $f
            (array.new_fixed $arr 1
              (struct.new $a
                (struct.new $b
                  (struct.new $c (local.get 0) (local.get 1))))))
          (i32.const 0)))
      (i32.add
        (struct.get_s $c 0 (struct.get $b 0 (struct.get $a 0 (local.get $out))))
        (struct.get_u $c 1 (struct.get $b 0 (struct.get $a 0 (local.get $out))))))
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))

  (func (export "g") (param "x" s32) (param "y" u32) (result s32)
    (canon lift (core func $i "g") gc))
)

(assert_return (invoke "g" (s32.const -12) (u32.const 1000)) (s32.const 988))

;; 4. GC <-> LinearMemory for nested tuple inside `list` (packed `s8`/`u16` & `struct.get_s`/`_u`).
(component
  (component $LinCallee
    (core module $m
      (memory (export "m") 1)
      (func (export "f") (param i32 i32) (result i32)
        (i32.add (local.get 0) (local.get 1)))
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" (tuple s8 u16)) (result s32)
      (canon lift (core func $i "f") (memory (core memory $i "m"))))
  )
  (instance $lin (instantiate $LinCallee))
  (alias export $lin "f" (func $af))
  (core func $l (canon lower (func $af) gc))

  (core module $m
    (import "" "f" (func $f (param i32 i32) (result i32)))
    (func (export "g") (param i32 i32) (result i32)
      local.get 0 local.get 1 call $f)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))
  (func (export "g") (param "x" s32) (param "y" u32) (result s32)
    (canon lift (core func $i "g") gc))
)

(assert_return (invoke "g" (s32.const -10) (u32.const 65535)) (s32.const 65525))
