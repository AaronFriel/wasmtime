//! Writing down an instance whose guest tasks are all waiting, and building it
//! again in a fresh store of the same component.
//!
//! A callback-lifted task which waits on a waitable set has no Wasm stack: its
//! state is linear memory, globals, tables, the live part of the garbage
//! collected heap (see `snapshot_gc`), the handle tables and the records this
//! module keeps for tasks, sets, streams and pending host calls. Nothing else
//! is carried, and anything else refuses the snapshot by name. Without a Wasm
//! stack there is no reference on one.
//!
//! A [`Snapshot`] is plain data. [`Instance::restore`] treats it as untrusted:
//! every index, length and handle in it is checked before it is used, so a
//! forged snapshot can only confuse the guest it restores.
//!
//! Host resources are not captured: a guest handle keeps the `rep` the
//! embedder gave it, and on restore the embedder is asked whether it still
//! stands for something.
//!
//! Cost: `O(memory + live heap + handles + tasks + calls)` both ways, and once
//! more `O(compiled code)` when the heap holds objects.

use super::futures_and_streams::{UnitRead, UnitStreamEnd, restore_unit_stream, unit_stream_end};
#[cfg(feature = "gc")]
use super::snapshot_gc;
use super::task_group_hook::TaskGroup;
use super::*;
use crate::component::matching::InstanceType;
use crate::component::{Func, ResourceType, Val};
#[cfg(feature = "gc")]
use crate::runtime::store::StoreOpaque;
use crate::runtime::vm::component::InstanceState;
#[cfg(feature = "gc")]
use crate::sync::Mutex;
use crate::vm::{VMHandleTableSlot, VMScope, VMTransmitLocalState, VMTypedResource};
use crate::{Global, Mutability, Ref, Val as CoreVal};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
#[cfg(feature = "gc")]
use alloc::sync::Arc;
use alloc::vec::Vec;
use serde_derive::{Deserialize, Serialize};
use wasmtime_environ::component::{
    CanonicalOptionsDataModel, InterfaceType, TypeFuncIndex, TypeResourceTableIndex,
    TypeStreamTableIndex,
};

const PAGE: usize = 4096;

/// A waiting instance, written down.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    /// Linear memories in store order.
    pub memories: Vec<SnapshotMemory>,
    /// Mutable numeric globals in store order, as raw bits.
    globals: Vec<u128>,
    /// Sizes of the core tables, which must not have changed.
    tables: Vec<u64>,
    /// The runtime component instance which holds the handles.
    instance: u32,
    next: u32,
    slots: Vec<Slot>,
    thread_next: u32,
    threads: Vec<Slot>,
    backpressure: u16,
    sets: u32,
    tasks: Vec<SnapshotTask>,
    calls: Vec<SnapshotCall>,
    done: Vec<SnapshotDone>,
    streams: Vec<SnapshotStream>,
    groups: u32,
    /// What the garbage collected heap holds that is live.
    #[cfg(feature = "gc")]
    gc: snapshot_gc::SnapshotGc,
    /// Set when the heap holds objects: the engine's settings, the collector
    /// and the compiled component it was written from.
    build: u64,
}

impl Snapshot {
    /// The embedder's names of the tasks in it, and whether each has given its
    /// result already.
    pub fn tasks(&self) -> impl Iterator<Item = (u64, bool)> {
        self.tasks.iter().map(|t| (t.tag, t.returned))
    }

    /// The embedder's names of the host calls which are open in it.
    pub fn host_calls(&self) -> impl Iterator<Item = u64> {
        self.calls.iter().map(|c| c.tag)
    }
}

/// A memory: its size in its own pages, and its non-zero 4 KiB pages.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotMemory {
    /// Size in wasm pages.
    pub size: u64,
    /// (number of the 4 KiB page, its bytes).
    pub pages: Vec<(u32, Vec<u8>)>,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
