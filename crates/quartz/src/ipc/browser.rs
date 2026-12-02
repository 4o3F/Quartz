pub(crate) use crate::core::app::browser_input::{BrowserCapturePort, BrowserStreamKey};

use quartz_protocol::status::{BrowserStream, BrowserStreamId};

impl BrowserStreamKey {
    /// Projects this stream key to its wire representation for `core.status` and `state`.
    #[must_use]
    pub(crate) fn to_protocol_stream(&self) -> BrowserStream {
        BrowserStream {
            browser_stream: BrowserStreamId(self.profile_instance_id.to_string()),
            browser: self.browser,
        }
    }
}
