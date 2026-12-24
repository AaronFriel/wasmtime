;;! component_model_gc = true
;;! gc = true

;; Tests for the component model `record` type under `#773` GC ABI:
;; - Top-level `record` parameters/results flatten field-by-field (`<= 16`).
;; - Nested `record`s inside `list<T>` or `> 16`-field overflow structs lower to
;;   immutable `final` `(ref $struct)` types with `#773` storage widths.

;; 1. Flattened top-level `record` GC <-> GC (no `core-type` needed on `canon lower`).
(component
  (type $r (record (field "x" u32) (field "y" u32)))
  (component $A
    (import "r" (type $t (eq $r)))
    (core module $m
      (func (export "f") (param i32 i32) (result i32 i32)
        local.get 0
        local.get 1)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $t) (result $t)
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A (with "r" (type $r))))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

  (core module $m
    (import "" "f" (func $f (param i32 i32) (result i32 i32)))
    (func (export "gx") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      call $f
      drop)
    (func (export "gy") (param i32 i32) (result i32)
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

  (func (export "gx") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "gx") gc))
  (func (export "gy") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "gy") gc))
)

(assert_return (invoke "gx" (u32.const 10) (u32.const 20)) (u32.const 10))
(assert_return (invoke "gy" (u32.const 10) (u32.const 20)) (u32.const 20))

;; 2. Boxed `record` inside `(list $r)` with mixed packed `i8`/`i16`, `bool`,
;;    `char`, `enum` (`i8`), and `flags` (`i8`).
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
        (field i8)
        (field i8)))
      (type $arr (array (ref $t)))
      (func (export "f") (param (ref $arr)) (result (ref $arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" (list $r)) (result (list $r))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A
    (with "color" (type $color))
    (with "perms" (type $perms))))
  (alias export $a "f" (func $af))

  (core func $l (canon lower (func $af) gc))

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
      (field i8)
      (field i8)))
    (type $arr (array (ref $t)))
    (import "" "f" (func $f (param (ref $arr)) (result (ref $arr))))
    (func $call (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result (ref $t))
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
      array.new_fixed $arr 1
      call $f
      i32.const 0
      array.get $arr)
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
      struct.get_u $t 8)
    (func (export "get_perms") (param i32 i32 i32 i32 i32 i64 f64 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3 local.get 4
      local.get 5 local.get 6 local.get 7 local.get 8 local.get 9
      call $call
      struct.get_u $t 9)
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

;; GC heap bools and flags use canonical bit patterns.
(assert_return
  (invoke "get-bool"
    (u32.const 1) (u32.const 255) (s32.const -42) (u32.const 65535) (s32.const -300)
    (u64.const 99) (f64.const 2.5) (u32.const 97) (u32.const 1) (u32.const 3))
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
    (u64.const 0) (f64.const 0) (u32.const 97) (u32.const 0) (u32.const 3))
  (u32.const 3))

;; Invalid char and invalid enum discriminant inside GC record must trap.
(assert_trap
  (invoke "get-col"
    (u32.const 0) (u32.const 0) (s32.const 0) (u32.const 0) (s32.const 0)
    (u64.const 0) (f64.const 0) (u32.const 0xd800) (u32.const 0) (u32.const 0))
  "invalid `char` bit pattern")

