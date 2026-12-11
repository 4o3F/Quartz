use crate::format::settings::SettingsFormat;
mod chain_card;
mod forms;
mod render;
#[cfg(test)]
mod tests;

use crate::format::Arg;
pub(in crate::app::shell) use crate::model::selfreg::policies::Evaluation;
pub(in crate::app::shell) use crate::model::selfreg::policies::PolicyPanel;
use crate::model::selfreg::policies::{self, PolicyWrite, logical_day};
use crate::request::LoadDataError;
use crate::{
    app::shell::{Page, pages::selfreg::SelfRegScreen},
    format::Msg,
    link::Link,
    model::selfreg::chains::{
        self, Effect, FocusAction, FocusWrite, PageConnection, focus_available, object_id,
        reservation_activity,
    },
};
pub(in crate::app::shell) use forms::Field;
pub(in crate::app::shell) use forms::Form;
use gpui_kit::{
    AppContext as _, Context, Entity, Window,
    component::input::{InputEvent, InputState},
};
use quartz_schema as wire;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::app::shell) enum Tab {
    #[default]
    Focus,
    Policies,
}
#[derive(Debug, Clone)]
pub(in crate::app::shell) struct FocusChainMenu {
    pub object: wire::selfreg::ProtocolObjectId,
    pub position: gpui_kit::Point<gpui_kit::Pixels>,
}
#[derive(Debug, Default)]
pub(in crate::app::shell) struct View {
    pub tab: Tab,
    pub time_pattern: Option<String>,
    pub time_labels: BTreeMap<i64, String>,
    pub task_times: BTreeMap<wire::selfreg::ProtocolObjectId, i64>,
    pub pending_labels: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub review_timeline: Option<ReviewTimeline>,
    pub show_config_history: bool,
    pub start_flyout: Option<wire::selfreg::ProtocolObjectId>,
    pub menu: Option<FocusChainMenu>,
    pub forms: super::form_panel::FormPanel,
    pub goals: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub counts: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub open_review: Option<wire::selfreg::FocusSuspectRef>,
    pub leave: Option<Page>,
}
/// Display facts associated with a policy card.
#[derive(Debug, Clone)]
pub(in crate::app::shell) struct PolicyCard {
    pub activation_date: Option<String>,
    pub lit_on: Option<wire::topic::LocalDate>,
    pub recent_results: Vec<u8>,
    pub today_result: Option<wire::selfreg::PolicyCheckResult>,
}
/// Compact review entries supplied by the page's read model.
pub(in crate::app::shell) struct ReviewTimeline {
    pub settlement: String,
    pub entries: Vec<ReviewEntry>,
}
pub(in crate::app::shell) struct ReviewEntry {
    pub time: String,
    pub kind: Msg,
    pub text: String,
    pub source: String,
}
impl std::fmt::Debug for ReviewEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewEntry")
            .field("time", &self.time)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Debug for ReviewTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewTimeline")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub(in crate::app::shell) enum Write {
    Focus(FocusWrite),
    Policy(PolicyWrite),
}
impl Write {
    pub(in crate::app::shell) async fn execute(
        self,
        link: &Link,
    ) -> Result<wire::selfreg::SelfregReceipt, LoadDataError> {
        match self {
            Self::Focus(write) => match write {
                FocusWrite::Save(r) => link.focus_save_chain(*r).await,
                FocusWrite::Start(r) => link.focus_start(r).await,
                FocusWrite::Reserve(r) => link.focus_reserve(r).await,
                FocusWrite::Immediate(r) => link.focus_immediate(r).await,
                FocusWrite::Complete(r) => link.focus_complete(r).await,
                FocusWrite::Abandon(r) => link.focus_abandon(r).await,
                FocusWrite::Report(r) => link.focus_report(r).await.map(|r| r.receipt),
            },
            Self::Policy(write) => match write {
                PolicyWrite::PolicyCreate(r) => link.policy_create(r).await,
                PolicyWrite::PolicyUpdate(r) => link.policy_update(r).await,
                PolicyWrite::GroupCreate(r) => link.policy_group_create(r).await,
                PolicyWrite::GroupRelightMember(r) => link.policy_group_relight_member(r).await,
                PolicyWrite::Strengthen(r) => link.policy_strengthen(r).await,
                PolicyWrite::Freeze(r) => link.policy_freeze(r).await,
                PolicyWrite::Unfreeze(r) => link.policy_unfreeze(r).await,
                PolicyWrite::Light(r) => link.policy_light(r).await,
                PolicyWrite::Extinguish(r) => link.policy_extinguish(r).await,
                PolicyWrite::Settle(r) => link.policy_settle(r).await,
            },
        }
    }
}
impl SelfRegScreen {
    pub(in crate::app::shell) fn open_selfreg_page(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        if !self.selfreg_visible(cx) {
            return;
        }
        let effect = self.selfreg.open_page(if shell_link.is_some() {
            PageConnection::Available
        } else {
            PageConnection::Unavailable
        });
        self.run_focus_effect(effect, cx);
    }

