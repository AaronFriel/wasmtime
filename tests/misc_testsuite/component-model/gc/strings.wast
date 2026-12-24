;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; Tests for component model `string` under the GC data model:
;; - `utf8` `(array i8)`
;; - `utf16` `(array i16)`
;; - `latin1+utf16` `(ref array)` (runtime `(array i8)` vs `(array i16)`)
;; - GC <-> GC, Linear <-> GC, GC <-> Linear transcoding
;; - strings inside records & lists
;; - invalid UTF-8, unpaired UTF-16 surrogate, and out-of-bounds traps

;; 1. GC <-> GC transcoding across `utf8`, `utf16`, and `latin1+utf16`.
(component
  (component $Callee
    (core module $m
      (type $u8 (array i8))
      (type $u16 (array i16))

      (func (export "echo-utf8") (param (ref $u8)) (result (ref $u8))
        local.get 0)

      (func (export "echo-utf16") (param (ref $u16)) (result (ref $u16))
        local.get 0)

      (func (export "echo-compact") (param (ref array)) (result (ref array))
        local.get 0)

      ;; Produces UTF-16 "a🦀" = [0x61, 0xd83e, 0xdd80]
      (func (export "emoji-utf16") (result (ref $u16))
        (array.new_fixed $u16 3 (i32.const 0x61) (i32.const 0xd83e) (i32.const 0xdd80)))

      ;; Produces compact Latin-1 "éa" as (array i8) = [0xe9, 0x61]
      (func (export "latin1-compact") (result (ref array))
        (array.new_fixed $u8 2 (i32.const 0xe9) (i32.const 0x61)))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-utf8") (param "s" string) (result string)
      (canon lift (core func $i "echo-utf8") string-encoding=utf8 gc))
    (func (export "echo-utf16") (param "s" string) (result string)
      (canon lift (core func $i "echo-utf16") string-encoding=utf16 gc))
    (func (export "echo-compact") (param "s" string) (result string)
      (canon lift (core func $i "echo-compact") string-encoding=latin1+utf16 gc))
    (func (export "emoji-utf16") (result string)
      (canon lift (core func $i "emoji-utf16") string-encoding=utf16 gc))
    (func (export "latin1-compact") (result string)
      (canon lift (core func $i "latin1-compact") string-encoding=latin1+utf16 gc))
  )

  (instance $c (instantiate $Callee))
  (alias export $c "echo-utf8" (func $c_u8))
  (alias export $c "echo-utf16" (func $c_u16))
  (alias export $c "echo-compact" (func $c_compact))
  (alias export $c "emoji-utf16" (func $c_emoji))
  (alias export $c "latin1-compact" (func $c_latin1))

  (core type $u8 (array i8))
  (core type $u16 (array i16))
  (core type $sig_u8 (func (param (ref $u8)) (result (ref $u8))))
  (core type $sig_u16 (func (param (ref $u16)) (result (ref $u16))))
  (core type $sig_compact (func (param (ref array)) (result (ref array))))
  (core type $sig_res_u8 (func (result (ref $u8))))
  (core type $sig_res_compact (func (result (ref array))))

  ;; Same encoding & cross-encoding lowerings
  (core func $u8_to_u8 (canon lower (func $c_u8) string-encoding=utf8 gc (core-type $sig_u8)))
  (core func $u16_via_u8 (canon lower (func $c_u8) string-encoding=utf16 gc (core-type $sig_u16)))
  (core func $compact_via_u8 (canon lower (func $c_u8) string-encoding=latin1+utf16 gc (core-type $sig_compact)))
  (core func $u8_via_u16 (canon lower (func $c_u16) string-encoding=utf8 gc (core-type $sig_u8)))
  (core func $u8_via_compact (canon lower (func $c_compact) string-encoding=utf8 gc (core-type $sig_u8)))
  (core func $u16_via_compact (canon lower (func $c_compact) string-encoding=utf16 gc (core-type $sig_u16)))
  (core func $emoji_as_u8 (canon lower (func $c_emoji) string-encoding=utf8 gc (core-type $sig_res_u8)))
  (core func $emoji_as_compact (canon lower (func $c_emoji) string-encoding=latin1+utf16 gc (core-type $sig_res_compact)))
  (core func $latin1_as_u8 (canon lower (func $c_latin1) string-encoding=utf8 gc (core-type $sig_res_u8)))
  (core func $latin1_as_compact (canon lower (func $c_latin1) string-encoding=latin1+utf16 gc (core-type $sig_res_compact)))

  (core module $m
    (type $u8 (array i8))
    (type $u16 (array i16))
    (import "" "u8_to_u8" (func $u8_to_u8 (param (ref $u8)) (result (ref $u8))))
    (import "" "u16_via_u8" (func $u16_via_u8 (param (ref $u16)) (result (ref $u16))))
    (import "" "compact_via_u8" (func $compact_via_u8 (param (ref array)) (result (ref array))))
    (import "" "u8_via_u16" (func $u8_via_u16 (param (ref $u8)) (result (ref $u8))))
    (import "" "u8_via_compact" (func $u8_via_compact (param (ref $u8)) (result (ref $u8))))
    (import "" "u16_via_compact" (func $u16_via_compact (param (ref $u16)) (result (ref $u16))))
    (import "" "emoji_as_u8" (func $emoji_as_u8 (result (ref $u8))))
    (import "" "emoji_as_compact" (func $emoji_as_compact (result (ref array))))
    (import "" "latin1_as_u8" (func $latin1_as_u8 (result (ref $u8))))
    (import "" "latin1_as_compact" (func $latin1_as_compact (result (ref array))))

    (func (export "test-empty-and-utf8") (result i32)
      (local $out (ref $u8))
      (if (i32.ne (array.len (call $u8_to_u8 (array.new_fixed $u8 0))) (i32.const 0))
        (then (unreachable)))
      ;; "café" = [0x63, 0x61, 0x66, 0xc3, 0xa9]
      (local.set $out
        (call $u8_to_u8
          (array.new_fixed $u8 5 (i32.const 0x63) (i32.const 0x61) (i32.const 0x66) (i32.const 0xc3) (i32.const 0xa9))))
      (i32.add
        (i32.mul (array.len (local.get $out)) (i32.const 1000))
        (array.get_u $u8 (local.get $out) (i32.const 4))))

    (func (export "test-cross-utf16") (result i32)
      (local $out16 (ref $u16))
      (local $out8 (ref $u8))
      ;; "café🦀" in UTF-16: [0x63, 0x61, 0x66, 0xe9, 0xd83e, 0xdd80]
      (local.set $out16
        (call $u16_via_u8
          (array.new_fixed $u16 6
            (i32.const 0x63) (i32.const 0x61) (i32.const 0x66)
            (i32.const 0xe9) (i32.const 0xd83e) (i32.const 0xdd80))))
      (if (i32.ne (array.len (local.get $out16)) (i32.const 6)) (then (unreachable)))
      (if (i32.ne (array.get_u $u16 (local.get $out16) (i32.const 4)) (i32.const 0xd83e)) (then (unreachable)))

      ;; Also u8 -> u16 callee -> u8
      (local.set $out8
        (call $u8_via_u16
          (array.new_fixed $u8 4 (i32.const 0xf0) (i32.const 0x9f) (i32.const 0xa6) (i32.const 0x80))))
      (if (i32.ne (array.len (local.get $out8)) (i32.const 4)) (then (unreachable)))
      (array.get_u $u8 (local.get $out8) (i32.const 3)))

    (func (export "test-compact-roundtrips") (result i32)
      (local $cmp (ref array))
      (local $c8 (ref $u8))
      (local $c16 (ref $u16))

      ;; Compact Latin-1 [0xe9, 0x61] passed through utf8 callee -> still (array i8) [0xe9, 0x61]
      (local.set $cmp
        (call $compact_via_u8 (array.new_fixed $u8 2 (i32.const 0xe9) (i32.const 0x61))))
      (if (i32.eqz (ref.test (ref $u8) (local.get $cmp))) (then (unreachable)))
      (local.set $c8 (ref.cast (ref $u8) (local.get $cmp)))
      (if (i32.ne (array.get_u $u8 (local.get $c8) (i32.const 0)) (i32.const 0xe9)) (then (unreachable)))

      ;; Compact non-Latin1 [0x0100, 0x61] passed through utf8 callee -> (array i16)
      (local.set $cmp
        (call $compact_via_u8 (array.new_fixed $u16 2 (i32.const 0x0100) (i32.const 0x61))))
      (if (i32.eqz (ref.test (ref $u16) (local.get $cmp))) (then (unreachable)))
      (local.set $c16 (ref.cast (ref $u16) (local.get $cmp)))
      (if (i32.ne (array.get_u $u16 (local.get $c16) (i32.const 0)) (i32.const 0x0100)) (then (unreachable)))

      ;; "a🦀" utf16 -> utf8 = [0x61, 0xf0, 0x9f, 0xa6, 0x80]
      (local.set $c8 (call $emoji_as_u8))
      (if (i32.ne (array.len (local.get $c8)) (i32.const 5)) (then (unreachable)))
      (if (i32.ne (array.get_u $u8 (local.get $c8) (i32.const 1)) (i32.const 0xf0)) (then (unreachable)))

      ;; "a🦀" utf16 -> compact must stay (array i16)
      (local.set $cmp (call $emoji_as_compact))
      (if (i32.eqz (ref.test (ref $u16) (local.get $cmp))) (then (unreachable)))

      ;; "éa" compact (array i8) -> utf8 = [0xc3, 0xa9, 0x61]
      (local.set $c8 (call $latin1_as_u8))
      (if (i32.ne (array.len (local.get $c8)) (i32.const 3)) (then (unreachable)))
      (if (i32.ne (array.get_u $u8 (local.get $c8) (i32.const 0)) (i32.const 0xc3)) (then (unreachable)))

      ;; "éa" compact -> compact = (array i8)
      (local.set $cmp (call $latin1_as_compact))
      (if (i32.eqz (ref.test (ref $u8) (local.get $cmp))) (then (unreachable)))

      ;; utf8 & utf16 through compact callee
      (local.set $c8 (call $u8_via_compact (array.new_fixed $u8 3 (i32.const 0xe2) (i32.const 0x82) (i32.const 0xac))))
      (if (i32.ne (array.len (local.get $c8)) (i32.const 3)) (then (unreachable)))
      (local.set $c16 (call $u16_via_compact (array.new_fixed $u16 1 (i32.const 0x20ac))))
      (array.get_u $u16 (local.get $c16) (i32.const 0)))
  )

  ;; Instantiate harness module
  (core instance $mi (instantiate $m
    (with "" (instance
      (export "u8_to_u8" (func $u8_to_u8))
      (export "u16_via_u8" (func $u16_via_u8))
      (export "compact_via_u8" (func $compact_via_u8))
      (export "u8_via_u16" (func $u8_via_u16))
      (export "u8_via_compact" (func $u8_via_compact))
      (export "u16_via_compact" (func $u16_via_compact))
      (export "emoji_as_u8" (func $emoji_as_u8))
      (export "emoji_as_compact" (func $emoji_as_compact))
      (export "latin1_as_u8" (func $latin1_as_u8))
      (export "latin1_as_compact" (func $latin1_as_compact))
    ))))
  (func (export "test-empty-and-utf8") (result s32)
    (canon lift (core func $mi "test-empty-and-utf8") gc))
  (func (export "test-cross-utf16") (result s32)
    (canon lift (core func $mi "test-cross-utf16") gc))
  (func (export "test-compact-roundtrips") (result s32)
    (canon lift (core func $mi "test-compact-roundtrips") gc))
)
(assert_return (invoke "test-empty-and-utf8") (s32.const 5169))
(assert_return (invoke "test-cross-utf16") (s32.const 0x80))
(assert_return (invoke "test-compact-roundtrips") (s32.const 0x20ac))

