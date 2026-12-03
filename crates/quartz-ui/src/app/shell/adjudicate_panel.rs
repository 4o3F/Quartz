pub(super) mod evidence;
mod render;
#[cfg(test)]
mod tests;
use super::{
    AppShell, Page, SelfRegScreen,
    selfreg::{self, Tab},
};
use crate::{
    format::Msg,
    link::LoadDataError,
    model::selfreg::{AdjudicatePanel, PrecedentDraft, Submission},
};
use evidence::{Evidence, Loaded, Target};
use gpui_kit::{
    AppContext as _, Context, Entity, Task, Window,
    component::input::{InputEvent, InputState, Position, TextareaState},
};
use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(super) enum Panel {
    #[default]
    Closed,
    Loading,
    Ready(Box<Ready>),
    Handled,
    Failed,
}
#[derive(Debug)]
pub(super) struct Ready {
    pub model: AdjudicatePanel,
    pub target: wire::selfreg::FocusSuspectRef,
    pub definition: wire::selfreg::FocusDefinitionView,
    pub node_number: u64,
    pub precedents: Vec<wire::selfreg::FocusPrecedent>,
    pub(super) evidence: Evidence,
    pub(super) summary: Option<wire::selfreg::FocusEventSummary>,
    pub outcome: Option<bool>,
    pub evidence_loading: bool,
    pub new_id: wire::selfreg::PrecedentId,
    pub new_text: String,
    pub machine: bool,
    pub previewing: bool,
    pub continuous: String,
    pub cumulative: String,
}
impl Ready {
    pub(in crate::app::shell) fn new(loaded: Loaded, new_id: wire::selfreg::PrecedentId) -> Self {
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
    pub fn allow(
        &mut self,
        uuid: wire::selfreg::SelfregRequestUuid,
        at: i64,
    ) -> Option<wire::selfreg::FocusJudgeAllowRequest> {
        if !self.can_allow(at) {
            return None;
        }
        self.model.begin_save(uuid, at)
    }
    pub fn fail(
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
    pub fn report(&self) -> String {
        let mut text = format!(
            "quartz-rules/1\n{}/blob/main/docs/rules/rule-format.md\n\n{} / {} / {}\n",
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
#[derive(Debug, Default)]
pub(super) struct Adjudication {
    pub panel: Panel,
    pub intent: Option<wire::selfreg::SelfregOpenReview>,
    target: Option<Target>,
    generation: u64,
    pub text: Option<Entity<TextareaState>>,
    pub continuous: Option<Entity<InputState>>,
    pub cumulative: Option<Entity<InputState>>,
    pub copy: Option<Entity<TextareaState>>,
    pub copy_text: Option<String>,
    pub error: Option<LoadDataError>,
    pub notice: Option<Msg>,
    last_feedback: Option<wire::selfreg::ToastFeedback>,
    pub focus_pending: bool,
    pub expiry: Option<Task<()>>,
}
impl SelfRegScreen {
    pub(super) fn observe_toast_feedback(
        &mut self,
        feedback: Option<wire::selfreg::ToastFeedback>,
    ) {
        if feedback != self.adjudication.last_feedback {
            if let Some(feedback) = feedback {
                self.adjudication.notice = Some(match feedback {
                    wire::selfreg::ToastFeedback::Handled => Msg::AdjudicateHandled,
                    wire::selfreg::ToastFeedback::Expired => Msg::AdjudicateExpired,
                });
            }
            self.adjudication.last_feedback = feedback;
        }
    }
    pub(super) fn finish_review_target(&mut self) {
        let Panel::Ready(ready) = &mut self.adjudication.panel else {
            return;
        };
        let version = self
            .selfreg
            .snapshot
            .as_ref()
            .map_or(ready.model.version(), |s| {
                s.version.max(ready.model.version())
            });
        if self
            .selfreg_view
            .loaded_version
            .is_some_and(|loaded| loaded >= version)
            && let Some(state) = self
                .selfreg
                .chains
                .iter()
                .find(|s| selfreg::object_id(s) == &ready.target.object)
            && !state.pending.iter().any(|p| {
                p.target.generation == ready.target.generation
                    && p.target.event_id == ready.target.event_id
            })
        {
            self.adjudication.panel = Panel::Handled;
            self.adjudication.expiry = None;
        } else {
            ready.model.update_version(version);
        }
    }
    pub(super) fn close_review_state(&mut self) {
        self.adjudication.panel = Panel::Closed;
        self.adjudication.generation = self.adjudication.generation.wrapping_add(1);
        self.adjudication.expiry = None;
        self.adjudication.text = None;
        self.adjudication.continuous = None;
        self.adjudication.cumulative = None;
        self.adjudication.copy = None;
        self.adjudication.copy_text = None;
        self.adjudication.error = None;
        self.adjudication.target = None;
    }
}
impl AppShell {
    pub(crate) fn open_selfreg_review(
        &mut self,
        intent: wire::selfreg::SelfregOpenReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let wire::selfreg::SelfregOpenReview::Abandon {
            object,
            generation,
            version,
        } = intent
        {
            self.set_page(super::Page::SelfReg, cx);
            self.selfreg_screen.selfreg_view.tab = super::selfreg::Tab::Focus;
            self.selfreg_screen.selfreg_view.menu = None;
            self.selfreg_screen.selfreg_view.abandon = Some(selfreg::AbandonConfirmation {
                object,
                generation,
                version,
            });
            self.open_selfreg_page(cx);
            cx.notify();
            return;
        }
        self.selfreg_screen.selfreg_view.open_review = None;
        self.selfreg_screen.adjudication.intent = Some(intent);
        self.sync_adjudication(window, cx);
        cx.notify();
    }
    pub(super) fn sync_adjudication(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_screen.selfreg_settings.values.is_some() && !self.selfreg_visible() {
            self.selfreg_screen.adjudication = Adjudication::default();
            if self.side_panel == Some(super::side_panel::SidePanel::Adjudication) {
                self.side_panel = None;
            }
            return;
        }
        if !self.selfreg_visible() {
            return;
        }
        if !self.selfreg_screen.selfreg_view.busy {
            if let Some(intent) = self.selfreg_screen.adjudication.intent.take() {
                self.load_adjudication(Target::Link(intent), cx);
            }
            if let Some(target) = self.selfreg_screen.selfreg_view.open_review.take() {
                self.load_adjudication(Target::Local(target), cx);
            }
        }
        if self.side_panel == Some(super::side_panel::SidePanel::Adjudication)
            && self.selfreg_screen.adjudication.focus_pending
        {
            window.focus(&self.panel_focus, cx);
            self.selfreg_screen.adjudication.focus_pending = false;
        }
        if matches!(self.selfreg_screen.adjudication.panel, Panel::Ready(_))
            && self.selfreg_screen.adjudication.text.is_none()
        {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(self.formatter.text(Msg::AdjudicateTextPlaceholder))
            });
            cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel
                {
                    let value = input.read(cx).value().to_string();
                    if ready.new_text == value {
                        return;
                    }
                    ready.new_text = value;
                    ready.model.set_text(&ready.new_text);
                    this.selfreg_screen.adjudication.expiry = None;
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_screen.adjudication.text = Some(input);
            for continuous in [true, false] {
                let input = cx.new(|cx| InputState::new(window, cx));
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel
                    {
                        let value = input.read(cx).value().to_string();
                        let current = if continuous {
                            &mut ready.continuous
                        } else {
                            &mut ready.cumulative
                        };
                        if *current == value {
                            return;
                        }
                        *current = value;
                        ready.update_caps();
                        this.selfreg_screen.adjudication.expiry = None;
                        cx.notify();
                    }
                })
                .detach();
                if continuous {
                    self.selfreg_screen.adjudication.continuous = Some(input);
                } else {
                    self.selfreg_screen.adjudication.cumulative = Some(input);
                }
            }
        }
    }
    fn load_adjudication(&mut self, target: Target, cx: &mut Context<Self>) {
        if self.selfreg_screen.selfreg_view.busy {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        if !self.open_side_panel(super::side_panel::SidePanel::Adjudication, cx) {
            return;
        }
        self.selfreg_screen.close_review_state();
        if self.page == Page::Settings {
            self.close_source_dialog(cx);
        }
        self.page = Page::SelfReg;
        self.selfreg_screen.select_selfreg_tab(Tab::Focus);
        self.cancel_details(cx);
        self.today_screen.annotation_editor.close_draft();
        self.close_policy_panel();
        self.open_selfreg_page(cx);
        self.selfreg_screen.adjudication.panel = Panel::Loading;
        self.selfreg_screen.adjudication.target = Some(target.clone());
        self.selfreg_screen.adjudication.focus_pending = true;
        let generation = self.selfreg_screen.adjudication.generation;
        cx.spawn(async move |this, cx| {
            let result = evidence::load(&link, &target).await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_screen.adjudication.generation != generation
                    || !this.selfreg_visible()
                {
                    return;
                }
                match result {
                    Ok(Some(loaded)) => {
                        if let Some(uuid) = selfreg::object_uuid() {
                            let mut ready = Ready::new(loaded, wire::selfreg::PrecedentId(uuid.0));
                            ready.preselect(&target);
                            this.selfreg_screen.adjudication.panel = Panel::Ready(Box::new(ready));
                        } else {
                            this.selfreg_screen.adjudication.panel = Panel::Failed;
                        }
                    }
                    Ok(None) => this.selfreg_screen.adjudication.panel = Panel::Handled,
                    Err(error) => {
                        this.selfreg_screen.adjudication.error = Some(error);
                        this.selfreg_screen.adjudication.panel = Panel::Failed;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn request_review_preview(&mut self, cx: &mut Context<Self>) {
        let Panel::Ready(ready) = &mut self.selfreg_screen.adjudication.panel else {
            return;
        };
        if ready.previewing || ready.invalid_caps() {
            return;
        }
        let Some(request) = ready.model.preview_request() else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        ready.previewing = true;
        self.selfreg_screen.adjudication.error = None;
        let generation = self.selfreg_screen.adjudication.generation;
        let at = selfreg::now();
        cx.spawn(async move |this, cx| {
            let result = link.focus_preview_allow(request.clone()).await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_screen.adjudication.generation != generation {
                    return;
                }
                let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel else {
                    return;
                };
                ready.previewing = false;
                match result {
                    Ok(response) => {
                        if ready.model.accept_preview(request, response, at) {
                            let delay =
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(
                                        u64::try_from(
                                            at.saturating_add(600_000)
                                                .saturating_sub(selfreg::now())
                                                .max(0),
                                        )
                                        .unwrap_or(0),
                                    ));
                            this.selfreg_screen.adjudication.expiry =
                                Some(cx.spawn(async move |this, cx| {
                                    delay.await;
                                    let _ = this.update(cx, |_, cx| cx.notify());
                                }));
                        }
                    }
                    Err(error) => this.selfreg_screen.adjudication.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn select_review_scope(
        &mut self,
        scope: wire::selfreg::PrecedentScope,
        cx: &mut Context<Self>,
    ) {
        if let Panel::Ready(ready) = &mut self.selfreg_screen.adjudication.panel
            && ready.model.submission == Submission::Editing
        {
            ready.model.set_machine_scope(scope);
            self.selfreg_screen.adjudication.expiry = None;
            self.request_review_preview(cx);
        }
        cx.notify();
    }
    fn toggle_review_machine(&mut self, cx: &mut Context<Self>) {
        if let Panel::Ready(ready) = &mut self.selfreg_screen.adjudication.panel
            && ready.model.submission == Submission::Editing
        {
            ready.machine = !ready.machine;
            if ready.machine {
                ready.model.set_machine_scope(ready.model.scope());
            } else {
                ready.model.text_only();
            }
            self.selfreg_screen.adjudication.expiry = None;
            self.request_review_preview(cx);
        }
        cx.notify();
    }
    fn allow_review(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(uuid) = selfreg::request_uuid() else {
            return;
        };
        let request = if let Panel::Ready(ready) = &mut self.selfreg_screen.adjudication.panel {
            ready.allow(uuid, selfreg::now())
        } else {
            None
        };
        if let Some(request) = request {
            self.submit_review(ReviewWrite::Allow(request), cx);
        }
    }
    fn fail_review(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(uuid) = selfreg::request_uuid() else {
            return;
        };
        let version = self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .map(|s| s.version);
        let request = if let Panel::Ready(ready) = &mut self.selfreg_screen.adjudication.panel {
            let version = version
                .unwrap_or(ready.model.version())
                .max(ready.model.version());
            ready.fail(uuid, version)
        } else {
            None
        };
        if let Some(request) = request {
            self.submit_review(ReviewWrite::Fail(request), cx);
        }
    }
    fn submit_review(&mut self, write: ReviewWrite, cx: &mut Context<Self>) {
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let generation = self.selfreg_screen.adjudication.generation;
        self.selfreg_screen.selfreg_view.busy = true;
        self.selfreg_screen.selfreg.conflicted = false;
        self.selfreg_screen.adjudication.error = None;
        cx.spawn(async move |this, cx| {
            let result = match write {
                ReviewWrite::Allow(r) => link.focus_judge_allow(r).await,
                ReviewWrite::Fail(r) => link.focus_judge_fail(r).await,
            };
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_screen.adjudication.generation {
                    return;
                }
                this.selfreg_screen.selfreg_view.busy = false;
                match result {
                    Ok(receipt) => {
                        if let Some(snapshot) = &mut this.selfreg_screen.selfreg.snapshot {
                            snapshot.version = snapshot.version.max(receipt.state_version);
                        }
                        this.selfreg_screen.adjudication.panel = Panel::Handled;
                        this.selfreg_screen.adjudication.expiry = None;
                        this.open_selfreg_page(cx);
                    }
                    Err(error) => {
                        if let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel {
                            ready.model.finish_save();
                            ready.model.invalidate_preview();
                        }
                        this.selfreg_screen.adjudication.error = Some(error);
                        this.open_selfreg_page(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(in crate::app::shell) fn preview_review_copy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Panel::Ready(ready) = &self.selfreg_screen.adjudication.panel else {
            return;
        };
        let text = format!(
            "{}\n{}\n",
            ready.report(),
            self.formatter.text(Msg::AdjudicateMyNeed)
        );
        let editor = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 16));
        editor.update(cx, |state, cx| {
            state.set_value(text.clone(), window, cx);
            let line = u32::try_from(text.bytes().filter(|byte| *byte == b'\n').count())
                .unwrap_or(u32::MAX);
            state.set_cursor_position(Position::new(line, 0), window, cx);
        });
        cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selfreg_screen.adjudication.copy_text =
                    Some(editor.read(cx).value().to_string());
                cx.notify();
            }
        })
        .detach();
        self.selfreg_screen.adjudication.copy_text = Some(text);
        self.selfreg_screen.adjudication.copy = Some(editor);
        cx.notify();
    }
}
#[derive(Debug)]
enum ReviewWrite {
    Allow(wire::selfreg::FocusJudgeAllowRequest),
    Fail(wire::selfreg::FocusJudgeFailRequest),
}