;; Each malformed heap value gets a fresh component instance after a trap.
(component
  (component $A
    (type $r' (record (field "value" bool)))
    (export $r "r" (type $r'))
    (core module $m
      (type $record (struct (field i8)))
      (type $array (array (ref $record)))
      (func (export "echo") (param (ref $array)) (result (ref $array)) local.get 0))
    (core instance $i (instantiate $m))
    (func (export "echo") (param "x" (list $r)) (result (list $r))
      (canon lift (core func $i "echo") gc)))
  (instance $a (instantiate $A))
  (alias export $a "echo" (func $echo))
  (core func $lower (canon lower (func $echo) gc))
  (core module $m
    (type $record (struct (field i8)))
    (type $array (array (ref $record)))
    (import "" "echo" (func $echo (param (ref $array)) (result (ref $array))))
    (func (export "bad-bool") (result i32)
      (drop (call $echo (array.new_fixed $array 1 (struct.new $record (i32.const 2)))))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "" (instance (export "echo" (func $lower))))))
  (func (export "bad-bool") (result s32) (canon lift (core func $i "bad-bool") gc)))
(assert_trap (invoke "bad-bool") "unreachable")

(component
  (component $A
    (type $flags' (flags "read" "write"))
    (export $flags "flags" (type $flags'))
    (type $r' (record (field "value" $flags)))
    (export $r "r" (type $r'))
    (core module $m
      (type $record (struct (field i8)))
      (type $array (array (ref $record)))
      (func (export "echo") (param (ref $array)) (result (ref $array)) local.get 0))
    (core instance $i (instantiate $m))
    (func (export "echo") (param "x" (list $r)) (result (list $r))
      (canon lift (core func $i "echo") gc)))
  (instance $a (instantiate $A))
  (alias export $a "echo" (func $echo))
  (core func $lower (canon lower (func $echo) gc))
  (core module $m
    (type $record (struct (field i8)))
    (type $array (array (ref $record)))
    (import "" "echo" (func $echo (param (ref $array)) (result (ref $array))))
    (func (export "bad-flags") (result i32)
      (drop (call $echo (array.new_fixed $array 1 (struct.new $record (i32.const 4)))))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "" (instance (export "echo" (func $lower))))))
  (func (export "bad-flags") (result s32) (canon lift (core func $i "bad-flags") gc)))
(assert_trap (invoke "bad-flags") "unreachable")

(component
  (type $color (enum "red" "green" "blue"))
  (component $A
    (import "color" (type $c (eq $color)))
    (type $r_def (record (field "col" $c)))
    (export $r "r" (type $r_def))
    (core module $m
      (type $t (struct (field i8)))
      (type $arr (array (ref $t)))
      (func (export "f") (param (ref $arr)) (result (ref $arr)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" (list $r)) (result (list $r))
      (canon lift (core func $i "f") gc))
  )
  (instance $a (instantiate $A (with "color" (type $color))))
  (alias export $a "f" (func $af))
  (core func $l (canon lower (func $af) gc))
  (core module $m
    (type $t (struct (field i8)))
    (type $arr (array (ref $t)))
    (import "" "f" (func $f (param (ref $arr)) (result (ref $arr))))
    (func (export "bad-enum") (result i32)
      i32.const 3
      struct.new $t
      array.new_fixed $arr 1
      call $f
      i32.const 0
      array.get $arr
      struct.get_u $t 0)
  )
  (core instance $i (instantiate $m (with "" (instance (export "f" (func $l))))))
  (func (export "bad-enum") (result u32)
    (canon lift (core func $i "bad-enum") gc))
)
(assert_trap (invoke "bad-enum") "discriminant")

;; 3. GC-lowered caller calling a linear-memory-lifted callee (flattened top-level record).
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

  (core func $l0 (canon lower (func $af0) gc))
  (core func $l1 (canon lower (func $af1) gc))
  (core func $l2 (canon lower (func $af2) gc))

  (core module $m
    (import "" "f0" (func $f0 (param i32 i32 i32) (result i32)))
    (import "" "f1" (func $f1 (param i32 i32 i32) (result i32)))
    (import "" "f2" (func $f2 (param i32 i32 i32) (result i32)))
    (func (export "g0") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 call $f0)
    (func (export "g1") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 call $f1)
    (func (export "g2") (param i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 call $f2)
  )
  (core instance $i (instantiate $m
    (with "" (instance (export "f0" (func $l0)) (export "f1" (func $l1)) (export "f2" (func $l2))))))

  (func (export "g0") (param "a" s32) (param "b" u32) (param "c" u32) (result s32)
    (canon lift (core func $i "g0") gc))
  (func (export "g1") (param "a" s32) (param "b" u32) (param "c" u32) (result u32)
    (canon lift (core func $i "g1") gc))
  (func (export "g2") (param "a" s32) (param "b" u32) (param "c" u32) (result bool)
    (canon lift (core func $i "g2") gc))
)

(assert_return (invoke "g0" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (s32.const -128))
(assert_return (invoke "g1" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (u32.const 0xffff))
(assert_return (invoke "g2" (s32.const -128) (u32.const 0xffff) (u32.const 5)) (bool.const true))

;; 4. Linear-memory-lowered caller calling a GC-lifted callee, with nested
;;    records & tuples (both top-level flattened and boxed inside `list<outer>`).
(component
  (type $inner (record (field "a" u32) (field "b" s16)))
  (component $A
    (import "inner" (type $in (eq $inner)))
    (type $outer_def (record (field "in" $in) (field "pair" (tuple u8 u32))))
    (export $out "outer" (type $outer_def))
    (core module $m
      (type $inner (struct (field i32) (field i16)))
      (type $pair (struct (field i8) (field i32)))
      (type $outer (struct (field (ref $inner)) (field (ref $pair))))
      (type $outer_arr (array (ref $outer)))
      (func (export "f") (param i32 i32 i32 i32) (result i32 i32 i32 i32)
        local.get 0 local.get 1 local.get 2 local.get 3)
      (func (export "f-list") (param (ref $outer_arr)) (result (ref $outer_arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "f") (param "a" $out) (result $out)
      (canon lift (core func $i "f") gc))
    (func (export "f-list") (param "a" (list $out)) (result (list $out))
      (canon lift (core func $i "f-list") gc))
  )
  (instance $a (instantiate $A
    (with "inner" (type $inner))))
  (alias export $a "f" (func $af))
  (alias export $a "f-list" (func $af_list))

  (core module $mem
    (memory (export "m") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (i32.const 2048))
  )
  (core instance $mem_inst (instantiate $mem))
  (core func $l (canon lower (func $af) (memory (core memory $mem_inst "m"))))
  (core func $l_list (canon lower (func $af_list)
    (memory (core memory $mem_inst "m"))
    (realloc (core func $mem_inst "realloc"))))

  (core module $m
    (import "mem" "m" (memory 1))
    (import "" "f" (func $f (param i32 i32 i32 i32 i32)))
    (import "" "f_list" (func $f_list (param i32 i32 i32)))
    (func (export "g") (param i32 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3
      i32.const 0
      call $f
      i32.const 4
      i32.load16_s)
    (func (export "g_pair0") (param i32 i32 i32 i32) (result i32)
      local.get 0 local.get 1 local.get 2 local.get 3
      i32.const 0
      call $f
      i32.const 8
      i32.load8_u)
    (func (export "g_list") (param i32 i32 i32 i32) (result i32)
      ;; write one 16-byte $outer at offset 512: in.a(+0), in.b(+4), pair.0(+8), pair.1(+12)
      (i32.store (i32.const 512) (local.get 0))
      (i32.store16 (i32.const 516) (local.get 1))
      (i32.store8 (i32.const 520) (local.get 2))
      (i32.store (i32.const 524) (local.get 3))
      (call $f_list (i32.const 512) (i32.const 1) (i32.const 128))
      ;; read out[0].in.b from ptr at 128 + 4
      (i32.load16_s (i32.add (i32.load (i32.const 128)) (i32.const 4))))
  )
  (core instance $i (instantiate $m
    (with "mem" (instance (export "m" (memory $mem_inst "m"))))
    (with "" (instance (export "f" (func $l)) (export "f_list" (func $l_list))))))

  (func (export "g") (param "a" u32) (param "b" s32) (param "c" u32) (param "d" u32) (result s32)
    (canon lift (core func $i "g") gc))
  (func (export "g-pair0") (param "a" u32) (param "b" s32) (param "c" u32) (param "d" u32) (result u32)
    (canon lift (core func $i "g_pair0") gc))
  (func (export "g-list") (param "a" u32) (param "b" s32) (param "c" u32) (param "d" u32) (result s32)
    (canon lift (core func $i "g_list") gc))
)

(assert_return (invoke "g" (u32.const 10) (s32.const -321) (u32.const 0xab) (u32.const 42)) (s32.const -321))
(assert_return (invoke "g-pair0" (u32.const 10) (s32.const -321) (u32.const 0xab) (u32.const 42)) (u32.const 0xab))
(assert_return (invoke "g-list" (u32.const 10) (s32.const -321) (u32.const 0xab) (u32.const 42)) (s32.const -321))

;; 5. Empty record types are invalid in the component model.
(assert_invalid
  (component
    (type $empty (record))
  )
  "record type must have at least one field")

;; 6. 20-bit `flags` at struct field index > 0 inside a GC record.
(component
  (type $f20' (flags
    "f0" "f1" "f2" "f3" "f4" "f5" "f6" "f7" "f8" "f9"
    "f10" "f11" "f12" "f13" "f14" "f15" "f16" "f17" "f18" "f19"))
  (export $f20 "f20" (type $f20'))
  (component $Callee
    (import "f20" (type $f (eq $f20)))
    (type $r' (record (field "a" u32) (field "flags" $f)))
    (export $r "r" (type $r'))
    (core module $m
      (func (export "f") (param i32 i32) (result i32 i32)
        (local.get 0)
        (local.get 1)))
    (core instance $i (instantiate $m))
    (func (export "f") (param "x" $r) (result $r)
      (canon lift (core func $i "f") gc))
    (core module $m_list
      (type $s (struct (field i32) (field i32)))
      (type $arr (array (ref $s)))
      (func (export "flist") (param (ref $arr)) (result (ref $arr)) local.get 0))
    (core instance $il (instantiate $m_list))
    (func (export "flist") (param "xs" (list $r)) (result (list $r))
      (canon lift (core func $il "flist") gc))
  )
  (instance $c (instantiate $Callee (with "f20" (type $f20))))
  (alias export $c "f" (func $cf))
  (alias export $c "flist" (func $cflist))
  (core type $s (struct (field i32) (field i32)))
  (core type $arr (array (ref $s)))
  (core type $sig_f (func (param i32 i32) (result i32 i32)))
  (core type $sig_flist (func (param (ref $arr)) (result (ref $arr))))
  (core func $lf (canon lower (func $cf) gc (core-type $sig_f)))
  (core func $lflist (canon lower (func $cflist) gc (core-type $sig_flist)))
  (core module $m
    (type $s (struct (field i32) (field i32)))
    (type $arr (array (ref $s)))
    (import "" "f" (func $f (param i32 i32) (result i32 i32)))
    (import "" "flist" (func $flist (param (ref $arr)) (result (ref $arr))))
    (func (export "test-flags20-field1") (result i32)
      (local $out (ref $arr))
      (call $f (i32.const 123) (i32.const -1))
      (if (i32.ne (i32.const 0xfffff)) (then (unreachable)))
      (if (i32.ne (i32.const 123)) (then (unreachable)))
      (local.set $out
        (call $flist (array.new_fixed $arr 1 (struct.new $s (i32.const 99) (i32.const 0xfffff)))))
      (i32.add
        (struct.get $s 0 (array.get $arr (local.get $out) (i32.const 0)))
        (struct.get $s 1 (array.get $arr (local.get $out) (i32.const 0))))))
  (core instance $mi (instantiate $m
    (with "" (instance (export "f" (func $lf)) (export "flist" (func $lflist))))))
  (func (export "test-flags20-field1") (result u32)
    (canon lift (core func $mi "test-flags20-field1") gc))
)
(assert_return (invoke "test-flags20-field1") (u32.const 1048674))