    pub(in crate::app::shell) fn run_focus_effect(
        &mut self,
        effect: Effect,
        cx: &mut Context<Self>,
    ) {
        let shell_page = self.context.nav.read(cx).page;
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            Effect::None => {}
            Effect::RefreshReviewTarget => self.finish_review_target(),
            Effect::SendWrite(write) => self.run_selfreg_write(Write::Focus(write), cx),
            Effect::ReloadPage => {
                if shell_page == crate::app::shell::Page::SelfReg {
                    self.open_selfreg_page(cx);
                }
            }
            Effect::LoadPage(load) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result =
                        load_page(&link, load.day.clone(), load.after, load.policy_after).await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.selfreg_visible(cx) {
                            return;
                        }
                        let loaded = result.is_ok();
                        let Some(effect) = this.selfreg.apply_page_loaded(&load, result, now())
                        else {
                            return;
                        };
                        this.run_focus_effect(effect, cx);
                        if loaded {
                            this.close_unavailable_settlement(cx);
                        }
                        let effect = this.selfreg.finish_page_load();
                        this.run_focus_effect(effect, cx);
                        if (this.context.nav.read(cx).page == crate::app::shell::Page::SelfReg)
                            && this.selfreg_write_ready(cx)
                            && this.selfreg.page_error().is_none()
                            && let Some(group) =
                                this.selfreg.policies_mut().take_pending_group_extinguish()
                        {
                            this.preview_extinguish(group, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }
        }
    }
    pub(in crate::app::shell) fn run_selfreg_write(
        &mut self,
        write: Write,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        if !self.selfreg_write_ready(cx) {
            return;
        }
        let Some(link) = shell_link.clone() else {
            return;
        };
        let chain_commit =
            matches!(&write, Write::Focus(write) if matches!(write, FocusWrite::Save(_)));
        let created = match &write {
            Write::Policy(write) => write.created_object(),
            Write::Focus(_) => None,
        };
        let policy_commit = matches!(&write, Write::Policy(write) if write.is_form_save());
        let instance = self.selfreg.instance().clone();
        if !self.selfreg.begin_write() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = write.execute(&link).await;
            let _ = this.update(cx, |this, cx| {
                if !this.selfreg.accept_write_completion(&instance) {
                    return;
                }
                if !this.selfreg_visible(cx) {
                    return;
                }
                let effect = this.selfreg.finish_write(result);
                if matches!(effect, Effect::ReloadPage) {
                    this.selfreg_view.forms.record_created(created.as_ref());
                    if (policy_commit || chain_commit)
                        && this.context.nav.read(cx).panel
                            == Some(crate::app::shell::side_panel::SidePanel::SelfregForm)
                    {
                        this.set_panel(None, cx);
                    }
                    if policy_commit {
                        this.selfreg_view.forms.mark_clean();
                        this.selfreg_view.forms.close_form();
                        this.selfreg_view.forms.clear_inputs();
                        this.selfreg_view.forms.clear_marker();
                    }
                    if chain_commit {
                        this.selfreg_view.forms.close_form();
                        this.selfreg_view.forms.clear_inputs();
                        this.selfreg_view.forms.mark_clean();
                    }
                    this.close_policy_panel(cx);
                    this.open_selfreg_page(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(in crate::app::shell) fn perform_focus(
        &mut self,
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible(cx) {
            return;
        }
        if let Some(id) = request_uuid() {
            let effect = self.selfreg.apply_focus(object, action, id);
            self.run_focus_effect(effect, cx);
        }
    }
    pub(in crate::app::shell) fn edit_chain(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg.busy() || !self.selfreg_visible(cx) {
            return;
        }
        let Some(reservation_id) = object_uuid() else {
            return;
        };
        let Some(form) = self.selfreg.chain_form(
            object,
            reservation_id,
            if object.is_none() {
                object_uuid()
            } else {
                None
            },
        ) else {
            return;
        };
        self.show_selfreg_form(Form::Chain(Box::new(form)), window, cx);
    }
    pub(in crate::app::shell) fn show_selfreg_form(
        &mut self,
        form: Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_side_panel(crate::app::shell::side_panel::SidePanel::SelfregForm, cx) {
            return;
        }
        self.selfreg_view.forms.open(form, window, cx);
        self.selfreg.set_validation(None);
        cx.notify();
    }
    pub(in crate::app::shell) fn save_chain_form(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Chain(form)) = self.selfreg_view.forms.form() else {
            return;
        };
        let Some(uuid) = request_uuid() else {
            return;
        };
        let effect = self.selfreg.save_chain(form, uuid);
        self.run_focus_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn sync_selfreg_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_page = self.context.nav.read(cx).page;
        let shell_formatter = self.context.env.read(cx).formatter;

        if !(shell_page == crate::app::shell::Page::SelfReg) || !self.selfreg_visible(cx) {
            return;
        }
        let mut default_counts = Vec::new();
        for state in self.selfreg.chains() {
            let id = object_id(state).clone();
            if !self.selfreg_view.goals.contains_key(&id) {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(shell_formatter.text(Msg::SelfregGoal))
                });
                let object = id.clone();
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg
                            .set_goal_value(object.clone(), input.read(cx).value().to_string());
                    }
                })
                .detach();
                self.selfreg_view.goals.insert(id.clone(), input);
            }
            if let wire::selfreg::FocusDefinitionView::Reservation { definition } =
                &state.definition
                && definition.per_count_ms.is_some()
                && !self.selfreg_view.counts.contains_key(&id)
            {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(shell_formatter.text(Msg::SelfregCount))
                });
                input.update(cx, |state, cx| state.set_value("1", window, cx));
                let object = id.clone();
                default_counts.push(id.clone());
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg
                            .set_count_value(object.clone(), input.read(cx).value().to_string());
                        cx.notify();
                    }
                })
                .detach();
                self.selfreg_view.counts.insert(id, input);
            }
        }
        for id in default_counts {
            self.selfreg.set_count_value(id, "1".into());
        }
    }
}
pub(in crate::app::shell) fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
pub(in crate::app::shell) fn request_uuid() -> Option<wire::selfreg::SelfregRequestUuid> {
    wire::Uuid::new_v4()
        .ok()
        .map(wire::selfreg::SelfregRequestUuid)
}
pub(in crate::app::shell) fn object_uuid() -> Option<wire::selfreg::ProtocolObjectId> {
    request_uuid().map(|id| wire::selfreg::ProtocolObjectId(id.0))
}
async fn load_page(
    link: &Link,
    day_value: wire::selfreg::SelfregLogicalDayView,
    after: Option<wire::selfreg::SelfregEventId>,
    policy_after: Option<wire::selfreg::SelfregEventId>,
) -> Result<wire::selfreg::SelfregPageResponse, LoadDataError> {
    let mut page = link
        .selfreg_page(wire::selfreg::SelfregPageRequest {
            logical_day: logical_day(&day_value),
            after,
            policy_after,
        })
        .await?;
    while let Some(after) = page.history.next.take() {
        let next = link
            .focus_history(wire::selfreg::FocusHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        chains::append_history_page(&mut page.history, next);
    }
    while let Some(after) = page.policy_history.next.take() {
        let next = link
            .policy_history(wire::selfreg::PolicyHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        chains::append_history_page(&mut page.policy_history, next);
    }
    Ok(page)
}

impl SelfRegScreen {
    pub(in crate::app::shell) fn deadline_time(&self, at: i64, cx: &gpui_kit::App) -> String {
        let shell_formatter = self.context.env.read(cx).formatter;
        let shell_hour_cycle = self.context.env.read(cx).hour_cycle;
        format_deadline_time(
            at,
            &self.selfreg_view.time_labels,
            self.selfreg_view.time_pattern.as_deref(),
            shell_formatter,
            shell_hour_cycle,
        )
    }
    pub(in crate::app::shell) fn deadline_label(&self, at: i64, cx: &gpui_kit::App) -> String {
        let shell_formatter = self.context.env.read(cx).formatter;

        let minutes = u64::try_from(at.saturating_sub(self.selfreg.display_at()).max(0))
            .unwrap_or(0)
            .div_ceil(60_000);
        shell_formatter.text_with(
            Msg::SelfregDeadline,
            &[
                Arg::End.with(&self.deadline_time(at, cx)),
                Arg::Minutes.with(&minutes.to_string()),
            ],
        )
    }
}

pub(super) fn format_deadline_time(
    at: i64,
    labels: &BTreeMap<i64, String>,
    pattern: Option<&str>,
    formatter: crate::format::Formatter,
    hour_cycle: Option<wire::state::HourCycle>,
) -> String {
    if let Some(label) = labels.get(&at) {
        return label.clone();
    }
    if let Some(pattern) = pattern {
        return jiff::Timestamp::from_millisecond(at)
            .map(|at| at.strftime(pattern).to_string())
            .unwrap_or_else(|_| at.to_string());
    }
    let cycle = hour_cycle;
    formatter
        .backup_timestamp(at, &jiff::tz::TimeZone::system(), cycle)
        .unwrap_or_else(|| at.to_string())
}

pub(super) use render::page_button;

impl SelfRegScreen {
    pub(in crate::app::shell) fn run_policy_effect(
        &mut self,
        effect: policies::Effect,
        cx: &mut Context<Self>,
    ) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            policies::Effect::None => {}
            policies::Effect::SendWrite(write) => self.run_selfreg_write(Write::Policy(write), cx),
            policies::Effect::Reload { close_panel, error } => {
                if close_panel {
                    self.close_policy_panel(cx);
                }
                self.open_selfreg_page(cx);
                self.selfreg.set_page_error(error);
            }
            policies::Effect::PreviewExpiry(expires_at) => {
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(
                        u64::try_from(
                            expires_at
                                .saturating_sub(crate::app::shell::pages::selfreg::view::now())
                                .max(0),
                        )
                        .unwrap_or(0),
                    ));
                self.policy_actions
                    .set_policy_expiry(Some(cx.spawn(async move |this, cx| {
                        delay.await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })));
            }
            policies::Effect::Preview(load) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                self.policy_actions
                    .set_policy_preview(Some(cx.spawn(async move |this, cx| {
                        let result = link.policy_preview_extinguish(load.request.clone()).await;
                        let _ = this.update(cx, |this, cx| {
                            if !this.selfreg.accept_policy_preview_completion(&load) {
                                return;
                            }
                            this.policy_actions.set_policy_preview(None);
                            if !this.selfreg_visible(cx) {
                                return;
                            }
                            let effect = this.selfreg.finish_policy_preview(load, result);
                            this.run_policy_effect(effect, cx);
                            cx.notify();
                        });
                    })));
            }
            policies::Effect::Evaluate(day) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                let instance = self.selfreg.instance().clone();
                cx.spawn(async move |this, cx| {
                    let result = async {
                        let mut response = link
                            .policy_evaluate(wire::selfreg::PolicyEvaluateRequest {
                                logical_day: day.clone(),
                                after: None,
                                limit: None,
                            })
                            .await?;
                        while let Some(after) = response.next.take() {
                            let next = link
                                .policy_evaluate(wire::selfreg::PolicyEvaluateRequest {
                                    logical_day: day.clone(),
                                    after: Some(after),
                                    limit: None,
                                })
                                .await?;
                            if next.version != response.version {
                                return Err(crate::request::LoadDataError::Stale);
                            }
                            response.suggestions.extend(next.suggestions);
                            response.next = next.next;
                        }
                        Ok::<_, crate::request::LoadDataError>(response)
                    }
                    .await;
                    let _ = this.update(cx, |this, cx| {
                        let visible = this.selfreg_visible(cx);
                        this.selfreg
                            .finish_policy_evaluation(&instance, result, visible);
                        if visible {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            policies::Effect::Settle(batch) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let mut version = batch.version;
                    let mut failure = None;
                    let mut completed = Vec::new();
                    for mut request in batch.requests {
                        request.expected_version = version;
                        let object = request.object.clone();
                        match link.policy_settle(request).await {
                            Ok(receipt) => {
                                version = receipt.state_version;
                                completed.push(object);
                            }
                            Err(error) => {
                                failure = Some(error);
                                break;
                            }
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        let effect = this.selfreg.finish_policy_settlement(
                            &batch.instance,
                            version,
                            completed,
                            batch.proposal,
                            failure,
                        );
                        if matches!(effect, policies::Effect::None) {
                            return;
                        }
                        this.run_policy_effect(effect, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
    pub(super) fn load_policy_rule_choices(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();
        let shell_formatter = self.context.env.read(cx).formatter;

        let Some(link) = shell_link.clone() else {
            return;
        };
        let Some(Form::Policy(form)) = self.selfreg_view.forms.form() else {
            return;
        };
        let object = form.id.clone();
        let instance = self.selfreg.instance().clone();
        let formatter = shell_formatter;
        self.selfreg.policies_mut().begin_rule_choices();
        cx.spawn(async move |this, cx| {
            let result = async {
                let tree = link.request(wire::rules::RuleSetsTreeRequest { kind: wire::rules::AuthoredRuleKind::PolicyCheck }).await?;
                let mut choices = Vec::new();
                for node in tree.nodes.into_iter().filter(|node| node.enabled) {
                    let response = link.get_rule_set(node.key, wire::rules::RuleView::Own).await?;
                    let detail = crate::model::RuleSetDetail::from_protocol(response);
                    choices.extend(policies::rule_choices(&detail, formatter));
                }
                Ok::<_, crate::request::LoadDataError>(choices)
            }.await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg.instance() != &instance || !matches!(this.selfreg_view.forms.form(), Some(Form::Policy(form)) if form.id == object) {
                    return;
                }
                this.selfreg.finish_rule_choices(result);
                cx.notify();
            });
        }).detach();
    }
}
