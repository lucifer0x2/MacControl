use super::*;

const MOMENT: Duration = Duration::from_millis(16);

/// Its number doubles as its capture time.
fn picture(number: u64, restarts: bool, len: usize) -> Picture {
    let data = vec![0; len];
    Picture { number: number as u32, config: None, capture_us: number, keyframe: false, restarts, data, confirm: None }
}

fn taken(state: &mut State, now: Instant) -> Option<(u64, u32, bool)> {
    state.take(now).map(|next| (next.picture.capture_us, next.skipped, next.behind))
}

#[test]
fn a_decoder_that_keeps_up_gets_every_picture() {
    let (mut state, start) = (State::default(), Instant::now());
    for number in 0..3 {
        assert!(!state.push(start, picture(number, number == 2, 10)));
    }
    for number in 0..3 {
        assert_eq!(taken(&mut state, start + MOMENT), Some((number, 0, false)));
    }
    assert_eq!((taken(&mut state, start), state.bytes), (None, 0));
}

#[test]
fn one_that_is_behind_jumps_to_the_newest_picture_that_needs_no_other() {
    let (mut state, start) = (State::default(), Instant::now());
    for number in 0..8u64 {
        state.push(start + MOMENT * number as u32, picture(number, matches!(number, 2 | 5), 10));
    }
    let now = start + BEHIND_AFTER;
    assert_eq!(taken(&mut state, now), Some((5, 5, false)));
    assert_eq!(taken(&mut state, now), Some((6, 0, false)), "what follows it builds on it");
    assert_eq!(state.bytes, 10);
}

#[test]
fn without_such_a_picture_none_is_left_out() {
    let (mut state, start) = (State::default(), Instant::now());
    state.push(start, picture(0, false, 10));
    state.push(start + MOMENT, picture(1, false, 10));
    assert_eq!(taken(&mut state, start + BEHIND_AFTER), Some((0, 0, true)));
    assert_eq!(taken(&mut state, start + BEHIND_AFTER), Some((1, 0, false)));
}

#[test]
fn a_decoder_that_stands_still_does_not_fill_the_memory() {
    let (mut state, start) = (State::default(), Instant::now());
    let third = MAX_BYTES / 3;
    for number in 0..3 {
        assert!(!state.push(start, picture(number, false, third)));
    }
    assert!(state.push(start, picture(3, false, third)), "a key frame is needed now");
    assert_eq!((state.waiting.len(), state.bytes), (0, 0));
    assert!(!state.push(start, picture(4, false, 10)), "asked for once");
    assert!(!state.push(start, picture(5, true, third)));
    assert!(!state.push(start, picture(6, false, 10)));
    assert_eq!(taken(&mut state, start), Some((5, 5, false)));
    assert_eq!(taken(&mut state, start), Some((6, 0, false)));
}

#[test]
fn a_picture_too_many_that_needs_no_other_takes_the_place_of_the_rest() {
    let (mut state, start) = (State::default(), Instant::now());
    state.push(start, picture(0, false, MAX_BYTES));
    assert!(!state.push(start, picture(1, true, 10)));
    assert_eq!(taken(&mut state, start), Some((1, 1, false)));
}
