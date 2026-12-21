//! The quiet timer: one GC hint per page, a full quiet period after its last batch.

use std::time::{Duration, Instant};

use karui_host::idle::{QuietTimer, trim_soon};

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

#[test]
fn next_deadline_is_the_earliest_quiet_end() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    assert_eq!(timer.next_deadline(), None);
    timer.batch(3, at(t0, 500));
    timer.batch(2, at(t0, 200));
    assert_eq!(timer.next_deadline(), Some(at(t0, 1200)));
    timer.batch(2, at(t0, 900));
    assert_eq!(timer.next_deadline(), Some(at(t0, 1500)));
    assert_eq!(timer.due(at(t0, 1500)), vec![3]);
    assert_eq!(timer.next_deadline(), Some(at(t0, 1900)));
    assert_eq!(timer.due(at(t0, 1900)), vec![2]);
    assert_eq!(timer.next_deadline(), None);
}

#[test]
fn a_page_that_keeps_drawing_soon_after_its_hint_backs_off() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    timer.batch(2, at(t0, 0));
    assert_eq!(timer.due(at(t0, 1000)), vec![2]);
    // Draws again 500 ms after the hint: the next quiet period is 2 s.
    timer.batch(2, at(t0, 1500));
    assert_eq!(timer.next_deadline(), Some(at(t0, 3500)));
    assert!(timer.due(at(t0, 3499)).is_empty());
    assert_eq!(timer.due(at(t0, 3500)), vec![2]);
    // Again soon after: 4 s, then 8 s, and no longer than 8 s.
    let mut now = 3600;
    for period in [4000, 8000, 8000] {
        timer.batch(2, at(t0, now));
        assert_eq!(timer.next_deadline(), Some(at(t0, now + period)), "after {now}");
        assert_eq!(timer.due(at(t0, now + period)), vec![2]);
        now += period + 100;
    }
}

#[test]
fn a_1s_rhythm_never_reaches_its_backed_off_period() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    timer.batch(2, at(t0, 0));
    assert_eq!(timer.due(at(t0, 1000)), vec![2]);
    // One update a second from then on: no more hints while it goes on.
    for second in 2..20 {
        timer.batch(2, at(t0, second * 1000));
        assert!(timer.due(at(t0, second * 1000 + 999)).is_empty(), "second {second}");
    }
}

#[test]
fn backoff_resets_after_a_long_quiet() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    timer.batch(2, at(t0, 0));
    assert_eq!(timer.due(at(t0, 1000)), vec![2]);
    timer.batch(2, at(t0, 1500));
    assert_eq!(timer.due(at(t0, 3500)), vec![2]);
    // 20 s later (more than three of its 2 s periods): back to 1 s.
    timer.batch(2, at(t0, 23_500));
    assert_eq!(timer.next_deadline(), Some(at(t0, 24_500)));
}

#[test]
fn a_forgotten_page_is_not_due() {
    let t0 = Instant::now();
    let mut timer = QuietTimer::default();
    timer.batch(2, at(t0, 0));
    timer.batch(3, at(t0, 0));
    timer.forget(2);
    assert_eq!(timer.due(at(t0, 5000)), vec![3]);
    assert_eq!(timer.next_deadline(), None);
}

#[test]
fn trim_runs_off_the_ui_thread() {
    let handle = trim_soon(Duration::ZERO).expect("the trim thread starts");
    assert_eq!(handle.thread().name(), Some("karui-trim"));
    assert_ne!(handle.thread().id(), std::thread::current().id());
    handle.join().expect("the trim thread finishes");
}