;; 2. Linear <-> GC string transcoding across `utf8`, `utf16`, `latin1+utf16`, plus compound records/lists.
(component
  (type $person' (record (field "name" string) (field "tags" (list string))))
  (export $person "person" (type $person'))

  (component $GcSide
    (import "person" (type $p (eq $person)))
    (core module $m
      (type $u8 (array i8))
      (type $tags (array (ref $u8)))

      (func (export "echo-utf8") (param (ref $u8)) (result (ref $u8))
        local.get 0)

      (func (export "echo-compact") (param (ref array)) (result (ref array))
        local.get 0)

      (func (export "echo-person") (param (ref $u8) (ref $tags)) (result (ref $u8) (ref $tags))
        local.get 0
        local.get 1)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-utf8") (param "s" string) (result string)
      (canon lift (core func $i "echo-utf8") string-encoding=utf8 gc))
    (func (export "echo-compact") (param "s" string) (result string)
      (canon lift (core func $i "echo-compact") string-encoding=latin1+utf16 gc))
    (func (export "echo-person") (param "p" $p) (result $p)
      (canon lift (core func $i "echo-person") string-encoding=utf8 gc))
  )

  (component $LinearSide
    (import "person" (type $p (eq $person)))
    (core module $m
      (memory (export "mem") 1)
      (global $bump (mut i32) (i32.const 1024))
      (func (export "realloc") (param i32 i32 i32 i32) (result i32)
        (local $ptr i32)
        (local.set $ptr
          (i32.and
            (i32.add (global.get $bump) (i32.sub (local.get 2) (i32.const 1)))
            (i32.xor (i32.sub (local.get 2) (i32.const 1)) (i32.const -1))))
        (global.set $bump (i32.add (local.get $ptr) (local.get 3)))
        (local.get $ptr))

      (func (export "echo-utf8") (param i32 i32) (result i32)
        (local $ret i32)
        (local.set $ret (i32.const 64))
        (i32.store (local.get $ret) (local.get 0))
        (i32.store offset=4 (local.get $ret) (local.get 1))
        (local.get $ret))

      (func (export "echo-compact") (param i32 i32) (result i32)
        (local $ret i32)
        (local.set $ret (i32.const 128))
        (i32.store (local.get $ret) (local.get 0))
        (i32.store offset=4 (local.get $ret) (local.get 1))
        (local.get $ret))
    )
    (core instance $i (instantiate $m))
    (func (export "echo-utf8") (param "s" string) (result string)
      (canon lift (core func $i "echo-utf8") (memory (core memory $i "mem")) (realloc (core func $i "realloc")) string-encoding=utf8))
    (func (export "echo-compact") (param "s" string) (result string)
      (canon lift (core func $i "echo-compact") (memory (core memory $i "mem")) (realloc (core func $i "realloc")) string-encoding=latin1+utf16))
  )

  (instance $gc (instantiate $GcSide (with "person" (type $person))))
  (instance $lin (instantiate $LinearSide (with "person" (type $person))))
  (alias export $gc "echo-utf8" (func $gc_echo_utf8))
  (alias export $gc "echo-compact" (func $gc_echo_compact))
  (alias export $gc "echo-person" (func $gc_echo_person))
  (alias export $lin "echo-utf8" (func $lin_echo_utf8))
  (alias export $lin "echo-compact" (func $lin_echo_compact))

  ;; Linear caller invoking GC callee
  (core module $lin_caller_mem
    (memory (export "mem") 1)
    (global $bump (mut i32) (i32.const 2048))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $ptr i32)
      (local.set $ptr
        (i32.and
          (i32.add (global.get $bump) (i32.sub (local.get 2) (i32.const 1)))
          (i32.xor (i32.sub (local.get 2) (i32.const 1)) (i32.const -1))))
      (global.set $bump (i32.add (local.get $ptr) (local.get 3)))
      (local.get $ptr))
  )
  (core instance $lmem (instantiate $lin_caller_mem))
  (core func $gc_u8_from_lin_u8 (canon lower (func $gc_echo_utf8) (memory (core memory $lmem "mem")) (realloc (core func $lmem "realloc")) string-encoding=utf8))
  (core func $gc_u8_from_lin_u16 (canon lower (func $gc_echo_utf8) (memory (core memory $lmem "mem")) (realloc (core func $lmem "realloc")) string-encoding=utf16))
  (core func $gc_u8_from_lin_compact (canon lower (func $gc_echo_utf8) (memory (core memory $lmem "mem")) (realloc (core func $lmem "realloc")) string-encoding=latin1+utf16))
  (core func $gc_cmp_from_lin_compact (canon lower (func $gc_echo_compact) (memory (core memory $lmem "mem")) (realloc (core func $lmem "realloc")) string-encoding=latin1+utf16))
  (core func $gc_person_from_lin (canon lower (func $gc_echo_person) (memory (core memory $lmem "mem")) (realloc (core func $lmem "realloc")) string-encoding=utf8))

  ;; GC caller invoking Linear callee
  (core type $u8 (array i8))
  (core type $sig_u8 (func (param (ref $u8)) (result (ref $u8))))
  (core type $sig_compact (func (param (ref array)) (result (ref array))))
  (core func $lin_u8_from_gc_u8 (canon lower (func $lin_echo_utf8) string-encoding=utf8 gc (core-type $sig_u8)))
  (core func $lin_cmp_from_gc_u8 (canon lower (func $lin_echo_compact) string-encoding=utf8 gc (core-type $sig_u8)))
  (core func $lin_cmp_from_gc_cmp (canon lower (func $lin_echo_compact) string-encoding=latin1+utf16 gc (core-type $sig_compact)))

  (core module $lin_caller
    (import "" "mem" (memory 1))
    (import "" "u8_u8" (func $u8_u8 (param i32 i32 i32)))
    (import "" "u8_u16" (func $u8_u16 (param i32 i32 i32)))
    (import "" "u8_cmp" (func $u8_cmp (param i32 i32 i32)))
    (import "" "cmp_cmp" (func $cmp_cmp (param i32 i32 i32)))
    (import "" "person_lin" (func $person_lin (param i32 i32 i32 i32 i32)))

    (func (export "test-lin-to-gc") (result i32)
      ;; Linear utf8 "hi!" at 100
      (i32.store8 (i32.const 100) (i32.const 0x68))
      (i32.store8 (i32.const 101) (i32.const 0x69))
      (i32.store8 (i32.const 102) (i32.const 0x21))
      (call $u8_u8 (i32.const 100) (i32.const 3) (i32.const 200))
      (if (i32.ne (i32.load (i32.const 204)) (i32.const 3)) (then (unreachable)))
      (if (i32.ne (i32.load8_u (i32.load (i32.const 200))) (i32.const 0x68)) (then (unreachable)))

      ;; Linear utf16 "é" = [0x00e9] at 120
      (i32.store16 (i32.const 120) (i32.const 0x00e9))
      (call $u8_u16 (i32.const 120) (i32.const 1) (i32.const 220))
      (if (i32.ne (i32.load (i32.const 224)) (i32.const 1)) (then (unreachable)))
      (if (i32.ne (i32.load16_u (i32.load (i32.const 220))) (i32.const 0x00e9)) (then (unreachable)))

      ;; Linear latin1 [0xe9, 0x61] -> GC utf8 -> Linear latin1 untagged
      (i32.store8 (i32.const 140) (i32.const 0xe9))
      (i32.store8 (i32.const 141) (i32.const 0x61))
      (call $u8_cmp (i32.const 140) (i32.const 2) (i32.const 240))
      (if (i32.ne (i32.load (i32.const 244)) (i32.const 2)) (then (unreachable)))
      (if (i32.ne (i32.load8_u (i32.load (i32.const 240))) (i32.const 0xe9)) (then (unreachable)))

      ;; Linear utf16 tagged [0xd83e, 0xdd80] -> GC compact -> Linear compact tagged
      (i32.store16 (i32.const 160) (i32.const 0xd83e))
      (i32.store16 (i32.const 162) (i32.const 0xdd80))
      (call $cmp_cmp (i32.const 160) (i32.const 0x80000002) (i32.const 260))
      (if (i32.ne (i32.load (i32.const 264)) (i32.const 0x80000002)) (then (unreachable)))

      ;; Record + list<string>: person { name: "ok", tags: ["a", "b"] }
      (i32.store16 (i32.const 300) (i32.const 0x6b6f)) ;; "ok"
      (i32.store8 (i32.const 310) (i32.const 0x61))    ;; "a"
      (i32.store8 (i32.const 312) (i32.const 0x62))    ;; "b"
      ;; tags array at 320: (ptr, len) x 2
      (i32.store (i32.const 320) (i32.const 310))
      (i32.store (i32.const 324) (i32.const 1))
      (i32.store (i32.const 328) (i32.const 312))
      (i32.store (i32.const 332) (i32.const 1))
      (call $person_lin (i32.const 300) (i32.const 2) (i32.const 320) (i32.const 2) (i32.const 400))
      ;; Result layout at 400: name_ptr(400), name_len(404), tags_ptr(408), tags_len(412)
      (if (i32.ne (i32.load (i32.const 404)) (i32.const 2)) (then (unreachable)))
      (if (i32.ne (i32.load (i32.const 412)) (i32.const 2)) (then (unreachable)))
      (i32.load8_u (i32.load (i32.load (i32.const 408)))))
  )

  (core module $gc_caller
    (type $u8 (array i8))
    (type $u16 (array i16))
    (import "" "lin_u8" (func $lin_u8 (param (ref $u8)) (result (ref $u8))))
    (import "" "lin_cmp_u8" (func $lin_cmp_u8 (param (ref $u8)) (result (ref $u8))))
    (import "" "lin_cmp_cmp" (func $lin_cmp_cmp (param (ref array)) (result (ref array))))

    (func (export "test-gc-to-lin") (result i32)
      (local $out8 (ref $u8))
      (local $cmp (ref array))
      (local.set $out8
        (call $lin_u8 (array.new_fixed $u8 3 (i32.const 0x61) (i32.const 0x62) (i32.const 0x63))))
      (if (i32.ne (array.len (local.get $out8)) (i32.const 3)) (then (unreachable)))

      (local.set $out8
        (call $lin_cmp_u8 (array.new_fixed $u8 2 (i32.const 0xc3) (i32.const 0xa9))))
      (if (i32.ne (array.len (local.get $out8)) (i32.const 2)) (then (unreachable)))

      ;; Latin1 array -> Linear compact -> GC compact stays (array i8)
      (local.set $cmp
        (call $lin_cmp_cmp (array.new_fixed $u8 2 (i32.const 0xe9) (i32.const 0x61))))
      (if (i32.eqz (ref.test (ref $u8) (local.get $cmp))) (then (unreachable)))

      ;; Non-Latin1 UTF-16 array -> Linear compact -> GC compact stays (array i16)
      (local.set $cmp
        (call $lin_cmp_cmp (array.new_fixed $u16 2 (i32.const 0xd83e) (i32.const 0xdd80))))
      (if (i32.eqz (ref.test (ref $u16) (local.get $cmp))) (then (unreachable)))
      (array.len (local.get $cmp)))
  )

  (core instance $lc (instantiate $lin_caller
    (with "" (instance
      (export "mem" (memory $lmem "mem"))
      (export "u8_u8" (func $gc_u8_from_lin_u8))
      (export "u8_u16" (func $gc_u8_from_lin_u16))
      (export "u8_cmp" (func $gc_u8_from_lin_compact))
      (export "cmp_cmp" (func $gc_cmp_from_lin_compact))
      (export "person_lin" (func $gc_person_from_lin))
    ))))
  (core instance $gc_c (instantiate $gc_caller
    (with "" (instance
      (export "lin_u8" (func $lin_u8_from_gc_u8))
      (export "lin_cmp_u8" (func $lin_cmp_from_gc_u8))
      (export "lin_cmp_cmp" (func $lin_cmp_from_gc_cmp))
    ))))
  (func (export "test-lin-to-gc") (result s32)
    (canon lift (core func $lc "test-lin-to-gc") gc))
  (func (export "test-gc-to-lin") (result s32)
    (canon lift (core func $gc_c "test-gc-to-lin") gc))
)
(assert_return (invoke "test-lin-to-gc") (s32.const 0x61))
(assert_return (invoke "test-gc-to-lin") (s32.const 2))

;; 3. Invalid UTF-8 / UTF-16 / out-of-bounds traps under GC.
(component
  (component $Callee
    (core module $m
      (type $u8 (array i8))
      (func (export "take-utf8") (param (ref $u8)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-utf8") (param "s" string) (result s32)
      (canon lift (core func $i "take-utf8") string-encoding=utf8 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-utf8" (func $c_u8))
  (core type $u8 (array i8))
  (core type $sig_u8 (func (param (ref $u8)) (result i32)))
  (core func $l_u8 (canon lower (func $c_u8) string-encoding=utf8 gc (core-type $sig_u8)))
  (core module $m
    (type $u8 (array i8))
    (import "" "u8" (func $u8 (param (ref $u8)) (result i32)))
    (func (export "bad-utf8") (result i32)
      (call $u8 (array.new_fixed $u8 1 (i32.const 0xff)))))
  (core instance $mi (instantiate $m (with "" (instance (export "u8" (func $l_u8))))))
  (func (export "bad-utf8") (result s32) (canon lift (core func $mi "bad-utf8") gc))
)
(assert_trap (invoke "bad-utf8") "invalid utf8 encoding")

(component
  (component $Callee
    (core module $m
      (type $u16 (array i16))
      (func (export "take-utf16") (param (ref $u16)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-utf16") (param "s" string) (result s32)
      (canon lift (core func $i "take-utf16") string-encoding=utf16 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-utf16" (func $c_u16))
  (core type $u16 (array i16))
  (core type $sig_u16 (func (param (ref $u16)) (result i32)))
  (core func $l_u16 (canon lower (func $c_u16) string-encoding=utf16 gc (core-type $sig_u16)))
  (core module $m
    (type $u16 (array i16))
    (import "" "u16" (func $u16 (param (ref $u16)) (result i32)))
    (func (export "bad-utf16") (result i32)
      (call $u16 (array.new_fixed $u16 1 (i32.const 0xd800)))))
  (core instance $mi (instantiate $m (with "" (instance (export "u16" (func $l_u16))))))
  (func (export "bad-utf16") (result s32) (canon lift (core func $mi "bad-utf16") gc))
)
(assert_trap (invoke "bad-utf16") "invalid utf16 encoding")

(component
  (component $Callee
    (core module $m
      (func (export "take-compact") (param (ref array)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-compact") (param "s" string) (result s32)
      (canon lift (core func $i "take-compact") string-encoding=latin1+utf16 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-compact" (func $c_cmp))
  (core type $sig_cmp (func (param (ref array)) (result i32)))
  (core func $l_cmp (canon lower (func $c_cmp) string-encoding=latin1+utf16 gc (core-type $sig_cmp)))
  (core module $m
    (type $u16 (array i16))
    (import "" "cmp" (func $cmp (param (ref array)) (result i32)))
    (func (export "bad-compact-utf16") (result i32)
      (call $cmp (array.new_fixed $u16 1 (i32.const 0xdead)))))
  (core instance $mi (instantiate $m (with "" (instance (export "cmp" (func $l_cmp))))))
  (func (export "bad-compact-utf16") (result s32) (canon lift (core func $mi "bad-compact-utf16") gc))
)
(assert_trap (invoke "bad-compact-utf16") "invalid utf16 encoding")

(component
  (component $Callee
    (core module $m
      (type $u8 (array i8))
      (func (export "take-utf8") (param (ref $u8)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-utf8") (param "s" string) (result s32)
      (canon lift (core func $i "take-utf8") string-encoding=utf8 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-utf8" (func $c_u8))
  (core module $m_mem
    (memory (export "mem") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 0)))
  (core instance $lm (instantiate $m_mem))
  (core func $l_u8_lin (canon lower (func $c_u8) (memory (core memory $lm "mem")) (realloc (core func $lm "realloc")) string-encoding=utf8))
  (core module $m
    (import "" "u8_lin" (func $u8_lin (param i32 i32) (result i32)))
    (func (export "oob-linear") (result i32)
      (call $u8_lin (i32.const 65535) (i32.const 10))))
  (core instance $mi (instantiate $m (with "" (instance (export "u8_lin" (func $l_u8_lin))))))
  (func (export "oob-linear") (result s32) (canon lift (core func $mi "oob-linear") gc))
)
(assert_trap (invoke "oob-linear") "string content out-of-bounds")

;; Reject mutable `(array (mut i8))` and invalid element `(array i32)` passed to `latin1+utf16`.
(component
  (component $Callee
    (core module $m
      (func (export "take-compact") (param (ref array)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-compact") (param "s" string) (result s32)
      (canon lift (core func $i "take-compact") string-encoding=latin1+utf16 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-compact" (func $c_cmp))
  (core type $sig_cmp (func (param (ref array)) (result i32)))
  (core func $l_cmp (canon lower (func $c_cmp) string-encoding=latin1+utf16 gc (core-type $sig_cmp)))
  (core module $m
    (type $mut_i8 (array (mut i8)))
    (import "" "cmp" (func $cmp (param (ref array)) (result i32)))
    (func (export "mut-arr") (result i32)
      (call $cmp (array.new_fixed $mut_i8 1 (i32.const 0x61)))))
  (core instance $mi (instantiate $m (with "" (instance (export "cmp" (func $l_cmp))))))
  (func (export "mut-arr") (result s32) (canon lift (core func $mi "mut-arr") gc))
)
(assert_trap (invoke "mut-arr") "expected final immutable singleton-rec-group GC array for string")

(component
  (component $Callee
    (core module $m
      (func (export "take-compact") (param (ref array)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "take-compact") (param "s" string) (result s32)
      (canon lift (core func $i "take-compact") string-encoding=latin1+utf16 gc)))
  (instance $c (instantiate $Callee))
  (alias export $c "take-compact" (func $c_cmp))
  (core type $sig_cmp (func (param (ref array)) (result i32)))
  (core func $l_cmp (canon lower (func $c_cmp) string-encoding=latin1+utf16 gc (core-type $sig_cmp)))
  (core module $m
    (type $i32_arr (array i32))
    (import "" "cmp" (func $cmp (param (ref array)) (result i32)))
    (func (export "i32-arr") (result i32)
      (call $cmp (array.new_fixed $i32_arr 1 (i32.const 0x61)))))
  (core instance $mi (instantiate $m (with "" (instance (export "cmp" (func $l_cmp))))))
  (func (export "i32-arr") (result s32) (canon lift (core func $mi "i32-arr") gc))
)
(assert_trap (invoke "i32-arr") "incompatible with encoding")
