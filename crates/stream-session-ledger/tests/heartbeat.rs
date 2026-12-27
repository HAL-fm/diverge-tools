//! Heartbeats: the merge rule, the two-status transition, and the measurements that are refused.
//!
//! The rule is the reference's `RecordHeartbeat` (L158-191).

use stream_session_ledger::{
    Effect, Error, Instant, Ledger, SessionStatus, StartRequest, Telemetry,
};

fn at(secs: i64) -> Instant {
    Instant::from_secs(secs)
}

fn started() -> Ledger {
    Ledger::new()
        .start(&StartRequest::new("s1", "t1", "a1"), at(1_000))
        .expect("an empty ledger accepts a start")
        .ledger
}

fn status_after(ledger: &Ledger, telemetry: &Telemetry) -> SessionStatus {
    ledger
        .heartbeat("s1", telemetry, at(1_010))
        .expect("a heartbeat on a live session")
        .session
        .status
}

// ported: reference RecordHeartbeat L158-191 - a healthy heartbeat takes a provisioned session live.
#[test]
fn a_healthy_heartbeat_moves_a_provisioned_session_to_live() {
    let ledger = started();
    let mut telemetry = Telemetry::new(30.0, 0);
    telemetry.bitrate_kbps = 4_500;
    telemetry.duration_seconds = 12.5;
    telemetry.codec = "h264/aac".to_owned();

    let outcome = ledger
        .heartbeat("s1", &telemetry, at(1_010))
        .expect("a healthy heartbeat");

    assert_eq!(outcome.session.status, SessionStatus::Live);
    assert_eq!(outcome.session.last_heartbeat, at(1_010));
    assert_eq!(outcome.session.metrics.bitrate_kbps, 4_500);
    assert_eq!(outcome.session.metrics.fps, 30.0);
    assert_eq!(outcome.session.metrics.dropped_frames, 0);
    assert_eq!(outcome.session.metrics.duration_seconds, 12.5);
    assert_eq!(outcome.session.metrics.codec, "h264/aac");
    // The heartbeat carried no resolution, so the start's default is still there (L179-181).
    assert_eq!(outcome.session.metrics.resolution, "1920x1080");
    assert_eq!(outcome.session.created_at, at(1_000));
    // A heartbeat implies nothing for the outside world; the caller has no effect to carry out.
    assert!(outcome.effects.is_empty());
    assert_eq!(outcome.ledger.get("s1"), Some(outcome.session.clone()));
}

// vector: L184-188 - `FPS < 10.0 || DroppedFrames > 120` is degraded, anything else is live. The
// boundaries are inclusive on the healthy side, and a degraded session returns to live.
#[test]
fn the_degrade_line_is_fps_below_ten_or_more_than_a_hundred_and_twenty_dropped() {
    let ledger = started();

    assert_eq!(
        status_after(&ledger, &Telemetry::new(10.0, 0)),
        SessionStatus::Live
    );
    assert_eq!(
        status_after(&ledger, &Telemetry::new(9.99, 0)),
        SessionStatus::Degraded
    );
    assert_eq!(
        status_after(&ledger, &Telemetry::new(30.0, 120)),
        SessionStatus::Live
    );
    assert_eq!(
        status_after(&ledger, &Telemetry::new(30.0, 121)),
        SessionStatus::Degraded
    );
    assert_eq!(
        status_after(&ledger, &Telemetry::new(0.0, 0)),
        SessionStatus::Degraded
    );
    assert_eq!(
        status_after(&ledger, &Telemetry::new(-1.0, 0)),
        SessionStatus::Degraded
    );
    // Either condition is enough on its own.
    assert_eq!(
        status_after(&ledger, &Telemetry::new(9.0, 5_000)),
        SessionStatus::Degraded
    );
}

// vector: L184-188 - the transition is recomputed on every heartbeat, so degraded is not a trap.
#[test]
fn a_degraded_session_returns_to_live_on_a_healthy_heartbeat() {
    let ledger = started();
    let degraded = ledger
        .heartbeat("s1", &Telemetry::new(4.0, 900), at(1_010))
        .expect("a degraded heartbeat");
    assert_eq!(degraded.session.status, SessionStatus::Degraded);

    let recovered = degraded
        .ledger
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_020))
        .expect("a healthy heartbeat");
    assert_eq!(recovered.session.status, SessionStatus::Live);
    assert_eq!(recovered.session.last_heartbeat, at(1_020));
}

// vector: L172-181 - bitrate, frame rate, dropped frames and duration are overwritten on every
// heartbeat, including with zero; codec and resolution only when the heartbeat carries a non-empty
// value.
#[test]
fn metrics_are_overwritten_including_with_zero_but_codec_and_resolution_are_not_blanked() {
    let ledger = started();
    let mut first = Telemetry::new(30.0, 3);
    first.bitrate_kbps = 900;
    first.duration_seconds = 12.5;
    first.codec = "h264/aac".to_owned();
    first.resolution = "1280x720".to_owned();
    let once = ledger
        .heartbeat("s1", &first, at(1_010))
        .expect("the first heartbeat");
    assert_eq!(once.session.metrics, first);

    let bare = Telemetry::new(30.0, 0);
    let twice = once
        .ledger
        .heartbeat("s1", &bare, at(1_020))
        .expect("a bare heartbeat");

    assert_eq!(twice.session.metrics.bitrate_kbps, 0);
    assert_eq!(twice.session.metrics.duration_seconds, 0.0);
    assert_eq!(twice.session.metrics.dropped_frames, 0);
    assert_eq!(twice.session.metrics.fps, 30.0);
    assert_eq!(twice.session.metrics.codec, "h264/aac");
    assert_eq!(twice.session.metrics.resolution, "1280x720");
}

