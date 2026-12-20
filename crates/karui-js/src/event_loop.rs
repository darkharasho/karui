//! The event loop: a current-thread Tokio runtime and `LocalSet` that run async ops, plus the
//! phases that call back into JS.
//!
//! One turn runs, in Node's order:
//! 1. timers that are due, each followed by a microtask checkpoint;
//! 2. a wait for I/O: async ops make progress until one completes or the next timer is due (no
//!    wait when immediates are queued);
//! 3. completed async ops, settling their promises, each followed by a checkpoint;
//! 4. the immediates queued before this phase, each followed by a checkpoint;
//! 5. FinalizationRegistry cleanups queued by a GC, each followed by a checkpoint (V8 posts them
//!    as tasks to Node's loop). They never keep the loop alive.
//!
//! The loop ends when no handle is ref'd and no async op is pending. A weak op (one registered with
//! [`OpRegistry::async_op_weak`](crate::ops::OpRegistry::async_op_weak), such as a read from a pipe
//! or the wait for a child) does not count: what it waits on holds a liveness handle instead, so
//! `unref()` can let the process exit while it is pending.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{poll_fn, Future};
use std::panic::AssertUnwindSafe;
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::task::{Context, Poll};
use std::time::Instant;

use anyhow::Context as _;
use tokio::sync::Notify;
use tokio::task::LocalSet;

use crate::engine::{Engine, JsError};
use crate::ops::{LocalBoxFuture, OpError, OpValue};

/// The id of the promise an async op settles.
pub(crate) type PromiseId = u32;

/// A settled op: its promise, its result, and whether it was weak.
type Completion = (PromiseId, Result<OpValue, OpError>, bool);

pub(crate) struct EventLoop {
    local: LocalSet,
    /// Always `Some` until dropped.
    runtime: Option<tokio::runtime::Runtime>,
    completions: Rc<RefCell<VecDeque<Completion>>>,
    completed: Rc<Notify>,
    /// Async ops spawned and not yet settled, except weak ones.
    pending: Cell<usize>,
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        // Pending op futures go before the runtime that drives them.
        drop(std::mem::take(&mut self.local));
        // Blocking-pool work still running (a weak op's blocking read from a pipe on Windows,
        // whose writer outlives us) is left to finish on its own instead of being waited for.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl EventLoop {
    pub(crate) fn new() -> anyhow::Result<EventLoop> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("starting the Tokio runtime")?;
        Ok(EventLoop {
            local: LocalSet::new(),
            runtime: Some(runtime),
            completions: Rc::default(),
            completed: Rc::default(),
            pending: Cell::new(0),
        })
    }

    fn runtime(&self) -> &tokio::runtime::Runtime {
        self.runtime
            .as_ref()
            .expect("the runtime lives until the loop drops")
    }

    /// Makes Tokio's runtime current until the guard drops, so a sync op can create Tokio I/O
    /// objects (a child process, its pipes) that async ops then drive.
    pub(crate) fn enter(&self) -> tokio::runtime::EnterGuard<'_> {
        self.runtime().enter()
    }

    /// Runs `start` (an async op, which may call Tokio when it builds its future) and spawns the
    /// future; its result settles promise `id`. A panic in the future rejects the promise. Unless
    /// `weak`, the op keeps the loop alive until it settles.
    pub(crate) fn spawn(
        &self,
        id: PromiseId,
        name: &'static str,
        weak: bool,
        start: impl FnOnce() -> LocalBoxFuture<'static, Result<OpValue, OpError>>,
    ) {
        let future = {
            let _runtime = self.runtime().enter();
            let _local = self.local.enter();
            start()
        };
        if !weak {
            self.pending.set(self.pending.get() + 1);
        }
        let completions = self.completions.clone();
        let completed = self.completed.clone();
        self.local.spawn_local(async move {
            let result = CatchUnwind(future).await.unwrap_or_else(|panic| {
                Err(OpError {
                    message: format!("internal error in {name}: {panic}"),
                    ..OpError::default()
                })
            });
            completions.borrow_mut().push_back((id, result, weak));
            completed.notify_one();
        });
    }

    /// Lets async ops run until one completes or `deadline` passes (`None`: no deadline). They
    /// always get at least one turn, even when `deadline` has passed.
    ///
    /// It also ends when the last ref'd handle goes (`unrefed_all`, from
    /// [`Handles::unrefed_all`](crate::ops::Handles::unrefed_all)), which can happen outside any
    /// op, so that the loop sees it may exit.
    fn wait(&self, deadline: Option<Instant>, unrefed_all: &Notify, alive: impl Fn() -> bool) {
        let completions = &self.completions;
        let completed = &self.completed;
        self.runtime().block_on(self.local.run_until(async move {
            tokio::task::yield_now().await;
            if !completions.borrow().is_empty() || !alive() {
                return;
            }
            let mut completed = pin!(completed.notified());
            let mut unrefed_all = pin!(unrefed_all.notified());
            let woken = poll_fn(|cx| {
                if completed.as_mut().poll(cx).is_ready()
                    || unrefed_all.as_mut().poll(cx).is_ready()
                {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            });
            match deadline {
                Some(deadline) => {
                    let deadline = tokio::time::Instant::from_std(deadline);
                    let _ = tokio::time::timeout_at(deadline, woken).await;
                }
                None => woken.await,
            }
        }));
    }

    fn take_completion(&self) -> Option<(PromiseId, Result<OpValue, OpError>)> {
        let (id, result, weak) = self.completions.borrow_mut().pop_front()?;
        if !weak {
            self.pending.set(self.pending.get() - 1);
        }
        Some((id, result))
    }

    fn has_completions(&self) -> bool {
        !self.completions.borrow().is_empty()
    }
}

