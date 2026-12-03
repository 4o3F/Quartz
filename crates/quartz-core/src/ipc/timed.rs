use crate::core::app::ports::timed::{TimedCommand, TimedDeadline};
use quartz_protocol::{ErrorKind, Op, ProtocolError};

impl TimedCommand {
    pub(crate) fn decode(op: Op, body: serde_json::Value) -> Result<Self, ProtocolError> {
        use quartz_protocol::timed::{
            PrivacyModeSetRequest, TrackingKeepAliveRequest, TrackingPauseRequest,
            TrackingResumeRequest,
        };
        let invalid = || ProtocolError::new(ErrorKind::BadRequest);
        Ok(match op {
            Op::TrackingPause => {
                let request: TrackingPauseRequest =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                Self::Pause(TimedDeadline::UtcMillis(request.until_utc_ms))
            }
            Op::TrackingResume => {
                let _: TrackingResumeRequest =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                Self::Resume
            }
            Op::TrackingKeepAlive => {
                let request: TrackingKeepAliveRequest =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                Self::KeepTiming(TimedDeadline::UtcMillis(request.until_utc_ms))
            }
            Op::PrivacyModeSet => {
                let request: PrivacyModeSetRequest =
                    serde_json::from_value(body).map_err(|_| invalid())?;
                match request {
                    PrivacyModeSetRequest::Enable { until_utc_ms } => {
                        Self::EnablePrivacy(TimedDeadline::UtcMillis(until_utc_ms))
                    }
                    PrivacyModeSetRequest::Disable => Self::DisablePrivacy,
                }
            }
            _ => return Err(invalid()),
        })
    }
}
