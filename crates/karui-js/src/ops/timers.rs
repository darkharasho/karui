//! Timers and immediates for `internal/timers.js`.
//!
//! Every timer and immediate is a liveness handle, and its id is the handle's id. Deadlines live in
//! one heap ordered by (deadline, arming order); the event loop sleeps until the earliest one and
//! asks JS to run each due timer with `runTimer(id)`. Re-arming a timer leaves its old heap entry
//! behind, and that entry is skipped when it reaches the top. Immediates are a FIFO of ids that the
//! loop hands to `runImmediate(id)`.
//!
//! Ops:
//! - `timerStart(ms) -> id` arms a new ref'd timer;
//! - `timerRestart(id, ms, refed)` arms it again from now (an interval's next run, `refresh()`),
//!   bringing back its handle if it had fired;
//! - `timerClear(id)` disarms it and releases its handle;
//! - `immediateStart() -> id` queues a ref'd immediate, `immediateClear(id)` drops it;
//! - `handleRef(id)` and `handleUnref(id)` (re)ref or unref any handle.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::{HandleId, OpError, OpRegistry, OpState, OpValue};

#[derive(Default)]
pub(crate) struct Timers {
    /// (deadline, arming sequence number, id), earliest first.
    heap: BinaryHeap<Reverse<(Instant, u64, u32)>>,
    /// Armed timers: id -> the sequence number of their live heap entry.
    armed: HashMap<u32, u64>,
    seq: u64,
    immediates: VecDeque<HandleId>,
}

impl Timers {
    fn arm(&mut self, id: HandleId, delay: Duration) {
        self.seq += 1;
        self.armed.insert(id.0, self.seq);
        self.heap
            .push(Reverse((Instant::now() + delay, self.seq, id.0)));
    }

    fn disarm(&mut self, id: HandleId) {
        self.armed.remove(&id.0);
    }

    /// Drops heap entries that a re-arm or a clear made stale.
    fn skip_stale(&mut self) {
        while let Some(Reverse((_, seq, id))) = self.heap.peek() {
            if self.armed.get(id) == Some(seq) {
                break;
            }
            self.heap.pop();
        }
    }

    /// The earliest armed deadline.
    pub(crate) fn next_deadline(&mut self) -> Option<Instant> {
        self.skip_stale();
        self.heap.peek().map(|Reverse((deadline, _, _))| *deadline)
    }

    /// Disarms and returns the earliest timer due at `now`.
    pub(crate) fn pop_due(&mut self, now: Instant) -> Option<HandleId> {
        if self.next_deadline()? > now {
            return None;
        }
        let Reverse((_, _, id)) = self.heap.pop()?;
        self.armed.remove(&id);
        Some(HandleId(id))
    }

    pub(crate) fn has_immediates(&self) -> bool {
        !self.immediates.is_empty()
    }

    /// The whole queue, for one check phase: immediates queued while it runs wait for the next.
    pub(crate) fn take_immediates(&mut self) -> VecDeque<HandleId> {
        std::mem::take(&mut self.immediates)
    }
}

impl OpState {
    /// Whether to run immediate `id` from a taken queue: `false` if it was cleared (even during
    /// this phase), else `true` with its handle released.
    pub(crate) fn start_immediate(&mut self, id: HandleId) -> bool {
        let live = self.handles.is_live(id);
        if live {
            self.release(id);
        }
        live
    }
}

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("timerStart", timer_start);
    registry.sync("timerRestart", timer_restart);
    registry.sync("timerClear", timer_clear);
    registry.sync("immediateStart", immediate_start);
    registry.sync("immediateClear", immediate_clear);
    registry.sync("handleRef", handle_ref);
    registry.sync("handleUnref", handle_unref);
}

fn invalid(message: &str) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_TYPE", message)
}

fn id_arg(args: &[OpValue], i: usize) -> Result<HandleId, OpError> {
    match args.get(i) {
        Some(OpValue::Number(n)) if *n >= 0.0 && *n <= u32::MAX as f64 && n.fract() == 0.0 => {
            Ok(HandleId(*n as u32))
        }
        _ => Err(invalid("The \"id\" argument must be a handle id")),
    }
}

/// A delay in milliseconds; JS has already clamped it to Node's 1..=2^31-1.
fn delay_arg(args: &[OpValue], i: usize) -> Result<Duration, OpError> {
    match args.get(i) {
        Some(OpValue::Number(ms)) if ms.is_finite() && *ms >= 0.0 => {
            Ok(Duration::from_secs_f64(ms / 1000.0))
        }
        _ => Err(invalid("The \"ms\" argument must be a non-negative number")),
    }
}

fn timer_start(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let delay = delay_arg(&args, 0)?;
    let id = state.ref_handle();
    state.timers.arm(id, delay);
    Ok(OpValue::Number(id.0.into()))
}