/// Whether anything keeps the loop alive: a ref'd handle or a pending async op.
pub(crate) fn alive(engine: &Engine) -> bool {
    engine.state().borrow().handles.any_refed() || engine.event_loop().pending.get() > 0
}

/// Runs the loop until nothing keeps it alive. `process.exit()` or a fatal error (an uncaught
/// exception or unhandled rejection that no listener handles) ends it with `Err`.
pub(crate) fn run(engine: &mut Engine) -> Result<(), JsError> {
    let state = engine.state();
    let event_loop = engine.event_loop();
    let alive = || state.borrow().handles.any_refed() || event_loop.pending.get() > 0;
    while alive() {
        let now = Instant::now();
        loop {
            let due = state.borrow_mut().timers.pop_due(now);
            let Some(id) = due else { break };
            engine.call_hook("runTimer", OpValue::Number(id.0.into()))?;
            engine.checkpoint()?;
        }

        if !alive() {
            break;
        }
        let deadline = {
            let mut state = state.borrow_mut();
            if state.timers.has_immediates()
                || event_loop.has_completions()
                || engine.has_cleanups()
            {
                Some(now)
            } else {
                state.timers.next_deadline()
            }
        };
        let unrefed_all = state.borrow().handles.unrefed_all();
        event_loop.wait(deadline, &unrefed_all, alive);

        while let Some((id, result)) = event_loop.take_completion() {
            engine.settle(id, result)?;
            engine.checkpoint()?;
        }

        // Only those queued before this phase; ones they queue wait for the next turn.
        let queued = state.borrow_mut().timers.take_immediates();
        for id in queued {
            if !state.borrow_mut().start_immediate(id) {
                continue;
            }
            engine.call_hook("runImmediate", OpValue::Number(id.0.into()))?;
            engine.checkpoint()?;
        }

        engine.run_cleanups()?;
    }
    Ok(())
}

