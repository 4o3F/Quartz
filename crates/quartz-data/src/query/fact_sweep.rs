//! Cooperative fact scanning and slicing for one or two rule snapshots.

use super::{
    RunQueryError,
    input::{InputRow, QueryRange},
    pipeline::{DerivedSegments, Pipeline},
    timing::{QueryStage, QueryTimer},
};
use crate::store::query::ReadSnapshot;

#[derive(Debug)]
enum Stage {
    Read,
    Web,
    Sweep,
    Complete,
}

#[derive(Debug)]
pub(super) struct FactSweepDriver {
    primary: Option<Pipeline>,
    peer: Option<Pipeline>,
    stage: Stage,
}
pub(super) struct SweepOutput {
    pub primary: DerivedSegments,
    pub peer: Option<DerivedSegments>,
}
impl FactSweepDriver {
    pub(super) fn new(primary: Pipeline) -> Self {
        Self {
            primary: Some(primary),
            peer: None,
            stage: Stage::Read,
        }
    }
    pub(super) fn paired(primary: Pipeline, peer: Pipeline) -> Self {
        Self {
            primary: Some(primary),
            peer: Some(peer),
            stage: Stage::Read,
        }
    }
    #[cfg(test)]
    pub(super) fn reading_web(&self) -> bool {
        matches!(self.stage, Stage::Web)
    }

    /// Retains a pending scan or yields its derived facts after a bounded turn.
    pub(super) fn step(
        mut self: Box<Self>,
        snapshot: &mut ReadSnapshot,
        range: QueryRange,
        read_web: bool,
    ) -> Result<std::ops::ControlFlow<SweepOutput, Box<Self>>, RunQueryError> {
        match self.advance(snapshot, range, read_web, &mut QueryTimer::disabled())? {
            Some(output) => Ok(std::ops::ControlFlow::Break(output)),
            None => Ok(std::ops::ControlFlow::Continue(self)),
        }
    }

    /// Advances exactly one read batch, stage transition, or bounded sweep.
    pub(super) fn advance(
        &mut self,
        snapshot: &mut ReadSnapshot,
        range: QueryRange,
        read_web: bool,
        timer: &mut QueryTimer<'_>,
    ) -> Result<Option<SweepOutput>, RunQueryError> {
        let primary = self
            .primary
            .as_mut()
            .ok_or(RunQueryError::AdvanceQueryError)?;
        match self.stage {
            Stage::Read | Stage::Web => {
                let rows = timer.measure(QueryStage::Read, || {
                    if matches!(self.stage, Stage::Web) {
                        snapshot.read_web_batch(range).map(|rows| {
                            rows.map(|rows| rows.into_iter().map(InputRow::Web).collect())
                        })
                    } else {
                        snapshot.read_batch(range)
                    }
                })?;
                if let Some(rows) = rows {
                    if let Some(peer) = &mut self.peer {
                        for input in rows {
                            let row = primary.classified(input.clone());
                            primary.ingest_classified(row)?;
                            let row = peer.classified(input);
                            peer.ingest_classified(row)?;
                        }
                    } else {
                        let rows =
                            timer.measure(QueryStage::Classify, || primary.classify_rows(rows));
                        timer.measure(QueryStage::Slice, || {
                            for row in rows {
                                primary.ingest_classified(row)?;
                            }
                            Ok::<(), RunQueryError>(())
                        })?;
                    }
                } else if matches!(self.stage, Stage::Read) {
                    timer.measure(QueryStage::Slice, || {
                        primary.finish_input();
                        if let Some(peer) = &mut self.peer {
                            peer.finish_input();
                        }
                    });
                    self.stage = if read_web { Stage::Web } else { Stage::Sweep };
                } else {
                    self.stage = Stage::Sweep;
                }
            }
            Stage::Sweep => {
                let done = timer.measure(QueryStage::Slice, || {
                    let primary_done = primary.advance();
                    let peer_done = self.peer.as_mut().is_none_or(Pipeline::advance);
                    primary_done && peer_done
                });
                if done {
                    self.stage = Stage::Complete;
                    return timer.measure(QueryStage::Slice, || {
                        Ok(Some(SweepOutput {
                            primary: self
                                .primary
                                .take()
                                .ok_or(RunQueryError::AdvanceQueryError)?
                                .into_segments(),
                            peer: self.peer.take().map(Pipeline::into_segments),
                        }))
                    });
                }
            }
            Stage::Complete => return Err(RunQueryError::AdvanceQueryError),
        }
        Ok(None)
    }
}
