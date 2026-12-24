;;! component_model_gc = true
;;! component_model_fixed_length_lists = true
;;! multi_memory = true
;;! gc = true

;; Baseline (`cm_gc_zero_copy = false` by default) identity (`ref.eq`) checks:
;; GC->GC crossings copy validated values across component boundaries, so
;; `ref.eq` returns `0` for `list<u8>`, nested `record`, `list<record>`, and
;; overflow `record`, as well as non-eligible validated types (`list<bool>`,
;; `list<char>`, `string`, `variant`, `list<u8, 4>`).

(component
  (component $Callee
    (type $pair' (record (field "a" u32) (field "b" u64)))
    (export $pair "pair" (type $pair'))
    (type $box' (record (field "tag" u32) (field "p" $pair)))
    (export $box "box" (type $box'))
    (type $var' (variant (case "none") (case "some" u32)))
    (export $var "var" (type $var'))

    (core module $m
      (type $u8_arr (array i8))
      (type $pair (struct (field i32) (field i64)))
      (type $box (struct (field i32) (field (ref $pair))))
      (type $box_arr (array (ref $box)))
      (type $pair_arr (array (ref $pair)))
      (rec
        (type $v (sub (struct (field i8))))
        (type $v0 (sub final $v (struct (field i8))))
        (type $v1 (sub final $v (struct (field i8) (field i32))))
      )

      (func (export "echo-bytes") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-boxes") (param (ref $box_arr)) (result (ref $box_arr))
        local.get 0)
      (func (export "echo-pairs") (param (ref $pair_arr)) (result (ref $pair_arr))
        local.get 0)
      (func (export "echo-bools") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-str") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
      (func (export "echo-var") (param (ref $v)) (result (ref $v))
        local.get 0)
      (func (export "echo-fixed4") (param (ref $u8_arr)) (result (ref $u8_arr))
        local.get 0)
    )
    (core instance $i (instantiate $m))
    (func (export "echo-bytes") (param "x" (list u8)) (result (list u8))
      (canon lift (core func $i "echo-bytes") gc))
    (func (export "echo-boxes") (param "x" (list $box)) (result (list $box))
      (canon lift (core func $i "echo-boxes") gc))
    (func (export "echo-pairs") (param "x" (list $pair)) (result (list $pair))
      (canon lift (core func $i "echo-pairs") gc))
    (func (export "echo-bools") (param "x" (list bool)) (result (list bool))
      (canon lift (core func $i "echo-bools") gc))
    (func (export "echo-str") (param "x" string) (result string)
      (canon lift (core func $i "echo-str") string-encoding=utf8 gc))
    (func (export "echo-var") (param "x" $var) (result $var)
      (canon lift (core func $i "echo-var") gc))
    (func (export "echo-fixed4") (param "x" (list u8 4)) (result (list u8 4))
      (canon lift (core func $i "echo-fixed4") gc))
  )

  (instance $cal (instantiate $Callee))
  (alias export $cal "box" (type $box))
  (alias export $cal "pair" (type $pair))
  (alias export $cal "echo-bytes" (func $echo_bytes))
  (alias export $cal "echo-boxes" (func $echo_boxes))
  (alias export $cal "echo-pairs" (func $echo_pairs))
  (alias export $cal "echo-bools" (func $echo_bools))
  (alias export $cal "echo-str" (func $echo_str))
  (alias export $cal "echo-var" (func $echo_var))
  (alias export $cal "echo-fixed4" (func $echo_fixed4))

  (core type $u8_arr (array i8))
  (core type $c_pair (struct (field i32) (field i64)))
  (core type $c_box (struct (field i32) (field (ref $c_pair))))
  (core type $c_box_arr (array (ref $c_box)))
  (core type $c_pair_arr (array (ref $c_pair)))
  (core rec
    (type $v (sub (struct (field i8))))
    (type $v0 (sub final $v (struct (field i8))))
    (type $v1 (sub final $v (struct (field i8) (field i32))))
  )
  (core type $sig_bytes (func (param (ref $u8_arr)) (result (ref $u8_arr))))
  (core type $sig_boxes (func (param (ref $c_box_arr)) (result (ref $c_box_arr))))
  (core type $sig_pairs (func (param (ref $c_pair_arr)) (result (ref $c_pair_arr))))
  (core type $sig_var (func (param (ref $v)) (result (ref $v))))

  (core func $l_bytes (canon lower (func $echo_bytes) gc (core-type $sig_bytes)))
  (core func $l_boxes (canon lower (func $echo_boxes) gc (core-type $sig_boxes)))
  (core func $l_pairs (canon lower (func $echo_pairs) gc (core-type $sig_pairs)))
  (core func $l_bools (canon lower (func $echo_bools) gc (core-type $sig_bytes)))
  (core func $l_str (canon lower (func $echo_str) string-encoding=utf8 gc (core-type $sig_bytes)))
  (core func $l_var (canon lower (func $echo_var) gc (core-type $sig_var)))
  (core func $l_fixed4 (canon lower (func $echo_fixed4) gc (core-type $sig_bytes)))

  (core module $m
    (type $u8_arr (array i8))
    (type $c_pair (struct (field i32) (field i64)))
    (type $c_box (struct (field i32) (field (ref $c_pair))))
    (type $c_box_arr (array (ref $c_box)))
    (type $c_pair_arr (array (ref $c_pair)))
    (rec
      (type $v (sub (struct (field i8))))
      (type $v0 (sub final $v (struct (field i8))))
      (type $v1 (sub final $v (struct (field i8) (field i32))))
    )
    (import "" "bytes" (func $bytes (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "boxes" (func $boxes (param (ref $c_box_arr)) (result (ref $c_box_arr))))
    (import "" "pairs" (func $pairs (param (ref $c_pair_arr)) (result (ref $c_pair_arr))))
    (import "" "bools" (func $bools (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "str" (func $str (param (ref $u8_arr)) (result (ref $u8_arr))))
    (import "" "var" (func $var (param (ref $v)) (result (ref $v))))
    (import "" "fixed4" (func $fixed4 (param (ref $u8_arr)) (result (ref $u8_arr))))

    (func (export "eq-bytes") (result i32)
      (local $in (ref $u8_arr))
      (local.set $in (array.new_fixed $u8_arr 4 (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 4)))
      (ref.eq (local.get $in) (call $bytes (local.get $in))))

    (func (export "eq-nested-pair") (result i32)
      (local $p (ref $c_pair))
      (local $out (ref $c_box_arr))
      (local.set $p (struct.new $c_pair (i32.const 7) (i64.const 99)))
      (local.set $out (call $boxes (array.new_fixed $c_box_arr 1 (struct.new $c_box (i32.const 1) (local.get $p)))))
      (ref.eq (local.get $p) (struct.get $c_box 1 (array.get $c_box_arr (local.get $out) (i32.const 0)))))

    (func (export "eq-pairs") (result i32)
      (local $in (ref $c_pair_arr))
      (local.set $in (array.new_fixed $c_pair_arr 1 (struct.new $c_pair (i32.const 3) (i64.const 4))))
      (ref.eq (local.get $in) (call $pairs (local.get $in))))

    (func (export "eq-non-eligible") (result i32)
      (local $b (ref $u8_arr))
      (local $s (ref $u8_arr))
      (local $vr (ref $v))
      (local $f4 (ref $u8_arr))
      (local.set $b (array.new_fixed $u8_arr 2 (i32.const 0) (i32.const 1)))
      (local.set $s (array.new_fixed $u8_arr 2 (i32.const 0x6f) (i32.const 0x6b)))
      (local.set $vr (struct.new $v1 (i32.const 1) (i32.const 42)))
      (local.set $f4 (array.new_fixed $u8_arr 4 (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 4)))
      (i32.or
        (i32.or (ref.eq (local.get $b) (call $bools (local.get $b)))
                (ref.eq (local.get $s) (call $str (local.get $s))))
        (i32.or (ref.eq (local.get $vr) (call $var (local.get $vr)))
                (ref.eq (local.get $f4) (call $fixed4 (local.get $f4))))))
  )

  (core instance $mi (instantiate $m
    (with "" (instance
      (export "bytes" (func $l_bytes))
      (export "boxes" (func $l_boxes))
      (export "pairs" (func $l_pairs))
      (export "bools" (func $l_bools))
      (export "str" (func $l_str))
      (export "var" (func $l_var))
      (export "fixed4" (func $l_fixed4))))))

  (func (export "eq-bytes") (result s32) (canon lift (core func $mi "eq-bytes") gc))
  (func (export "eq-nested-pair") (result s32) (canon lift (core func $mi "eq-nested-pair") gc))
  (func (export "eq-pairs") (result s32) (canon lift (core func $mi "eq-pairs") gc))
  (func (export "eq-non-eligible") (result s32) (canon lift (core func $mi "eq-non-eligible") gc))
)
(assert_return (invoke "eq-bytes") (s32.const 0))
(assert_return (invoke "eq-nested-pair") (s32.const 0))
(assert_return (invoke "eq-pairs") (s32.const 0))
(assert_return (invoke "eq-non-eligible") (s32.const 0))
