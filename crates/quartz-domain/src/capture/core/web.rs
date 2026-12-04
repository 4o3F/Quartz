//! Browser correlation streams and the retained web interval.

use super::super::{
    BrowserSnapshot, BrowserStreamKey, BrowserStreamRef, CaptureStep, CaptureWrite, RowId,
    Timestamp, WebEndReason, browser::BrowserStreams, ids::IdAllocator, privacy::CapturedWeb,
};
#[derive(Debug, Default)]
pub(super) struct WebCorrelator {
    streams: BrowserStreams,
    open: Option<ActiveWebInterval>,
}
#[derive(Debug)]
pub(super) struct ActiveWebInterval {
    id: RowId,
    start: Timestamp,
    fields: CapturedWeb,
}
impl WebCorrelator {
    pub(super) fn streams(&self) -> &BrowserStreams {
        &self.streams
    }
    pub(super) fn update(&mut self, stream: BrowserStreamRef, snapshot: BrowserSnapshot) {
        self.streams.update(stream, snapshot);
    }
    pub(super) fn remove(&mut self, id: BrowserStreamKey) {
        self.streams.remove(id);
    }
    pub(super) fn fields(&self) -> Option<&CapturedWeb> {
        self.open.as_ref().map(|web| &web.fields)
    }
    pub(super) fn id(&self) -> Option<RowId> {
        self.open.as_ref().map(|web| web.id)
    }
    pub(super) fn clear(&mut self) {
        self.open = None;
    }
    pub(super) fn take(&mut self) -> Option<ActiveWebInterval> {
        self.open.take()
    }
    pub(super) fn open(
        &mut self,
        fields: CapturedWeb,
        interval: RowId,
        at: Timestamp,
        ids: &mut IdAllocator,
        step: &mut CaptureStep,
    ) {
        debug_assert!(self.open.is_none());
        let id = ids.row();
        step.writes.push(CaptureWrite::OpenWebInterval(
            fields.to_open(id, interval, at),
        ));
        self.open = Some(ActiveWebInterval {
            id,
            start: at,
            fields,
        });
    }
    pub(super) fn close_previous(
        old: Option<ActiveWebInterval>,
        at: Timestamp,
        position: usize,
        step: &mut CaptureStep,
    ) {
        if let Some(web) = old {
            step.writes.insert(
                position,
                CaptureWrite::CloseWebInterval {
                    id: web.id,
                    at: Timestamp {
                        utc: at.utc.max(web.start.utc),
                        mono: at.mono.max(web.start.mono),
                    },
                    reason: WebEndReason::PolicyChanged,
                },
            );
        }
    }
    pub(super) fn close(&mut self, at: Timestamp, reason: WebEndReason, step: &mut CaptureStep) {
        if let Some(web) = self.open.take() {
            let at = Timestamp {
                utc: at.utc.max(web.start.utc),
                mono: at.mono.max(web.start.mono),
            };
            step.writes.push(CaptureWrite::CloseWebInterval {
                id: web.id,
                at,
                reason,
            });
        }
    }
}
