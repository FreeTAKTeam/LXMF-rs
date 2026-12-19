//! Event cursor and retention-gap behaviour of the in-process backend state.

use lxmf_sdk::{error_code, EventCursor, Severity};
use serde_json::json;

use crate::state::BackendState;
use crate::InProcessBackendLimits;

#[test]
fn lagging_cursor_reports_eviction_before_resuming_at_first_retained_event() {
    let limits = InProcessBackendLimits { event_retention: 1, ..Default::default() };
    let mut state = BackendState::new("test".into(), limits);
    for _ in 0..3 {
        state.record_event("sample", Severity::Info, json!({})).expect("record event");
    }
    let gap = state.poll(Some(&EventCursor("0".into())), 1).expect("poll gap");
    assert_eq!(gap.dropped_count, 2);
    assert_eq!(gap.events.len(), 1);
    assert_eq!(gap.events[0].event_type, "StreamGap");
    assert_eq!(gap.events[0].payload["expected_seq_no"], 1);
    assert_eq!(gap.events[0].payload["observed_seq_no"], 3);
    assert_eq!(gap.events[0].payload["dropped_count"], 2);
    let next = state.poll(Some(&gap.next_cursor), 1).expect("resume from gap");
    assert_eq!(next.dropped_count, 0);
    assert_eq!(next.events[0].seq_no, 3);
}

#[test]
fn zero_retention_preserves_position_and_rejects_malformed_cursors() {
    let limits = InProcessBackendLimits { event_retention: 0, ..Default::default() };
    let mut state = BackendState::new("test".into(), limits);
    for _ in 0..2 {
        state.record_event("sample", Severity::Info, json!({})).expect("record event");
    }
    assert_eq!(state.snapshot().expect("snapshot").event_stream_position, 2);
    let gap = state.poll(None, 1).expect("poll gap");
    assert_eq!(gap.dropped_count, 2);
    let next = state.poll(Some(&gap.next_cursor), 1).expect("resume from gap");
    assert!(next.events.is_empty());
    assert_eq!(next.next_cursor, gap.next_cursor);
    let err = state.poll(Some(&EventCursor("invalid".into())), 1).expect_err("cursor");
    assert_eq!(err.code(), error_code::VALIDATION_INVALID_ARGUMENT);
}
