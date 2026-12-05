//! GPUI-free adjudication state, evidence and transitions.

use super::{
    AdjudicatePanel, LadderEvidence, Submission,
    chains::{self, PageConnection, SelfRegPage},
};
use crate::{format::Msg, request::LoadDataError};
use quartz_schema as wire;

#[derive(Debug, Default)]
pub(crate) struct Evidence {
    pub fields: LadderEvidence,
    pub application: Option<String>,
    pub domain: Option<String>,
    pub duration_ms: u64,
    pub source: Source,
    pub deleted: bool,
    pub incomplete: bool,
}
#[derive(Debug, Default)]
pub(crate) enum Source {
    #[default]
    User,
    Monitor,
    External(Option<String>),
}
pub(crate) struct Loaded {
    pub state: wire::selfreg::FocusObjectState,
    pub version: wire::selfreg::SelfregVersion,
    pub pending: wire::selfreg::FocusPendingSuspect,
    pub evidence: Evidence,
}
#[derive(Debug, Clone)]
pub(crate) enum Target {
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

#[derive(Debug, Default)]
pub(crate) enum Panel {
    #[default]
    Closed,
    Loading,
    Ready(Box<Ready>),
    Handled,
    Failed,
}
pub(crate) struct Ready {
    pub model: AdjudicatePanel,
    pub target: wire::selfreg::FocusSuspectRef,
    pub definition: wire::selfreg::FocusDefinitionView,
    pub node_number: u64,
    pub precedents: Vec<wire::selfreg::FocusPrecedent>,
    pub evidence: Evidence,
    pub summary: Option<wire::selfreg::FocusEventSummary>,
    pub outcome: Option<bool>,
    pub evidence_loading: bool,
    pub new_id: wire::selfreg::PrecedentId,
    pub new_text: String,
    pub machine: bool,
    pub previewing: bool,
    pub continuous: String,
    pub cumulative: String,
    pub activity_rows: Vec<ActivityRow>,
    pub activity_summary: Option<String>,
}
impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ready")
            .field("target", &self.target)
            .field("node_number", &self.node_number)
            .field("outcome", &self.outcome)
            .field("evidence_loading", &self.evidence_loading)
            .field("new_id", &self.new_id)
            .field("new_text", &"[redacted]")
            .field("machine", &self.machine)
            .field("previewing", &self.previewing)
            .finish_non_exhaustive()
    }
}
/// A display row in the affected-activity summary. Debug redacts titles.
#[derive(Clone)]
pub(crate) struct ActivityRow {
    pub date: String,
    pub title: String,
    pub duration: String,
}
impl std::fmt::Debug for ActivityRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivityRow")
            .field("date", &self.date)
            .field("duration", &self.duration)
            .finish_non_exhaustive()
    }
}
impl Ready {
    pub(crate) fn new(loaded: Loaded, new_id: wire::selfreg::PrecedentId) -> Self {
        let target = wire::selfreg::FocusSuspectRef {
            object: loaded.pending.target.object,
            generation: loaded.pending.target.generation,
            event_id: loaded.pending.target.event_id,
        };
        let candidates = if loaded.evidence.deleted || loaded.evidence.incomplete {
            vec![]
        } else {
            loaded
                .evidence
                .fields
                .candidates(&format!("allow_{}", new_id.to_string().replace('-', "_")))
        };
        let mut model = AdjudicatePanel::new(
            target.clone(),
            loaded.version,
            new_id.clone(),
            String::new(),
            candidates,
        );
        if let Some(precedent) = loaded.state.precedents.first() {
            model.reuse(precedent);
        }
        Self {
            model,
            target,
            definition: loaded.state.definition,
            node_number: loaded.state.node_number,
            precedents: loaded.state.precedents,
            evidence: loaded.evidence,
            summary: loaded.pending.summary,
            outcome: None,
            evidence_loading: false,
            new_id,
            new_text: String::new(),
            machine: false,
            previewing: false,
            continuous: String::new(),
            cumulative: String::new(),
            activity_rows: Vec::new(),
            activity_summary: None,
        }
    }
    fn preselect(&mut self, target: &Target) {
        self.outcome = match target {
            Target::Link(wire::selfreg::SelfregOpenReview::Pending {
                preselect_allow: true,
                ..
            }) => Some(true),
            _ => None,
        };
    }
    fn caps(&self) -> Result<Option<wire::selfreg::PrecedentCaps>, ()> {
        fn minutes(value: &str) -> Result<Option<std::num::NonZeroU64>, ()> {
            if value.trim().is_empty() {
                return Ok(None);
            }
            let value = value
                .trim()
                .parse::<u64>()
                .map_err(|_| ())?
                .checked_mul(60_000)
                .filter(|v| i64::try_from(*v).is_ok())
                .ok_or(())?;
            std::num::NonZeroU64::new(value).map(Some).ok_or(())
        }
        let caps = wire::selfreg::PrecedentCaps {
            continuous_ms: minutes(&self.continuous)?,
            cumulative_ms: minutes(&self.cumulative)?,
        };
        Ok((caps.continuous_ms.is_some() || caps.cumulative_ms.is_some()).then_some(caps))
    }
    pub fn invalid_caps(&self) -> bool {
        self.machine && self.caps().is_err()
    }
    fn update_caps(&mut self) {
        if let Ok(caps) = self.caps() {
            self.model.set_caps(caps);
        } else {
            self.model.invalidate_preview();
        }
    }
    pub fn can_allow(&self, at: i64) -> bool {
        !self.previewing && !self.invalid_caps() && self.model.can_save(at)
    }
    fn allow(
        &mut self,
        uuid: wire::selfreg::SelfregRequestUuid,
        at: i64,
    ) -> Option<wire::selfreg::FocusJudgeAllowRequest> {
        if !self.can_allow(at) {
            return None;
        }
        self.model.begin_save(uuid, at)
    }
    fn fail(
        &mut self,
        uuid: wire::selfreg::SelfregRequestUuid,
        version: wire::selfreg::SelfregVersion,
    ) -> Option<wire::selfreg::FocusJudgeFailRequest> {
        if self.model.submission != Submission::Editing {
            return None;
        }
        self.model.submission = Submission::Submitting;
        Some(wire::selfreg::FocusJudgeFailRequest {
            request_uuid: uuid,
            expected_version: version,
            suspect: self.target.clone(),
        })
    }
    fn report(&self) -> String {
        let mut text = format!(
            "{}\n{}/blob/main/docs/rules/rule-format.md\n\n{} / {} / {}\n",
            quartz_types::RULE_FORMAT_VERSION,
            env!("CARGO_PKG_REPOSITORY"),
            self.target.object,
            self.target.generation.0,
            self.target.event_id.0
        );
        if let Some(app) = &self.evidence.application {
            text.push_str(&format!("application: {app}\n"));
        }
        if let Some(domain) = &self.evidence.domain {
            text.push_str(&format!("domain: {domain}\n"));
        }
        if let Some(title) = &self.evidence.fields.title {
            text.push_str(&format!("title: {title}\n"));
        }
        if let Some(doc) = &self.evidence.fields.document {
            text.push_str(&format!("document: {doc}\n"));
        }
        text.push_str(&format!("duration_ms: {}\n", self.evidence.duration_ms));
        for precedent in &self.precedents {
            text.push_str(&format!("- {}\n", precedent.text));
        }
        text
    }
}
/// Work for the shell to execute after a transition.
#[derive(Debug)]
pub(crate) enum Effect {
    None,
    Load(Load),
    Preview(PreviewLoad),
    PreviewExpiry(i64),
    CancelExpiry,
    RefreshPreview,
    SendWrite { generation: u64, write: ReviewWrite },
    ReloadPage { cancel_expiry: bool },
}

