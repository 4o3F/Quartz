use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use quartz_schema::query::{DocumentRef, ReferenceRange};
use rmcp::ErrorData;

use crate::tools::invalid;

pub(super) const HANDLE_CAPACITY: usize = 128;
pub(super) const HANDLE_PLACEHOLDER: &str = "doc-18446744073709551615";

#[derive(Debug)]
pub(super) struct DocumentHandle {
    id: String,
    reference: DocumentRef,
    range: ReferenceRange,
    created: Instant,
}
#[derive(Debug, Default)]
pub(crate) struct Handles {
    pub(super) documents: VecDeque<DocumentHandle>,
    pub(super) next: u64,
}
impl Handles {
    pub(crate) fn clear(&mut self) {
        self.documents.clear();
    }
    fn expire(&mut self) {
        self.documents
            .retain(|h| h.created.elapsed() < Duration::from_secs(600));
    }
    pub(super) fn insert(
        &mut self,
        reference: &DocumentRef,
        range: Option<ReferenceRange>,
    ) -> Option<String> {
        let range = range?;
        self.expire();
        if let Some(index) = self
            .documents
            .iter()
            .position(|h| h.reference == *reference && h.range == range)
        {
            let mut handle = self.documents.remove(index)?;
            handle.created = Instant::now();
            let id = handle.id.clone();
            self.documents.push_back(handle);
            return Some(id);
        }
        if self.documents.len() == HANDLE_CAPACITY {
            self.documents.pop_front();
        }
        self.next = self.next.checked_add(1)?;
        let id = format!("doc-{}", self.next);
        self.documents.push_back(DocumentHandle {
            id: id.clone(),
            reference: reference.clone(),
            range,
            created: Instant::now(),
        });
        Some(id)
    }
    pub(crate) fn resolve(&mut self, id: &str) -> Result<(DocumentRef, ReferenceRange), ErrorData> {
        self.expire();
        self.documents
            .iter()
            .find(|h| h.id == id)
            .map(|h| (h.reference.clone(), h.range))
            .ok_or_else(|| invalid("文档句柄已失效，请重新查询文档榜单"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_expire_are_bounded_and_clear_on_disconnect() {
        let mut handles = Handles::default();
        let range = Some(ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 1,
        });
        let first = handles
            .insert(&DocumentRef::from_encoded("private-0".into()), range)
            .expect("handle");
        for i in 1..=128 {
            handles.insert(&DocumentRef::from_encoded(format!("private-{i}")), range);
        }
        assert_eq!(handles.documents.len(), 128);
        assert!(handles.resolve(&first).is_err());
        let id = handles.documents.back().expect("last").id.clone();
        handles.documents.back_mut().expect("last").created =
            Instant::now() - Duration::from_secs(601);
        assert!(handles.resolve(&id).is_err());
        let id = handles.documents.front().expect("first").id.clone();
        handles.clear();
        assert!(handles.resolve(&id).is_err());
    }
}