// vector: L176-181 - a supplied codec and resolution do replace the stored ones.
#[test]
fn a_heartbeat_supplying_a_codec_and_resolution_replaces_them() {
    let ledger = started();
    let mut telemetry = Telemetry::new(30.0, 0);
    telemetry.codec = "av1/opus".to_owned();
    telemetry.resolution = "1920x1080".to_owned();
    let outcome = ledger
        .heartbeat("s1", &telemetry, at(1_010))
        .expect("a heartbeat with a codec");
    assert_eq!(outcome.session.metrics.codec, "av1/opus");
    assert_eq!(outcome.session.metrics.resolution, "1920x1080");
}

// vector: L167-169 - a heartbeat after the end is refused, naming the status it ended in.
#[test]
fn a_heartbeat_on_a_closed_session_is_refused() {
    let closed = started()
        .end("s1", "media.example/rec/s1.mp4")
        .expect("an end on a live session");
    let error = closed
        .ledger
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect_err("a closed session takes no heartbeat");
    assert_eq!(
        error,
        Error::AlreadyEnded {
            session_id: "s1".to_owned(),
            status: SessionStatus::Closed,
        }
    );
    assert_eq!(error.to_string(), "session s1 is already CLOSED");
    assert_eq!(error.code(), "session_already_ended");
}

// vector: L167-169 - and an expired one, with its own status in the message.
#[test]
fn a_heartbeat_on_an_expired_session_is_refused() {
    let expire = started()
        .sweep(at(1_031), stream_session_ledger::Ttl::from_secs(30))
        .expect("a sweep with a positive span");
    let error = expire
        .ledger
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_040))
        .expect_err("an expired session takes no heartbeat");
    assert_eq!(error.to_string(), "session s1 is already EXPIRED");
}

// vector: L162-165 - an unknown session is not found.
#[test]
fn a_heartbeat_on_an_unknown_session_is_refused() {
    let error = started()
        .heartbeat("s9", &Telemetry::new(30.0, 0), at(1_010))
        .expect_err("an unknown session");
    assert_eq!(
        error,
        Error::NotFound {
            session_id: "s9".to_owned()
        }
    );
    assert_eq!(error.to_string(), "session s9 not found");
    assert_eq!(error.code(), "session_not_found");
}

// gotcha 4: in Go `NaN < 10.0` is false and `NaN > 120` is false, so a NaN frame rate was recorded
// as live (L184). A non-finite frame rate is refused here.
#[test]
fn a_non_finite_frame_rate_is_refused() {
    let ledger = started();
    for fps in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = ledger
            .heartbeat("s1", &Telemetry::new(fps, 0), at(1_010))
            .expect_err("a frame rate that is not a number");
        assert_eq!(
            error,
            Error::NotFinite {
                field: stream_session_ledger::NumericField::Fps
            }
        );
        assert_eq!(error.code(), "fps_not_finite");
        assert_eq!(error.to_string(), "fps must be a finite number");
    }
}

// gotcha 4: the duration is a measurement too, and the same rule holds for it.
#[test]
fn a_non_finite_duration_is_refused() {
    let ledger = started();
    let mut telemetry = Telemetry::new(30.0, 0);
    telemetry.duration_seconds = f64::NAN;
    let error = ledger
        .heartbeat("s1", &telemetry, at(1_010))
        .expect_err("a duration that is not a number");
    assert_eq!(
        error,
        Error::NotFinite {
            field: stream_session_ledger::NumericField::DurationSeconds
        }
    );
    assert_eq!(error.code(), "duration_not_finite");
    assert_eq!(error.to_string(), "durationSeconds must be a finite number");
}

// gotcha 4: the reference accepted a negative dropped-frame count, which can never cross `> 120`
// and so read as healthy. It is refused instead of kept, for the same reason NaN is.
#[test]
fn a_negative_dropped_frame_count_is_refused() {
    let ledger = started();
    let error = ledger
        .heartbeat("s1", &Telemetry::new(30.0, -5), at(1_010))
        .expect_err("a negative count");
    assert_eq!(error, Error::DroppedFramesNegative { dropped_frames: -5 });
    assert_eq!(error.code(), "dropped_frames_negative");
    assert_eq!(
        error.to_string(),
        "droppedFrames must not be negative, got -5"
    );
}

// A refusal changes nothing: the session keeps the status and the instant it had.
#[test]
fn a_refused_heartbeat_leaves_the_session_alone() {
    let ledger = started();
    let live = ledger
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect("a healthy heartbeat");

    assert!(
        live.ledger
            .heartbeat("s1", &Telemetry::new(f64::NAN, 0), at(1_020))
            .is_err()
    );
    assert!(
        live.ledger
            .heartbeat("s1", &Telemetry::new(30.0, -1), at(1_020))
            .is_err()
    );

    let stored = live.ledger.get("s1").expect("the session is still there");
    assert_eq!(stored, live.session);
    assert_eq!(stored.last_heartbeat, at(1_010));
}

// A heartbeat implies no outside effect, so a caller that only carries effects has nothing to do.
#[test]
fn a_heartbeat_returns_no_effects() {
    let effects: Vec<Effect> = started()
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect("a healthy heartbeat")
        .effects;
    assert!(effects.is_empty());
}
