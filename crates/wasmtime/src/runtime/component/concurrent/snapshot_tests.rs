use super::*;
use crate::component::{Component, Linker};
use crate::{Config, Engine, Store};
use std::sync::{Arc, Mutex};
use std::vec;

/// `run(n)` adds `n` to a global, asks the host `wait(n)`, and answers what the
/// host said plus the global. It keeps `n` in a context slot and the waitable
/// set in memory, and is lifted with a callback.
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
  (core func $set (canon context.set i32 0))
  (core func $get (canon context.get i32 0))
  (core module $m
    (import "" "mem" (memory 1))
    (import "" "wait" (func $wait (param i32 i32) (result i32)))
    (import "" "new" (func $new (result i32)))
    (import "" "join" (func $join (param i32 i32)))
    (import "" "return" (func $return (param i32)))
    (import "" "drop" (func $drop (param i32)))
    (import "" "drop-set" (func $drop-set (param i32)))
    (import "" "set" (func $set (param i32)))
    (import "" "get" (func $get (result i32)))
    (global $sum (mut i32) (i32.const 0))
    (func (export "run") (param $n i32) (result i32)
      (local $r i32) (local $set i32)
      (global.set $sum (i32.add (global.get $sum) (local.get $n)))
      (call $set (local.get $n))
      (local.set $r (call $wait (local.get $n) (i32.mul (local.get $n) (i32.const 4))))
      (local.set $set (call $new))
      (call $join (i32.shr_u (local.get $r) (i32.const 4)) (local.get $set))
      (i32.store (i32.add (i32.const 1024) (i32.mul (local.get $n) (i32.const 4))) (local.get $set))
      (i32.or (i32.const 2) (i32.shl (local.get $set) (i32.const 4))))
    (func (export "cb") (param $event i32) (param $p1 i32) (param $p2 i32) (result i32)
      (local $n i32) (local $set i32)
      (local.set $n (call $get))
      (local.set $set (i32.load (i32.add (i32.const 1024) (i32.mul (local.get $n) (i32.const 4)))))
      (if (i32.ne (local.get $p2) (i32.const 2)) (then unreachable))
      (call $join (local.get $p1) (i32.const 0))
      (call $drop (local.get $p1))
      (call $drop-set (local.get $set))
      (call $return (i32.add (i32.load (i32.mul (local.get $n) (i32.const 4))) (global.get $sum)))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "" (instance
    (export "mem" (memory $libc "mem"))
    (export "wait" (func $wait'))
    (export "new" (func $new))
    (export "join" (func $join))
    (export "return" (func $return))
    (export "drop" (func $drop))
    (export "drop-set" (func $drop-set))
    (export "set" (func $set))
    (export "get" (func $get))))))
  (func (export "run") async (param "n" u32) (result u32)
    (canon lift (core func $i "run") async (callback (core func $i "cb"))))
)
"#;

/// The host side: what was asked, and whether it answers yet.
#[derive(Clone, Default)]
struct Host {
    asked: Arc<Mutex<Vec<u32>>>,
    answer: bool,
    name_calls: bool,
}

async fn answer<T>(at: &Accessor<T>, host: Host, n: u32) -> Result<Vec<Val>> {
    if host.name_calls {
        at.with(|mut s| s.as_context_mut().set_host_call_tag(u64::from(n) + 100))?;
    }
    host.asked.lock().unwrap().push(n);
    if !host.answer {
        std::future::pending::<()>().await;
    }
    Ok(vec![Val::U32(n * 10)])
}

struct Hooks {
    func: Func,
    host: Host,
}

impl<T: Send + 'static> RestoreHooks<T> for Hooks {
    fn export(&mut self, _: u64) -> Result<Func> {
        Ok(self.func)
    }
    fn host_resource(&mut self, _: ResourceType, _: u32) -> Result<()> {
        bail!("there are none")
    }
    fn host_call(&mut self, tag: u64) -> Result<ResumedCall<T>> {
        let host = self.host.clone();
        Ok(Box::new(move |at: &Accessor<T>| {
            Box::pin(answer(at, host, (tag - 100) as u32))
        }))
    }
}

fn engine() -> Result<Engine> {
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    Engine::new(&config)
}

async fn fresh(engine: &Engine, host: &Host) -> Result<(Store<()>, Instance, Func)> {
    let component = Component::new(engine, GUEST)?;
    let mut linker = Linker::new(engine);
    let host = host.clone();
    linker
        .root()
        .func_new_concurrent("wait", move |at, _, args, results| {
            let host = host.clone();
            let Val::U32(n) = args[0] else { unreachable!() };
            Box::pin(async move {
                results[0] = answer(at, host, n).await?.remove(0);
                Ok(())
            })
        })?;
    let mut store = Store::new(engine, ());
    let instance = linker.instantiate_async(&mut store, &component).await?;
    let func = instance.get_func(&mut store, "run").unwrap();
    Ok((store, instance, func))
}

/// Lets the store's event loop run whatever it has.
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

