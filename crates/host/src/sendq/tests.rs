use super::*;
use std::sync::Arc;

#[test]
fn backlog_is_the_age_of_the_oldest_unsent_message() {
    let q = SendQueue::<Vec<u8>>::default();
    let t0 = Instant::now();
    assert_eq!(q.backlog_ms_at(t0), 0);
    q.push_at(t0, None, vec![1]);
    q.push_at(t0 + Duration::from_millis(40), None, vec![2]);
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(100)), 100);

    // Popped but not yet written still counts.
    assert_eq!(q.pop(), Some(vec![1]));
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(120)), 120);
    q.sent();
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(120)), 80);

    assert_eq!(q.pop(), Some(vec![2]));
    q.sent();
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(500)), 0);
}

#[test]
fn messages_come_out_in_order() {
    let q = SendQueue::<Vec<u8>>::default();
    for i in 0..5u8 {
        q.push(vec![i]);
    }
    for i in 0..5u8 {
        assert_eq!(q.pop(), Some(vec![i]));
        q.sent();
    }
}

#[test]
fn urgent_items_go_first_and_are_no_backlog() {
    let q = SendQueue::<u8>::default();
    let t0 = Instant::now();
    q.push_at(t0, None, 1);
    q.push_urgent(8);
    q.push_urgent(9);
    assert_eq!(q.pop(), Some(8));
    assert_eq!(q.take_urgent(), Some(9));
    assert_eq!(q.take_urgent(), None);
    // The urgent items did not start the clock of the one still queued, nor stop it.
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(30)), 30);
    assert_eq!(q.pop(), Some(1));
    q.sent();
    q.push_urgent(7);
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(90)), 0);
}

#[test]
fn discarded_items_are_gone_and_no_longer_backlog() {
    let q = SendQueue::<u8>::default();
    let t0 = Instant::now();
    for (at, item) in [(0, 1), (10, 2), (20, 3), (30, 4)] {
        q.push_at(t0 + Duration::from_millis(at), None, item);
    }
    assert_eq!(q.pop(), Some(1));
    q.push_urgent(0);
    // The item being written is not in the queue any more, so it stays.
    assert_eq!(q.discard(|item| *item < 4), 3);
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(50)), 50);
    q.sent();
    assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(50)), 20);
    assert_eq!(q.pop(), Some(4));
}

#[test]
fn the_focused_view_goes_before_the_others_and_messages_before_all() {
    let q = SendQueue::<&str>::default();
    for (view, item) in [(0, "desktop 1"), (1, "window 1"), (0, "desktop 2"), (1, "window 2")] {
        q.push_for(view, item);
    }
    q.push("message 1");
    q.push("message 2");
    q.focus(Some(1));
    assert_eq!(q.pop(), Some("message 1"));
    assert_eq!(q.pop(), Some("message 2"));
    assert_eq!(q.pop(), Some("window 1"));
    // The focus moves while some of both waits.
    q.focus(Some(0));
    assert_eq!(q.pop(), Some("desktop 1"));
    q.focus(None);
    assert_eq!((q.pop(), q.pop()), (Some("desktop 2"), Some("window 2")), "the older one first");
}

#[test]
fn a_view_in_the_back_is_not_shut_out() {
    let q = SendQueue::<u8>::default();
    let now = Instant::now();
    q.push_at(now - PATIENCE, Some(0), 1);
    q.push_at(now, Some(0), 2);
    for item in 10..12 {
        q.push_at(now, Some(1), item);
    }
    q.focus(Some(1));
    let order: Vec<u8> = (0..4).filter_map(|_| q.pop()).collect();
    assert_eq!(order, [1, 10, 11, 2]);
}

#[test]
fn each_view_has_a_backlog_of_its_own() {
    let q = SendQueue::<u8>::default();
    let long_ago = Instant::now() - Duration::from_secs(10);
    q.push_at(long_ago, Some(0), 1);
    q.push_for(1, 2);
    assert!(q.backlog_ms_of(0) >= 10_000 && q.backlog_ms_of(1) < 10_000);
    assert_eq!(q.backlog_ms_of(2), 0);
    // Also while it is being written.
    assert_eq!(q.pop(), Some(1));
    assert!(q.backlog_ms_of(0) >= 10_000 && q.backlog_ms_of(1) < 10_000);
    assert!(q.backlog_ms() >= 10_000);
    q.sent();
    assert_eq!(q.backlog_ms_of(0), 0);
    assert!(q.backlog_ms() < 10_000);
}

#[test]
fn close_wakes_a_waiting_writer_and_refuses_new_messages() {
    let q = Arc::new(SendQueue::<Vec<u8>>::default());
    let waiter = {
        let q = q.clone();
        std::thread::spawn(move || q.pop())
    };
    std::thread::sleep(Duration::from_millis(20));
    q.close();
    assert_eq!(waiter.join().unwrap(), None);
    q.push(vec![1]);
    q.push_urgent(vec![2]);
    assert_eq!(q.pop(), None);
    assert_eq!(q.backlog_ms(), 0);
    assert!(q.is_closed());
}