#[derive(Debug)]
pub(crate) struct Load {
    pub generation: u64,
    pub request: Option<wire::selfreg::FocusEvidenceRequest>,
}

#[derive(Debug)]
pub(crate) struct PreviewLoad {
    pub generation: u64,
    pub request: wire::selfreg::FocusPreviewAllowRequest,
    pub requested_at: i64,
}

#[derive(Debug)]
pub(crate) enum ReviewWrite {
    Allow(wire::selfreg::FocusJudgeAllowRequest),
    Fail(wire::selfreg::FocusJudgeFailRequest),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CapField {
    Continuous,
    Cumulative,
}

#[derive(Default)]
pub(crate) struct Adjudication {
    pub panel: Panel,
    pub intent: Option<wire::selfreg::SelfregOpenReview>,
    pub target: Option<Target>,
    generation: u64,
    pub copy_text: Option<String>,
    pub error: Option<LoadDataError>,
    pub notice: Option<Msg>,
    last_feedback: Option<wire::selfreg::ToastFeedback>,
}

impl std::fmt::Debug for Adjudication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adjudication")
            .field("panel", &self.panel)
            .field("target", &self.target)
            .field("generation", &self.generation)
            .field("copy_text", &self.copy_text.as_ref().map(|_| "[redacted]"))
            .field("error", &self.error)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

impl Adjudication {
    pub fn observe_toast_feedback(&mut self, feedback: Option<wire::selfreg::ToastFeedback>) {
        if feedback != self.last_feedback {
            if let Some(feedback) = feedback {
                self.notice = Some(match feedback {
                    wire::selfreg::ToastFeedback::Handled => Msg::AdjudicateHandled,
                    wire::selfreg::ToastFeedback::Expired => Msg::AdjudicateExpired,
                });
            }
            self.last_feedback = feedback;
        }
    }

