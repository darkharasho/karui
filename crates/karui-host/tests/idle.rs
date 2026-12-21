//! The quiet timer: one GC hint per page, a full quiet period after its last batch.

use std::time::{Duration, Instant};

use karui_host::idle::QuietTimer;

fn at(base: Instant, ms: u64) -> Instant {
    base + Duration::from_millis(ms)
}

#[test]
fn gc_hint_once_per_quiet_period() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    for ms in [0, 300, 600] {
        timer.batch(2, at(t0, ms));
    }
    assert!(timer.due(at(t0, 1500)).is_empty());
    assert_eq!(timer.due(at(t0, 1600)), vec![2]);
    assert!(timer.due(at(t0, 5000)).is_empty());
    timer.batch(2, at(t0, 6000));
    assert_eq!(timer.due(at(t0, 7000)), vec![2]);
}

#[test]
fn pages_are_independent() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    timer.batch(2, at(t0, 0));
    timer.batch(3, at(t0, 500));
    assert_eq!(timer.due(at(t0, 1000)), vec![2]);
    assert!(timer.due(at(t0, 1400)).is_empty());
    assert_eq!(timer.due(at(t0, 1500)), vec![3]);
    assert!(timer.due(at(t0, 3000)).is_empty());
}
