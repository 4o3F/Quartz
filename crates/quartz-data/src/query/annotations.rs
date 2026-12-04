//! Single-response snapshot annotation reader bounded by item cap and frame limit.

use super::RunQueryError;
use crate::budget::ListBudget;
use crate::store::query::{AnnotationScan, ReadSnapshot};
use quartz_domain::facts::QueryRange;
use quartz_schema::{
    annotations::{ANNOTATIONS_MAX_ENTITIES, QueryAnnotationsResponse, SavedAnnotation},
    query::QueryVersions,
};

#[derive(Debug)]
pub(super) struct AnnotationRead {
    scan: AnnotationScan,
    entities: Vec<SavedAnnotation>,
    versions: QueryVersions,
    budget: ListBudget,
    truncated: bool,
}
impl AnnotationRead {
    pub(super) fn new(
        max_response_bytes: usize,
        versions: QueryVersions,
    ) -> Result<Self, RunQueryError> {
        let empty = QueryAnnotationsResponse {
            entities: Vec::new(),
            versions: versions.clone(),
            truncated: false,
        };
        let budget = ListBudget::new(&empty, max_response_bytes)?;
        Ok(Self {
            scan: AnnotationScan::default(),
            entities: Vec::new(),
            versions,
            budget,
            truncated: false,
        })
    }
    /// Reads one stored row per turn so capture writes can interleave.
    pub(super) fn advance(
        &mut self,
        snapshot: &mut ReadSnapshot,
        range: QueryRange,
    ) -> Result<Option<QueryAnnotationsResponse>, RunQueryError> {
        let Some(entity) = snapshot.read_saved_annotation(range, &mut self.scan)? else {
            return Ok(Some(self.finish()));
        };
        if self.entities.len() >= ANNOTATIONS_MAX_ENTITIES {
            self.truncated = true;
            return Ok(Some(self.finish()));
        }
        if !self.budget.push(&entity)? {
            self.truncated = true;
            return Ok(Some(self.finish()));
        }
        self.entities.push(entity);
        Ok(None)
    }
    fn finish(&mut self) -> QueryAnnotationsResponse {
        QueryAnnotationsResponse {
            entities: std::mem::take(&mut self.entities),
            versions: self.versions.clone(),
            truncated: self.truncated,
        }
    }
}

#[cfg(test)]
mod tests;