fn timer_restart(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = id_arg(&args, 0)?;
    let delay = delay_arg(&args, 1)?;
    let refed = matches!(args.get(2), Some(OpValue::Bool(true)));
    if !state.handles.is_live(id) {
        state.handles.set(id, refed);
    }
    state.timers.arm(id, delay);
    Ok(OpValue::Undefined)
}

fn timer_clear(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = id_arg(&args, 0)?;
    state.timers.disarm(id);
    state.release(id);
    Ok(OpValue::Undefined)
}

fn immediate_start(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = state.ref_handle();
    state.timers.immediates.push_back(id);
    Ok(OpValue::Number(id.0.into()))
}

fn immediate_clear(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    // The queue entry stays and is skipped once its handle is gone.
    state.release(id_arg(&args, 0)?);
    Ok(OpValue::Undefined)
}

fn handle_ref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    state.reref_handle(id_arg(&args, 0)?);
    Ok(OpValue::Undefined)
}

fn handle_unref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    state.unref_handle(id_arg(&args, 0)?);
    Ok(OpValue::Undefined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeOptions;

    fn state() -> OpState {
        OpState::new(RuntimeOptions {
            argv: vec![],
            exec_path: "x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        })
    }

    fn n(v: f64) -> OpValue {
        OpValue::Number(v)
    }

    fn start(state: &mut OpState, ms: f64) -> HandleId {
        match timer_start(state, vec![n(ms)]).unwrap() {
            OpValue::Number(id) => HandleId(id as u32),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn due_timers_come_out_in_deadline_then_arming_order() {
        let mut s = state();
        let late = start(&mut s, 50.0);
        let a = start(&mut s, 0.0);
        let b = start(&mut s, 0.0);
        let now = Instant::now();
        assert_eq!(s.timers.pop_due(now), Some(a));
        assert_eq!(s.timers.pop_due(now), Some(b));
        assert_eq!(s.timers.pop_due(now), None);
        assert!(s.timers.next_deadline().unwrap() > now);
        assert_eq!(
            s.timers.pop_due(now + Duration::from_millis(60)),
            Some(late)
        );
        // Fired timers keep their handles until JS clears or restarts them.
        assert!(s.handles.any_refed());
    }

    #[test]
    fn cleared_and_rearmed_timers_skip_stale_entries() {
        let mut s = state();
        let a = start(&mut s, 0.0);
        let b = start(&mut s, 0.0);
        timer_clear(&mut s, vec![n(a.0.into())]).unwrap();
        timer_restart(&mut s, vec![n(b.0.into()), n(1000.0), OpValue::Bool(true)]).unwrap();
        assert_eq!(s.timers.pop_due(Instant::now()), None);
        assert!(!s.handles.is_live(a));
        let later = Instant::now() + Duration::from_secs(2);
        assert_eq!(s.timers.pop_due(later), Some(b));
        assert_eq!(s.timers.pop_due(later), None, "b's first entry is stale");
    }

    #[test]
    fn restart_brings_back_a_released_handle() {
        let mut s = state();
        let a = start(&mut s, 0.0);
        timer_clear(&mut s, vec![n(a.0.into())]).unwrap();
        assert!(!s.handles.any_refed());
        timer_restart(&mut s, vec![n(a.0.into()), n(0.0), OpValue::Bool(false)]).unwrap();
        assert!(s.handles.is_live(a) && !s.has_ref(a));
        assert!(!s.handles.any_refed());
    }

    #[test]
    fn immediates_are_fifo_and_skip_cleared_ones() {
        let mut s = state();
        let ids: Vec<HandleId> = (0..3)
            .map(|_| match immediate_start(&mut s, vec![]).unwrap() {
                OpValue::Number(id) => HandleId(id as u32),
                other => panic!("{other:?}"),
            })
            .collect();
        immediate_clear(&mut s, vec![n(ids[1].0.into())]).unwrap();
        let queue = s.timers.take_immediates();
        assert_eq!(Vec::from(queue.clone()), ids, "cleared entries stay queued");
        assert!(!s.timers.has_immediates());
        let run: Vec<HandleId> = queue
            .into_iter()
            .filter(|id| s.start_immediate(*id))
            .collect();
        assert_eq!(run, vec![ids[0], ids[2]]);
        assert!(!s.handles.is_live(ids[0]), "a run immediate is released");
        assert!(!s.handles.any_refed());
    }

    #[test]
    fn unref_lets_the_loop_end() {
        let mut s = state();
        let a = start(&mut s, 10_000.0);
        handle_unref(&mut s, vec![n(a.0.into())]).unwrap();
        assert!(!s.handles.any_refed());
        handle_ref(&mut s, vec![n(a.0.into())]).unwrap();
        assert!(s.handles.any_refed());
    }
}
