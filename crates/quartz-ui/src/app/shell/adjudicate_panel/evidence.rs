use crate::{
    link::{Link, LoadDataError},
    model::selfreg::LadderEvidence,
};
use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(in crate::app::shell) struct Evidence {
    pub fields: LadderEvidence,
    pub application: Option<String>,
    pub domain: Option<String>,
    pub duration_ms: u64,
    pub source: Source,
    pub deleted: bool,
    pub incomplete: bool,
}
#[derive(Debug, Default)]
pub(in crate::app::shell) enum Source {
    #[default]
    User,
    Monitor,
    External(Option<String>),
}
pub(in crate::app::shell) struct Loaded {
    pub state: wire::selfreg::FocusObjectState,
    pub version: wire::selfreg::SelfregVersion,
    pub pending: wire::selfreg::FocusPendingSuspect,
    pub evidence: Evidence,
}
#[derive(Debug, Clone)]
pub(super) enum Target {
    Local(wire::selfreg::FocusSuspectRef),
    Link(wire::selfreg::SelfregOpenReview),
}
impl Target {
    pub fn object(&self) -> Option<&wire::selfreg::ProtocolObjectId> {
        match self {
            Self::Local(target) => Some(&target.object),
            Self::Link(wire::selfreg::SelfregOpenReview::Pending { object, .. }) => Some(object),
            _ => None,
        }
    }
}
pub(super) fn locate(
    target: &Target,
    state: &wire::selfreg::FocusObjectState,
    history: &wire::selfreg::SelfregHistoryResponse,
) -> Option<wire::selfreg::FocusPendingSuspect> {
    match target {
        Target::Local(target) => state
            .pending
            .iter()
            .find(|p| {
                p.target.object == target.object
                    && p.target.generation == target.generation
                    && p.target.event_id == target.event_id
            })
            .cloned(),
        Target::Link(wire::selfreg::SelfregOpenReview::Pending {
            object,
            generation,
            event_uuid,
            ..
        }) => {
            let event = history.events.iter().find(|event| {
                event.object == *object
                    && event
                        .payload
                        .data
                        .get("metadata")
                        .and_then(|m| m.get("request_uuid"))
                        .and_then(|v| v.as_str())
                        == Some(event_uuid.to_string().as_str())
            })?;
            state
                .pending
                .iter()
                .find(|p| {
                    p.target.object == *object
                        && p.target.generation == *generation
                        && p.target.event_id == event.id
                })
                .cloned()
        }
        Target::Link(wire::selfreg::SelfregOpenReview::PendingList) => {
            state.pending.first().cloned()
        }
        Target::Link(wire::selfreg::SelfregOpenReview::Handled) => None,
    }
}
pub(super) async fn load(link: &Link, target: &Target) -> Result<Option<Loaded>, LoadDataError> {
    let object = if let Some(object) = target.object() {
        object.clone()
    } else if matches!(
        target,
        Target::Link(wire::selfreg::SelfregOpenReview::PendingList)
    ) {
        let mut after = None;
        loop {
            let chains = link
                .focus_chains(wire::selfreg::FocusChainsRequest {
                    archived: Some(wire::selfreg::FocusArchiveFilter::All),
                    after,
                    limit: None,
                })
                .await?;
            if let Some(state) = chains.chains.iter().find(|s| !s.pending.is_empty()) {
                break super::super::selfreg::object_id(state).clone();
            }
            if chains.next.is_none() {
                return Ok(None);
            }
            after = chains.next;
        }
    } else {
        return Ok(None);
    };
    let response = link
        .focus_get(wire::selfreg::FocusGetRequest {
            object: object.clone(),
        })
        .await?;
    let mut history = link
        .focus_history(wire::selfreg::FocusHistoryRequest {
            object: Some(object.clone()),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = history.next.take() {
        let next = link
            .focus_history(wire::selfreg::FocusHistoryRequest {
                object: Some(object.clone()),
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != history.version {
            return Err(LoadDataError::Stale);
        }
        history.events.extend(next.events);
        history.next = next.next;
    }
    if history.version != response.version {
        return Err(LoadDataError::Stale);
    }
    let Some(pending) = locate(target, &response.state, &history) else {
        return Ok(None);
    };
    let event = history
        .events
        .iter()
        .find(|event| event.id == pending.target.event_id);
    let source = event.map(|e| &e.source);
    let mut evidence = Evidence {
        deleted: matches!(
            pending.evidence,
            wire::selfreg::SelfregEvidenceView::Deleted
        ),
        ..Default::default()
    };
    evidence.source = match source {
        Some(wire::selfreg::SelfregSignalSource::Monitor) => Source::Monitor,
        Some(wire::selfreg::SelfregSignalSource::External { source_id }) => {
            let id = source_id.as_ref().or(match &pending.evidence {
                wire::selfreg::SelfregEvidenceView::External { source_id, .. } => Some(source_id),
                _ => None,
            });
            let mut name = None;
            let mut after = None;
            if let Some(id) = id {
                loop {
                    let response = link
                        .signal_sources_list(wire::selfreg::SignalSourcesListRequest {
                            after,
                            limit: None,
                        })
                        .await?;
                    if let Some(source) = response.sources.into_iter().find(|s| s.id == *id) {
                        name = Some(source.name);
                        break;
                    }
                    if response.next.is_none() {
                        break;
                    }
                    after = response.next;
                }
            }
            Source::External(name)
        }
        _ => Source::User,
    };
    if let (
        wire::selfreg::SelfregEvidenceView::Facts {
            fact_kind,
            first,
            last,
        },
        Some(event),
    ) = (&pending.evidence, event)
    {
        let mut cursor = None;
        let mut spans = Vec::new();
        loop {
            let response = link
                .request(wire::query::QueryFactsRequest {
                    local_date: event.logical_day.date,
                    after: cursor,
                    limit: Some(2000),
                })
                .await?;
            for fact in response.facts {
                let kind = match &fact.fields {
                    wire::facts::FactFields::Foreground { .. }
                    | wire::facts::FactFields::NoForeground { .. } => {
                        wire::selfreg::SelfregFactKind::Foreground
                    }
                    wire::facts::FactFields::Availability { .. } => {
                        wire::selfreg::SelfregFactKind::Availability
                    }
                    _ => continue,
                };
                if kind == *fact_kind
                    && (fact.id.0 >= first.get() && fact.id.0 <= last.get())
                    && let Some(end) = fact.endpoint().filter(|end| *end > fact.start_utc_ms)
                {
                    spans.push((fact.start_utc_ms, end));
                }
            }
            if response.next_after.is_none() {
                break;
            }
            cursor = response.next_after;
        }
        evidence.deleted = spans.is_empty();
        evidence.incomplete = u64::try_from(spans.len()).ok()
            != last
                .get()
                .checked_sub(first.get())
                .and_then(|n| u64::try_from(n).ok())
                .and_then(|n| n.checked_add(1));
        evidence.duration_ms = spans
            .iter()
            .map(|(start, end)| u64::try_from(end.saturating_sub(*start)).unwrap_or(0))
            .fold(0, u64::saturating_add);
        if *fact_kind == wire::selfreg::SelfregFactKind::Foreground
            && let (Some(start), Some(end)) = (
                spans.iter().map(|s| s.0).min(),
                spans.iter().map(|s| s.1).max(),
            )
        {
            if end.saturating_sub(start) > wire::query::SEGMENT_DETAIL_MAX_SPAN_MS {
                evidence.incomplete = true;
            } else {
                let details = link
                    .request(wire::query::QuerySegmentDetailRequest {
                        start_utc_ms: start,
                        end_utc_ms: end,
                        app: None,
                        window_instance: None,
                    })
                    .await?;
                evidence.incomplete |= details.truncated;
                if !evidence.incomplete
                    && let Some(seed) = details
                        .evidence
                        .iter()
                        .filter(|e| e.fact_id >= *first && e.fact_id <= *last)
                        .max_by_key(|e| e.end_utc_ms)
                    && let Some(interval) = details.intervals.iter().find(|row| {
                        row.start_utc_ms < seed.end_utc_ms && row.end_utc_ms > seed.start_utc_ms
                    })
                {
                    evidence.fields = fields(interval, seed);
                    evidence.application =
                        interval.app.as_ref().map(|app| app.display_name.clone());
                    evidence.domain = seed.domain.clone();
                }
            }
        }
    } else if let wire::selfreg::SelfregEvidenceView::External {
        observation: wire::selfreg::ExternalObservationView::Duration { duration_ms },
        ..
    } = &pending.evidence
    {
        evidence.duration_ms = *duration_ms;
    }
    Ok(Some(Loaded {
        state: response.state,
        version: response.version,
        pending,
        evidence,
    }))
}
pub(super) fn fields(
    interval: &wire::query::TimelineSegment,
    seed: &wire::selfreg::SelfregEvidenceSegment,
) -> LadderEvidence {
    let application = interval.app.as_ref().and(seed.application_identity.clone());
    LadderEvidence {
        title: application.as_ref().and(interval.title.clone()),
        document: application.as_ref().and(
            interval
                .extraction
                .as_ref()
                .and_then(|e| e.document.clone()),
        ),
        domain: seed.domain.clone(),
        application,
        category: match &interval.category {
            wire::query::CategoryRef::Classified { category } => category.uuid.0.parse().ok(),
            wire::query::CategoryRef::Unclassified => None,
        },
    }
}