enum Slot {
    Free(u32),
    Own {
        ty: u32,
        rep: u32,
        lent: u32,
    },
    Borrow {
        ty: u32,
        rep: u32,
        lent: u32,
        task: u32,
    },
    Set(u32),
    Call(u32),
    Done(u32),
    Stream {
        stream: u32,
        write: bool,
        kind: u32,
        done: u32,
    },
    Thread(u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotTask {
    /// The embedder's name for the call this task answers.
    tag: u64,
    group: u32,
    /// Whether it has given its result already.
    returned: bool,
    /// Index of its thread in the thread handle table.
    thread: u32,
    context: [u32; NUM_COMPONENT_CONTEXT_SLOTS],
    /// The set it waits on.
    waits_on: u32,
    borrows: u32,
    lenders: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotCall {
    /// The embedder's name for this host call.
    tag: u64,
    group: u32,
    ty: u32,
    options: u32,
    retptr: u64,
    /// The object which is the result struct of a garbage collected guest.
    out: Option<u32>,
    set: Option<u32>,
    lenders: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotDone {
    group: u32,
    cancelled: bool,
    set: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotStream {
    ty: u32,
    set: Option<u32>,
    read: Option<UnitRead>,
}

/// The future which answers a host call that was open at the snapshot: the
/// values of its results.
pub type ResumedCall<T> = Box<
    dyn for<'a> FnOnce(
            &'a Accessor<T>,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Val>>> + Send + 'a>>
        + Send
        + Sync,
>;

/// What [`Instance::restore`] asks of the embedder.
pub trait RestoreHooks<T: 'static> {
    /// The export which the task named `tag` is a call of.
    fn export(&mut self, tag: u64) -> Result<Func>;
    /// Whether `rep` still stands for a host resource of type `ty`.
    fn host_resource(&mut self, ty: ResourceType, rep: u32) -> Result<()>;
    /// What answers the host call named `tag`, and the number of results it
    /// gives.
    fn host_call(&mut self, tag: u64) -> Result<ResumedCall<T>>;
}

/// A call of an export which was open at the snapshot, open again.
pub struct RestoredCall {
    /// The embedder's name for it.
    pub tag: u64,
    /// Its task group, as the [`TaskGroupHook`](crate::component::TaskGroupHook)
    /// will name it from now on.
    pub group: TaskGroupId,
    /// Absent once the export has given its result.
    pub result: Option<Pin<Box<dyn Future<Output = Result<Vec<Val>>> + Send>>>,
}

struct Analysis {
    snapshot: Snapshot,
}

/// Stands in for the embedder where [`Instance::snapshot`] checks its own work.
struct AnyResource;

impl<T: 'static> RestoreHooks<T> for AnyResource {
    fn export(&mut self, _: u64) -> Result<Func> {
        bail!("nothing is restored here")
    }
    fn host_resource(&mut self, _: ResourceType, _: u32) -> Result<()> {
        Ok(())
    }
    fn host_call(&mut self, _: u64) -> Result<ResumedCall<T>> {
        bail!("nothing is restored here")
    }
}

fn refuse<T>(what: &str) -> Result<T> {
    bail!("not now: {what}")
}

impl Instance {
    /// The functions in the core tables of a fresh instance, to be given to
    /// [`Instance::snapshot`] later: a guest which changed a table is not
    /// carried. Cost `O(table elements)`.
    pub fn table_baseline<T: 'static>(self, mut store: StoreContextMut<'_, T>) -> Result<Vec<u64>> {
        let mut tables = Vec::new();
        store.0.for_each_table(|_, t| tables.push(t));
        let mut all = Vec::new();
        for table in tables {
            let size = table.size(&store);
            all.push(size);
            // Other references are carried with the heap, not compared, and
            // reading one here would root it.
            if cfg!(feature = "gc")
                && !matches!(
                    table.ty(&store).element().heap_type().top(),
                    crate::HeapTopType::Func
                )
            {
                continue;
            }
            for i in 0..size {
                match table.get(&mut store, i) {
                    Some(Ref::Func(Some(f))) => {
                        all.push(f.vm_func_ref(store.0).as_ptr() as usize as u64)
                    }
                    Some(Ref::Func(None)) => all.push(0),
                    Some(_) => bail!("not carried: a table of references"),
                    None => bail!("table out of bounds"),
                }
            }
        }
        Ok(all)
    }

    /// Why this instance cannot be written down now, or `None` if it can.
    pub fn snapshot_blocker<T: 'static>(
        self,
        mut store: StoreContextMut<'_, T>,
        baseline: &[u64],
        call_of: impl FnMut(TaskGroupId) -> Option<u64>,
    ) -> Option<String> {
        self.analyze(store.as_context_mut(), baseline, call_of)
            .err()
            .map(|e| alloc::format!("{e}"))
    }

    /// Writes the instance down. Nothing in it changes. `call_of` names the
    /// embedder's call for each task group.
    ///
    /// Call this between two turns of the event loop, for example from
    /// [`Accessor::with`] inside `run_concurrent`; the error says what
    /// prevents it.
    pub fn snapshot<T: 'static>(
        self,
        mut store: StoreContextMut<'_, T>,
        baseline: &[u64],
        call_of: impl FnMut(TaskGroupId) -> Option<u64>,
    ) -> Result<Snapshot> {
        let mut a = self.analyze(store.as_context_mut(), baseline, call_of)?;
        let memories: Vec<_> = store.0.all_memories().collect();
        for m in memories {
            let Some(m) = m.unshared() else {
                return refuse("a shared memory");
            };
            let size = m.size(&store);
            let pages = m
                .data(&store)
                .chunks(PAGE)
                .enumerate()
                .filter(|(_, p)| p.iter().any(|b| *b != 0))
                .map(|(i, p)| (i as u32, p.to_vec()))
                .collect();
            a.snapshot.memories.push(SnapshotMemory { size, pages });
        }
        Ok(a.snapshot)
    }

