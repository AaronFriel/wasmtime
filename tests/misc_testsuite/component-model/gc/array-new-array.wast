;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; `canon array.new-array`: a new array holding a range of another. The canonical
;; ABI's lists and strings are immutable arrays, so it is how a guest hands out
;; content it computed at run time.

(component definition $Arrays
  (core type $m8 (array (mut i8)))
  (core type $i8 (array i8))
  (core type $m16 (array (mut i16)))
  (core type $i16 (array i16))
  (core type $m64 (array (mut i64)))
  (core type $i64 (array i64))
  (core type $box (struct (field i32)))
  (core type $mref (array (mut (ref null $box))))
  (core type $iref (array (ref null $box)))

  (core func $f8 (canon array.new-array $i8 $m8))
  (core func $f16 (canon array.new-array $i16 $m16))
  (core func $f64 (canon array.new-array $i64 $m64))
  (core func $fref (canon array.new-array $iref $mref))

  (core module $m
    (type $m8 (array (mut i8)))
    (type $i8 (array i8))
    (type $m16 (array (mut i16)))
    (type $i16 (array i16))
    (type $m64 (array (mut i64)))
    (type $i64 (array i64))
    (type $box (struct (field i32)))
    (type $mref (array (mut (ref null $box))))
    (type $iref (array (ref null $box)))
    (import "" "f8" (func $f8 (param (ref null $m8) i32 i32) (result (ref $i8))))
    (import "" "f16" (func $f16 (param (ref null $m16) i32 i32) (result (ref $i16))))
    (import "" "f64" (func $f64 (param (ref null $m64) i32 i32) (result (ref $i64))))
    (import "" "fref" (func $fref (param (ref null $mref) i32 i32) (result (ref $iref))))

    (func $four (result (ref $m8))
      (array.new_fixed $m8 4 (i32.const 97) (i32.const 98) (i32.const 99) (i32.const 100)))

    (func (export "range") (param $start i32) (param $len i32) (result (ref $i8))
      (call $f8 (call $four) (local.get $start) (local.get $len)))

    (func (export "range-len") (param $start i32) (param $len i32) (result i32)
      (array.len (call $f8 (call $four) (local.get $start) (local.get $len))))

    (func (export "null") (result (ref $i8))
      (call $f8 (ref.null $m8) (i32.const 0) (i32.const 0)))

    ;; The source is written after the copy was made: the copy keeps what it had.
    (func (export "wide") (result i32)
      (local $s16 (ref null $m16))
      (local $s64 (ref null $m64))
      (local $d16 (ref null $i16))
      (local $d64 (ref null $i64))
      (local.set $s16 (array.new_fixed $m16 3 (i32.const 1) (i32.const 40000) (i32.const 3)))
      (local.set $s64 (array.new_fixed $m64 3 (i64.const 1) (i64.const -2) (i64.const 0x123456789abcdef)))
      (local.set $d16 (call $f16 (local.get $s16) (i32.const 1) (i32.const 2)))
      (local.set $d64 (call $f64 (local.get $s64) (i32.const 1) (i32.const 2)))
      (array.set $m16 (local.get $s16) (i32.const 1) (i32.const 0))
      (array.set $m64 (local.get $s64) (i32.const 1) (i64.const 0))
      (i32.and
        (i32.and
          (i32.eq (array.get_u $i16 (local.get $d16) (i32.const 0)) (i32.const 40000))
          (i32.eq (array.get_u $i16 (local.get $d16) (i32.const 1)) (i32.const 3)))
        (i32.and
          (i64.eq (array.get $i64 (local.get $d64) (i32.const 0)) (i64.const -2))
          (i64.eq (array.get $i64 (local.get $d64) (i32.const 1)) (i64.const 0x123456789abcdef)))))

    ;; References, a null among them. The source is let go and garbage is made
    ;; before they are read.
    (func (export "refs") (result i32)
      (local $src (ref null $mref))
      (local $dst (ref null $iref))
      (local $i i32)
      (local.set $src (array.new_default $mref (i32.const 4)))
      (array.set $mref (local.get $src) (i32.const 1) (struct.new $box (i32.const 11)))
      (array.set $mref (local.get $src) (i32.const 3) (struct.new $box (i32.const 31)))
      (local.set $dst (call $fref (local.get $src) (i32.const 1) (i32.const 3)))
      (local.set $src (ref.null $mref))
      (loop $garbage
        (drop (array.new_default $m8 (i32.const 1024)))
        (drop (struct.new $box (i32.const 99)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $garbage (i32.lt_u (local.get $i) (i32.const 2000))))
      (if (i32.eqz (ref.is_null (array.get $iref (local.get $dst) (i32.const 1)))) (then unreachable))
      (i32.add
        (struct.get $box 0 (array.get $iref (local.get $dst) (i32.const 0)))
        (struct.get $box 0 (array.get $iref (local.get $dst) (i32.const 2))))))

  (core instance $i (instantiate $m
    (with "" (instance
      (export "f8" (func $f8))
      (export "f16" (func $f16))
      (export "f64" (func $f64))
      (export "fref" (func $fref))))))

  ;; A string and a list made at run time, lifted to the host.
  (func (export "text") (param "start" u32) (param "len" u32) (result string)
    (canon lift (core func $i "range") gc))
  (func (export "bytes") (param "start" u32) (param "len" u32) (result (list u8))
    (canon lift (core func $i "range") gc))
  (func (export "range-len") (param "start" u32) (param "len" u32) (result u32)
    (canon lift (core func $i "range-len") gc))
  (func (export "null") (result string) (canon lift (core func $i "null") gc))
  (func (export "wide") (result u32) (canon lift (core func $i "wide") gc))
  (func (export "refs") (result u32) (canon lift (core func $i "refs") gc))
)

(component instance $a $Arrays)
(assert_return (invoke "text" (u32.const 0) (u32.const 4)) (str.const "abcd"))
(assert_return (invoke "text" (u32.const 1) (u32.const 2)) (str.const "bc"))
(assert_return (invoke "bytes" (u32.const 1) (u32.const 2)) (list.const (u8.const 98) (u8.const 99)))
(assert_return (invoke "text" (u32.const 4) (u32.const 0)) (str.const ""))
(assert_return (invoke "wide") (u32.const 1))
(assert_return (invoke "refs") (u32.const 42))

;; Each of these traps. A trap ends the instance it happens in, so each has one
;; of its own.
(component instance $past $Arrays)
(assert_trap (invoke "range-len" (u32.const 1) (u32.const 4)) "out of bounds array access")

(component instance $start $Arrays)
(assert_trap (invoke "range-len" (u32.const 5) (u32.const 0)) "out of bounds array access")

(component instance $overflow $Arrays)
(assert_trap (invoke "range-len" (u32.const 2) (u32.const 0xffffffff)) "out of bounds array access")

(component instance $null $Arrays)
(assert_trap (invoke "null") "null reference")

(component instance $after $Arrays)
(assert_return (invoke "range-len" (u32.const 0) (u32.const 4)) (u32.const 4))
