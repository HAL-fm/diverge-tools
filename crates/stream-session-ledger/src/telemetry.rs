//! What a heartbeat measures.
//!
//! The fields are the reference's `StreamTelemetry` (L27-34), and the merge rule a heartbeat
//! applies to them is the reference's too (L172-181): bitrate, frame rate, dropped frames and
//! duration are overwritten on every heartbeat, including with zero, while codec and resolution are
//! only overwritten when the heartbeat carries a non-empty value. An empty codec or resolution is
//! therefore "not supplied", exactly as `telemetry.Codec != ""` meant it there.

use std::fmt;

use crate::error::{Error, NumericField};

/// The frame rate below which a heartbeat is degraded (L184).
pub const MIN_FPS: f64 = 10.0;

/// The dropped-frame count above which a heartbeat is degraded (L184).
pub const MAX_DROPPED_FRAMES: i64 = 120;

/// One heartbeat's measurements.
///
/// An empty [`codec`](Self::codec) or [`resolution`](Self::resolution) means the heartbeat did not
/// carry one, which is what makes a later heartbeat able to leave the stored value alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Telemetry {
    /// Transport bitrate, in kilobits per second.
    pub bitrate_kbps: i64,
    /// Frames per second. Must be finite.
    pub fps: f64,
    /// Frames dropped since the stream began. Must not be negative.
    pub dropped_frames: i64,
    /// How long the stream has been running, in seconds. Must be finite.
    pub duration_seconds: f64,
    /// The codec pair, when the heartbeat carries one. Opaque to this crate.
    pub codec: String,
    /// The resolution, when the heartbeat carries one. Opaque to this crate.
    pub resolution: String,
}

impl Telemetry {
    /// No measurements at all: the state a session is provisioned in (L127-130).
    pub const ZERO: Self = Self {
        bitrate_kbps: 0,
        fps: 0.0,
        dropped_frames: 0,
        duration_seconds: 0.0,
        codec: String::new(),
        resolution: String::new(),
    };

    /// A heartbeat carrying a frame rate and a dropped-frame count, and nothing else.
    #[must_use]
    pub fn new(fps: f64, dropped_frames: i64) -> Self {
        Self {
            fps,
            dropped_frames,
            ..Self::ZERO
        }
    }

    /// Whether this heartbeat says the stream is degraded (L184-188).
    ///
    /// `fps < 10.0 || droppedFrames > 120`, which is the reference's rule to the letter: a frame
    /// rate of exactly ten is live, and so is a dropped count of exactly 120.
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        self.fps < MIN_FPS || self.dropped_frames > MAX_DROPPED_FRAMES
    }

    /// Refuse a measurement that is not a measurement.
    ///
    /// A non-finite frame rate or duration is refused rather than compared: in the reference a NaN
    /// frame rate read as healthy, because `NaN < 10.0` is false in Go and `NaN > 120` is too, so a
    /// stream that was reporting nothing at all was recorded as live (L184, gotcha 4). A negative
    /// dropped-frame count is refused for the same reason: it can never cross the threshold, so it
    /// would read as healthy no matter how bad the stream was.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if !self.fps.is_finite() {
            return Err(Error::NotFinite {
                field: NumericField::Fps,
            });
        }
        if !self.duration_seconds.is_finite() {
            return Err(Error::NotFinite {
                field: NumericField::DurationSeconds,
            });
        }
        if self.dropped_frames < 0 {
            return Err(Error::DroppedFramesNegative {
                dropped_frames: self.dropped_frames,
            });
        }
        Ok(())
    }
}

impl Default for Telemetry {
    fn default() -> Self {
        Self::ZERO
    }
}

impl fmt::Display for Telemetry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}kbps {}fps {}dropped {}s",
            self.bitrate_kbps, self.fps, self.dropped_frames, self.duration_seconds
        )
    }
}
