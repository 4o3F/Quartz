use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ButtonStyle, ControlState, HeaderOptions, InfoBarOptions, InfoBarStyle,
            RampExt as _, RingSize, RingTone, SkeletonTone, Widgets,
        },
    },
    format::Arg,
    layout::PanelPlacement,
};
use evidence::Source;
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful,
    Styled as _,
    component::input::{Input, Textarea},
    div, px,
};

impl AppShell {
    pub(in crate::app::shell) fn render_adjudicate_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let space = &ui.metrics.space;
        let mut body = div().flex().flex_col().min_w(px(0.)).gap(space.xl);
        let mut footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .w_full()
            .gap(space.s);
        let mut title = self.formatter.text(Msg::AdjudicateRuling);
        let mut subtitle;
        if let Panel::Ready(ready) = &self.selfreg_screen.adjudication.panel {
            let busy = ready.model.submission == Submission::Submitting;
            let name = match &ready.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition } => definition.name.clone(),
                wire::selfreg::FocusDefinitionView::Reservation { .. } => {
                    self.formatter.text(Msg::SelfregReservationConfig)
                }
            };
            title = format!("{title} · {name}");
            subtitle = self.formatter.text_with(
                Msg::AdjudicateChainPosition,
                &[
                    Arg::Value.with(&ready.target.generation.0.to_string()),
                    Arg::Count.with(&ready.node_number.to_string()),
                ],
            );
            let source = match &ready.evidence.source {
                Source::Monitor => self.formatter.text(Msg::SelfregSourceMonitor),
                Source::User => self.formatter.text(Msg::SelfregSourceUser),
                Source::External(name) => format!(
                    "{} · {}",
                    self.formatter.text(Msg::SelfregSourceExternal),
                    name.as_deref().unwrap_or_default()
                ),
            };
            subtitle.push_str(&format!(
                " · {} · {source}",
                self.selfreg_screen
                    .selfreg
                    .chains
                    .iter()
                    .flat_map(|s| &s.pending)
                    .find(|p| p.target.event_id == ready.target.event_id)
                    .map(|p| self.deadline_time(p.at))
                    .unwrap_or_default()
            ));
            if let Some(error) = &self.selfreg_screen.adjudication.error {
                body = body.child(
                    if error.code()
                        == crate::link::LoadDataErrorCode::Protocol(
                            wire::ErrorKind::SelfregPreviewStale,
                        )
                    {
                        self.ruling_notice(
                            ui,
                            InfoBarStyle::Caution,
                            None,
                            self.formatter.text(Msg::AdjudicatePreviewExpired),
                        )
                    } else {
                        self.ruling_notice(
                            ui,
                            InfoBarStyle::Critical,
                            Some(self.formatter.text(Msg::AdjudicateOperationFailed)),
                            self.formatter.text(Msg::AdjudicateCheckRetry),
                        )
                    },
                );
            }
            let summary = if let Some(summary) = ready
                .summary
                .as_ref()
                .and_then(|summary| self.formatter.focus_event_summary(&name, summary))
            {
                summary
            } else {
                format!(
                    "{} · {} · {}",
                    name,
                    ready.evidence.domain.as_deref().unwrap_or_default(),
                    self.formatter
                        .detail_duration(std::time::Duration::from_millis(
                            ready.evidence.duration_ms
                        ))
                )
            };
            body = body.child(
                self.ruling_step(ui, 1, self.formatter.text(Msg::AdjudicateWhatHappened))
                    .child(summary),
            );
            let mut evidence =
                self.ruling_step(ui, 2, self.formatter.text(Msg::AdjudicateEvidence));
            if ready.evidence_loading {
                evidence = evidence
                    .child(
                        div()
                            .flex()
                            .gap(space.s)
                            .child(ui.ring(RingSize::Small, RingTone::Accent))
                            .child(self.formatter.text(Msg::AdjudicateEvidenceLoading)),
                    )
                    .child(ui.skeleton(px(220.), px(14.)))
                    .child(ui.skeleton(px(160.), px(14.)));
            } else if ready.evidence.deleted {
                evidence = evidence.child(self.ruling_notice(
                    ui,
                    InfoBarStyle::Neutral,
                    None,
                    self.formatter.text(Msg::AdjudicateEvidenceDeleted),
                ));
            } else {
                if ready.evidence.incomplete {
                    evidence = evidence.child(self.ruling_notice(
                        ui,
                        InfoBarStyle::Caution,
                        None,
                        self.formatter.text(Msg::AdjudicateEvidencePartial),
                    ));
                }
                let mut well = self.focus_well(ui);
                for (label, value) in [
                    (
                        self.formatter.text(Msg::AdjudicateApplication),
                        ready.evidence.application.clone().unwrap_or_default(),
                    ),
                    (
                        self.formatter.text(Msg::AdjudicateEvidenceTitle),
                        ready.evidence.fields.title.clone().unwrap_or_else(|| {
                            self.formatter.text(Msg::AdjudicateTitleUnavailable)
                        }),
                    ),
                    (
                        self.formatter.text(Msg::AdjudicateDomain),
                        ready.evidence.domain.clone().unwrap_or_default(),
                    ),
                    (
                        self.formatter
                            .text(Msg::TodayAnnotationsEditorCategoryLabel),
                        if self.selfreg_screen.selfreg_view.is_focus_preview() {
                            self.formatter.text(Msg::CategoryEntertainment)
                        } else {
                            ready
                                .evidence
                                .fields
                                .category
                                .as_ref()
                                .map(|id| {
                                    self.rules_screen
                                        .rules
                                        .categories()
                                        .and_then(|catalog| catalog.find(id))
                                        .map(|item| {
                                            self.formatter.category_name(&item.display_name)
                                        })
                                        .unwrap_or_else(|| id.to_string())
                                })
                                .unwrap_or_default()
                        },
                    ),
                    (
                        self.formatter.text(Msg::AdjudicateDuration),
                        self.formatter
                            .detail_duration(std::time::Duration::from_millis(
                                ready.evidence.duration_ms,
                            )),
                    ),
                ] {
                    let value = if label
                        == self
                            .formatter
                            .text(Msg::TodayAnnotationsEditorCategoryLabel)
                    {
                        let color = if self.selfreg_screen.selfreg_view.is_focus_preview() {
                            crate::model::BuiltinCategory::Entertainment.color()
                        } else {
                            ready
                                .evidence
                                .fields
                                .category
                                .as_ref()
                                .and_then(|uuid| {
                                    self.rules_screen
                                        .rules
                                        .categories()
                                        .and_then(|catalog| catalog.find(uuid))
                                })
                                .map_or(crate::model::CategoryColor::Neutral, |item| item.color)
                        };
                        ui.category_chip(color, value).into_any_element()
                    } else {
                        div().w_full().min_w(px(0.)).child(value).into_any_element()
                    };
                    well = well.child(
                        div()
                            .flex()
                            .gap(space.s)
                            .child(
                                div()
                                    .w(px(76.))
                                    .flex_shrink_0()
                                    .text_color(ui.palette.text_secondary)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .child(value),
                            ),
                    );
                }
                evidence = evidence.child(well);
            }
            body = body.child(evidence);
            body = body.child(self.render_ruling_choices(ui, ready, cx));
            if ready.outcome == Some(true) {
                let mut precedent_section =
                    self.ruling_step(ui, 4, self.formatter.text(Msg::AdjudicatePrecedent));
                for (index, precedent) in ready.precedents.iter().enumerate() {
                    let id = precedent.id.clone();
                    let selected = matches!(ready.model.precedent(),PrecedentDraft::Existing {id:selected} if selected==&id);
                    precedent_section = precedent_section.child(
                        ui.radio(
                            ("adjudicate-precedent", index),
                            crate::app::widgets::ChoiceOptions {
                                on: selected,
                                state: if busy {
                                    ControlState::Disabled
                                } else {
                                    ControlState::Rest
                                },
                                label: Some(&precedent.text),
                                description: Some(&self.formatter.text_with(
                                    Msg::FocusReuseCount,
                                    &[Arg::Count.with(&precedent.reuse_count.to_string())],
                                )),
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel
                                && let Some(precedent) =
                                    ready.precedents.iter().find(|p| p.id == id)
                            {
                                ready.model.reuse(precedent);
                                ready.machine = false;
                                this.selfreg_screen.adjudication.expiry = None;
                                cx.notify();
                            }
                        })),
                    );
                }
                let is_new = matches!(ready.model.precedent(), PrecedentDraft::New { .. });
                precedent_section = precedent_section.child(
                    ui.radio(
                        "adjudicate-new-text",
                        crate::app::widgets::ChoiceOptions {
                            on: is_new,
                            state: if busy {
                                ControlState::Disabled
                            } else {
                                ControlState::Rest
                            },
                            label: Some(&self.formatter.text(Msg::FocusNewOne)),
                            description: None,
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel {
                            ready
                                .model
                                .write_new(ready.new_id.clone(), ready.new_text.clone());
                            ready.machine = false;
                            this.selfreg_screen.adjudication.expiry = None;
                            cx.notify();
                        }
                    })),
                );
                if let Some(input) = &self.selfreg_screen.adjudication.text {
                    precedent_section = precedent_section.child(
                        ui.text_area(
                            "ruling-precedent-text",
                            crate::app::widgets::InputOptions {
                                active: !ready.machine,
                                state: if busy || !is_new {
                                    ControlState::Disabled
                                } else {
                                    ControlState::Rest
                                },
                                ..Default::default()
                            },
                            Some(2),
                            Textarea::new(input)
                                .appearance(false)
                                .bordered(false)
                                .p_0()
                                .disabled(busy || !is_new)
                                .ramp(ui, Ramp::Body)
                                .h(ui.line_height(Ramp::Body) * 2.)
                                .w_full()
                                .min_w(px(0.)),
                            Some(&format!("{} / 2000", ready.new_text.chars().count())),
                        ),
                    );
                }
                if is_new {
                    let has_fields = ready.model.scopes().next().is_some();
                    let toggle = ui
                        .check(
                            "adjudicate-machine",
                            crate::app::widgets::ChoiceOptions {
                                on: ready.machine,
                                state: if has_fields && !busy {
                                    ControlState::Rest
                                } else {
                                    ControlState::Disabled
                                },
                                label: Some(&self.formatter.text(Msg::AdjudicateMachine)),
                                description: Some(&self.formatter.text(Msg::FocusAutoAllow)),
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_review_machine(cx)));
                    precedent_section = precedent_section.child(toggle);
                    if ready.evidence.fields.title.is_none() {
                        precedent_section = precedent_section.child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(self.formatter.text(Msg::AdjudicateNoTitle)),
                        );
                    }
                    if ready.machine {
                        for (index, scope) in ready.model.scopes().enumerate() {
                            let description = match scope {
                                wire::selfreg::PrecedentScope::Title => {
                                    ready.evidence.fields.title.as_deref().unwrap_or_default()
                                }
                                wire::selfreg::PrecedentScope::Document => ready
                                    .evidence
                                    .fields
                                    .document
                                    .as_deref()
                                    .unwrap_or_default(),
                                wire::selfreg::PrecedentScope::Website => {
                                    ready.evidence.domain.as_deref().unwrap_or_default()
                                }
                                wire::selfreg::PrecedentScope::Application => {
                                    ready.evidence.application.as_deref().unwrap_or_default()
                                }
                                wire::selfreg::PrecedentScope::Category => "",
                                wire::selfreg::PrecedentScope::TextOnly => "",
                            };
                            precedent_section = precedent_section.child(
                                ui.radio(
                                    ("adjudicate-scope", index),
                                    crate::app::widgets::ChoiceOptions {
                                        on: scope == ready.model.scope(),
                                        label: Some(&self.formatter.text(scope_msg(scope))),
                                        description: Some(description),
                                        state: if busy {
                                            ControlState::Disabled
                                        } else {
                                            ControlState::Rest
                                        },
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.select_review_scope(scope, cx),
                                )),
                            );
                        }
                        for (label, input) in [
                            (
                                Msg::AdjudicateContinuous,
                                self.selfreg_screen.adjudication.continuous.as_ref(),
                            ),
                            (
                                Msg::AdjudicateCumulative,
                                self.selfreg_screen.adjudication.cumulative.as_ref(),
                            ),
                        ] {
                            precedent_section = precedent_section.child(self.formatter.text(label));
                            if let Some(input) = input {
                                precedent_section = precedent_section.child(
                                    Input::new(input)
                                        .disabled(busy)
                                        .ramp(ui, Ramp::Body)
                                        .w_full()
                                        .min_w(px(0.)),
                                );
                            }
                        }
                        if ready.invalid_caps() {
                            precedent_section = precedent_section
                                .child(self.formatter.text(Msg::AdjudicateCapsInvalid));
                        }
                        precedent_section =
                            precedent_section.child(self.review_preview(ui, ready, cx));
                    }
                }

                body = body.child(precedent_section);
            }
            footer = footer
                .child(
                    ui.subtle_button(
                        "adjudicate-copy-preview",
                        Density::Compact,
                        ButtonContent::IconLabel(
                            gpui_kit::assets::IconName::Copy,
                            self.formatter.text(Msg::AdjudicateCopySummary),
                        ),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.preview_review_copy(window, cx)),
                    ),
                )
                .child(div().flex_1());
            let label = if busy {
                self.formatter.text(Msg::AdjudicateSavingRuling)
            } else {
                match ready.outcome {
                    Some(true) => self.formatter.text(Msg::AdjudicateSaveAllow),
                    Some(false) => self.formatter.text(Msg::AdjudicateConfirmFail),
                    None => self.formatter.text(Msg::AdjudicateChooseOutcome),
                }
            };
            let enabled = self.selfreg_write_ready()
                && !busy
                && match ready.outcome {
                    Some(true) => ready.can_allow(selfreg::now()),
                    Some(false) => true,
                    None => false,
                };
            let primary = if busy {
                ui.loading_button("save-ruling", Density::Standard, label, ButtonStyle::Accent)
            } else {
                ui.button_in_state(
                    "save-ruling",
                    Density::Standard,
                    ButtonContent::Label(label),
                    ButtonStyle::Accent,
                    if enabled {
                        ControlState::Rest
                    } else {
                        ControlState::Disabled
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Panel::Ready(ready) = &this.selfreg_screen.adjudication.panel {
                        if ready.outcome == Some(true) {
                            this.allow_review(cx);
                        } else if ready.outcome == Some(false) {
                            this.fail_review(cx);
                        }
                    }
                }))
            };
            footer = footer.child(primary);
        } else {
            let failed = matches!(self.selfreg_screen.adjudication.panel, Panel::Failed);
            subtitle = self
                .selfreg_screen
                .selfreg
                .chains
                .iter()
                .find_map(|s| match &s.definition {
                    wire::selfreg::FocusDefinitionView::Chain { definition } => {
                        Some(definition.name.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            if matches!(self.selfreg_screen.adjudication.panel, Panel::Loading) {
                body = body
                    .child(
                        div()
                            .flex()
                            .gap(space.s)
                            .child(ui.ring(RingSize::Small, RingTone::Accent))
                            .child(self.formatter.text(Msg::AdjudicateEvidenceLoading)),
                    )
                    .child(ui.skeleton(px(220.), px(14.)))
                    .child(ui.skeleton(px(160.), px(14.)));
            } else {
                body = body.child(self.ruling_notice(
                    ui,
                    if failed {
                        InfoBarStyle::Critical
                    } else {
                        InfoBarStyle::Neutral
                    },
                    Some(if failed {
                        self.formatter.text(Msg::AdjudicateItemLoadFailed)
                    } else {
                        self.formatter.text(Msg::AdjudicateNothingToRule)
                    }),
                    if failed {
                        self.formatter.text(Msg::SettingsLoadFailedMessage)
                    } else {
                        self.formatter.text(Msg::AdjudicateAlreadyHandled)
                    },
                ));
            }
            footer = footer.child(div().flex_1()).child(
                ui.button(
                    "ruling-close-footer",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregClose)),
                )
                .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx))),
            );
            if failed {
                footer = footer.child(
                    ui.accent_button(
                        "retry-adjudication",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregRetry)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(target) = this.selfreg_screen.adjudication.target.clone() {
                            this.load_adjudication(target, cx);
                        }
                    })),
                );
            }
        }
        let header = ui.panel_head(
            HeaderOptions {
                title: &title,
                description: Some(&subtitle),
                meta: None,
            },
            None,
            None,
            None,
            ui.icon_button(
                "adjudicate-close",
                Density::Standard,
                gpui_kit::assets::IconName::Close,
                self.formatter.text(Msg::SelfregClose),
                ControlState::Rest,
            )
            .on_click(cx.listener(|this, _, window, cx| this.close_side_panel(window, cx))),
        );
        ui.panel(
            "adjudicate-panel",
            placement,
            header,
            ui.panel_content("adjudicate-scroll").child(body),
            Some(footer.into_any_element()),
        )
        .track_focus(&self.panel_focus)
    }
    fn render_ruling_choices(
        &self,
        ui: &Widgets<'_>,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let busy = ready.model.submission == Submission::Submitting;
        let mut choice = self.ruling_step(ui, 3, self.formatter.text(Msg::AdjudicateRuling));
        for (allow, label, description) in [
            (
                false,
                self.formatter.text(Msg::AdjudicateNotAllowed),
                self.formatter.text_with(
                    Msg::FocusFailConsequence,
                    &[Arg::Value.with(&(ready.target.generation.0 + 1).to_string())],
                ),
            ),
            (
                true,
                self.formatter.text(Msg::AdjudicateAllowed),
                self.formatter.text(Msg::AdjudicateAllowExplanation),
            ),
        ] {
            let selected = ready.outcome == Some(allow);
            choice = choice.child(
                div()
                    .p(space.m)
                    .border_1()
                    .border_color(if selected {
                        ui.palette.accent_fill
                    } else {
                        ui.palette.stroke_divider
                    })
                    .rounded(ui.metrics.radius.control)
                    .child(
                        ui.radio(
                            if allow {
                                "outcome-allow"
                            } else {
                                "outcome-fail"
                            },
                            crate::app::widgets::ChoiceOptions {
                                on: selected,
                                label: Some(&label),
                                description: Some(&description),
                                state: if busy {
                                    ControlState::Disabled
                                } else {
                                    ControlState::Rest
                                },
                            },
                        )
                        .w_full()
                        .min_w(px(0.))
                        .py(px(0.))
                        .min_h(px(0.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Panel::Ready(ready) = &mut this.selfreg_screen.adjudication.panel
                                && ready.model.submission == Submission::Editing
                            {
                                ready.outcome = Some(allow);
                                cx.notify();
                            }
                        })),
                    ),
            );
        }
        choice.into_any_element()
    }

    fn ruling_step(&self, ui: &Widgets<'_>, n: usize, title: String) -> Div {
        ui.panel_section(None, None).child(
            div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.s)
                .child(
                    div()
                        .w(px(20.))
                        .h(px(20.))
                        .border_1()
                        .border_color(ui.palette.stroke_control)
                        .rounded_full()
                        .text_center()
                        .ramp(ui, Ramp::Caption)
                        .child(n.to_string()),
                )
                .child(div().ramp(ui, Ramp::BodyStrong).child(title)),
        )
    }
    fn ruling_notice(
        &self,
        ui: &Widgets<'_>,
        style: InfoBarStyle,
        title: Option<String>,
        body: String,
    ) -> Div {
        ui.info_bar(
            InfoBarOptions {
                style,
                title: title.as_deref(),
                body: &body,
                code: None,
                page: false,
            },
            None,
            None,
        )
    }
    fn review_preview(&self, ui: &Widgets<'_>, ready: &Ready, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let mut view = div().flex().flex_col().min_w(px(0.)).gap(space.s);
        if ready.model.preview().is_none() {
            view = view.child(
                ui.button(
                    "adjudicate-preview",
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::AdjudicatePreview)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.request_review_preview(cx))),
            );
        }
        if ready.previewing {
            return view
                .child(self.formatter.text(Msg::AdjudicatePreviewLoading))
                .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(48.)));
        }
        if let Some(preview) = ready.model.preview() {
            if !ready.model.can_save(selfreg::now()) {
                return self
                    .ruling_notice(
                        ui,
                        InfoBarStyle::Caution,
                        None,
                        self.formatter.text(Msg::AdjudicatePreviewExpired),
                    )
                    .child(
                        ui.button(
                            "preview-again",
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::AdjudicatePreviewAgain)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.request_review_preview(cx))),
                    );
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
            #[cfg(feature = "preview")]
            if self.selfreg_screen.selfreg_view.is_focus_preview() {
                for row in self
                    .formatter
                    .text(Msg::SampleAdjudicateActivityList)
                    .lines()
                {
                    let mut parts = row.split(" · ");
                    let date = parts.next().unwrap_or_default();
                    let title = parts.next().unwrap_or_default();
                    let duration = parts.next().unwrap_or_default();
                    view = view.child(
                        div()
                            .flex()
                            .gap(space.s)
                            .ramp(ui, Ramp::Caption)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(ui.palette.text_secondary)
                                    .child(date.to_owned()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .child(title.to_owned()),
                            )
                            .child(
                                div()
                                    .text_color(ui.palette.text_secondary)
                                    .child(duration.to_owned()),
                            ),
                    );
                }
                view = view.child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text(Msg::SampleAdjudicateOtherApplications)),
                );
            }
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
fn scope_msg(scope: wire::selfreg::PrecedentScope) -> Msg {
    match scope {
        wire::selfreg::PrecedentScope::Title => Msg::AdjudicateScopeTitle,
        wire::selfreg::PrecedentScope::Document => Msg::AdjudicateScopeDocument,
        wire::selfreg::PrecedentScope::Website => Msg::AdjudicateScopeWebsite,
        wire::selfreg::PrecedentScope::Application => Msg::AdjudicateScopeApplication,
        wire::selfreg::PrecedentScope::Category => Msg::AdjudicateScopeCategory,
        wire::selfreg::PrecedentScope::TextOnly => Msg::FocusNewOne,
    }
}
