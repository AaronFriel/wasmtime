use super::*;
use crate::component::{Component, Linker, Resource, ResourceType};
use crate::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use std::vec;
use std::vec::Vec;

/// `run(n)` builds, in the collected heap, a ring of `n + 2` nodes, a megabyte
/// or so of byte arrays when asked, a table and globals of references, then
/// waits for the host. When it goes on it walks all of it, allocates a lot so
/// that the collector runs, walks it again and answers a sum.
const GUEST: &str = r#"
(component
  (import "wait" (func $wait async (param "n" u32) (result u32)))
  (core module $libc (memory (export "mem") 1))
  (core instance $libc (instantiate $libc))
  (core func $wait' (canon lower (func $wait) async (memory (core memory $libc "mem"))))
  (core func $new (canon waitable-set.new))
  (core func $drop-set (canon waitable-set.drop))
  (core func $join (canon waitable.join))
  (core func $return (canon task.return (result u32)))
  (core func $drop (canon subtask.drop))
  (core module $m
    (import "" "mem" (memory 1))
    (import "" "wait" (func $wait (param i32 i32) (result i32)))
    (import "" "new" (func $new (result i32)))
    (import "" "join" (func $join (param i32 i32)))
    (import "" "return" (func $return (param i32)))
    (import "" "drop" (func $drop (param i32)))
    (import "" "drop-set" (func $drop-set (param i32)))
    (type $bytes (array (mut i8)))
    (type $op (func (param i32) (result i32)))
    (type $node (struct (field $v (mut i32)) (field $next (mut (ref null $node))) (field $text (ref $bytes))
      (field $f (mut (ref null $op))) (field $small (mut i31ref)) (field $any (mut anyref)) (field $wide (mut i64))))
    (type $list (array (mut (ref null $node))))
    (type $blocks (array (mut (ref null $bytes))))
    (global $all (ref $list) (array.new_default $list (i32.const 8)))
    (global $head (mut (ref null $node)) (ref.null $node))
    (global $op (mut (ref null $op)) (ref.null $op))
    (global $big (mut (ref null $blocks)) (ref.null $blocks))
    (global $socket (mut i32) (i32.const 0))
    (table $t 4 anyref)
    (func $double (type $op) (i32.mul (local.get 0) (i32.const 2)))
    (func $triple (type $op) (i32.mul (local.get 0) (i32.const 3)))
    (elem declare func $double $triple)
    (func $build (param $n i32) (local $i i32) (local $first (ref null $node)) (local $last (ref null $node)) (local $node (ref null $node))
      (loop $more
        (local.set $node (struct.new $node (local.get $i) (ref.null $node)
          (array.new $bytes (i32.add (local.get $i) (i32.const 1)) (i32.const 3))
          (ref.func $triple) (ref.i31 (local.get $i)) (ref.null any) (i64.const 0x100000001)))
        (if (ref.is_null (local.get $first)) (then (local.set $first (local.get $node)))
          (else (struct.set $node $next (local.get $last) (local.get $node))))
        (local.set $last (local.get $node))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $more (i32.lt_u (local.get $i) (i32.add (local.get $n) (i32.const 2)))))
      ;; the ring, and a node that holds itself
      (struct.set $node $next (local.get $last) (local.get $first))
      (struct.set $node $any (local.get $first) (local.get $first))
      (global.set $head (local.get $first))
      (array.set $list (global.get $all) (i32.and (local.get $n) (i32.const 7)) (local.get $first))
      (table.set $t (i32.const 1) (local.get $last))
      (table.set $t (i32.const 2) (ref.i31 (i32.const 77)))
      (table.set $t (i32.const 3) (global.get $all))
      (global.set $op (ref.func $double)))
    (func (export "fill") (param $blocks i32) (local $i i32)
      (global.set $big (array.new_default $blocks (local.get $blocks)))
      (loop $more
        (array.set $blocks (global.get $big) (local.get $i) (array.new $bytes (i32.and (local.get $i) (i32.const 255)) (i32.const 1000)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $more (i32.lt_u (local.get $i) (local.get $blocks)))))
    (func $walk (param $n i32) (result i32) (local $i i32) (local $sum i32) (local $node (ref null $node))
      (local.set $node (global.get $head))
      (loop $more
        (local.set $sum (i32.add (local.get $sum)
          (i32.add (struct.get $node $v (local.get $node))
            (i32.add (array.get_u $bytes (struct.get $node $text (local.get $node)) (i32.const 2))
              (i32.add (call_ref $op (i32.const 1) (ref.as_non_null (struct.get $node $f (local.get $node))))
                (i31.get_u (ref.as_non_null (struct.get $node $small (local.get $node)))))))))
        (local.set $sum (i32.add (local.get $sum) (i32.wrap_i64 (i64.shr_u (struct.get $node $wide (local.get $node)) (i64.const 32)))))
        (local.set $node (struct.get $node $next (local.get $node)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $more (i32.lt_u (local.get $i) (i32.add (local.get $n) (i32.const 2)))))
      ;; round the ring, back at the first, which holds itself and is in the list
      (if (i32.eqz (ref.eq (local.get $node) (global.get $head))) (then unreachable))
      (if (i32.eqz (ref.eq (ref.cast (ref eq) (struct.get $node $any (local.get $node))) (global.get $head))) (then unreachable))
      (if (i32.eqz (ref.eq (array.get $list (global.get $all) (i32.and (local.get $n) (i32.const 7))) (global.get $head))) (then unreachable))
      (if (i32.eqz (ref.eq (ref.cast (ref eq) (table.get $t (i32.const 3))) (global.get $all))) (then unreachable))
      (local.set $sum (i32.add (local.get $sum) (i31.get_u (ref.cast (ref i31) (table.get $t (i32.const 2))))))
      (local.set $sum (i32.add (local.get $sum) (struct.get $node $v (ref.cast (ref $node) (table.get $t (i32.const 1))))))
      (i32.add (local.get $sum) (call_ref $op (i32.const 100) (ref.as_non_null (global.get $op)))))
    (func $churn (local $i i32)
      (loop $more
        (drop (array.new $bytes (i32.const 0) (i32.const 4000)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $more (i32.lt_u (local.get $i) (i32.const 2000)))))
    (func (export "run") (param $n i32) (result i32) (local $r i32) (local $set i32)
      (call $build (local.get $n))
      (i32.store (i32.const 0) (local.get $n))
      (local.set $r (call $wait (local.get $n) (i32.const 16)))
      (local.set $set (call $new))
      (call $join (i32.shr_u (local.get $r) (i32.const 4)) (local.get $set))
      (global.set $socket (local.get $set))
      (i32.or (i32.const 2) (i32.shl (local.get $set) (i32.const 4))))
    (func (export "cb") (param $event i32) (param $p1 i32) (param $p2 i32) (result i32) (local $n i32) (local $before i32)
      (local.set $n (i32.load (i32.const 0)))
      (call $join (local.get $p1) (i32.const 0))
      (call $drop (local.get $p1))
      (call $drop-set (global.get $socket))
      (local.set $before (call $walk (local.get $n)))
      (call $churn)
      (if (i32.ne (local.get $before) (call $walk (local.get $n))) (then unreachable))
      (call $return (local.get $before))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "" (instance
    (export "mem" (memory $libc "mem"))
    (export "wait" (func $wait'))
    (export "new" (func $new))
    (export "join" (func $join))
    (export "return" (func $return))
    (export "drop" (func $drop))
    (export "drop-set" (func $drop-set))))))
  (func (export "run") async (param "n" u32) (result u32)
    (canon lift (core func $i "run") async (callback (core func $i "cb"))))
  (func (export "fill") (param "blocks" u32) (canon lift (core func $i "fill")))
)
"#;

/// The garbage collected ABI: the host's resources are `externref`s held in
/// globals, and the open call's result goes into a struct.
const ABI: &str = r#"
(component
  (import "host" (instance $host
    (export "thing" (type $thing (sub resource)))
    (export "make" (func (param "n" u32) (result (own $thing))))
    (export "read" (func (param "t" (borrow $thing)) (result u32)))))
  (alias export $host "thing" (type $thing))
  (import "wait" (func $wait async (param "n" u32) (result u32)))
  (core func $make (canon lower (func $host "make") gc))
  (core func $read (canon lower (func $host "read") gc))
  (core func $drop-thing (canon resource.drop $thing gc))
  (core func $wait' (canon lower (func $wait) async gc))
  (core func $new (canon waitable-set.new))
  (core func $drop-set (canon waitable-set.drop))
  (core func $join (canon waitable.join))
  (core func $return (canon task.return (result u32) gc))
  (core func $drop (canon subtask.drop))
  (core module $m
    (type $out (struct (field (mut i32))))
    (import "" "make" (func $make (param i32) (result (ref extern))))
    (import "" "read" (func $read (param (ref extern)) (result i32)))
    (import "" "drop-thing" (func $drop-thing (param (ref extern))))
    (import "" "wait" (func $wait (param i32 (ref $out)) (result i32)))
    (import "" "new" (func $new (result i32)))
    (import "" "join" (func $join (param i32 i32)))
    (import "" "return" (func $return (param i32)))
    (import "" "drop" (func $drop (param i32)))
    (import "" "drop-set" (func $drop-set (param i32)))
    (global $thing (mut externref) (ref.null extern))
    (global $gone (mut externref) (ref.null extern))
    (global $out (mut (ref null $out)) (ref.null $out))
    (global $set (mut i32) (i32.const 0))
    (func (export "run") (param $n i32) (result i32) (local $r i32)
      (global.set $thing (call $make (local.get $n)))
      (global.set $gone (call $make (i32.const 9)))
      (call $drop-thing (ref.as_non_null (global.get $gone)))
      (global.set $out (struct.new $out (i32.const 0)))
      (local.set $r (call $wait (local.get $n) (ref.as_non_null (global.get $out))))
      (global.set $set (call $new))
      (call $join (i32.shr_u (local.get $r) (i32.const 4)) (global.get $set))
      (i32.or (i32.const 2) (i32.shl (global.get $set) (i32.const 4))))
    (func (export "cb") (param $event i32) (param $p1 i32) (param $p2 i32) (result i32)
      (call $join (local.get $p1) (i32.const 0))
      (call $drop (local.get $p1))
      (call $drop-set (global.get $set))
      (call $return (i32.add (call $read (ref.as_non_null (global.get $thing)))
        (struct.get $out 0 (global.get $out))))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "" (instance
    (export "make" (func $make))
    (export "read" (func $read))
    (export "drop-thing" (func $drop-thing))
    (export "wait" (func $wait'))
    (export "new" (func $new))
    (export "join" (func $join))
    (export "return" (func $return))
    (export "drop" (func $drop))
    (export "drop-set" (func $drop-set))))))
  (func (export "run") async (param "n" u32) (result u32)
    (canon lift (core func $i "run") async (callback (core func $i "cb")) gc))
)
"#;

struct Thing;

struct State {
    limits: StoreLimits,
}

#[derive(Clone, Default)]
struct Host {
    asked: Arc<Mutex<usize>>,
    answer: bool,
}

async fn answer<T>(at: &Accessor<T>, host: Host, n: u32) -> Result<u32> {
    at.with(|mut s| s.as_context_mut().set_host_call_tag(u64::from(n) + 100))?;
    *host.asked.lock().unwrap() += 1;
    // Never at once: the guests here wait for what they asked.
    tokio::task::yield_now().await;
    if !host.answer {
        std::future::pending::<()>().await;
    }
    Ok(n * 10)
}

struct Hooks {
    func: Func,
    host: Host,
}

impl RestoreHooks<State> for Hooks {
    fn export(&mut self, _: u64) -> Result<Func> {
        Ok(self.func)
    }
    fn host_resource(&mut self, _: ResourceType, _: u32) -> Result<()> {
        Ok(())
    }
    fn host_call(&mut self, tag: u64) -> Result<ResumedCall<State>> {
        let host = self.host.clone();
        Ok(Box::new(move |at: &Accessor<State>| {
            Box::pin(async move { Ok(vec![Val::U32(answer(at, host, (tag - 100) as u32).await?)]) })
        }))
    }
}

fn engine() -> Result<Engine> {
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    config.wasm_component_model_gc(true);
    config.wasm_gc(true);
    config.wasm_function_references(true);
    // So that a guest which a damaged snapshot confused cannot run on.
    config.consume_fuel(true);
    config.collector(crate::Collector::DeferredReferenceCounting);
    Engine::new(&config)
}

async fn fresh(
    engine: &Engine,
    component: &Component,
    host: &Host,
    limit: usize,
) -> Result<(Store<State>, Instance, Func)> {
    let mut linker = Linker::new(engine);
    let h = host.clone();
    linker
        .root()
        .func_new_concurrent("wait", move |at, _, args, results| {
            let h = h.clone();
            let Val::U32(n) = args[0] else { unreachable!() };
            Box::pin(async move {
                results[0] = Val::U32(answer(at, h, n).await?);
                Ok(())
            })
        })?;
    if component
        .component_type()
        .imports(engine)
        .any(|i| i.0 == "host")
    {
        let mut inner = linker.instance("host")?;
        inner.resource("thing", ResourceType::host::<Thing>(), |_, _| Ok(()))?;
        inner.func_wrap("make", |_, (n,): (u32,)| {
            Ok((Resource::<Thing>::new_own(n),))
        })?;
        inner.func_wrap("read", |_, (t,): (Resource<Thing>,)| Ok((t.rep(),)))?;
    }
    let limits = StoreLimitsBuilder::new().memory_size(limit).build();
    let mut store = Store::new(engine, State { limits });
    store.limiter(|s| &mut s.limits);
    store.set_fuel(1_000_000_000)?;
    let instance = linker.instantiate_async(&mut store, component).await?;
    let func = instance.get_func(&mut store, "run").unwrap();
    Ok((store, instance, func))
}

async fn turns(n: usize) {
    for _ in 0..n {
        let mut done = false;
        std::future::poll_fn(|cx| {
            if done {
                return Poll::Ready(());
            }
            done = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        })
        .await;
    }
}

/// One call, waiting for the host, with `blocks` thousand-byte arrays beside
/// what it built. Returns the snapshot and how long writing it took.
async fn suspended(
    engine: &Engine,
    component: &Component,
    n: u32,
    blocks: u32,
) -> Result<(Snapshot, std::time::Duration)> {
    let host = Host::default();
    let (mut store, instance, func) = fresh(engine, component, &host, 64 << 20).await?;
    let baseline = instance.table_baseline(store.as_context_mut())?;
    if blocks > 0 {
        let fill = instance.get_typed_func::<(u32,), ()>(&mut store, "fill")?;
        fill.call_async(&mut store, (blocks,)).await?;
    }
    store
        .run_concurrent(async |at| -> Result<_> {
            let mut tags = BTreeMap::new();
            let arg = [Val::U32(n)];
            let mut out = [Val::Bool(false)];
            let _a = at.with(|mut s| -> Result<_> {
                let a = func.start_call_concurrent(s.as_context_mut(), &arg, &mut out)?;
                tags.insert(a.group(), 1);
                Ok(a)
            })?;
            turns(20).await;
            assert_eq!(*host.asked.lock().unwrap(), 1);
            at.with(|mut s| {
                let start = Instant::now();
                let snapshot =
                    instance.snapshot(s.as_context_mut(), &baseline, |g| tags.get(&g).copied())?;
                Ok((snapshot, start.elapsed()))
            })
        })
        .await?
}

/// Restores, lets the host answer and returns what the call answers, and how
/// long restoring took.
async fn resumed(
    engine: &Engine,
    component: &Component,
    snapshot: &Snapshot,
    limit: usize,
) -> Result<(u32, std::time::Duration)> {
    let host = Host {
        answer: true,
        ..Host::default()
    };
    let (mut store, instance, func) = fresh(engine, component, &host, limit).await?;
    let start = Instant::now();
    let restored = instance.restore(store.as_context_mut(), snapshot, &mut Hooks { func, host })?;
    let took = start.elapsed();
    // A collection of what was just made, before the guest looks at it.
    store.gc_async(None).await?;
    store
        .run_concurrent(async |_| {
            let call = restored.into_iter().next().unwrap();
            let Val::U32(v) = call.result.unwrap().await?[0] else {
                unreachable!()
            };
            Ok((v, took))
        })
        .await?
}

/// What `run(n)` answers when nothing interrupts it.
async fn straight(engine: &Engine, component: &Component, n: u32) -> Result<u32> {
    let host = Host {
        answer: true,
        ..Host::default()
    };
    let (mut store, _, func) = fresh(engine, component, &host, 64 << 20).await?;
    let mut out = [Val::Bool(false)];
    func.call_async(&mut store, &[Val::U32(n)], &mut out)
        .await?;
    let Val::U32(v) = out[0] else { unreachable!() };
    Ok(v)
}

fn bytes(snapshot: &Snapshot) -> Snapshot {
    postcard::from_bytes(&postcard::to_allocvec(snapshot).unwrap()).unwrap()
}

#[tokio::test]
async fn a_heap_with_cycles_goes_on_in_another_store() -> Result<()> {
    let engine = engine()?;
    let component = Component::new(&engine, GUEST)?;
    for n in [0, 5, 40] {
        let want = straight(&engine, &component, n).await?;
        let (snapshot, _) = suspended(&engine, &component, n, 0).await?;
        let snapshot = bytes(&snapshot);
        assert_eq!(
            resumed(&engine, &component, &snapshot, 64 << 20).await?.0,
            want
        );
        assert_eq!(
            resumed(&engine, &component, &snapshot, 64 << 20).await?.0,
            want
        );
    }
    Ok(())
}

#[tokio::test]
async fn handles_and_an_open_call_of_the_gc_abi_go_over() -> Result<()> {
    let engine = engine()?;
    let component = Component::new(&engine, ABI)?;
    let want = straight(&engine, &component, 4).await?;
    assert_eq!(want, 44);
    let (snapshot, _) = suspended(&engine, &component, 4, 0).await?;
    let snapshot = bytes(&snapshot);
    assert_eq!(
        resumed(&engine, &component, &snapshot, 64 << 20).await?.0,
        want
    );
    Ok(())
}

#[tokio::test]
async fn a_heap_larger_than_the_grant_or_of_another_build_is_refused() -> Result<()> {
    let engine = engine()?;
    let component = Component::new(&engine, GUEST)?;
    let (snapshot, _) = suspended(&engine, &component, 1, 2000).await?;
    let why = resumed(&engine, &component, &snapshot, 1 << 20)
        .await
        .unwrap_err();
    assert!(
        format!("{why:?}").contains("grow") || format!("{why:?}").contains("big enough"),
        "{why:?}"
    );
    let mut other = snapshot.clone();
    other.build ^= 1;
    let why = resumed(&engine, &component, &other, 64 << 20)
        .await
        .unwrap_err();
    assert!(why.to_string().contains("another build"), "{why}");
    Ok(())
}

#[tokio::test]
async fn how_long_a_megabyte_takes() -> Result<()> {
    let engine = engine()?;
    let component = Component::new(&engine, GUEST)?;
    let (snapshot, wrote) = suspended(&engine, &component, 1, 1024).await?;
    let size = postcard::to_allocvec(&snapshot).unwrap().len();
    let (_, read) = resumed(&engine, &component, &snapshot, 64 << 20).await?;
    std::eprintln!(
        "heap: {} objects, {size} bytes written; snapshot {wrote:?}, restore {read:?}",
        snapshot.gc.objects.len()
    );
    // And as many small objects.
    let (snapshot, wrote) = suspended(&engine, &component, 6000, 0).await?;
    let size = postcard::to_allocvec(&snapshot).unwrap().len();
    let (_, read) = resumed(&engine, &component, &snapshot, 64 << 20).await?;
    std::eprintln!(
        "heap: {} small objects, {size} bytes written; snapshot {wrote:?}, restore {read:?}",
        snapshot.gc.objects.len()
    );
    Ok(())
}

/// Each field of a written heap changed, one at a time.
#[tokio::test]
async fn a_damaged_heap_is_refused_and_never_panics() -> Result<()> {
    use super::snapshot_gc::{Elems, Field, Name, Object, Ref, SnapshotGc};
    let engine = engine()?;
    let component = Component::new(&engine, GUEST)?;
    let abi = Component::new(&engine, ABI)?;

    let wrong_refs = [
        Ref::Null,
        Ref::I31(2),
        Ref::I31(3),
        Ref::Object(u32::MAX),
        Ref::Object(0),
        Ref::Object(1),
        Ref::Object(2),
        Ref::Func {
            instance: 9,
            func: 0,
        },
        Ref::Func {
            instance: 0,
            func: 1 << 30,
        },
        Ref::Func {
            instance: 1,
            func: 0,
        },
    ];
    let mut tried = 0;
    let mut accepted = 0;
    for component in [&component, &abi] {
        let (good, _) = suspended(&engine, component, 3, 0).await?;
        let mut bad: Vec<SnapshotGc> = Vec::new();
        let mut change = |f: &dyn Fn(&mut SnapshotGc)| {
            let mut gc = good.gc.clone();
            f(&mut gc);
            bad.push(gc);
        };
        for i in 0..good.gc.objects.len().min(12) {
            match &good.gc.objects[i] {
                Object::Struct { ty, fields } => {
                    for name in [
                        Name { instance: 9, ..*ty },
                        Name {
                            ty: ty.ty + 1,
                            ..*ty
                        },
                        Name {
                            ty: u32::MAX,
                            ..*ty
                        },
                        Name { ty: 0, ..*ty },
                    ] {
                        change(&|g| {
                            let Object::Struct { ty, .. } = &mut g.objects[i] else {
                                unreachable!()
                            };
                            *ty = name;
                        });
                    }
                    change(&|g| {
                        let Object::Struct { fields, .. } = &mut g.objects[i] else {
                            unreachable!()
                        };
                        fields.pop();
                    });
                    change(&|g| {
                        let Object::Struct { fields, .. } = &mut g.objects[i] else {
                            unreachable!()
                        };
                        fields.push(Field::Ref(Ref::Null));
                    });
                    for at in 0..fields.len() {
                        for value in wrong_refs
                            .iter()
                            .map(|r| Field::Ref(*r))
                            .chain([Field::Bytes(vec![]), Field::Bytes(vec![1; 64])])
                        {
                            change(&|g| {
                                let Object::Struct { fields, .. } = &mut g.objects[i] else {
                                    unreachable!()
                                };
                                fields[at] = value.clone();
                            });
                        }
                    }
                }
                Object::Array { .. } => {
                    change(&|g| {
                        let Object::Array { ty, .. } = &mut g.objects[i] else {
                            unreachable!()
                        };
                        ty.ty = ty.ty.wrapping_sub(1);
                    });
                    for elems in [
                        Elems::Bytes(vec![0; 3]),
                        Elems::Bytes(vec![]),
                        Elems::Refs(vec![Ref::Object(u32::MAX)]),
                        Elems::Refs(vec![Ref::I31(1)]),
                        Elems::Refs(vec![Ref::Object(i as u32)]),
                    ] {
                        change(&|g| {
                            let Object::Array { elems: e, .. } = &mut g.objects[i] else {
                                unreachable!()
                            };
                            *e = elems.clone();
                        });
                    }
                }
                Object::Handle { .. } => {
                    for (part, ty, index, live) in [
                        (7, Some(0), 1, true),
                        (0, Some(9), 1, true),
                        (0, Some(0), 0, true),
                        (0, Some(0), 999, true),
                        (0, None, 999, true),
                        (0, Some(9), 999, false),
                    ] {
                        change(&|g| {
                            g.objects[i] = Object::Handle {
                                part,
                                ty,
                                index,
                                live,
                            };
                        });
                    }
                }
            }
            // The object replaced by one of another kind.
            change(&|g| {
                g.objects[i] = Object::Handle {
                    part: 0,
                    ty: Some(0),
                    index: 1,
                    live: false,
                };
            });
        }
        change(&|g| {
            g.objects.pop();
        });
        change(&|g| g.objects.clear());
        for at in 0..good.gc.globals.len() {
            for r in wrong_refs {
                change(&|g| g.globals[at] = r);
            }
        }
        change(&|g| {
            g.globals.pop();
        });
        change(&|g| g.globals.push(Ref::Null));
        for t in 0..good.gc.tables.len() {
            for at in 0..good.gc.tables[t].len() {
                for r in wrong_refs {
                    change(&|g| g.tables[t][at] = r);
                }
            }
            change(&|g| {
                g.tables[t].pop();
            });
        }
        change(&|g| g.tables.push(vec![]));
        change(&|g| {
            g.tables.pop();
        });
        for gc in bad {
            let mut snapshot = good.clone();
            snapshot.gc = gc;
            tried += 1;
            // A change which keeps every type is accepted and may confuse the
            // guest; the host must only never panic.
            if try_it(&engine, component, &snapshot).await? {
                accepted += 1;
            }
        }
        for out in [None, Some(u32::MAX), Some(1)] {
            let mut snapshot = good.clone();
            snapshot.calls[0].out = out;
            try_it(&engine, component, &snapshot).await?;
        }
        // And every byte of the whole.
        let written = postcard::to_allocvec(&good).unwrap();
        for at in 0..written.len() {
            for flip in [1u8, 0x80, 0xff] {
                let mut written = written.clone();
                written[at] ^= flip;
                let Ok(snapshot) = postcard::from_bytes::<Snapshot>(&written) else {
                    continue;
                };
                if snapshot.memories.iter().any(|m| m.size > 64) {
                    continue;
                }
                try_it(&engine, component, &snapshot).await?;
            }
        }
    }
    std::eprintln!("damaged heaps: {tried} changes by field, {accepted} well typed and accepted");
    assert!(tried > accepted && tried > 100);
    Ok(())
}

/// Whether the snapshot was taken in. A guest which was may only trap.
async fn try_it(engine: &Engine, component: &Component, snapshot: &Snapshot) -> Result<bool> {
    let host = Host {
        answer: true,
        ..Host::default()
    };
    let (mut store, instance, func) = fresh(engine, component, &host, 16 << 20).await?;
    store.set_fuel(2_000_000)?;
    let restored = instance.restore(store.as_context_mut(), snapshot, &mut Hooks { func, host });
    if restored.is_err() {
        return Ok(false);
    }
    let _ = store.gc_async(None).await;
    let _ = store
        .run_concurrent(async |_| {
            turns(20).await;
            Ok::<_, crate::Error>(())
        })
        .await;
    Ok(true)
}
