mod render;
use crate::{
    app::shell::pages::selfreg::{SelfRegScreen, view::Tab},
    format::Msg,
    model::selfreg::{
        adjudication::{self, CapField, Effect, Panel, ReviewWrite, Target},
        chains::PageConnection,
    },
};
use gpui_kit::{
    AppContext as _, Context, Entity, Task, Window,
    component::input::{InputEvent, InputState, Position, TextareaState},
};
use quartz_schema as wire;

#[derive(Debug, Default)]
pub(in crate::app::shell) struct AdjudicationView {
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
    pub(in crate::app::shell) fn observe_toast_feedback(
        &mut self,
        feedback: Option<wire::selfreg::ToastFeedback>,
    ) {
        self.adjudication.state.observe_toast_feedback(feedback);
    }
    pub(in crate::app::shell) fn finish_review_target(&mut self) {
        if matches!(
            self.adjudication.state.refresh_target(&self.selfreg),
            Effect::CancelExpiry
        ) {
            self.adjudication.expiry = None;
        }
    }
    pub(in crate::app::shell) fn close_review_state(&mut self) {
        self.adjudication.state.close();
        self.adjudication.clear_inputs();
    }
}
impl SelfRegScreen {
    pub(in crate::app::shell) fn sync_adjudication(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_enabled = self.context.env.read(cx).enabled;
        let shell_panel = self.context.nav.read(cx).panel;
        let shell_formatter = self.context.env.read(cx).formatter;

        if shell_enabled.is_some() && !self.selfreg_visible(cx) {
            self.adjudication = AdjudicationView::default();
            if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Adjudication) {
                self.set_panel(None, cx);
            }
            return;
        }
        if !self.selfreg_visible(cx) {
            return;
        }
        if !self.selfreg.busy() {
            if let Some(intent) = self.adjudication.state.intent.take() {
                self.load_adjudication(Target::Link(intent), cx);
            }
            if let Some(target) = self.selfreg_view.open_review.take() {
                self.load_adjudication(Target::Local(target), cx);
            }
        }
        if shell_panel == Some(crate::app::shell::side_panel::SidePanel::Adjudication)
            && self.adjudication.focus_pending
        {
            window.focus(&self.panel_focus, cx);
            self.adjudication.focus_pending = false;
        }
        if matches!(self.adjudication.state.panel, Panel::Ready(_))
            && self.adjudication.text.is_none()
        {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 8)
                    .placeholder(shell_formatter.text(Msg::AdjudicateTextPlaceholder))
            });
            cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let effect = this
                        .adjudication
                        .state
                        .set_text(input.read(cx).value().to_string());
                    this.run_adjudication_effect(effect, cx);
                    cx.notify();
                }
            })
            .detach();
            self.adjudication.text = Some(input);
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
                            .adjudication
                            .state
                            .set_cap(field, input.read(cx).value().to_string());
                        this.run_adjudication_effect(effect, cx);
                        cx.notify();
                    }
                })
                .detach();
                if continuous {
                    self.adjudication.continuous = Some(input);
                } else {
                    self.adjudication.cumulative = Some(input);
                }
            }
        }
    }
    fn load_adjudication(&mut self, target: Target, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        if !self.selfreg.busy() && shell_link.is_some() {
            cx.emit(crate::app::shell::pages::selfreg::host::SelfRegEvent::Review(target));
        }
    }
    pub(in crate::app::shell) fn begin_adjudication(
        &mut self,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        self.adjudication.clear_inputs();
        self.select_selfreg_tab(Tab::Focus);
        self.close_policy_panel(cx);
        self.open_selfreg_page(cx);
        self.adjudication.focus_pending = true;
        let effect = self.adjudication.state.begin_load(target);
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn preview_review_copy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let Some(text) = self
            .adjudication
            .state
            .begin_copy(&shell_formatter.text(Msg::AdjudicateMyNeed))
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
                this.adjudication.state.copy_text = Some(editor.read(cx).value().to_string());
                cx.notify();
            }
        })
        .detach();
        self.adjudication.copy = Some(editor);
        cx.notify();
    }

    fn run_adjudication_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        match effect {
            Effect::None => {}
            Effect::CancelExpiry => self.adjudication.expiry = None,
            Effect::RefreshPreview => {
                self.adjudication.expiry = None;
                self.request_review_preview(cx);
            }
            Effect::PreviewExpiry(expires_at) => {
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
                self.adjudication.expiry = Some(cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                }));
            }
            Effect::ReloadPage { cancel_expiry } => {
                if cancel_expiry {
                    self.adjudication.expiry = None;
                }
                self.open_selfreg_page(cx);
            }
            Effect::Load(load) => {
                let Some(link) = shell_link.clone() else {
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
                        if !this.selfreg_visible(cx) {
                            return;
                        }
                        let new_id = if matches!(&result, Ok(Some(_))) {
                            crate::app::shell::pages::selfreg::view::object_uuid()
                                .map(|id| wire::selfreg::PrecedentId(id.0))
                        } else {
                            None
                        };
                        if this
                            .adjudication
                            .state
                            .finish_load(load.generation, result, new_id)
                        {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Effect::Preview(load) => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.focus_preview_allow(load.request.clone()).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(effect) = this.adjudication.state.finish_preview(load, result) {
                            this.run_adjudication_effect(effect, cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Effect::SendWrite { generation, write } => {
                let Some(link) = shell_link.clone() else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = match write {
                        ReviewWrite::Allow(request) => link.focus_judge_allow(request).await,
                        ReviewWrite::Fail(request) => link.focus_judge_fail(request).await,
                    };
                    let _ = this.update(cx, |this, cx| {
                        if let Some(effect) = this.adjudication.state.finish_write(
                            &mut this.selfreg,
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
        let shell_link = self.context.env.read(cx).link.clone();

        if shell_link.is_none() {
            return;
        }
        let effect = self
            .adjudication
            .state
            .begin_preview(crate::app::shell::pages::selfreg::view::now());
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn select_review_scope(
        &mut self,
        scope: wire::selfreg::PrecedentScope,
        cx: &mut Context<Self>,
    ) {
        let effect = self.adjudication.state.select_scope(scope);
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn toggle_review_machine(&mut self, cx: &mut Context<Self>) {
        let effect = self.adjudication.state.toggle_machine();
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }

    fn submit_review(&mut self, cx: &mut Context<Self>) {
        let shell_link = self.context.env.read(cx).link.clone();

        if !self.selfreg_write_ready(cx) {
            return;
        }
        let Some(uuid) = crate::app::shell::pages::selfreg::view::request_uuid() else {
            return;
        };
        let connection = if shell_link.is_some() {
            PageConnection::Available
        } else {
            PageConnection::Unavailable
        };
        let effect = self.adjudication.state.begin_submit(
            &mut self.selfreg,
            uuid,
            crate::app::shell::pages::selfreg::view::now(),
            connection,
        );
        self.run_adjudication_effect(effect, cx);
        cx.notify();
    }
}
