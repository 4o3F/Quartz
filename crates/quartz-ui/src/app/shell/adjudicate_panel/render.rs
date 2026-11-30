use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, SkeletonTone, Widgets},
    },
    format::Arg,
    layout::PanelPlacement,
};
use evidence::Source;
use gpui_kit::{
    ClipboardItem, Div, InteractiveElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _,
    component::{
        input::{Editor, Input},
        radio::Radio,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
impl<F> AppShell<F> {
    pub(in crate::app::shell) fn adjudication_open(&self) -> bool {
        !matches!(self.adjudication.panel, Panel::Closed)
    }
}
impl AppShell {
    pub(in crate::app::shell) fn render_adjudicate_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let space = &ui.metrics.space;
        let mut body = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(space.m)
            .p(space.l);
        match &self.adjudication.panel {
            Panel::Closed => {}
            Panel::Loading => {
                body = body.child(self.formatter.text(Msg::AdjudicateLoading));
                for _ in 0..3 {
                    body = body.child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(48.)));
                }
            }
            Panel::Handled => body = body.child(self.formatter.text(Msg::AdjudicateHandled)),
            Panel::Failed => {
                body = body
                    .child(self.formatter.text(Msg::AdjudicateLoadFailed))
                    .child(
                        ui.button(
                            "retry-adjudication",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregRetry)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(target) = this.adjudication.target.clone() {
                                this.load_adjudication(target, cx);
                                cx.notify();
                            }
                        })),
                    );
            }
            Panel::Ready(ready) => {
                let busy = ready.model.submission == Submission::Submitting;
                let name = match &ready.definition {
                    wire::FocusDefinitionView::Chain { definition } => definition.name.clone(),
                    wire::FocusDefinitionView::Reservation { definition } => format!(
                        "{} · {}",
                        self.formatter.text(Msg::SelfregReservationConfig),
                        definition.target_chain
                    ),
                };
                body = body
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .whitespace_normal()
                            .child(name),
                    )
                    .child(self.formatter.text_with(
                        Msg::AdjudicateChainPosition,
                        &[
                            Arg::Value.with(&ready.target.generation.0.to_string()),
                            Arg::Count.with(&ready.node_number.to_string()),
                        ],
                    ));
                let source = match &ready.evidence.source {
                    Source::User => self.formatter.text(Msg::SelfregSourceUser),
                    Source::Monitor => self.formatter.text(Msg::SelfregSourceMonitor),
                    Source::External(name) => format!(
                        "{}{}",
                        self.formatter.text(Msg::SelfregSourceExternal),
                        name.as_ref()
                            .map(|name| format!(" · {name}"))
                            .unwrap_or_default()
                    ),
                };
                body = body.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(source),
                );
                if let Some(app) = &ready.evidence.application {
                    body = body.child(div().whitespace_normal().child(app.clone()));
                }
                if let Some(domain) = &ready.evidence.domain {
                    body = body.child(div().whitespace_normal().child(domain.clone()));
                }
                body = body.child(
                    self.formatter
                        .detail_duration(std::time::Duration::from_millis(
                            ready.evidence.duration_ms,
                        )),
                );
                if ready.evidence.deleted {
                    body = body.child(self.formatter.text(Msg::AdjudicateEvidenceDeleted));
                } else if ready.evidence.incomplete {
                    body = body.child(self.formatter.text(Msg::AdjudicateEvidenceIncomplete));
                }
                if let Some(copy) = &self.adjudication.copy {
                    body = body
                        .child(self.formatter.text(Msg::AdjudicateCopyPreview))
                        .child(
                            Editor::new(copy)
                                .ramp(ui, Ramp::Body)
                                .font(ui.mono_font())
                                .h(px(240.))
                                .w_full()
                                .min_w(px(0.)),
                        )
                        .child(
                            ui.button(
                                "confirm-copy-adjudication",
                                Density::Compact,
                                ButtonContent::Label(self.formatter.text(Msg::AdjudicateCopy)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(text) = &this.adjudication.copy_text {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                }
                            })),
                        )
                        .child(
                            ui.button(
                                "return-from-copy",
                                Density::Compact,
                                ButtonContent::Label(self.formatter.text(Msg::AdjudicateBack)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.adjudication.copy = None;
                                this.adjudication.copy_text = None;
                                cx.notify();
                            })),
                        );
                } else {
                    body = body.child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .child(self.formatter.text(Msg::AdjudicateTextTitle)),
                    );
                    for (index, precedent) in ready.precedents.iter().enumerate() {
                        let id = precedent.id.clone();
                        let selected = matches!(ready.model.precedent(),PrecedentDraft::Existing {id:selected} if selected==&id);
                        body = body.child(
                            Radio::new(("adjudicate-precedent", index))
                                .label(self.formatter.text_with(
                                    Msg::AdjudicateReuse,
                                    &[
                                        Arg::Name.with(&precedent.text),
                                        Arg::Count.with(&precedent.reuse_count.to_string()),
                                    ],
                                ))
                                .checked(selected)
                                .disabled(busy)
                                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                    if *checked
                                        && let Panel::Ready(ready) = &mut this.adjudication.panel
                                        && let Some(precedent) =
                                            ready.precedents.iter().find(|p| p.id == id)
                                    {
                                        ready.model.reuse(precedent);
                                        ready.machine = false;
                                        this.adjudication.expiry = None;
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    let is_new = matches!(ready.model.precedent(), PrecedentDraft::New { .. });
                    body = body.child(
                        Radio::new("adjudicate-new-text")
                            .label(self.formatter.text(Msg::AdjudicateNewText))
                            .checked(is_new)
                            .disabled(busy)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                if *checked
                                    && let Panel::Ready(ready) = &mut this.adjudication.panel
                                {
                                    ready
                                        .model
                                        .write_new(ready.new_id.clone(), ready.new_text.clone());
                                    ready.machine = false;
                                    this.adjudication.expiry = None;
                                    cx.notify();
                                }
                            })),
                    );
                    if let Some(input) = &self.adjudication.text {
                        body = body.child(
                            Input::new(input)
                                .disabled(busy || !is_new)
                                .ramp(ui, Ramp::Body)
                                .w_full()
                                .min_w(px(0.)),
                        );
                    }
                    if is_new {
                        let has_fields = ready.model.scopes().next().is_some();
                        let toggle = if has_fields && !busy {
                            ui.button(
                                "adjudicate-machine",
                                Density::Compact,
                                ButtonContent::Label(self.formatter.text(Msg::AdjudicateMachine)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_review_machine(cx)))
                        } else {
                            ui.disabled_button(
                                "adjudicate-machine",
                                Density::Compact,
                                ButtonContent::Label(self.formatter.text(Msg::AdjudicateMachine)),
                            )
                        };
                        body = body.child(toggle);
                        if ready.evidence.fields.title.is_none() {
                            body = body.child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_secondary)
                                    .child(self.formatter.text(Msg::AdjudicateNoTitle)),
                            );
                        }
                        if ready.machine {
                            for (index, scope) in ready.model.scopes().enumerate() {
                                body = body.child(
                                    Radio::new(("adjudicate-scope", index))
                                        .label(self.formatter.text(scope_msg(scope)))
                                        .checked(scope == ready.model.scope())
                                        .disabled(busy)
                                        .on_change(cx.listener(
                                            move |this, checked: &bool, _, cx| {
                                                if *checked {
                                                    this.select_review_scope(scope, cx);
                                                }
                                            },
                                        )),
                                );
                            }
                            for (label, input) in [
                                (
                                    Msg::AdjudicateContinuous,
                                    self.adjudication.continuous.as_ref(),
                                ),
                                (
                                    Msg::AdjudicateCumulative,
                                    self.adjudication.cumulative.as_ref(),
                                ),
                            ] {
                                body = body.child(self.formatter.text(label));
                                if let Some(input) = input {
                                    body = body.child(
                                        Input::new(input)
                                            .disabled(busy)
                                            .ramp(ui, Ramp::Body)
                                            .w_full()
                                            .min_w(px(0.)),
                                    );
                                }
                            }
                            if ready.invalid_caps() {
                                body = body.child(self.formatter.text(Msg::AdjudicateCapsInvalid));
                            }
                            body = body.child(self.review_preview(ui, ready, cx));
                        }
                    }
                    body = body.child(
                        ui.button(
                            "adjudicate-copy-preview",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::AdjudicateCopyContext)),
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.preview_review_copy(window, cx)),
                        ),
                    );
                }
                if busy {
                    body = body.child(self.formatter.text(Msg::AdjudicateSubmitting));
                }
            }
        }
        if let Some(error) = &self.adjudication.error {
            body = body
                .child(self.formatter.text(Msg::AdjudicateOperationFailed))
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .child(error.code().to_string()),
                );
        }
        let mut footer = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .p(space.m)
            .gap(space.s)
            .border_t_1()
            .border_color(ui.palette.stroke_divider);
        if let Panel::Ready(ready) = &self.adjudication.panel {
            footer = footer.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::AdjudicateFailExplanation)),
            );
            let allow = ButtonContent::Label(self.formatter.text(Msg::AdjudicateAllow));
            let fail = ButtonContent::Label(self.formatter.text(Msg::AdjudicateFail));
            let allow = if self.selfreg_write_ready() && ready.can_allow(selfreg::now()) {
                ui.button("adjudicate-allow", Density::Standard, allow)
                    .on_click(cx.listener(|this, _, _, cx| this.allow_review(cx)))
            } else {
                ui.disabled_button("adjudicate-allow", Density::Standard, allow)
            };
            let fail =
                if self.selfreg_write_ready() && ready.model.submission == Submission::Editing {
                    ui.button("adjudicate-fail", Density::Standard, fail)
                        .on_click(cx.listener(|this, _, _, cx| this.fail_review(cx)))
                } else {
                    ui.disabled_button("adjudicate-fail", Density::Standard, fail)
                };
            footer = footer.child(
                div()
                    .flex()
                    .gap(space.s)
                    .min_w(px(0.))
                    .child(allow)
                    .child(fail),
            );
        }
        let header = div()
            .flex()
            .items_start()
            .gap(space.s)
            .min_w(px(0.))
            .p(space.m)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::AdjudicateTitle)),
            )
            .child(
                ui.button(
                    "adjudicate-close",
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregClose)),
                )
                .on_click(cx.listener(|this, _, window, cx| this.close_review(window, cx))),
            );
        div()
            .id("adjudicate-panel")
            .flex()
            .flex_col()
            .min_w(px(0.))
            .flex_shrink_0()
            .w(ui.metrics.layout.panel_width)
            .h_full()
            .bg(ui.palette.fill_layer)
            .border_l_1()
            .border_color(ui.palette.stroke_divider)
            .when(placement == PanelPlacement::Overlay, |panel| {
                panel.shadow(ui.shadows(&ui.metrics.shadow.overlay))
            })
            .track_focus(&self.panel_focus)
            .child(header)
            .child(
                div()
                    .id("adjudicate-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .min_w(px(0.))
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(body),
            )
            .child(footer)
    }
    fn review_preview(&self, ui: &Widgets<'_>, ready: &Ready, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let mut view = div().flex().flex_col().min_w(px(0.)).gap(space.s);
        view = view.child(
            ui.button(
                "adjudicate-preview",
                Density::Compact,
                ButtonContent::Label(self.formatter.text(Msg::AdjudicatePreview)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.request_review_preview(cx))),
        );
        if ready.previewing {
            return view
                .child(self.formatter.text(Msg::AdjudicatePreviewLoading))
                .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(48.)));
        }
        if let Some(preview) = ready.model.preview() {
            if !ready.model.can_save(selfreg::now()) {
                view = view.child(self.formatter.text(Msg::AdjudicatePreviewExpired));
            }
            view = view.child(
                self.formatter.text_with(
                    Msg::AdjudicatePreviewSummary,
                    &[
                        Arg::Count.with(&preview.matched_segments.to_string()),
                        Arg::Duration.with(&self.formatter.detail_duration(
                            std::time::Duration::from_millis(preview.matched_duration_ms),
                        )),
                    ],
                ),
            );
            view = view.child(
                self.formatter.text_with(
                    Msg::AdjudicatePreviewCapped,
                    &[Arg::Duration.with(&self.formatter.detail_duration(
                        std::time::Duration::from_millis(preview.capped_duration_ms),
                    ))],
                ),
            );
            for (index, entity) in preview
                .application_summaries
                .iter()
                .chain(&preview.domain_summaries)
                .enumerate()
            {
                let mut line = div()
                    .id(("adjudicate-preview-entity", index))
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .p(space.s)
                    .border_1()
                    .border_color(ui.palette.stroke_card)
                    .child(div().whitespace_normal().child(entity.name.clone()))
                    .child(
                        self.formatter
                            .detail_duration(std::time::Duration::from_millis(entity.duration_ms)),
                    );
                if !entity.explicitly_mentioned {
                    line = line
                        .border_color(ui.palette.accent_fill)
                        .child(self.formatter.text(Msg::AdjudicateUnmentioned));
                }
                view = view.child(line);
            }
            if preview.application_summaries.is_empty() && preview.domain_summaries.is_empty() {
                for entity in preview.applications.iter().chain(&preview.domains) {
                    view = view.child(div().whitespace_normal().child(entity.clone()));
                }
            }
            if preview.missing_facts > 0 || preview.truncated {
                view = view.child(self.formatter.text(Msg::AdjudicateEvidenceIncomplete));
            }
        } else {
            view = view.child(self.formatter.text(Msg::AdjudicatePreviewRequired));
        }
        view
    }
}
fn scope_msg(scope: wire::PrecedentScope) -> Msg {
    match scope {
        wire::PrecedentScope::Title => Msg::AdjudicateScopeTitle,
        wire::PrecedentScope::Document => Msg::AdjudicateScopeDocument,
        wire::PrecedentScope::Website => Msg::AdjudicateScopeWebsite,
        wire::PrecedentScope::Application => Msg::AdjudicateScopeApplication,
        wire::PrecedentScope::Category => Msg::AdjudicateScopeCategory,
        wire::PrecedentScope::TextOnly => Msg::AdjudicateNewText,
    }
}