/// Two calls, both waiting for the host, then written down.
async fn suspended(engine: &Engine, host: &Host) -> Result<Result<Snapshot, String>> {
    let (mut store, instance, func) = fresh(engine, host).await?;
    let baseline = instance.table_baseline(store.as_context_mut())?;
    store
        .run_concurrent(async |at| -> Result<_> {
            let mut tags = BTreeMap::new();
            let (mut one, mut two) = ([Val::Bool(false)], [Val::Bool(false)]);
            let (_a, _b) = at.with(|mut s| -> Result<_> {
                let a = func.start_call_concurrent(s.as_context_mut(), &[Val::U32(1)], &mut one)?;
                tags.insert(a.group(), 1);
                let b = func.start_call_concurrent(s.as_context_mut(), &[Val::U32(2)], &mut two)?;
                tags.insert(b.group(), 2);
                Ok((a, b))
            })?;
            turns(20).await;
            assert_eq!(host.asked.lock().unwrap().len(), 2);
            Ok(at.with(|mut s| {
                instance
                    .snapshot(s.as_context_mut(), &baseline, |g| tags.get(&g).copied())
                    .map_err(|e| e.to_string())
            }))
        })
        .await?
}

async fn resumed(engine: &Engine, snapshot: &Snapshot) -> Result<Vec<(u64, u32)>> {
    let host = Host {
        answer: true,
        name_calls: true,
        ..Host::default()
    };
    let (mut store, instance, func) = fresh(engine, &host).await?;
    let restored = instance.restore(store.as_context_mut(), snapshot, &mut Hooks { func, host })?;
    store
        .run_concurrent(async |_| {
            let mut all = vec![];
            for call in restored {
                let Val::U32(v) = call.result.unwrap().await?[0] else {
                    unreachable!()
                };
                all.push((call.tag, v));
            }
            Ok(all)
        })
        .await?
}

#[tokio::test]
async fn two_waiting_calls_go_on_in_another_store() -> Result<()> {
    let engine = engine()?;
    let host = Host {
        name_calls: true,
        ..Host::default()
    };
    let snapshot = suspended(&engine, &host).await?.unwrap();
    // As bytes, as an embedder would keep it.
    let bytes = postcard::to_allocvec(&snapshot).unwrap();
    let snapshot: Snapshot = postcard::from_bytes(&bytes).unwrap();
    let mut got = resumed(&engine, &snapshot).await?;
    got.sort();
    // 1 + 2 in the global, which both additions reached before the snapshot.
    assert_eq!(got, [(1, 13), (2, 23)]);
    // And the same snapshot again: restoring takes nothing from it.
    assert_eq!(resumed(&engine, &snapshot).await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn a_host_call_without_a_name_is_why_not() -> Result<()> {
    let engine = engine()?;
    let why = suspended(&engine, &Host::default()).await?.unwrap_err();
    assert!(why.contains("did not name"), "{why}");
    Ok(())
}

#[tokio::test]
async fn a_damaged_snapshot_is_refused_and_never_panics() -> Result<()> {
    let engine = engine()?;
    let host = Host {
        name_calls: true,
        ..Host::default()
    };
    let good = suspended(&engine, &host).await?.unwrap();

    let mut bad = good.clone();
    bad.next = 0;
    assert!(resumed(&engine, &bad).await.is_err());
    let mut bad = good.clone();
    bad.calls[0].options = 1000;
    assert!(resumed(&engine, &bad).await.is_err());
    let mut bad = good.clone();
    bad.tasks[0].waits_on = 9;
    assert!(resumed(&engine, &bad).await.is_err());
    let mut bad = good.clone();
    bad.memories[0].size = 1 << 40;
    assert!(resumed(&engine, &bad).await.is_err());
    let mut bad = good.clone();
    bad.memories[0].pages.push((1 << 30, vec![1; 10]));
    assert!(resumed(&engine, &bad).await.is_err());

    // Every single byte changed, one at a time: an error or a guest that goes
    // wrong, never a panic of the host. Results are not awaited, as a
    // confused guest may never answer.
    let bytes = postcard::to_allocvec(&good).unwrap();
    let component = Component::new(&engine, GUEST)?;
    let mut tried = 0;
    for at in 0..bytes.len() {
        for flip in [1u8, 0x80, 0xff] {
            let mut bytes = bytes.clone();
            bytes[at] ^= flip;
            let Ok(snapshot) = postcard::from_bytes::<Snapshot>(&bytes) else {
                continue;
            };
            if snapshot.memories.iter().any(|m| m.size > 64) {
                continue;
            }
            let host = Host {
                answer: true,
                name_calls: true,
                ..Host::default()
            };
            let mut linker = Linker::new(&engine);
            let h = host.clone();
            linker
                .root()
                .func_new_concurrent("wait", move |at, _, _, results| {
                    let h = h.clone();
                    Box::pin(async move {
                        results[0] = answer(at, h, 0).await?.remove(0);
                        Ok(())
                    })
                })?;
            let mut store = Store::new(&engine, ());
            let instance = linker.instantiate_async(&mut store, &component).await?;
            let func = instance.get_func(&mut store, "run").unwrap();
            let restored =
                instance.restore(store.as_context_mut(), &snapshot, &mut Hooks { func, host });
            if restored.is_ok() {
                tried += 1;
                let _ = store
                    .run_concurrent(async |_| {
                        turns(20).await;
                        Ok::<_, crate::Error>(())
                    })
                    .await;
            }
        }
    }
    assert!(tried > 0);
    Ok(())
}