/// A future whose panic is caught and returned as its message.
struct CatchUnwind(LocalBoxFuture<'static, Result<OpValue, OpError>>);

impl Future for CatchUnwind {
    type Output = Result<Result<OpValue, OpError>, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let future = &mut self.0;
        match std::panic::catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(result)) => Poll::Ready(Ok(result)),
            Err(panic) => Poll::Ready(Err(panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_default())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ops::{OpRegistry, OpState};
    use crate::RuntimeOptions;

    /// `sleepEcho(ms, value)`: `value` after `ms` milliseconds.
    fn sleep_echo(
        _: Rc<RefCell<OpState>>,
        args: Vec<OpValue>,
    ) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
        Box::pin(async move {
            let Some(OpValue::Number(ms)) = args.first() else {
                return Err(OpError::with_code("ERR_INVALID_ARG_TYPE", "ms"));
            };
            tokio::time::sleep(Duration::from_millis(*ms as u64)).await;
            Ok(args.get(1).cloned().unwrap_or(OpValue::Undefined))
        })
    }

    fn fail_later(
        _: Rc<RefCell<OpState>>,
        _: Vec<OpValue>,
    ) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
        Box::pin(async {
            tokio::task::yield_now().await;
            Err(OpError::with_code("ERR_TEST", "failed later"))
        })
    }

    fn panic_later(
        _: Rc<RefCell<OpState>>,
        _: Vec<OpValue>,
    ) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
        Box::pin(async {
            tokio::task::yield_now().await;
            panic!("op blew up")
        })
    }

    /// `holdInBackground(ms)`: takes a ref'd handle and settles at once; a background task (not
    /// an op) releases the handle after `ms` milliseconds, as an http connection task does.
    fn hold_in_background(
        state: Rc<RefCell<OpState>>,
        args: Vec<OpValue>,
    ) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
        let ms = match args.first() {
            Some(OpValue::Number(ms)) => *ms as u64,
            _ => 0,
        };
        let handle = state.borrow_mut().ref_handle();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            state.borrow_mut().release(handle);
        });
        Box::pin(async { Ok(OpValue::Undefined) })
    }

    /// `record(value)`: appends `value` to the resource table, in order.
    fn record(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
        state
            .resources
            .add(args.into_iter().next().unwrap_or(OpValue::Undefined));
        Ok(OpValue::Undefined)
    }

    /// Runs `main`, the body of `(ops) => { ... }`, and the loop; returns the recorded values.
    fn run_loop(main: &str) -> Result<Vec<OpValue>, JsError> {
        let mut registry = OpRegistry::default();
        registry.async_op("sleepEcho", sleep_echo);
        registry.async_op_weak("weakSleepEcho", sleep_echo);
        registry.async_op("failLater", fail_later);
        registry.async_op("panicLater", panic_later);
        registry.sync("record", record);
        registry.async_op("holdInBackground", hold_in_background);
        let options = RuntimeOptions {
            argv: vec![],
            exec_path: "x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        };
        let mut engine = Engine::new(registry, OpState::new(options)).unwrap();
        let source = format!("(ops) => ({{ main() {{ {main} }} }})");
        engine.bootstrap(&source, "test-loop", &[])?;
        engine.call_hook("main", OpValue::Undefined)?;
        // Pending op promises, the hooks and tracked rejections are only reachable from Rust.
        engine.gc();
        engine.checkpoint()?;
        engine.gc();
        run(&mut engine)?;
        let state = engine.state();
        let mut state = state.borrow_mut();
        Ok((1..)
            .map_while(|id| state.resources.take::<OpValue>(id))
            .collect())
    }

    fn s(v: &str) -> OpValue {
        OpValue::String(v.into())
    }

    #[test]
    fn async_ops_return_promises_and_keep_the_loop_alive() {
        let recorded = run_loop(
            "const p = ops.sleepEcho(20, 'slow'); ops.record(p instanceof Promise); \
             p.then((v) => ops.record(v)); \
             ops.sleepEcho(1, { fast: [1] }).then((v) => ops.record(v.fast[0]));",
        )
        .unwrap();
        assert_eq!(
            recorded,
            vec![OpValue::Bool(true), OpValue::Number(1.0), s("slow")]
        );
    }

    #[test]
    fn weak_ops_do_not_keep_the_loop_alive_but_settle_while_it_runs() {
        let started = Instant::now();
        let recorded = run_loop(
            "ops.weakSleepEcho(5000, 'never').then((v) => ops.record(v)); \
             ops.weakSleepEcho(1, 'weak').then((v) => ops.record(v)); \
             ops.sleepEcho(30, 'strong').then((v) => ops.record(v));",
        )
        .unwrap();
        assert_eq!(recorded, vec![s("weak"), s("strong")]);
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn a_handle_released_outside_an_op_lets_the_loop_end() {
        let started = Instant::now();
        let recorded =
            run_loop("ops.holdInBackground(50).then(() => ops.record('held'));").unwrap();
        assert_eq!(recorded, vec![s("held")]);
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn async_op_errors_reject_with_the_plain_error() {
        let recorded = run_loop(
            "ops.failLater().catch((e) => { ops.record(e.code); ops.record(e.message); });",
        )
        .unwrap();
        assert_eq!(recorded, vec![s("ERR_TEST"), s("failed later")]);
    }

    #[test]
    fn async_op_panics_reject() {
        let recorded = run_loop("ops.panicLater().catch((e) => ops.record(e.message));").unwrap();
        assert_eq!(
            recorded,
            vec![s("internal error in panicLater: op blew up")]
        );
    }

    #[test]
    fn async_ops_await_in_sequence() {
        let recorded = run_loop(
            "(async () => { for (const v of ['a', 'b', 'c']) ops.record(await ops.sleepEcho(1, v)); })();",
        )
        .unwrap();
        assert_eq!(recorded, vec![s("a"), s("b"), s("c")]);
    }

    #[test]
    fn many_pending_promises_survive_gc() {
        let recorded = run_loop(
            "const all = []; for (let i = 0; i < 200; i++) all.push(ops.sleepEcho(i % 7, { i }).then((v) => v.i)); \
             Promise.all(all).then((v) => ops.record(v.reduce((a, b) => a + b, 0)));",
        )
        .unwrap();
        assert_eq!(
            recorded,
            vec![OpValue::Number((0..200).sum::<i32>().into())]
        );
    }

    #[test]
    fn a_rejection_tracked_across_gc_is_still_reported() {
        let err = run_loop("Promise.reject(new Error('kept'));").unwrap_err();
        assert!(
            err.message().starts_with("Error: kept\n    at "),
            "{}",
            err.message()
        );
    }

    #[test]
    fn finalization_cleanups_run_as_tasks_after_a_gc() {
        let recorded = run_loop(
            "globalThis.registry = new FinalizationRegistry((held) => ops.record(held)); \
             ops.sleepEcho(1).then(() => { \
               (() => { registry.register({}, 'collected'); })(); \
               ops.gc(); ops.record('gc'); \
               ops.sleepEcho(20).then(() => ops.record('later')); });",
        )
        .unwrap();
        assert_eq!(recorded, vec![s("gc"), s("collected"), s("later")]);
    }

    #[test]
    fn cleanups_in_one_batch_survive_gcs_that_drop_their_registries() {
        // Three cleanups queued by one GC. Each drops the other registries and collects, so a
        // cleanup still waiting must stay rooted though its registry is unreachable.
        let recorded = run_loop(
            "const make = (name) => new FinalizationRegistry((held) => { \
               ops.record(held); \
               for (const other of ['r1', 'r2', 'r3']) if (other !== name) globalThis[other] = null; \
               for (let i = 0; i < 20000; i++) ({ i }); \
               ops.gc(); \
               for (let i = 0; i < 20000; i++) (function () { return i; }); \
             }); \
             for (const name of ['r1', 'r2', 'r3']) globalThis[name] = make(name); \
             ops.sleepEcho(1).then(() => { \
               (() => { r1.register({}, 'a'); r2.register({}, 'b'); r3.register({}, 'c'); })(); \
               ops.gc(); \
               ops.sleepEcho(20).then(() => ops.record('after')); });",
        )
        .unwrap();
        // The first callback drops the other registries, so (as in Node) theirs never run; the
        // order of the batch is unspecified.
        assert_eq!(recorded.len(), 2, "{recorded:?}");
        assert!(
            [s("a"), s("b"), s("c")].contains(&recorded[0]),
            "{recorded:?}"
        );
        assert_eq!(recorded[1], s("after"));
    }

    #[test]
    fn queued_cleanups_do_not_keep_the_loop_alive() {
        // run_loop's own GC queues the cleanup; nothing else keeps the loop alive.
        let recorded = run_loop(
            "globalThis.registry = new FinalizationRegistry((held) => ops.record(held)); \
             (() => { registry.register({}, 'collected'); })();",
        )
        .unwrap();
        assert_eq!(recorded, vec![]);
    }

    #[test]
    fn weak_ref_targets_are_released_after_the_checkpoint() {
        let recorded = run_loop(
            "const weak = new WeakRef({}); \
             ops.sleepEcho(1).then(() => { ops.gc(); ops.record(weak.deref() === undefined); });",
        )
        .unwrap();
        assert_eq!(recorded, vec![OpValue::Bool(true)]);
    }

    #[test]
    fn an_unhandled_op_rejection_is_fatal() {
        let err = run_loop("ops.failLater(); ops.sleepEcho(5000);").unwrap_err();
        assert!(
            err.message().starts_with("UnhandledPromiseRejection: ")
                && err.message().contains("#<Object>"),
            "{}",
            err.message()
        );
    }
}
