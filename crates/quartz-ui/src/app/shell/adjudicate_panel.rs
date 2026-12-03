mod render;
#[cfg(test)]
mod tests;
use super::{
    AppShell, Page, SelfRegScreen,
    selfreg::{self, Tab},
};
use crate::{
    format::Msg,
    model::selfreg::{
        adjudication::{self, CapField, Effect, Panel, ReviewWrite, Target},
        chains::{self, PageConnection},
    },
};
use gpui_kit::{
    AppContext as _, Context, Entity, Task, Window,
    component::input::{InputEvent, InputState, Position, TextareaState},
};
use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(super) struct AdjudicationView {
    pub state: adjudication::Adjudication,
    pub text: Option<Entity<TextareaState>>,
    pub continuous: Option<Entity<InputState>>,
    pub cumulative: Option<Entity<InputState>>,
    pub copy: Option<Entity<TextareaState>>,
    pub focus_pending: bool,
    pub expiry: Option<Task<()>>,
}
impl AdjudicationView {
    fn clear_inputs(&mut self) {
        self.expiry = None;
        self.text = None;
        self.continuous = None;
        self.cumulative = None;
        self.copy = None;
    }
}
impl SelfRegScreen {
    pub(super) fn observe_toast_feedback(
        &mut self,
        feedback: Option<wire::selfreg::ToastFeedback>,
    ) {
        self.adjudication.state.observe_toast_feedback(feedback);
    }
    pub(super) fn finish_review_target(&mut self) {
        if matches!(
            self.adjudication.state.refresh_target(&self.selfreg),
            Effect::CancelExpiry
        ) {
            self.adjudication.expiry = None;
        }
    }
    pub(super) fn close_review_state(&mut self) {
        self.adjudication.state.close();
        self.adjudication.clear_inputs();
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
            self.selfreg_screen.selfreg.abandon = Some(chains::AbandonConfirmation {
                object,
                generation,
                version,
            });
            self.open_selfreg_page(cx);
            cx.notify();
            return;
        }
        self.selfreg_screen.selfreg_view.open_review = None;
        self.selfreg_screen.adjudication.state.intent = Some(intent);
        self.sync_adjudication(window, cx);
        cx.notify();
    }
    pub(super) fn sync_adjudication(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_screen.selfreg_settings.values.is_some() && !self.selfreg_visible() {
            self.selfreg_screen.adjudication = AdjudicationView::default();
            if self.side_panel == Some(super::side_panel::SidePanel::Adjudication) {
                self.side_panel = None;
            }
            return;
        }
        if !self.selfreg_visible() {
            return;
        }
        if !self.selfreg_screen.selfreg.busy {
            if let Some(intent) = self.selfreg_screen.adjudication.state.intent.take() {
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
        if matches!(
            self.selfreg_screen.adjudication.state.panel,
            Panel::Ready(_)
        ) && self.selfreg_screen.adjudication.text.is_none()
        {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(self.formatter.text(Msg::AdjudicateTextPlaceholder))
            });
            cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let effect = this
                        .selfreg_screen
                        .adjudication
                        .state
                        .set_text(input.read(cx).value().to_string());
                    this.run_adjudication_effect(effect, cx);
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_screen.adjudication.text = Some(input);
            for continuous in [true, false] {
                let input = cx.new(|cx| InputState::new(window, cx));
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let field = if continuous {
                            CapField::Continuous
                        } else {
                            CapField::Cumulative
                        };
                        let effect = this
                            .selfreg_screen
                            .adjudication
                            .state
                            .set_cap(field, input.read(cx).value().to_string());
                        this.run_adjudication_effect(effect, cx);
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
        if self.selfreg_screen.selfreg.busy {
            return;
        }
        if self.live.is_none() {
            return;
        }
        if !self.open_side_panel(super::side_panel::SidePanel::Adjudication, cx) {
            return;
        }
        self.selfreg_screen.adjudication.clear_inputs();
        if self.page == Page::Settings {
            self.close_source_dialog(cx);
        }
        self.page = Page::SelfReg;
        self.selfreg_screen.select_selfreg_tab(Tab::Focus);
        self.cancel_details(cx);
        self.today_screen.annotation_editor.close_draft();
        self.close_policy_panel();
        self.open_selfreg_page(cx);
        self.selfreg_screen.adjudication.focus_pending = true;
        let effect = self.selfreg_screen.adjudication.state.begin_load(target);
        self.run_adjudication_effect(effect, cx);
    }
    pub(in crate::app::shell) fn preview_review_copy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self
            .selfreg_screen
            .adjudication
            .state
            .begin_copy(&self.formatter.text(Msg::AdjudicateMyNeed))
        else {
            return;
        };
        let editor = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 16));
        editor.update(cx, |state, cx| {
            let line = u32::try_from(text.bytes().filter(|byte| *byte == b'\n').count())
                .unwrap_or(u32::MAX);
            state.set_value(text, window, cx);
            state.set_cursor_position(Position::new(line, 0), window, cx);
        });
        cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selfreg_screen.adjudication.state.copy_text =
                    Some(editor.read(cx).value().to_string());
                cx.notify();
            }
        })
        .detach();
        self.selfreg_screen.adjudication.copy = Some(editor);
        cx.notify();
    }

    fn run_adjudication_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::None => {}
            Effect::CancelExpiry => self.selfreg_screen.adjudication.expiry = None,
            Effect::RefreshPreview => {
                self.selfreg_screen.adjudication.expiry = None;
                self.request_review_preview(cx);
            }
            Effect::PreviewExpiry(expires_at) => {
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(
                        u64::try_from(expires_at.saturating_sub(selfreg::now()).max(0))
                            .unwrap_or(0),
                    ));
                self.selfreg_screen.adjudication.expiry = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                }));
            }
            Effect::ReloadPage { cancel_expiry } => {
                if cancel_expiry {
                    self.selfreg_screen.adjudication.expiry = None;
                }
                self.open_selfreg_page(cx);
            }
            Effect::Load(load) => {
                let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = match load.request {
                        Some(request) => link
                            .focus_evidence(request)
                            .await
                            .map(|response| response.loaded.map(adjudication::Loaded::from)),
                        None => Ok(None),
                    };
                    let _ = this.update(cx, |this, cx| {
                        if !this.selfreg_visible() {
                            return;
                        }
                        let new_id = if matches!(&result, Ok(Some(_))) {
                            selfreg::object_uuid().map(|id| wire::selfreg::PrecedentId(id.0))
                        } else {
                            None
                        };
                        if this.selfreg_screen.adjudication.state.finish_load(
                            load.generation,
                            result,
                            new_id,
                        ) {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Effect::Preview(load) => {
                let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.focus_preview_allow(load.request.clone()).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(effect) = this
                            .selfreg_screen
                            .adjudication
                            .state
                            .finish_preview(load, result)
                        {
                            this.run_adjudication_effect(effect, cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Effect::SendWrite { generation, write } => {
                let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = match write {
                        ReviewWrite::Allow(request) => link.focus_judge_allow(request).await,
                        ReviewWrite::Fail(request) => link.focus_judge_fail(request).await,
                    };
                    let _ = this.update(cx, |this, cx| {
                        let screen = &mut this.selfreg_screen;
                        if let Some(effect) = screen.adjudication.state.finish_write(
                            &mut screen.selfreg,
                            generation,
                            result,
                        ) {
                            this.run_adjudication_effect(effect, cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn request_review_preview(&mut self, cx: &mut Context<Self>) {
        if self.live.is_none() {
            return;
        }
        let effect = self
            .selfreg_screen
            .adjudication
            .state
            .begin_preview(selfreg::now());
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn select_review_scope(
        &mut self,
        scope: wire::selfreg::PrecedentScope,
        cx: &mut Context<Self>,
    ) {
        let effect = self.selfreg_screen.adjudication.state.select_scope(scope);
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn toggle_review_machine(&mut self, cx: &mut Context<Self>) {
        let effect = self.selfreg_screen.adjudication.state.toggle_machine();
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn submit_review(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(uuid) = selfreg::request_uuid() else {
            return;
        };
        let connection = if self.live.is_some() {
            PageConnection::Available
        } else {
            PageConnection::Unavailable
        };
        let screen = &mut self.selfreg_screen;
        let effect = screen.adjudication.state.begin_submit(
            &mut screen.selfreg,
            uuid,
            selfreg::now(),
            connection,
        );
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }
}