    fn analyze<T: 'static>(
        self,
        mut store: StoreContextMut<'_, T>,
        baseline: &[u64],
        mut call_of: impl FnMut(TaskGroupId) -> Option<u64>,
    ) -> Result<Analysis> {
        if store.0.concurrent_state_mut()?.trapped {
            return refuse("it has trapped");
        }
        if self.table_baseline(store.as_context_mut())? != baseline {
            return refuse("it changed a table of functions");
        }
        let mut snapshot = Snapshot::default();
        let mut tables = Vec::new();
        store.0.for_each_table(|s, t| tables.push(t.size_(s)));
        snapshot.tables = tables;
        for g in all_globals(store.0) {
            let ty = g.ty(&store);
            if !matches!(ty.mutability(), Mutability::Var) {
                continue;
            }
            snapshot.globals.push(match g.get(&mut store) {
                CoreVal::I32(v) => v as u32 as u128,
                CoreVal::I64(v) => v as u64 as u128,
                CoreVal::F32(v) => v as u128,
                CoreVal::F64(v) => v as u128,
                CoreVal::V128(v) => v.as_u128(),
                // Carried with the heap.
                _ if cfg!(feature = "gc") => continue,
                _ => return refuse("a global holds a reference"),
            });
        }

        // The one runtime instance which has handles.
        let mut found = None;
        let (states, _) = self.id().get_mut(store.0).instance_states();
        for (index, state) in states.iter_mut() {
            if !state.handle_table().is_empty() || !state.thread_handle_table().is_empty() {
                if found.replace(index).is_some() {
                    return refuse("handles in two parts of the component");
                }
            }
        }
        let ci = found.unwrap_or(RuntimeComponentInstanceIndex::from_u32(0));
        snapshot.instance = ci.as_u32();
        let runtime = self.runtime_instance(ci);
        let state: &mut InstanceState = store.0.instance_state(runtime);
        let (next, slots) = state.handle_table().raw_slots()?;
        let slots: Vec<VMHandleTableSlot> = slots;
        let (thread_next, threads) = state.thread_handle_table().raw_slots()?;
        let instance_state = state.concurrent_state();
        if !instance_state.pending.is_empty() || instance_state.pending_start_count != 0 {
            return refuse("a call has not started yet");
        }
        if instance_state.do_not_enter || instance_state.do_not_suspend {
            return refuse("a call is running");
        }
        snapshot.backpressure = instance_state.backpressure;
        (snapshot.next, snapshot.thread_next) = (next, thread_next);

        let concurrent = store.0.concurrent_state_mut()?;
        if concurrent.switch_item.is_some()
            || concurrent.next_switch_item.is_some()
            || !concurrent.high_priority.is_empty()
            || !concurrent.low_priority.is_empty()
            || concurrent.worker_item.is_some()
            || concurrent.suspend_reason.is_some()
        {
            return refuse("work is queued");
        }

        // Everything in the table, by kind.
        let (mut guests, mut hosts, mut transmits) = (Vec::new(), Vec::new(), Vec::new());
        let mut all = BTreeSet::new();
        let mut group_refs = BTreeMap::new();
        for (rep, entry) in concurrent.table.get_mut().iter_mut() {
            all.insert(rep);
            let any = entry.entry();
            if any.is::<GuestTask>() {
                guests.push(rep);
            } else if any.is::<HostTask>() {
                hosts.push(rep);
            } else if any.is::<TaskGroup>() {
                group_refs.insert(rep, any.downcast_ref::<TaskGroup>().unwrap().ref_count);
            } else if any.is::<TransmitHandle>() {
                transmits.push(rep);
            }
        }
        let mut seen = BTreeSet::new();

        // Sets, numbered by the order of their handles.
        let mut sets = BTreeMap::new();
        for slot in &slots {
            if let VMHandleTableSlot::WaitableSet { rep } = slot {
                sets.insert(*rep, sets.len() as u32);
                seen.insert(*rep);
            }
        }
        snapshot.sets = sets.len() as u32;
        for (rep, _) in sets.iter() {
            let set = concurrent.get_mut(TableId::<WaitableSet>::new(*rep))?;
            if !set.ready.is_empty() {
                return refuse("an event waits to be delivered");
            }
            if set
                .waiting
                .values()
                .any(|m| !matches!(m, WaitMode::Callback(_)))
            {
                return refuse("a call waits in the middle of a synchronous call");
            }
        }
        let set_of = |s: Option<TableId<WaitableSet>>| -> Result<Option<u32>> {
            match s {
                None => Ok(None),
                Some(s) => match sets.get(&s.rep()) {
                    Some(i) => Ok(Some(*i)),
                    None => refuse("something is waited for synchronously"),
                },
            }
        };

        // Groups, numbered as they are met.
        let mut groups = BTreeMap::new();
        let mut counted: BTreeMap<u32, usize> = BTreeMap::new();
        let mut group_of = |g: TaskGroupId| {
            let n = groups.len() as u32;
            let i = *groups.entry(g.0.rep()).or_insert(n);
            *counted.entry(g.0.rep()).or_insert(0) += 1;
            i
        };

        // Tasks, each with its one thread.
        let mut tasks = BTreeMap::new();
        for rep in guests {
            let id = TableId::<GuestTask>::new(rep);
            let task = concurrent.get_mut(id)?;
            if task.instance.index != ci {
                return refuse("a task in another part of the component");
            }
            let returned = task.lift_result.is_none();
            let Caller::Host { tx, .. } = &task.caller else {
                return refuse("a call between two parts of one component");
            };
            if tx.is_none() != returned {
                return refuse("a call is being given up");
            }
            if task.lower_params.is_some() {
                return refuse("a call has not started yet");
            }
            if task.exited
                || task.callback.is_none()
                || task.event.is_some()
                || task.cancel_requested
                || task.cancel_request_delivered
                || !task.async_lifted
                || task.result.is_some()
                || task.threads.len() != 1
                || task.ref_count != 1
            {
                return refuse("a task is between two states");
            }
            if task.common.set.is_some() || task.common.handle.is_some() {
                return refuse("a task is itself waited for");
            }
            let (group, thread) = (task.group, *task.threads.iter().next().unwrap());
            let (lenders, borrows) = task.call_context.snapshot();
            let Some(tag) = call_of(group) else {
                return refuse("a task the embedder does not know");
            };
            let t = concurrent.get_mut(thread)?;
            if !matches!(t.state, GuestThreadState::Running) {
                return refuse("a call is in the middle of running");
            }
            let WakeOnCancel::Waiting(set) = t.wake_on_cancel else {
                return refuse("a task is not waiting");
            };
            let (Some(handle), context, sync) = (t.instance_rep, t.context, t.sync_call_set) else {
                return refuse("a thread without a handle");
            };
            let Some(waits_on) = set_of(Some(set))? else {
                unreachable!()
            };
            let s = concurrent.get_mut(sync)?;
            if !s.ready.is_empty() || !s.waiting.is_empty() {
                return refuse("a call waits in the middle of a synchronous call");
            }
            let this = QualifiedThreadId { task: id, thread };
            if !concurrent.get_mut(set)?.waiting.contains_key(&this) {
                return refuse("a task is not waiting");
            }
            seen.extend([rep, thread.rep(), sync.rep()]);
            tasks.insert(rep, (snapshot.tasks.len() as u32, thread.rep()));
            snapshot.tasks.push(SnapshotTask {
                tag,
                group: group_of(group),
                returned,
                thread: handle,
                context,
                waits_on,
                borrows,
                lenders: host_free(lenders),
            });
        }
        let mut waiting = 0;
        for rep in sets.keys() {
            let s = concurrent.get_mut(TableId::<WaitableSet>::new(*rep))?;
            waiting += s.waiting.len();
            if s.num_waiting != s.waiting.len() {
                return refuse("a waiter is about to wake");
            }
        }
        if waiting != snapshot.tasks.len() {
            return refuse("something waits which is not a task");
        }

        // Host calls which are still open, and finished ones the guest has
        // not let go of.
        let (mut calls, mut done) = (BTreeMap::new(), BTreeMap::new());
        #[cfg(feature = "gc")]
        let mut outs = Vec::new();
        for rep in hosts {
            let task = concurrent.get_mut(TableId::<HostTask>::new(rep))?;
            if task.common.event.is_some() {
                return refuse("an event waits to be delivered");
            }
            let set = set_of(task.common.set)?;
            let group = task.group;
            match task.state {
                HostTaskState::CalleeRunning(_) => {
                    let Some(resume) = task.resume.clone() else {
                        return refuse("a host call which cannot be made again");
                    };
                    if task.tag == 0 {
                        return refuse("a host call the embedder did not name");
                    }
                    let (lenders, _) = task.call_context.snapshot();
                    #[cfg(feature = "gc")]
                    if let Some(out) = &resume.out {
                        outs.push((snapshot.calls.len(), out.clone()));
                    }
                    calls.insert(rep, snapshot.calls.len() as u32);
                    snapshot.calls.push(SnapshotCall {
                        tag: task.tag,
                        group: group_of(group),
                        ty: resume.ty.as_u32(),
                        options: resume.options.as_u32(),
                        retptr: resume.retptr as u64,
                        out: None,
                        set,
                        lenders: host_free(lenders),
                    });
                }
                HostTaskState::CalleeDone { cancelled } => {
                    done.insert(rep, snapshot.done.len() as u32);
                    snapshot.done.push(SnapshotDone {
                        group: group_of(group),
                        cancelled,
                        set,
                    });
                }
                _ => return refuse("a host call is in the middle of running"),
            }
            seen.insert(rep);
        }

        // Streams with no payload, both ends here: how one task wakes another.
        let mut streams = BTreeMap::new();
        for rep in transmits {
            if seen.contains(&rep) {
                continue;
            }
            let UnitStreamEnd {
                state: state_rep,
                other,
                is_read,
                ..
            } = unit_stream_end(concurrent, rep)?;
            let (read_rep, write_rep) = if is_read { (rep, other) } else { (other, rep) };
            let end = unit_stream_end(concurrent, read_rep)?;
            let write = unit_stream_end(concurrent, write_rep)?;
            if write.set.is_some() {
                return refuse("a write end is waited for");
            }
            let index = snapshot.streams.len() as u32;
            streams.insert(read_rep, (index, false));
            streams.insert(write_rep, (index, true));
            seen.extend([read_rep, write_rep, state_rep]);
            snapshot.streams.push(SnapshotStream {
                ty: 0,
                set: match end.set {
                    None => None,
                    Some(s) => match sets.get(&s) {
                        Some(i) => Some(*i),
                        None => return refuse("a stream is waited for synchronously"),
                    },
                },
                read: end.read,
            });
        }

        for (g, refs) in &group_refs {
            if counted.get(g).copied() != Some(*refs) {
                return refuse("a task group is referred to from elsewhere");
            }
            seen.insert(*g);
        }
        snapshot.groups = groups.len() as u32;
        if seen != all {
            return refuse("it holds a stream, a future or an error context");
        }

        for slot in &slots {
            let written = match slot {
                VMHandleTableSlot::Free { next } => Slot::Free(*next),
                VMHandleTableSlot::ResourceOwn {
                    resource,
                    lend_count,
                } => Slot::Own {
                    ty: resource.ty,
                    rep: resource.rep,
                    lent: *lend_count,
                },
                VMHandleTableSlot::ResourceBorrow {
                    resource,
                    lend_count,
                    scope,
                } => {
                    let Some((task, _)) = scope.guest_task().and_then(|r| tasks.get(&r)) else {
                        return refuse("a borrowed handle outlives its call");
                    };
                    Slot::Borrow {
                        ty: resource.ty,
                        rep: resource.rep,
                        lent: *lend_count,
                        task: *task,
                    }
                }
                VMHandleTableSlot::WaitableSet { rep } => Slot::Set(sets[rep]),
                VMHandleTableSlot::HostTask { rep } => match (calls.get(rep), done.get(rep)) {
                    (Some(i), _) => Slot::Call(*i),
                    (_, Some(i)) => Slot::Done(*i),
                    _ => return refuse("a handle to an unknown call"),
                },
                VMHandleTableSlot::Stream { ty, rep, state } => {
                    let Some((index, write)) = streams.get(rep) else {
                        return refuse("a stream with an end elsewhere");
                    };
                    snapshot.streams[*index as usize].ty = *ty;
                    Slot::Stream {
                        stream: *index,
                        write: *write,
                        kind: state.kind,
                        done: state.done,
                    }
                }
                _ => return refuse("it holds a stream, a future or an error context"),
            };
            snapshot.slots.push(written);
        }
        for slot in &threads {
            snapshot.threads.push(match slot {
                VMHandleTableSlot::Free { next } => Slot::Free(*next),
                VMHandleTableSlot::GuestThread { rep } => {
                    match tasks.values().find(|t| t.1 == *rep) {
                        Some((task, _)) => Slot::Thread(*task),
                        None => return refuse("a thread without a task"),
                    }
                }
                _ => return refuse("an unknown thread handle"),
            });
        }
        #[cfg(feature = "gc")]
        {
            let (at, roots): (Vec<usize>, Vec<_>) = outs.into_iter().unzip();
            let (gc, ids) = snapshot_gc::capture(store.0, self, ci, &roots)?;
            snapshot.gc = gc;
            for (at, id) in at.into_iter().zip(ids) {
                snapshot.calls[at].out = Some(id);
            }
            if !snapshot.gc.objects.is_empty() {
                snapshot.build = self.id().get(store.0).component().fingerprint();
            }
        }
        // What a restore would refuse is refused now, while the instance can
        // still go on where it is.
        if let Err(e) = self.check(store.as_context_mut(), &snapshot, &mut AnyResource) {
            let why = alloc::format!("{e}");
            bail!(
                "not now: it could not be restored: {}",
                why.trim_start_matches("the snapshot is damaged: ")
            );
        }
        Ok(Analysis { snapshot })
    }

    /// Builds the instance which `snapshot` describes inside this freshly
    /// instantiated instance of the same component, before anything has run in
    /// it. The results of the restored calls must be awaited inside
    /// `run_concurrent`, where the guest continues.
    ///
    /// The snapshot is not trusted. After an error the store must be dropped.
    pub fn restore<T: Send + 'static>(
        self,
        mut store: StoreContextMut<'_, T>,
        snapshot: &Snapshot,
        hooks: &mut impl RestoreHooks<T>,
    ) -> Result<Vec<RestoredCall>> {
        let (states, _) = self.id().get_mut(store.0).instance_states();
        if states
            .iter_mut()
            .any(|(_, s)| !s.handle_table().is_empty() || !s.thread_handle_table().is_empty())
        {
            bail!("the snapshot cannot be restored: the instance has already run");
        }
        if !store.0.concurrent_state_mut()?.table.get_mut().is_empty() {
            bail!("the snapshot cannot be restored: the store has already been used");
        }
        let ci = self.check(store.as_context_mut(), snapshot, hooks)?;
        let runtime = self.runtime_instance(ci);
        restore_core(store.as_context_mut(), snapshot)?;

        // Waitable sets.
        let mut sets = Vec::new();
        for _ in 0..snapshot.sets {
            sets.push(
                store
                    .0
                    .concurrent_state_mut()?
                    .push(WaitableSet::default())?,
            );
        }

        // The tasks, each as the host's call would have made it, never queued.
        let mut tasks = Vec::new();
        let mut groups: Vec<Option<TaskGroupId>> = (0..snapshot.groups).map(|_| None).collect();
        let mut restored = Vec::new();
        for task in &snapshot.tasks {
            let func = hooks.export(task.tag)?;
            let (_, _, _, raw) = func.abi_info(store.0);
            if raw.instance != ci || raw.callback.is_none() || !raw.async_ {
                bail!("the export named {} cannot have been waiting", task.tag);
            }
            let (thread, rx, group) = func.prepare_waiting(store.as_context_mut())?;
            let state = store.0.concurrent_state_mut()?;
            let guest = state.get_mut(thread.task)?;
            guest.lower_params = None;
            if task.returned {
                guest.lift_result = None;
                let Caller::Host { tx, .. } = &mut guest.caller else {
                    bail_bug!("a prepared call has a host caller");
                };
                *tx = None;
            }
            guest.call_context.restore(&task.lenders, task.borrows)?;
            state.set_thread_running(thread.thread)?;
            let t = state.get_mut(thread.thread)?;
            t.context = task.context;
            t.instance_rep = Some(task.thread);
            state.decrement_task_ref_count(thread.task)?;
            groups[task.group as usize] = Some(group);
            tasks.push(thread);
            restored.push(RestoredCall {
                tag: task.tag,
                group,
                result: (!task.returned).then(|| {
                    Box::pin(StagedCall::<Vec<Val>>::restored(store.0.id(), rx, group))
                        as Pin<Box<_>>
                }),
            });
        }
        // Groups whose task is gone but whose calls are not.
        let mut orphans = Vec::new();
        for group in groups.iter_mut() {
            if group.is_none() {
                let made = store.0.concurrent_state_mut()?.make_task_group()?;
                orphans.push(made);
                *group = Some(made);
            }
        }

        // Streams.
        let mut stream_reps = Vec::new();
        for stream in &snapshot.streams {
            let state = store.0.concurrent_state_mut()?;
            let ends = restore_unit_stream(
                state,
                self,
                ci,
                TypeStreamTableIndex::from_u32(stream.ty),
                stream.read,
            )?;
            stream_reps.push(ends);
        }

        // Finished calls: nothing to run, only a task for the handle to name.
        let mut done = Vec::new();
        for call in &snapshot.done {
            let state = store.0.concurrent_state_mut()?;
            let group = groups[call.group as usize].unwrap();
            let task = HostTask::in_group(
                state,
                HostTaskState::CalleeDone {
                    cancelled: call.cancelled,
                },
                group,
            )?;
            done.push(state.push(task)?);
        }

        // Open calls: a new host future, the old handle and result address.
        let mut calls = Vec::new();
        // Where each one's result struct is put, once the heap is there.
        #[cfg(feature = "gc")]
        let mut awaiting = Vec::new();
        for call in &snapshot.calls {
            let answer = hooks.host_call(call.tag)?;
            let options = OptionsIndex::from_u32(call.options);
            let ty = TypeFuncIndex::from_u32(call.ty);
            let retptr = call.retptr as usize;
            let group = groups[call.group as usize].unwrap();
            let state = store.0.concurrent_state_mut()?;
            let mut task = HostTask::in_group(state, HostTaskState::CalleeStarted, group)?;
            task.tag = call.tag;
            task.resume = Some(HostResume {
                ty,
                options,
                retptr,
                #[cfg(feature = "gc")]
                out: None,
            });
            task.call_context.restore(&call.lenders, 0)?;
            let id = state.push(task)?;
            let future = store.as_context_mut().wrap_call(answer);
            let (join_handle, future) = JoinHandle::run(future);
            store.0.concurrent_state_mut()?.get_mut(id)?.state =
                HostTaskState::CalleeRunning(join_handle);
            let token = StoreToken::new(store.as_context_mut());
            #[cfg(feature = "gc")]
            let out = {
                let cell = Arc::new(Mutex::new(None));
                if let Some(object) = call.out {
                    awaiting.push((object, id, cell.clone()));
                }
                cell
            };
            let future = publish_host_task(
                token,
                id,
                Box::pin(future),
                true,
                move |store: StoreContextMut<'_, T>, results: Option<Vec<Val>>, _, _| {
                    #[cfg(feature = "gc")]
                    if let Some(out) = out.lock().take() {
                        return lower_resumed_gc(store, self, options, ty, out, results);
                    }
                    lower_resumed(store, self, options, ty, retptr, results)
                },
            );
            store
                .0
                .concurrent_state_mut()?
                .push_future(Some(id), future);
            calls.push(id);
        }
        for group in orphans {
            store
                .0
                .concurrent_state_mut()?
                .decrement_group_ref_count(group)?;
        }

        // The handle tables.
        let slots = snapshot
            .slots
            .iter()
            .map(|slot| {
                Ok(match *slot {
                    Slot::Free(next) => VMHandleTableSlot::Free { next },
                    Slot::Own { ty, rep, lent } => VMHandleTableSlot::ResourceOwn {
                        resource: VMTypedResource { ty, rep },
                        lend_count: lent,
                    },
                    Slot::Borrow {
                        ty,
                        rep,
                        lent,
                        task,
                    } => VMHandleTableSlot::ResourceBorrow {
                        resource: VMTypedResource { ty, rep },
                        scope: VMScope::id(tasks[task as usize].task.rep()),
                        lend_count: lent,
                    },
                    Slot::Set(i) => VMHandleTableSlot::WaitableSet {
                        rep: sets[i as usize].rep(),
                    },
                    Slot::Call(i) => VMHandleTableSlot::HostTask {
                        rep: calls[i as usize].rep(),
                    },
                    Slot::Done(i) => VMHandleTableSlot::HostTask {
                        rep: done[i as usize].rep(),
                    },
                    Slot::Stream {
                        stream,
                        write,
                        kind,
                        done,
                    } => {
                        let (w, r) = stream_reps[stream as usize];
                        VMHandleTableSlot::Stream {
                            rep: if write { w } else { r },
                            ty: snapshot.streams[stream as usize].ty,
                            state: VMTransmitLocalState { kind, done },
                        }
                    }
                    Slot::Thread(_) => bail!("a thread among the handles"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let threads = snapshot
            .threads
            .iter()
            .map(|slot| {
                Ok(match *slot {
                    Slot::Free(next) => VMHandleTableSlot::Free { next },
                    Slot::Thread(i) => VMHandleTableSlot::GuestThread {
                        rep: tasks[i as usize].thread.rep(),
                    },
                    _ => bail!("a handle among the threads"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        {
            let (state, counter) = store.0.instance_state_and_handle_counter(runtime);
            state
                .handle_table()
                .load_slots(counter, snapshot.next, slots)?;
            state
                .thread_handle_table()
                .load_slots(counter, snapshot.thread_next, threads)?;
            state.concurrent_state().backpressure = snapshot.backpressure;
        }
        self.id().get_mut(store.0).publish_handle_tables();

        // The heap, after the handles it names.
        #[cfg(feature = "gc")]
        {
            let objects: Vec<u32> = awaiting.iter().map(|a| a.0).collect();
            let roots =
                snapshot_gc::restore(store.as_context_mut(), self, ci, &snapshot.gc, &objects)?;
            for ((_, id, cell), root) in awaiting.into_iter().zip(roots) {
                *cell.lock() = Some(root.clone());
                let task = store.0.concurrent_state_mut()?.get_mut(id)?;
                match task.resume.as_mut() {
                    Some(resume) => resume.out = Some(root),
                    None => bail!("an open call without its result address"),
                }
            }
        }

        // Who waits for what.
        let state = store.0.concurrent_state_mut()?;
        for (task, thread) in snapshot.tasks.iter().zip(&tasks) {
            let set = sets[task.waits_on as usize];
            let s = state.get_mut(set)?;
            s.num_waiting += 1;
            s.waiting.insert(*thread, WaitMode::Callback(self));
            state.get_mut(thread.thread)?.wake_on_cancel = WakeOnCancel::Waiting(set);
        }
        let handles = |want: fn(&Slot) -> Option<u32>, i: u32| {
            snapshot
                .slots
                .iter()
                .position(|s| want(s) == Some(i))
                .map(|p| p as u32 + 1)
        };
        for (i, (call, id)) in snapshot.calls.iter().zip(&calls).enumerate() {
            let handle = handles(
                |s| match s {
                    Slot::Call(i) => Some(*i),
                    _ => None,
                },
                i as u32,
            );
            state.get_mut(*id)?.common.handle = handle;
            if let Some(set) = call.set {
                Waitable::Host(*id).join(state, Some(sets[set as usize]))?;
            }
        }
        for (i, (call, id)) in snapshot.done.iter().zip(&done).enumerate() {
            let handle = handles(
                |s| match s {
                    Slot::Done(i) => Some(*i),
                    _ => None,
                },
                i as u32,
            );
            state.get_mut(*id)?.common.handle = handle;
            if let Some(set) = call.set {
                Waitable::Host(*id).join(state, Some(sets[set as usize]))?;
            }
        }
        for (i, (stream, (w, r))) in snapshot.streams.iter().zip(&stream_reps).enumerate() {
            for (write, rep) in [(true, *w), (false, *r)] {
                let handle = snapshot
                    .slots
                    .iter()
                    .position(|s| {
                        matches!(s, Slot::Stream { stream, write: w, .. } if *stream == i as u32 && *w == write)
                    })
                    .map(|p| p as u32 + 1);
                state
                    .get_mut(TableId::<TransmitHandle>::new(rep))?
                    .common
                    .handle = handle;
            }
            if let Some(set) = stream.set {
                Waitable::Transmit(TableId::new(*r)).join(state, Some(sets[set as usize]))?;
            }
        }
        Ok(restored)
    }

    /// Everything the snapshot names, before anything is changed.
    fn check<T: 'static>(
        self,
        store: StoreContextMut<'_, T>,
        snapshot: &Snapshot,
        hooks: &mut impl RestoreHooks<T>,
    ) -> Result<RuntimeComponentInstanceIndex> {
        fn ensure_that(ok: bool, what: &str) -> Result<()> {
            if !ok {
                bail!("the snapshot is damaged: {what}");
            }
            Ok(())
        }
        #[cfg(feature = "gc")]
        if !snapshot.gc.objects.is_empty()
            && snapshot.build != self.id().get(store.0).component().fingerprint()
        {
            bail!("the snapshot is of another build of the component or the engine");
        }
        if snapshot.instance == u32::MAX {
            bail!("the snapshot is damaged: no such part");
        }
        let ci = RuntimeComponentInstanceIndex::from_u32(snapshot.instance);
        let (states, _) = self.id().get_mut(store.0).instance_states();
        ensure_that(states.get(ci).is_some(), "no such part")?;
        let limit = 1 << 20;
        let n = |len: usize| len <= limit;
        ensure_that(
            n(snapshot.slots.len())
                && n(snapshot.threads.len())
                && n(snapshot.tasks.len())
                && n(snapshot.calls.len())
                && n(snapshot.done.len())
                && n(snapshot.streams.len())
                && snapshot.sets as usize <= snapshot.slots.len()
                && snapshot.groups as usize
                    <= snapshot.tasks.len() + snapshot.calls.len() + snapshot.done.len(),
            "too much",
        )?;

        // Each handle table: a free list that ends at the end.
        for (next, slots) in [
            (snapshot.next, &snapshot.slots),
            (snapshot.thread_next, &snapshot.threads),
        ] {
            let free = slots.iter().filter(|s| matches!(s, Slot::Free(_))).count();
            let (mut at, mut steps) = (next as usize, 0);
            while at < slots.len() {
                let Slot::Free(after) = slots[at] else {
                    bail!("the snapshot is damaged: the free list");
                };
                steps += 1;
                ensure_that(steps <= free, "the free list goes round")?;
                at = after as usize;
            }
            ensure_that(at == slots.len() && steps == free, "the free list")?;
        }

        let group_ok = |g: u32| g < snapshot.groups;
        let set_ok = |s: Option<u32>| s.is_none_or(|s| s < snapshot.sets);
        let mut grouped = BTreeSet::new();
        let mut thread_handles = BTreeSet::new();
        for (i, t) in snapshot.tasks.iter().enumerate() {
            ensure_that(
                group_ok(t.group) && grouped.insert(t.group) && t.waits_on < snapshot.sets,
                "a task",
            )?;
            ensure_that(
                thread_handles.insert(t.thread)
                    && matches!(
                        (t.thread as usize).checked_sub(1).and_then(|h| snapshot.threads.get(h)),
                        Some(Slot::Thread(x)) if *x == i as u32
                    ),
                "a thread",
            )?;
        }
        let threads = snapshot
            .threads
            .iter()
            .filter(|s| matches!(s, Slot::Thread(_)))
            .count();
        ensure_that(threads == snapshot.tasks.len(), "the threads")?;

        let component = self.id().get(store.0).component().clone();
        let types = component.types();
        let env = component.env_component();
        let (mut sets, mut calls, mut done) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut ends = BTreeSet::new();
        let mut borrows = alloc::vec![0u32; snapshot.tasks.len()];
        let mut lent = alloc::vec![0u32; snapshot.slots.len()];
        for slot in &snapshot.slots {
            match *slot {
                Slot::Free(_) => {}
                Slot::Own { ty, rep, .. } | Slot::Borrow { ty, rep, .. } => {
                    ensure_that(
                        (ty as usize) < types.num_resource_tables(),
                        "a resource type",
                    )?;
                    let ty = TypeResourceTableIndex::from_u32(ty);
                    let resource = types[ty].unwrap_concrete_ty();
                    // Only the host's own resources mean anything outside.
                    if env.defined_resource_index(resource).is_none() {
                        let instance = self.id().get(store.0);
                        let ty = InstanceType::new(instance).resource_type(ty);
                        hooks.host_resource(ty, rep)?;
                    }
                    if let Slot::Borrow { task, .. } = *slot {
                        ensure_that((task as usize) < borrows.len(), "a borrow")?;
                        borrows[task as usize] += 1;
                    }
                }
                Slot::Set(i) => ensure_that(i < snapshot.sets && sets.insert(i), "a set")?,
                Slot::Call(i) => ensure_that(
                    (i as usize) < snapshot.calls.len() && calls.insert(i),
                    "a call",
                )?,
                Slot::Done(i) => ensure_that(
                    (i as usize) < snapshot.done.len() && done.insert(i),
                    "a finished call",
                )?,
                Slot::Stream {
                    stream,
                    write,
                    kind,
                    done,
                } => ensure_that(
                    (stream as usize) < snapshot.streams.len()
                        && ends.insert((stream, write))
                        && kind <= 3
                        && done <= 1,
                    "a stream",
                )?,
                Slot::Thread(_) => bail!("the snapshot is damaged: a thread among the handles"),
            }
        }
        ensure_that(
            sets.len() == snapshot.sets as usize
                && calls.len() == snapshot.calls.len()
                && done.len() == snapshot.done.len()
                && ends.len() == snapshot.streams.len() * 2,
            "something has no handle",
        )?;
        for (task, n) in snapshot.tasks.iter().zip(&borrows) {
            ensure_that(task.borrows == *n, "the count of borrows")?;
        }
        let lenders = snapshot
            .tasks
            .iter()
            .flat_map(|t| &t.lenders)
            .chain(snapshot.calls.iter().flat_map(|c| &c.lenders));
        for &(index, ty) in lenders {
            let at = (index as usize).checked_sub(1);
            let held = at.and_then(|i| match snapshot.slots.get(i) {
                Some(Slot::Own { ty: t, lent: l, .. } | Slot::Borrow { ty: t, lent: l, .. })
                    if *t == ty =>
                {
                    lent[i] += 1;
                    Some(lent[i] <= *l)
                }
                _ => None,
            });
            ensure_that(held == Some(true), "a lent handle")?;
        }

        for call in &snapshot.calls {
            ensure_that(
                group_ok(call.group) && set_ok(call.set) && call.tag != 0,
                "a host call",
            )?;
            ensure_that(
                (call.ty as usize) < types.num_functions()
                    && (call.options as usize) < env.options.len(),
                "a host call's type",
            )?;
            let ty = &types[TypeFuncIndex::from_u32(call.ty)];
            let options = &env.options[OptionsIndex::from_u32(call.options)];
            let results = &types[ty.results];
            let result = match &options.data_model {
                CanonicalOptionsDataModel::LinearMemory(memory) => {
                    #[cfg(feature = "gc")]
                    ensure_that(call.out.is_none(), "a host call's result struct")?;
                    results.types.is_empty()
                        || (memory.memory.is_some()
                            && (memory.realloc.is_some()
                                || !results.types.iter().any(|t| points(types, t))))
                }
                #[cfg(feature = "gc")]
                CanonicalOptionsDataModel::Gc {} => call.out.is_some() != results.types.is_empty(),
                #[cfg(not(feature = "gc"))]
                CanonicalOptionsDataModel::Gc {} => false,
            };
            ensure_that(
                ty.async_ && options.async_ && options.instance == ci && result,
                "a host call's options",
            )?;
            ensure_that(
                call.retptr <= u64::from(u32::MAX),
                "a host call's result address",
            )?;
        }
        ensure_that(
            snapshot
                .done
                .iter()
                .all(|c| group_ok(c.group) && set_ok(c.set)),
            "a finished call",
        )?;
        for stream in &snapshot.streams {
            ensure_that(
                (stream.ty as usize) < types.num_stream_tables() && set_ok(stream.set),
                "a stream",
            )?;
            if let Some(read) = &stream.read {
                ensure_that(
                    (read.options as usize) < env.options.len()
                        && env.options[OptionsIndex::from_u32(read.options)].instance == ci
                        && read.align.is_power_of_two()
                        && read.align <= 16,
                    "a stream's read",
                )?;
            }
        }
        #[cfg(feature = "gc")]
        {
            let slot = |ty: Option<u32>, index: u32| {
                let at = (index as usize)
                    .checked_sub(1)
                    .and_then(|i| snapshot.slots.get(i));
                match (ty, at) {
                    (Some(t), Some(Slot::Own { ty, .. } | Slot::Borrow { ty, .. })) => t == *ty,
                    (None, Some(s)) => !matches!(s, Slot::Free(_)),
                    _ => false,
                }
            };
            let outs: Vec<u32> = snapshot.calls.iter().filter_map(|c| c.out).collect();
            let tables = types.num_resource_tables();
            snapshot_gc::check(store.0, ci, tables, &snapshot.gc, &outs, &slot)?;
        }
        Ok(ci)
    }

    /// Whether [`Instance::restore`] would take `snapshot` back into an instance
    /// like this one, this instance's own included, without changing anything.
    /// [`Instance::snapshot`] has already asked it of what it wrote, all but
    /// the embedder's word on the host's resources, which this asks too. Cost
    /// `O(snapshot)`.
    pub fn check_snapshot<T: 'static>(
        self,
        store: StoreContextMut<'_, T>,
        snapshot: &Snapshot,
        hooks: &mut impl RestoreHooks<T>,
    ) -> Result<()> {
        self.check(store, snapshot, hooks).map(|_| ())
    }
}

/// Whether a value of this type may point at more memory.
fn points(types: &wasmtime_environ::component::ComponentTypes, ty: &InterfaceType) -> bool {
    match ty {
        InterfaceType::Bool
        | InterfaceType::S8
        | InterfaceType::U8
        | InterfaceType::S16
        | InterfaceType::U16
        | InterfaceType::S32
        | InterfaceType::U32
        | InterfaceType::S64
        | InterfaceType::U64
        | InterfaceType::Float32
        | InterfaceType::Float64
        | InterfaceType::Char
        | InterfaceType::Own(_)
        | InterfaceType::Borrow(_)
        | InterfaceType::Enum(_)
        | InterfaceType::Flags(_) => false,
        InterfaceType::Record(i) => types[*i].fields.iter().any(|f| points(types, &f.ty)),
        InterfaceType::Tuple(i) => types[*i].types.iter().any(|t| points(types, t)),
        InterfaceType::Variant(i) => types[*i]
            .cases
            .iter()
            .any(|(_, t)| t.as_ref().is_some_and(|t| points(types, t))),
        InterfaceType::Option(i) => points(types, &types[*i].ty),
        InterfaceType::Result(i) => [types[*i].ok, types[*i].err]
            .iter()
            .flatten()
            .any(|t| points(types, t)),
        _ => true,
    }
}

/// Guest handles lent out; the host's own lends are dropped, as its handles are
/// made anew.
fn host_free(lenders: Vec<(u32, Option<u32>)>) -> Vec<(u32, u32)> {
    lenders
        .into_iter()
        .filter_map(|(index, ty)| Some((index, ty?)))
        .collect()
}

#[cfg(feature = "gc")]
fn lower_resumed_gc<T: 'static>(
    store: StoreContextMut<'_, T>,
    instance: Instance,
    options: OptionsIndex,
    ty: TypeFuncIndex,
    out: crate::OwnedRooted<crate::StructRef>,
    results: Option<Vec<Val>>,
) -> Result<()> {
    let mut lower = crate::component::func::LowerContext::new(store, options, instance);
    lower.validate_scope_exit()?;
    let Some(results) = results else {
        return Ok(());
    };
    crate::component::func::lower_gc_async_result(&mut lower, ty, &results, &out)
}

fn all_globals(store: &mut StoreOpaque) -> Vec<Global> {
    let mut all = Vec::new();
    store.for_each_global(|_, g| all.push(g));
    all
}

fn restore_core<T: 'static>(mut store: StoreContextMut<'_, T>, snapshot: &Snapshot) -> Result<()> {
    let memories: Vec<_> = store.0.all_memories().collect();
    if memories.len() != snapshot.memories.len() {
        bail!("this instance has another number of memories");
    }
    for (m, image) in memories.into_iter().zip(&snapshot.memories) {
        let Some(m) = m.unshared() else {
            bail!("not carried: shared memory")
        };
        let have = m.size(&store);
        if image.size < have {
            bail!("the snapshot's memory is smaller than a fresh one");
        }
        if image.size > have {
            // The store's limiter has its say here.
            m.grow(&mut store, image.size - have)?;
        }
        let data = m.data_mut(&mut store);
        data.fill(0);
        for (i, page) in &image.pages {
            let at = (*i as usize).checked_mul(PAGE);
            match at.and_then(|at| data.get_mut(at..at.checked_add(page.len())?)) {
                Some(to) if page.len() <= PAGE => to.copy_from_slice(page),
                _ => bail!("the snapshot is damaged: a page outside memory"),
            }
        }
    }
    let mut values = snapshot.globals.iter();
    for g in all_globals(store.0) {
        let ty = g.ty(&store);
        if !matches!(ty.mutability(), Mutability::Var)
            || (cfg!(feature = "gc") && ty.content().is_ref())
        {
            continue;
        }
        let Some(v) = values.next().copied() else {
            bail!("this instance has more globals");
        };
        let v = match ty.content() {
            crate::ValType::I32 => CoreVal::I32(v as u32 as i32),
            crate::ValType::I64 => CoreVal::I64(v as u64 as i64),
            crate::ValType::F32 => CoreVal::F32(v as u32),
            crate::ValType::F64 => CoreVal::F64(v as u64),
            crate::ValType::V128 => CoreVal::V128(v.into()),
            // Carried with the heap.
            _ if cfg!(feature = "gc") => unreachable!(),
            _ => bail!("not carried: a global holding a reference"),
        };
        g.set(&mut store, v)?;
    }
    if values.next().is_some() {
        bail!("this instance has fewer globals");
    }
    let mut tables = Vec::new();
    store.0.for_each_table(|s, t| tables.push(t.size_(s)));
    if tables != snapshot.tables {
        bail!("this instance has other tables");
    }
    Ok(())
}

/// Puts the results of a resumed host call where the guest asked for them.
fn lower_resumed<T: 'static>(
    store: StoreContextMut<'_, T>,
    instance: Instance,
    options: OptionsIndex,
    ty: TypeFuncIndex,
    retptr: usize,
    results: Option<Vec<Val>>,
) -> Result<()> {
    let mut lower = crate::component::func::LowerContext::new(store, options, instance);
    lower.validate_scope_exit()?;
    let Some(results) = results else {
        return Ok(());
    };
    let tys = lower.types[lower.types[ty].results].types.try_clone()?;
    if results.len() != tys.len() {
        bail!("a resumed call gave another number of results");
    }
    if tys.is_empty() {
        return Ok(());
    }
    let abi = lower.types[lower.types[ty].results].abi.clone();
    let end = retptr.checked_add(usize::try_from(abi.size32)?);
    if retptr % usize::try_from(abi.align32)? != 0
        || end.is_none_or(|end| end > lower.as_slice().len())
    {
        bail!("the result address is outside memory");
    }
    let mut ptr = retptr;
    for (val, ty) in results.iter().zip(tys.iter()) {
        let offset = lower.types.canonical_abi(ty).next_field32_size(&mut ptr);
        val.store(&mut lower, *ty, offset)?;
    }
    Ok(())
}

#[cfg(all(test, feature = "cranelift", feature = "wat", feature = "gc-drc"))]
#[path = "snapshot_gc_tests.rs"]
mod gc_tests;
#[cfg(all(test, feature = "cranelift", feature = "wat"))]
#[path = "snapshot_tests.rs"]
mod tests;