    pub fn refresh_target(&mut self, page: &SelfRegPage) -> Effect {
        let Panel::Ready(ready) = &mut self.panel else {
            return Effect::None;
        };
        let version = page
            .data
            .snapshot
            .as_ref()
            .map_or(ready.model.version(), |s| {
                s.version.max(ready.model.version())
            });
        if page
            .loaded_version()
            .is_some_and(|loaded| loaded >= version)
            && let Some(state) = page
                .data
                .chains
                .iter()
                .find(|s| chains::object_id(s) == &ready.target.object)
            && !state.pending.iter().any(|p| {
                p.target.generation == ready.target.generation
                    && p.target.event_id == ready.target.event_id
            })
        {
            self.panel = Panel::Handled;
            Effect::CancelExpiry
        } else {
            ready.model.update_version(version);
            Effect::None
        }
    }

    pub fn close(&mut self) {
        self.panel = Panel::Closed;
        self.generation = self.generation.wrapping_add(1);
        self.copy_text = None;
        self.error = None;
        self.target = None;
    }

    pub fn begin_load(&mut self, target: Target) -> Effect {
        self.close();
        let request = target.request();
        self.panel = Panel::Loading;
        self.target = Some(target);
        Effect::Load(Load {
            generation: self.generation,
            request,
        })
    }

    /// Returns false when the load belongs to a closed or replaced panel.
    pub fn finish_load(
        &mut self,
        generation: u64,
        result: Result<Option<Loaded>, LoadDataError>,
        new_id: Option<wire::selfreg::PrecedentId>,
    ) -> bool {
        if self.generation != generation {
            return false;
        }
        match result {
            Ok(Some(loaded)) => {
                if let Some(new_id) = new_id {
                    let mut ready = Ready::new(loaded, new_id);
                    if let Some(target) = &self.target {
                        ready.preselect(target);
                    }
                    self.panel = Panel::Ready(Box::new(ready));
                } else {
                    self.panel = Panel::Failed;
                }
            }
            Ok(None) => self.panel = Panel::Handled,
            Err(error) => {
                self.error = Some(error);
                self.panel = Panel::Failed;
            }
        }
        true
    }

    pub fn set_text(&mut self, value: String) -> Effect {
        let Panel::Ready(ready) = &mut self.panel else {
            return Effect::None;
        };
        if ready.new_text == value {
            return Effect::None;
        }
        ready.new_text = value;
        ready.model.set_text(&ready.new_text);
        Effect::CancelExpiry
    }

    pub fn set_cap(&mut self, field: CapField, value: String) -> Effect {
        let Panel::Ready(ready) = &mut self.panel else {
            return Effect::None;
        };
        let current = match field {
            CapField::Continuous => &mut ready.continuous,
            CapField::Cumulative => &mut ready.cumulative,
        };
        if *current == value {
            return Effect::None;
        }
        *current = value;
        ready.update_caps();
        Effect::CancelExpiry
    }

    pub fn select_outcome(&mut self, allow: bool) {
        if let Panel::Ready(ready) = &mut self.panel
            && ready.model.submission == Submission::Editing
        {
            ready.outcome = Some(allow);
        }
    }

    pub fn reuse(&mut self, id: &wire::selfreg::PrecedentId) -> Effect {
        if let Panel::Ready(ready) = &mut self.panel
            && let Some(precedent) = ready.precedents.iter().find(|p| &p.id == id)
        {
            ready.model.reuse(precedent);
            ready.machine = false;
            return Effect::CancelExpiry;
        }
        Effect::None
    }

    pub fn write_new(&mut self) -> Effect {
        if let Panel::Ready(ready) = &mut self.panel {
            ready
                .model
                .write_new(ready.new_id.clone(), ready.new_text.clone());
            ready.machine = false;
            return Effect::CancelExpiry;
        }
        Effect::None
    }

