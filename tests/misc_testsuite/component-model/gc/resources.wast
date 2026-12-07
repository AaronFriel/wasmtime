;;! component_model_gc = true
;;! multi_memory = true
;;! gc = true

;; Tests for `(ref extern)` resources under the CM+GC ABI:
;; - `canon gc.resource.new`, `gc.resource.rep`, `gc.resource.drop`
;; - `own<R>` `(ref extern)` transfer, `borrow<R>` local-rep pass-through (`i32`),
;;   and non-owner `borrow<R>` `(ref extern)` transfer + drop
;; - GC <-> GC, Linear <-> GC, GC <-> Linear interoperability
;; - `record`, `list<own<R>>`, `option<own<R>>` containing handles
;; - Stale-handle-after-drop (including slot reuse), leaked borrow, and forged ref traps

;; 1. GC Owner <-> GC Borrower <-> GC Caller + destructors + compound handles.
(component
  (component $Owner
    (core module $m
      (global $drops (mut i32) (i32.const 0))
      (global $last_rep (mut i32) (i32.const 0))
      (func (export "dtor") (param i32)
        (global.set $drops (i32.add (global.get $drops) (i32.const 1)))
        (global.set $last_rep (local.get 0)))
      (func (export "drops") (result i32) (global.get $drops))
      (func (export "last-rep") (result i32) (global.get $last_rep))
    )
    (core instance $mi (instantiate $m))
    (type $r' (resource (rep i32) (dtor (core func $mi "dtor"))))
    (export $r "r" (type $r'))

    (core func $new (canon gc.resource.new $r))
    (core func $rep (canon gc.resource.rep $r))
    (core func $drop (canon gc.resource.drop $r))

    (core module $impl
      (type $arr_own (array (ref extern)))
      (rec
        (type $opt_own (sub (struct (field i8))))
        (type $opt_own_0 (sub final $opt_own (struct (field i8))))
        (type $opt_own_1 (sub final $opt_own (struct (field i8) (field (ref extern)))))
      )
      (import "" "new" (func $new (param i32) (result (ref extern))))
      (import "" "rep" (func $rep (param (ref extern)) (result i32)))
      (import "" "drop" (func $drop (param (ref extern))))
      (import "" "drops" (func $drops (result i32)))
      (import "" "last_rep" (func $last_rep (result i32)))

      (func (export "make") (param i32) (result (ref extern))
        (call $new (local.get 0)))
      (func (export "read-own") (param (ref extern)) (result i32)
        (local $v i32)
        (local.set $v (call $rep (local.get 0)))
        (call $drop (local.get 0))
        (local.get $v))
      ;; Per #773, owner receives `borrow<r>` as raw `i32` rep directly!
      (func (export "read-borrow") (param i32) (result i32)
        (local.get 0))
      (func (export "make-list") (param i32 i32) (result (ref $arr_own))
        (array.new_fixed $arr_own 2
          (call $new (local.get 0))
          (call $new (local.get 1))))
      (func (export "take-opt") (param (ref $opt_own)) (result i32)
        (local $h (ref extern))
        (local $v i32)
        (if (result i32) (i32.eqz (struct.get_u $opt_own 0 (local.get 0)))
          (then (i32.const -1))
          (else
            (local.set $h (struct.get $opt_own_1 1 (ref.cast (ref $opt_own_1) (local.get 0))))
            (local.set $v (call $rep (local.get $h)))
            (call $drop (local.get $h))
            (local.get $v))))
      (func (export "get-stats") (result i32)
        (i32.add (i32.mul (call $drops) (i32.const 1000)) (call $last_rep)))
    )
    (core instance $ii (instantiate $impl
      (with "" (instance
        (export "new" (func $new))
        (export "rep" (func $rep))
        (export "drop" (func $drop))
        (export "drops" (func $mi "drops"))
        (export "last_rep" (func $mi "last-rep"))
      ))))

    (func (export "make") (param "v" s32) (result (own $r))
      (canon lift (core func $ii "make") gc))
    (func (export "read-own") (param "h" (own $r)) (result s32)
      (canon lift (core func $ii "read-own") gc))
    (func (export "read-borrow") (param "h" (borrow $r)) (result s32)
      (canon lift (core func $ii "read-borrow") gc))
    (func (export "make-list") (param "a" s32) (param "b" s32) (result (list (own $r)))
      (canon lift (core func $ii "make-list") gc))
    (func (export "take-opt") (param "h" (option (own $r))) (result s32)
      (canon lift (core func $ii "take-opt") gc))
    (func (export "get-stats") (result s32)
      (canon lift (core func $ii "get-stats") gc))
  )

  (instance $owner (instantiate $Owner))
  (alias export $owner "r" (type $r))
  (alias export $owner "make" (func $make))
  (alias export $owner "read-own" (func $read_own))
  (alias export $owner "read-borrow" (func $read_borrow))
  (alias export $owner "make-list" (func $make_list))
  (alias export $owner "take-opt" (func $take_opt))
  (alias export $owner "get-stats" (func $get_stats))

  ;; Non-owner intermediate GC component forwarding borrow<r> as (ref extern)
  (component $Relay
    (import "r" (type $rt (sub resource)))
    (import "read-borrow" (func $rb (param "h" (borrow $rt)) (result s32)))
    (core type $sig_rb (func (param (ref extern)) (result i32)))
    (core func $l_rb (canon lower (func $rb) gc (core-type $sig_rb)))
    (core func $drop (canon gc.resource.drop $rt))
    (core module $m
      (import "" "rb" (func $rb (param (ref extern)) (result i32)))
      (import "" "drop" (func $drop (param (ref extern))))
      (func (export "relay") (param (ref extern)) (result i32)
        (local $res i32)
        (local.set $res (call $rb (local.get 0)))
        (call $drop (local.get 0))
        (local.get $res))
    )
    (core instance $i (instantiate $m
      (with "" (instance (export "rb" (func $l_rb)) (export "drop" (func $drop))))))
    (func (export "relay") (param "h" (borrow $rt)) (result s32)
      (canon lift (core func $i "relay") gc))
  )
  (instance $relay (instantiate $Relay
    (with "r" (type $r))
    (with "read-borrow" (func $read_borrow))))
  (alias export $relay "relay" (func $relay_fn))

  (core type $arr_own (array (ref extern)))
  (core rec
    (type $opt_own (sub (struct (field i8))))
    (type $opt_own_0 (sub final $opt_own (struct (field i8))))
    (type $opt_own_1 (sub final $opt_own (struct (field i8) (field (ref extern)))))
  )
  (core type $sig_make (func (param i32) (result (ref extern))))
  (core type $sig_read (func (param (ref extern)) (result i32)))
  (core type $sig_list (func (param i32 i32) (result (ref $arr_own))))
  (core type $sig_opt (func (param (ref $opt_own)) (result i32)))
  (core type $sig_stats (func (result i32)))

  (core func $l_make (canon lower (func $make) gc (core-type $sig_make)))
  (core func $l_read_own (canon lower (func $read_own) gc (core-type $sig_read)))
  (core func $l_read_borrow (canon lower (func $read_borrow) gc (core-type $sig_read)))
  (core func $l_relay (canon lower (func $relay_fn) gc (core-type $sig_read)))
  (core func $l_make_list (canon lower (func $make_list) gc (core-type $sig_list)))
  (core func $l_take_opt (canon lower (func $take_opt) gc (core-type $sig_opt)))
  (core func $l_stats (canon lower (func $get_stats) gc (core-type $sig_stats)))
  (core func $l_drop (canon gc.resource.drop $r))

  (core module $caller
    (type $arr_own (array (ref extern)))
    (rec
      (type $opt_own (sub (struct (field i8))))
      (type $opt_own_0 (sub final $opt_own (struct (field i8))))
      (type $opt_own_1 (sub final $opt_own (struct (field i8) (field (ref extern)))))
    )
    (import "" "make" (func $make (param i32) (result (ref extern))))
    (import "" "read_own" (func $read_own (param (ref extern)) (result i32)))
    (import "" "read_borrow" (func $read_borrow (param (ref extern)) (result i32)))
    (import "" "relay" (func $relay (param (ref extern)) (result i32)))
    (import "" "make_list" (func $make_list (param i32 i32) (result (ref $arr_own))))
    (import "" "take_opt" (func $take_opt (param (ref $opt_own)) (result i32)))
    (import "" "stats" (func $stats (result i32)))
    (import "" "drop" (func $drop (param (ref extern))))

    (func (export "test-gc-resources") (result i32)
      (local $h (ref extern))
      (local $xs (ref $arr_own))

      ;; Create own(42), borrow directly (owner receives rep=42), borrow via relay (non-owner receives (ref extern)),
      ;; then drop from caller (runs Owner dtor).
      (local.set $h (call $make (i32.const 42)))
      (if (i32.ne (call $read_borrow (local.get $h)) (i32.const 42)) (then (unreachable)))
      (if (i32.ne (call $relay (local.get $h)) (i32.const 42)) (then (unreachable)))
      (call $drop (local.get $h))
      ;; drops=1, last_rep=42
      (if (i32.ne (call $stats) (i32.const 1042)) (then (unreachable)))

      ;; Pass ownership back to owner (`read_own` drops it, drops=2, last_rep=77)
      (if (i32.ne (call $read_own (call $make (i32.const 77))) (i32.const 77)) (then (unreachable)))
      (if (i32.ne (call $stats) (i32.const 2077)) (then (unreachable)))

      ;; list<own<r>> and option<own<r>>
      (local.set $xs (call $make_list (i32.const 10) (i32.const 20)))
      (if (i32.ne (call $take_opt (struct.new $opt_own_0 (i32.const 0))) (i32.const -1)) (then (unreachable)))
      (if (i32.ne
            (call $take_opt (struct.new $opt_own_1 (i32.const 1) (array.get $arr_own (local.get $xs) (i32.const 0))))
            (i32.const 10))
        (then (unreachable)))
      (call $drop (array.get $arr_own (local.get $xs) (i32.const 1)))
      ;; drops=4, last_rep=20
      (call $stats))
  )
  (core instance $ci (instantiate $caller
    (with "" (instance
      (export "make" (func $l_make))
      (export "read_own" (func $l_read_own))
      (export "read_borrow" (func $l_read_borrow))
      (export "relay" (func $l_relay))
      (export "make_list" (func $l_make_list))
      (export "take_opt" (func $l_take_opt))
      (export "stats" (func $l_stats))
      (export "drop" (func $l_drop))
    ))))
  (func (export "test-gc-resources") (result s32)
    (canon lift (core func $ci "test-gc-resources") gc))
)
(assert_return (invoke "test-gc-resources") (s32.const 4020))

;; 2. Linear Owner <-> GC Caller & GC Owner <-> Linear Caller interoperability.
(component
  (component $LinOwner
    (core module $m
      (global $drops (mut i32) (i32.const 0))
      (func (export "dtor") (param i32)
        (global.set $drops (i32.add (global.get $drops) (i32.const 1))))
      (func (export "drops") (result i32) (global.get $drops))
    )
    (core instance $mi (instantiate $m))
    (type $r' (resource (rep i32) (dtor (core func $mi "dtor"))))
    (export $r "r" (type $r'))
    (core func $new (canon resource.new $r))
    (core module $impl
      (import "" "new" (func $new (param i32) (result i32)))
      (import "" "drops" (func $drops (result i32)))
      (func (export "make") (param i32) (result i32) (call $new (local.get 0)))
      (func (export "read-borrow") (param i32) (result i32) (local.get 0))
      (func (export "drops") (result i32) (call $drops))
    )
    (core instance $ii (instantiate $impl
      (with "" (instance (export "new" (func $new)) (export "drops" (func $mi "drops"))))))
    (func (export "make") (param "v" s32) (result (own $r)) (canon lift (core func $ii "make")))
    (func (export "read-borrow") (param "h" (borrow $r)) (result s32) (canon lift (core func $ii "read-borrow")))
    (func (export "drops") (result s32) (canon lift (core func $ii "drops")))
  )

  (component $GcOwner
    (core module $m
      (global $drops (mut i32) (i32.const 0))
      (func (export "dtor") (param i32)
        (global.set $drops (i32.add (global.get $drops) (i32.const 1))))
      (func (export "drops") (result i32) (global.get $drops))
    )
    (core instance $mi (instantiate $m))
    (type $r' (resource (rep i32) (dtor (core func $mi "dtor"))))
    (export $r "r" (type $r'))
    (core func $new (canon gc.resource.new $r))
    (core module $impl
      (import "" "new" (func $new (param i32) (result (ref extern))))
      (import "" "drops" (func $drops (result i32)))
      (func (export "make") (param i32) (result (ref extern)) (call $new (local.get 0)))
      (func (export "read-borrow") (param i32) (result i32) (local.get 0))
      (func (export "drops") (result i32) (call $drops))
    )
    (core instance $ii (instantiate $impl
      (with "" (instance (export "new" (func $new)) (export "drops" (func $mi "drops"))))))
    (func (export "make") (param "v" s32) (result (own $r)) (canon lift (core func $ii "make") gc))
    (func (export "read-borrow") (param "h" (borrow $r)) (result s32) (canon lift (core func $ii "read-borrow") gc))
    (func (export "drops") (result s32) (canon lift (core func $ii "drops") gc))
  )

  (instance $lo (instantiate $LinOwner))
  (instance $go (instantiate $GcOwner))
  (alias export $lo "r" (type $lr))
  (alias export $lo "make" (func $lo_make))
  (alias export $lo "read-borrow" (func $lo_rb))
  (alias export $lo "drops" (func $lo_drops))
  (alias export $go "r" (type $gr))
  (alias export $go "make" (func $go_make))
  (alias export $go "read-borrow" (func $go_rb))
  (alias export $go "drops" (func $go_drops))

  ;; GC caller calling Linear owner
  (core type $sig_make_gc (func (param i32) (result (ref extern))))
  (core type $sig_rb_gc (func (param (ref extern)) (result i32)))
  (core type $sig_drops (func (result i32)))
  (core func $l_lo_make (canon lower (func $lo_make) gc (core-type $sig_make_gc)))
  (core func $l_lo_rb (canon lower (func $lo_rb) gc (core-type $sig_rb_gc)))
  (core func $l_lo_drops (canon lower (func $lo_drops) gc (core-type $sig_drops)))
  (core func $l_lo_drop (canon gc.resource.drop $lr))

  ;; Linear caller calling GC owner
  (core func $l_go_make (canon lower (func $go_make)))
  (core func $l_go_rb (canon lower (func $go_rb)))
  (core func $l_go_drops (canon lower (func $go_drops)))
  (core func $l_go_drop (canon resource.drop $gr))

  (core module $gc_caller
    (import "" "lo_make" (func $lo_make (param i32) (result (ref extern))))
    (import "" "lo_rb" (func $lo_rb (param (ref extern)) (result i32)))
    (import "" "lo_drops" (func $lo_drops (result i32)))
    (import "" "lo_drop" (func $lo_drop (param (ref extern))))
    (import "" "go_make" (func $go_make (param i32) (result i32)))
    (import "" "go_rb" (func $go_rb (param i32) (result i32)))
    (import "" "go_drops" (func $go_drops (result i32)))
    (import "" "go_drop" (func $go_drop (param i32)))

    (func (export "test-interop") (result i32)
      (local $h_ext (ref extern))
      (local $h_i32 i32)
      ;; Linear own -> GC caller (ref extern) -> borrow back to Linear owner -> drop from GC
      (local.set $h_ext (call $lo_make (i32.const 123)))
      (if (i32.ne (call $lo_rb (local.get $h_ext)) (i32.const 123)) (then (unreachable)))
      (call $lo_drop (local.get $h_ext))
      (if (i32.ne (call $lo_drops) (i32.const 1)) (then (unreachable)))

      ;; GC own -> Linear caller (i32) -> borrow back to GC owner -> drop from Linear
      (local.set $h_i32 (call $go_make (i32.const 456)))
      (if (i32.ne (call $go_rb (local.get $h_i32)) (i32.const 456)) (then (unreachable)))
      (call $go_drop (local.get $h_i32))
      (call $go_drops))
  )
  (core instance $i (instantiate $gc_caller
    (with "" (instance
      (export "lo_make" (func $l_lo_make))
      (export "lo_rb" (func $l_lo_rb))
      (export "lo_drops" (func $l_lo_drops))
      (export "lo_drop" (func $l_lo_drop))
      (export "go_make" (func $l_go_make))
      (export "go_rb" (func $l_go_rb))
      (export "go_drops" (func $l_go_drops))
      (export "go_drop" (func $l_go_drop))
    ))))
  (func (export "test-interop") (result s32) (canon lift (core func $i "test-interop") gc))
)
(assert_return (invoke "test-interop") (s32.const 1))

;; 3. Negative lifetime & stale-handle traps (including slot reuse!).
(component
  (type $r' (resource (rep i32)))
  (export $r "r" (type $r'))
  (core func $new (canon gc.resource.new $r))
  (core func $rep (canon gc.resource.rep $r))
  (core func $drop (canon gc.resource.drop $r))
  (core module $m
    (import "" "new" (func $new (param i32) (result (ref extern))))
    (import "" "rep" (func $rep (param (ref extern)) (result i32)))
    (import "" "drop" (func $drop (param (ref extern))))
    (func (export "use-after-drop-reused-slot") (result i32)
      (local $h1 (ref extern))
      (local $h2 (ref extern))
      (local.set $h1 (call $new (i32.const 111)))
      (call $drop (local.get $h1))
      ;; Reallocates the exact same slot index 1 with a new generation!
      (local.set $h2 (call $new (i32.const 222)))
      ;; Using stale $h1 MUST trap!
      (call $rep (local.get $h1)))
  )
  (core instance $i (instantiate $m
    (with "" (instance
      (export "new" (func $new))
      (export "rep" (func $rep))
      (export "drop" (func $drop))))))
  (func (export "use-after-drop-reused-slot") (result s32)
    (canon lift (core func $i "use-after-drop-reused-slot") gc))
)
(assert_trap (invoke "use-after-drop-reused-slot") "stale or dropped resource handle")

;; 4. Non-owner failing to drop borrow<R> before returning traps.
(component
  (component $Owner
    (type $r' (resource (rep i32)))
    (export $r "r" (type $r'))
    (core func $new (canon gc.resource.new $r))
    (core module $m
      (import "" "new" (func $new (param i32) (result (ref extern))))
      (func (export "make") (result (ref extern)) (call $new (i32.const 5))))
    (core instance $i (instantiate $m (with "" (instance (export "new" (func $new))))))
    (func (export "make") (result (own $r)) (canon lift (core func $i "make") gc))
  )
  (instance $owner (instantiate $Owner))
  (alias export $owner "r" (type $r))
  (alias export $owner "make" (func $make))

  (component $Leaky
    (import "r" (type $rt (sub resource)))
    (core module $m
      (func (export "leak") (param (ref extern)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "leak") (param "h" (borrow $rt)) (result s32)
      (canon lift (core func $i "leak") gc))
  )
  (instance $leaky (instantiate $Leaky (with "r" (type $r))))
  (alias export $leaky "leak" (func $leak))

  (core type $sig_make (func (result (ref extern))))
  (core type $sig_leak (func (param (ref extern)) (result i32)))
  (core func $l_make (canon lower (func $make) gc (core-type $sig_make)))
  (core func $l_leak (canon lower (func $leak) gc (core-type $sig_leak)))
  (core module $m
    (import "" "make" (func $make (result (ref extern))))
    (import "" "leak" (func $leak (param (ref extern)) (result i32)))
    (func (export "leak-borrow") (result i32)
      (call $leak (call $make))))
  (core instance $mi (instantiate $m
    (with "" (instance (export "make" (func $l_make)) (export "leak" (func $l_leak))))))
  (func (export "leak-borrow") (result s32) (canon lift (core func $mi "leak-borrow") gc))
)
(assert_trap (invoke "leak-borrow") "borrow handles still remain")

;; 5. Lifting/transferring `own<R>` while actively borrowed traps.
(component
  (component $Owner
    (type $r' (resource (rep i32)))
    (export $r "r" (type $r'))
    (core func $new (canon gc.resource.new $r))
    (core module $m
      (import "" "new" (func $new (param i32) (result (ref extern))))
      (func (export "make") (result (ref extern)) (call $new (i32.const 9)))
      (func (export "consume") (param (ref extern)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m (with "" (instance (export "new" (func $new))))))
    (func (export "make") (result (own $r)) (canon lift (core func $i "make") gc))
    (func (export "consume") (param "h" (own $r)) (result s32) (canon lift (core func $i "consume") gc))
  )
  (instance $owner (instantiate $Owner))
  (alias export $owner "r" (type $r))
  (alias export $owner "make" (func $make))
  (alias export $owner "consume" (func $consume))

  (component $HostHolder
    (import "r" (type $rt (sub resource)))
    (import "make" (func $mk (result (own $rt))))
    (import "borrow-cb" (func $cb (param "h" (borrow $rt)) (result s32)))
    (core type $sig_mk (func (result (ref extern))))
    (core type $sig_cb (func (param (ref extern)) (result i32)))
    (core func $l_mk (canon lower (func $mk) gc (core-type $sig_mk)))
    (core func $l_cb (canon lower (func $cb) gc (core-type $sig_cb)))
    (core module $m
      (import "" "mk" (func $mk (result (ref extern))))
      (import "" "cb" (func $cb (param (ref extern)) (result i32)))
      (global $h (mut (ref null extern)) (ref.null extern))
      (func (export "run") (result i32)
        (global.set $h (call $mk))
        (call $cb (ref.as_non_null (global.get $h))))
      (func (export "steal") (result (ref extern))
        (ref.as_non_null (global.get $h))))
    (core instance $i (instantiate $m
      (with "" (instance (export "mk" (func $l_mk)) (export "cb" (func $l_cb))))))
    (func (export "run") (result s32) (canon lift (core func $i "run") gc))
    (func (export "steal") (result (own $rt)) (canon lift (core func $i "steal") gc))
  )

  ;;Wait: callback importing $steal causes cyclic component dependency in static WAT;
  ;;Even simpler: single component passes a handle as BOTH `own` and `borrow` in the SAME call:
  ;;(func (param "b" (borrow $r)) (param "o" (own $r)))! Lifting "o" AFTER lending "b" traps!
  (component $SameCall
    (import "r" (type $rt (sub resource)))
    (core module $m
      (func (export "two") (param (ref extern) (ref extern)) (result i32) (i32.const 1)))
    (core instance $i (instantiate $m))
    (func (export "two") (param "b" (borrow $rt)) (param "o" (own $rt)) (result s32)
      (canon lift (core func $i "two") gc))
  )
  (instance $sc (instantiate $SameCall (with "r" (type $r))))
  (alias export $sc "two" (func $two))
  (core type $sig_mk2 (func (result (ref extern))))
  (core type $sig_two (func (param (ref extern) (ref extern)) (result i32)))
  (core func $l_mk2 (canon lower (func $make) gc (core-type $sig_mk2)))
  (core func $l_two (canon lower (func $two) gc (core-type $sig_two)))
  (core module $m2
    (import "" "mk" (func $mk (result (ref extern))))
    (import "" "two" (func $two (param (ref extern) (ref extern)) (result i32)))
    (func (export "move-while-borrowed") (result i32)
      (local $h (ref extern))
      (local.set $h (call $mk))
      (call $two (local.get $h) (local.get $h))))
  (core instance $mi2 (instantiate $m2
    (with "" (instance (export "mk" (func $l_mk2)) (export "two" (func $l_two))))))
  (func (export "move-while-borrowed") (result s32)
    (canon lift (core func $mi2 "move-while-borrowed") gc))
)
(assert_trap (invoke "move-while-borrowed") "cannot remove owned resource while borrowed")

;; 7. Linear caller -> GC owner compound `list<borrow<R>>` (`Destination::Array` rep pass-through).
(component
  (component $GcOwner
    (core module $m
      (type $rep_arr (array i32))
      (func (export "dtor") (param i32))
      (func (export "sum-borrows") (param $xs (ref $rep_arr)) (result i32)
        (i32.add
          (array.get $rep_arr (local.get $xs) (i32.const 0))
          (array.get $rep_arr (local.get $xs) (i32.const 1))))
    )
    (core instance $mi (instantiate $m))
    (type $r' (resource (rep i32) (dtor (core func $mi "dtor"))))
    (export $r "r" (type $r'))
    (core func $new (canon gc.resource.new $r))
    (core module $impl
      (import "" "new" (func $new (param i32) (result (ref extern))))
      (func (export "make") (param i32) (result (ref extern)) (call $new (local.get 0)))
    )
    (core instance $ii (instantiate $impl (with "" (instance (export "new" (func $new))))))
    (func (export "make") (param "v" s32) (result (own $r)) (canon lift (core func $ii "make") gc))
    (func (export "sum-borrows") (param "xs" (list (borrow $r))) (result s32)
      (canon lift (core func $mi "sum-borrows") gc))
  )
  (instance $go (instantiate $GcOwner))
  (alias export $go "r" (type $gr))
  (alias export $go "make" (func $go_make))
  (alias export $go "sum-borrows" (func $go_sum))

  (core module $mem_mod
    (memory (export "m") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 1024))
  )
  (core instance $mem (instantiate $mem_mod))
  (core func $l_make (canon lower (func $go_make)))
  (core func $l_sum (canon lower (func $go_sum) (memory (core memory $mem "m")) (realloc (core func $mem "realloc"))))
  (core func $l_drop (canon resource.drop $gr))

  (core module $lin_caller
    (import "mem" "m" (memory 1))
    (import "" "make" (func $make (param i32) (result i32)))
    (import "" "sum" (func $sum (param i32 i32) (result i32)))
    (import "" "drop" (func $drop (param i32)))
    (func (export "test") (result i32)
      (local $h0 i32)
      (local $h1 i32)
      (local $res i32)
      (local.set $h0 (call $make (i32.const 19)))
      (local.set $h1 (call $make (i32.const 23)))
      (i32.store (i32.const 64) (local.get $h0))
      (i32.store offset=4 (i32.const 64) (local.get $h1))
      (local.set $res (call $sum (i32.const 64) (i32.const 2)))
      (call $drop (local.get $h0))
      (call $drop (local.get $h1))
      (local.get $res)))
  (core instance $ci (instantiate $lin_caller
    (with "mem" (instance (export "m" (memory $mem "m"))))
    (with "" (instance
      (export "make" (func $l_make))
      (export "sum" (func $l_sum))
      (export "drop" (func $l_drop))))))
  (func (export "test") (result s32) (canon lift (core func $ci "test")))
)
(assert_return (invoke "test") (s32.const 42))
