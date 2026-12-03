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
    fn request(&self) -> Option<wire::selfreg::FocusEvidenceRequest> {
        use wire::selfreg::{FocusEvidenceRequest, FocusEvidenceTarget, SelfregOpenReview};
        let target = match self {
            Self::Local(suspect) => FocusEvidenceTarget::Suspect {
                suspect: suspect.clone(),
            },
            Self::Link(SelfregOpenReview::Pending {
                object,
                generation,
                event_uuid,
                ..
            }) => FocusEvidenceTarget::Pending {
                object: object.clone(),
                generation: *generation,
                event_uuid: event_uuid.clone(),
            },
            Self::Link(SelfregOpenReview::PendingList) => FocusEvidenceTarget::PendingList {},
            Self::Link(SelfregOpenReview::Handled | SelfregOpenReview::Abandon { .. }) => {
                return None;
            }
        };
        Some(FocusEvidenceRequest { target })
    }
}
pub(super) async fn load(link: &Link, target: &Target) -> Result<Option<Loaded>, LoadDataError> {
    let Some(request) = target.request() else {
        return Ok(None);
    };
    Ok(link.focus_evidence(request).await?.loaded.map(Loaded::from))
}
impl From<wire::selfreg::FocusEvidenceLoaded> for Loaded {
    fn from(loaded: wire::selfreg::FocusEvidenceLoaded) -> Self {
        let evidence = loaded.evidence;
        Self {
            state: loaded.state,
            version: loaded.version,
            pending: loaded.pending,
            evidence: Evidence {
                fields: LadderEvidence {
                    title: evidence.title,
                    document: evidence.document,
                    domain: evidence.domain.clone(),
                    application: evidence.application_identity,
                    category: evidence.category,
                },
                application: evidence.application,
                domain: evidence.domain,
                duration_ms: evidence.duration_ms,
                source: match evidence.source {
                    wire::selfreg::FocusEvidenceSource::User => Source::User,
                    wire::selfreg::FocusEvidenceSource::Monitor => Source::Monitor,
                    wire::selfreg::FocusEvidenceSource::External { name } => Source::External(name),
                },
                deleted: evidence.deleted,
                incomplete: evidence.incomplete,
            },
        }
    }
}
