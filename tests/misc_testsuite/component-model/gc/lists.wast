;;! component_model_gc = true
;;! component_model_fixed_length_lists = true
;;! gc = true

;; Tests for component model `list<T>` and fixed-length `list<T, N>` under the
;; GC data model, including immutable GC arrays, packed elements, nested
;; lists/records, GC<->Linear conversions, and runtime length/null traps.

;; 1. GC <-> GC immutable `list<u8>` and `list<s8>`, including empty list.
(component
  (component $A
    (core module $m
      (type $u8_arr (array i8))
      (type $s8_arr (array i8))
      (func (export "echo-u8") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "sum-s8") (param (ref $s8_arr)) (result i32)
        (local $i i32)
        (local $len i32)
        (local $acc i32)
        (local.set $len (array.len (local.get 0)))
        (block $done
          (loop $next
            (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
            (local.set $acc (i32.add (local.get $acc) (array.get_s $s8_arr (local.get 0) (local.get $i))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $next)))
        (local.get $acc))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-u8") (param "a" (list u8)) (result (list u8))
      (canon lift (core func $i "echo-u8") gc))
    (func (export "sum-s8") (param "a" (list s8)) (result s32)
      (canon lift (core func $i "sum-s8") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "echo-u8" (func $echo_u8))
  (alias export $a "sum-s8" (func $sum_s8))

  (core type $u8_arr (array i8))
  (core type $s8_arr (array i8))
  (core type $echo_sig (func (param (ref $u8_arr)) (result (ref $u8_arr))))
  (core type $sum_sig (func (param (ref $s8_arr)) (result i32)))
  (core func $l_echo (canon lower (func $echo_u8) gc (core-type $echo_sig)))
  (core func $l_sum (canon lower (func $sum_s8) gc (core-type $sum_sig)))

  (core module $m
    (type $u8_arr (array i8))
    (type $s8_arr (array i8))
    (import "" "echo" (func $echo (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "sum" (func $sum (param (ref $s8_arr)) (result i32)))

    (func (export "test-empty") (result i32)
      (array.new_fixed $u8_arr 0)
      call $echo
      array.len)

    (func (export "test-u8") (result i32)
      (local $out (ref $u8_arr))
      (local.set $out
        (call $echo
          (array.new_fixed $u8_arr 3 (i32.const 10) (i32.const 200) (i32.const 255))))
      (i32.add
        (i32.add
          (array.get_u $u8_arr (local.get $out) (i32.const 0))
          (array.get_u $u8_arr (local.get $out) (i32.const 1)))
        (array.get_u $u8_arr (local.get $out) (i32.const 2))))

    (func (export "test-s8") (result i32)
      (array.new_fixed $s8_arr 3 (i32.const -5) (i32.const 127) (i32.const -128))
      call $sum)
  )
  (core instance $i (instantiate $m
    (with "" (instance (export "echo" (func $l_echo)) (export "sum" (func $l_sum))))))

  (func (export "test-empty") (result u32) (canon lift (core func $i "test-empty") gc))
  (func (export "test-u8") (result u32) (canon lift (core func $i "test-u8") gc))
  (func (export "test-s8") (result s32) (canon lift (core func $i "test-s8") gc))
)

(assert_return (invoke "test-empty") (u32.const 0))
(assert_return (invoke "test-u8") (u32.const 465))
(assert_return (invoke "test-s8") (s32.const -6))

;; 2. Nested `list<record>` (with non-nullable element struct) and `list<list<u32>>`,
;;    plus a `record` containing a `list<u16>` field.
(component
  (component $A
    (type $item_def (record (field "k" u16) (field "flag" bool)))
    (export $item "item" (type $item_def))
    (type $bag_def (record (field "vals" (list u16)) (field "tag" u32)))
    (export $bag "bag" (type $bag_def))
    (core module $m
      (type $item (struct (field i16) (field i8)))
      (type $item_list (array (ref $item)))
      (type $u32_arr (array i32))
      (type $nested (array (ref $u32_arr)))
      (type $u16_arr (array i16))
      (type $bag (struct (field (ref $u16_arr)) (field i32)))
      (type $bag_list (array (ref $bag)))

      (func (export "echo-items") (param (ref $item_list)) (result (ref $item_list))
        local.get 0)
      (func (export "echo-nested") (param (ref $nested)) (result (ref $nested))
        local.get 0)
      (func (export "echo-bags") (param (ref $bag_list)) (result (ref $bag_list))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-items") (param "a" (list $item)) (result (list $item))
      (canon lift (core func $i "echo-items") gc))
    (func (export "echo-nested") (param "a" (list (list u32))) (result (list (list u32)))
      (canon lift (core func $i "echo-nested") gc))
    (func (export "echo-bags") (param "a" (list $bag)) (result (list $bag))
      (canon lift (core func $i "echo-bags") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "echo-items" (func $echo_items))
  (alias export $a "echo-nested" (func $echo_nested))
  (alias export $a "echo-bags" (func $echo_bags))

  (core func $l_items (canon lower (func $echo_items) gc))
  (core func $l_nested (canon lower (func $echo_nested) gc))
  (core func $l_bags (canon lower (func $echo_bags) gc))

  (core module $m
    (type $item (struct (field i16) (field i8)))
    (type $item_list (array (ref $item)))
    (type $u32_arr (array i32))
    (type $nested (array (ref $u32_arr)))
    (type $u16_arr (array i16))
    (type $bag (struct (field (ref $u16_arr)) (field i32)))
    (type $bag_list (array (ref $bag)))

    (import "" "items" (func $items (param (ref $item_list)) (result (ref $item_list))))
    (import "" "nested" (func $nested (param (ref $nested)) (result (ref $nested))))
    (import "" "bags" (func $bags (param (ref $bag_list)) (result (ref $bag_list))))

    (func (export "check-items") (result i32)
      (local $out (ref $item_list))
      (local.set $out
        (call $items
          (array.new_fixed $item_list 2
            (struct.new $item (i32.const 1000) (i32.const 5))
            (struct.new $item (i32.const 234) (i32.const 0)))))
      (i32.add
        (struct.get_u $item 0 (array.get $item_list (local.get $out) (i32.const 0)))
        (struct.get_u $item 1 (array.get $item_list (local.get $out) (i32.const 0)))))

    (func (export "check-nested") (result i32)
      (local $out (ref $nested))
      (local.set $out
        (call $nested
          (array.new_fixed $nested 2
            (array.new_fixed $u32_arr 2 (i32.const 7) (i32.const 8))
            (array.new_fixed $u32_arr 1 (i32.const 99)))))
      (i32.add
        (array.get $u32_arr (array.get $nested (local.get $out) (i32.const 0)) (i32.const 1))
        (array.get $u32_arr (array.get $nested (local.get $out) (i32.const 1)) (i32.const 0))))

    (func (export "check-bag") (result i32)
      (local $out (ref $bag))
      (local.set $out
        (array.get $bag_list
          (call $bags
            (array.new_fixed $bag_list 1
              (struct.new $bag
                (array.new_fixed $u16_arr 2 (i32.const 300) (i32.const 400))
                (i32.const 42))))
          (i32.const 0)))
      (i32.add
        (array.get_u $u16_arr (struct.get $bag 0 (local.get $out)) (i32.const 1))
        (struct.get $bag 1 (local.get $out))))
  )
  (core instance $i (instantiate $m
    (with "" (instance
      (export "items" (func $l_items))
      (export "nested" (func $l_nested))
      (export "bags" (func $l_bags))))))

  (func (export "check-items") (result u32) (canon lift (core func $i "check-items") gc))
  (func (export "check-nested") (result u32) (canon lift (core func $i "check-nested") gc))
  (func (export "check-bag") (result u32) (canon lift (core func $i "check-bag") gc))
)

(assert_return (invoke "check-items") (u32.const 1001))
(assert_return (invoke "check-nested") (u32.const 107))
(assert_return (invoke "check-bag") (u32.const 442))

;; 3. GC <-> Linear Memory interop for `list<u8>` and `list<record>`.
(component
  (type $pair (record (field "a" u16) (field "b" s8)))
  (component $LinCallee
    (import "pair" (type $p (eq $pair)))
    (core module $m
      (memory (export "m") 1)
      (func (export "realloc") (param i32 i32 i32 i32) (result i32)
        ;; simple bump at offset 1024
        (i32.const 1024))
      (func (export "echo") (param $ptr i32) (param $len i32) (result i32)
        (local $i i32)
        (local $byte_len i32)
        (local.set $byte_len (i32.mul (local.get $len) (i32.const 4)))
        (block $done
          (loop $copy
            (br_if $done (i32.ge_u (local.get $i) (local.get $byte_len)))
            (i32.store8
              (i32.add (i32.const 2048) (local.get $i))
              (i32.load8_u (i32.add (local.get $ptr) (local.get $i))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $copy)))
        (i32.store (i32.const 4096) (i32.const 2048))
        (i32.store offset=4 (i32.const 4096) (local.get $len))
        (i32.const 4096))
    )
    (core instance $i (instantiate $m))
    (func (export "echo") (param "a" (list $p)) (result (list $p))
      (canon lift (core func $i "echo")
        (memory (core memory $i "m"))
        (realloc (core func $i "realloc"))))
  )
  (instance $lin (instantiate $LinCallee (with "pair" (type $pair))))
  (alias export $lin "echo" (func $lin_echo))

  (core type $p (struct (field i16) (field i8)))
  (core type $arr (array (ref $p)))
  (core type $sig (func (param (ref $arr)) (result (ref $arr))))
  (core func $l_lin (canon lower (func $lin_echo) gc (core-type $sig)))

  (core module $gc_caller
    (type $p (struct (field i16) (field i8)))
    (type $arr (array (ref $p)))
    (import "" "echo" (func $echo (param (ref $arr)) (result (ref $arr))))
    (func (export "roundtrip") (result i32)
      (local $out (ref $arr))
      (local.set $out
        (call $echo
          (array.new_fixed $arr 2
            (struct.new $p (i32.const 512) (i32.const -7))
            (struct.new $p (i32.const 9) (i32.const 12)))))
      (i32.add
        (struct.get_u $p 0 (array.get $arr (local.get $out) (i32.const 0)))
        (struct.get_s $p 1 (array.get $arr (local.get $out) (i32.const 0)))))
  )
  (core instance $gc_i (instantiate $gc_caller (with "" (instance (export "echo" (func $l_lin))))))
  (func (export "gc-to-lin-to-gc") (result s32) (canon lift (core func $gc_i "roundtrip") gc))
)

(assert_return (invoke "gc-to-lin-to-gc") (s32.const 505))

;; 4. Fixed-length `list<u32, 3>` GC<->GC and invalid runtime length trap.
(component
  (component $A
    (core module $m
      (type $arr (array i32))
      (func (export "echo") (param (ref $arr)) (result (ref $arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo") (param "a" (list u32 3)) (result (list u32 3))
      (canon lift (core func $i "echo") gc))
  )
  (instance $a (instantiate $A))
  (alias export $a "echo" (func $af))
  (core type $arr (array i32))
  (core type $sig (func (param (ref $arr)) (result (ref $arr))))
  (core func $l (canon lower (func $af) gc (core-type $sig)))
  (core module $m
    (type $arr (array i32))
    (import "" "echo" (func $echo (param (ref $arr)) (result (ref $arr))))
    (func (export "ok") (result i32)
      (local $out (ref $arr))
      (local.set $out
        (call $echo (array.new_fixed $arr 3 (i32.const 10) (i32.const 20) (i32.const 30))))
      (i32.add
        (array.get $arr (local.get $out) (i32.const 0))
        (array.get $arr (local.get $out) (i32.const 2))))
    (func (export "bad-len") (result i32)
      (call $echo (array.new_fixed $arr 2 (i32.const 1) (i32.const 2)))
      array.len)
  )
  (core instance $i (instantiate $m (with "" (instance (export "echo" (func $l))))))
  (func (export "ok") (result u32) (canon lift (core func $i "ok") gc))
  (func (export "bad-len") (result u32) (canon lift (core func $i "bad-len") gc))
)

(assert_return (invoke "ok") (u32.const 40))
(assert_trap (invoke "bad-len") "out-of-bounds")

;; 4b. Linear-Memory <-> GC fixed-length `list<u32, 3>` and `list<u8>`.
(component
  (component $GcCallee
    (core module $m
      (type $u32_3 (array i32))
      (type $u8_arr (array i8))
      (func (export "sum3") (param (ref $u32_3)) (result i32)
        (i32.add
          (i32.add
            (array.get $u32_3 (local.get 0) (i32.const 0))
            (array.get $u32_3 (local.get 0) (i32.const 1)))
          (array.get $u32_3 (local.get 0) (i32.const 2))))
      (func (export "rev3") (param (ref $u32_3)) (result (ref $u32_3))
        (array.new_fixed $u32_3 3
          (array.get $u32_3 (local.get 0) (i32.const 2))
          (array.get $u32_3 (local.get 0) (i32.const 1))
          (array.get $u32_3 (local.get 0) (i32.const 0))))
      (func (export "echo-bytes") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "sum3") (param "a" (list u32 3)) (result u32)
      (canon lift (core func $i "sum3") gc))
    (func (export "rev3") (param "a" (list u32 3)) (result (list u32 3))
      (canon lift (core func $i "rev3") gc))
    (func (export "echo-bytes") (param "a" (list u8)) (result (list u8))
      (canon lift (core func $i "echo-bytes") gc))
  )
  (instance $gc (instantiate $GcCallee))
  (alias export $gc "sum3" (func $sum3))
  (alias export $gc "rev3" (func $rev3))
  (alias export $gc "echo-bytes" (func $echo_bytes))

  (core module $mem_mod
    (memory (export "m") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (i32.const 2048))
  )
  (core instance $mem_inst (instantiate $mem_mod))
  (core func $l_sum3 (canon lower (func $sum3)))
  (core func $l_rev3 (canon lower (func $rev3) (memory (core memory $mem_inst "m"))))
  (core func $l_bytes (canon lower (func $echo_bytes)
    (memory (core memory $mem_inst "m"))
    (realloc (core func $mem_inst "realloc"))))

  (core module $m
    (import "mem" "m" (memory 1))
    (import "" "sum3" (func $sum3 (param i32 i32 i32) (result i32)))
    (import "" "rev3" (func $rev3 (param i32 i32 i32 i32)))
    (import "" "bytes" (func $bytes (param i32 i32 i32)))
    (func (export "lin-sum3") (result i32)
      (call $sum3 (i32.const 10) (i32.const 20) (i32.const 30)))
    (func (export "lin-rev3") (result i32)
      (call $rev3 (i32.const 11) (i32.const 22) (i32.const 33) (i32.const 0))
      (i32.load (i32.const 0)))
    (func (export "lin-bytes") (result i32)
      (i32.store8 (i32.const 512) (i32.const 0xaa))
      (i32.store8 (i32.const 513) (i32.const 0xbb))
      (call $bytes (i32.const 512) (i32.const 2) (i32.const 64))
      (i32.add
        (i32.load8_u (i32.load (i32.const 64)))
        (i32.load8_u (i32.add (i32.load (i32.const 64)) (i32.const 1)))))
  )
  (core instance $i (instantiate $m
    (with "mem" (instance (export "m" (memory $mem_inst "m"))))
    (with "" (instance
      (export "sum3" (func $l_sum3))
      (export "rev3" (func $l_rev3))
      (export "bytes" (func $l_bytes))))))
  (func (export "lin-sum3") (result u32) (canon lift (core func $i "lin-sum3") gc))
  (func (export "lin-rev3") (result u32) (canon lift (core func $i "lin-rev3") gc))
  (func (export "lin-bytes") (result u32) (canon lift (core func $i "lin-bytes") gc))
)

(assert_return (invoke "lin-sum3") (u32.const 60))
(assert_return (invoke "lin-rev3") (u32.const 33))
(assert_return (invoke "lin-bytes") (u32.const 357))

;; 5. Returning nullable `(ref null $arr)` fails `#773` GC validation (lists return non-nullable `(ref $arr)`).
(assert_invalid
  (component
    (core module $m
      (type $arr (array i32))
      (func (export "echo") (param (ref $arr)) (result (ref null $arr))
        (local.get 0))
    )
    (core instance $i (instantiate $m))
    (func (export "echo") (param "a" (list u32)) (result (list u32))
      (canon lift (core func $i "echo") gc))
  )
  "do not match")

;; 6. `list<bool>` canonicalization (`255 -> 1`), `list<char>` invalid-char trap, and `list<flags20>`.
(component
  (type $f20' (flags
    "f0" "f1" "f2" "f3" "f4" "f5" "f6" "f7" "f8" "f9"
    "f10" "f11" "f12" "f13" "f14" "f15" "f16" "f17" "f18" "f19"))
  (export $f20 "f20" (type $f20'))

  (component $GcCallee
    (import "f20" (type $f (eq $f20)))
    (core module $m
      (type $b_arr (array i8))
      (type $c_arr (array i32))
      (type $f_arr (array i32))
      (func (export "bools") (param (ref $b_arr)) (result (ref $b_arr)) local.get 0)
      (func (export "chars") (param (ref $c_arr)) (result i32) (i32.const 1))
      (func (export "flags20") (param (ref $f_arr)) (result (ref $f_arr)) local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "bools") (param "xs" (list bool)) (result (list bool))
      (canon lift (core func $i "bools") gc))
    (func (export "chars") (param "xs" (list char)) (result u32)
      (canon lift (core func $i "chars") gc))
    (func (export "flags20") (param "xs" (list $f)) (result (list $f))
      (canon lift (core func $i "flags20") gc))
  )

  (instance $gc (instantiate $GcCallee (with "f20" (type $f20))))
  (alias export $gc "bools" (func $gc_bools))
  (alias export $gc "chars" (func $gc_chars))
  (alias export $gc "flags20" (func $gc_flags20))

  (core type $b_arr (array i8))
  (core type $c_arr (array i32))
  (core type $f_arr (array i32))

  (core type $sig_bools (func (param (ref $b_arr)) (result (ref $b_arr))))
  (core type $sig_chars (func (param (ref $c_arr)) (result i32)))
  (core type $sig_flags20 (func (param (ref $f_arr)) (result (ref $f_arr))))

  (core func $l_bools (canon lower (func $gc_bools) gc (core-type $sig_bools)))
  (core func $l_chars (canon lower (func $gc_chars) gc (core-type $sig_chars)))
  (core func $l_flags20 (canon lower (func $gc_flags20) gc (core-type $sig_flags20)))

  (core module $m
    (type $b_arr (array i8))
    (type $c_arr (array i32))
    (type $f_arr (array i32))
    (import "" "bools" (func $bools (param (ref $b_arr)) (result (ref $b_arr))))
    (import "" "chars" (func $chars (param (ref $c_arr)) (result i32)))
    (import "" "flags20" (func $flags20 (param (ref $f_arr)) (result (ref $f_arr))))

    (func (export "test-bools-and-flags") (result i32)
      (local $bs (ref $b_arr))
      (local $fs (ref $f_arr))
      (local.set $bs (call $bools (array.new_fixed $b_arr 2 (i32.const 0) (i32.const 255))))
      (if (i32.ne (array.get_u $b_arr (local.get $bs) (i32.const 1)) (i32.const 1))
        (then (unreachable)))
      (local.set $fs (call $flags20 (array.new_fixed $f_arr 1 (i32.const -1))))
      ;; upper 12 bits must be masked to (1 << 20) - 1 = 0xfffff
      (array.get $f_arr (local.get $fs) (i32.const 0)))

    (func (export "bad-char") (result i32)
      (call $chars (array.new_fixed $c_arr 1 (i32.const 0xd800))))
  )
  (core instance $mi (instantiate $m
    (with "" (instance
      (export "bools" (func $l_bools))
      (export "chars" (func $l_chars))
      (export "flags20" (func $l_flags20))))))
  (func (export "test-bools-and-flags") (result u32) (canon lift (core func $mi "test-bools-and-flags") gc))
  (func (export "bad-char") (result u32) (canon lift (core func $mi "bad-char") gc))
)
(assert_return (invoke "test-bools-and-flags") (u32.const 0xfffff))
(assert_trap (invoke "bad-char") "invalid `char` bit pattern")

;; Fixed-length inner `list<u32, 2>` given runtime len=1 traps on GC->Linear.
(component
  (component $LinCallee
    (core module $m
      (memory (export "m") 1)
      (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 1024))
      (func (export "inner2") (param i32 i32) (result i32) (i32.const 0)))
    (core instance $i (instantiate $m))
    (func (export "inner2") (param "xs" (list (list u32 2))) (result u32)
      (canon lift (core func $i "inner2") (memory (core memory $i "m")) (realloc (core func $i "realloc")))))
  (instance $lin (instantiate $LinCallee))
  (alias export $lin "inner2" (func $lin_inner2))
  (core type $inner2 (array i32))
  (core type $outer_inner2 (array (ref $inner2)))
  (core type $sig_inner2 (func (param (ref $outer_inner2)) (result i32)))
  (core func $l_inner2 (canon lower (func $lin_inner2) gc (core-type $sig_inner2)))
  (core module $m
    (type $inner2 (array i32))
    (type $outer_inner2 (array (ref $inner2)))
    (import "" "inner2" (func $inner2 (param (ref $outer_inner2)) (result i32)))
    (func (export "bad-inner-len") (result i32)
      (call $inner2 (array.new_fixed $outer_inner2 1 (array.new_fixed $inner2 1 (i32.const 9))))))
  (core instance $mi (instantiate $m (with "" (instance (export "inner2" (func $l_inner2))))))
  (func (export "bad-inner-len") (result u32) (canon lift (core func $mi "bad-inner-len") gc))
)
(assert_trap (invoke "bad-inner-len") "list content out-of-bounds")