    pub fn select_scope(&mut self, scope: wire::selfreg::PrecedentScope) -> Effect {
        if let Panel::Ready(ready) = &mut self.panel
            && ready.model.submission == Submission::Editing
        {
            ready.model.set_machine_scope(scope);
            return Effect::RefreshPreview;
        }
        Effect::None
    }

    pub fn toggle_machine(&mut self) -> Effect {
        if let Panel::Ready(ready) = &mut self.panel
            && ready.model.submission == Submission::Editing
        {
            ready.machine = !ready.machine;
            if ready.machine {
                ready.model.set_machine_scope(ready.model.scope());
            } else {
                ready.model.text_only();
            }
            return Effect::RefreshPreview;
        }
        Effect::None
    }

    pub fn begin_preview(&mut self, at: i64) -> Effect {
        let Panel::Ready(ready) = &mut self.panel else {
            return Effect::None;
        };
        if ready.previewing || ready.invalid_caps() {
            return Effect::None;
        }
        let Some(request) = ready.model.preview_request() else {
            return Effect::None;
        };
        ready.previewing = true;
        self.error = None;
        Effect::Preview(PreviewLoad {
            generation: self.generation,
            request,
            requested_at: at,
        })
    }

    pub fn finish_preview(
        &mut self,
        load: PreviewLoad,
        result: Result<wire::selfreg::FocusPreviewAllowResponse, LoadDataError>,
    ) -> Option<Effect> {
        if self.generation != load.generation {
            return None;
        }
        let Panel::Ready(ready) = &mut self.panel else {
            return None;
        };
        ready.previewing = false;
        Some(match result {
            Ok(response) => {
                if ready
                    .model
                    .accept_preview(load.request, response, load.requested_at)
                {
                    Effect::PreviewExpiry(load.requested_at.saturating_add(600_000))
                } else {
                    Effect::None
                }
            }
            Err(error) => {
                self.error = Some(error);
                Effect::None
            }
        })
    }

    pub fn begin_submit(
        &mut self,
        page: &mut SelfRegPage,
        uuid: wire::selfreg::SelfregRequestUuid,
        at: i64,
        connection: PageConnection,
    ) -> Effect {
        if !page.write_ready() {
            return Effect::None;
        }
        let Panel::Ready(ready) = &mut self.panel else {
            return Effect::None;
        };
        let write = match ready.outcome {
            Some(true) => ready.allow(uuid, at).map(ReviewWrite::Allow),
            Some(false) => {
                let version = page
                    .data
                    .snapshot
                    .as_ref()
                    .map_or(ready.model.version(), |s| {
                        s.version.max(ready.model.version())
                    });
                ready.fail(uuid, version).map(ReviewWrite::Fail)
            }
            None => None,
        };
        let Some(write) = write else {
            return Effect::None;
        };
        if connection == PageConnection::Unavailable {
            return self
                .finish_write(
                    page,
                    self.generation,
                    Err(crate::request::RequestCoreError::Disconnected.into()),
                )
                .unwrap_or(Effect::None);
        }
        page.session.busy = true;
        page.session.conflicted = false;
        self.error = None;
        Effect::SendWrite {
            generation: self.generation,
            write,
        }
    }

    pub fn finish_write(
        &mut self,
        page: &mut SelfRegPage,
        generation: u64,
        result: Result<wire::selfreg::SelfregReceipt, LoadDataError>,
    ) -> Option<Effect> {
        if generation != self.generation {
            return None;
        }
        page.session.busy = false;
        let cancel_expiry = result.is_ok();
        match result {
            Ok(receipt) => {
                if let Some(snapshot) = &mut page.data.snapshot {
                    snapshot.version = snapshot.version.max(receipt.state_version);
                }
                self.panel = Panel::Handled;
            }
            Err(error) => {
                if let Panel::Ready(ready) = &mut self.panel {
                    ready.model.finish_save();
                    ready.model.invalidate_preview();
                }
                self.error = Some(error);
            }
        }
        Some(Effect::ReloadPage { cancel_expiry })
    }

    pub fn begin_copy(&mut self, my_need: &str) -> Option<String> {
        let Panel::Ready(ready) = &self.panel else {
            return None;
        };
        let text = format!("{}\n{my_need}\n", ready.report());
        self.copy_text = Some(text.clone());
        Some(text)
    }
}

#[cfg(test)]
mod tests;
