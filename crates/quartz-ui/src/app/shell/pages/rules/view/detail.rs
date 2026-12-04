use super::*;
use crate::format::categories::CategoryFormat;
use crate::format::rules::RulesFormat;

impl RulesScreen {
    pub(in crate::app::shell::pages::rules) fn render_rules_detail_pane(
        &self,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let card =
            ui.card()
                .flex()
                .flex_col()
                .gap(space.m)
                .p(space.l)
                .map(|card| match arrangement {
                    ChartArrangement::SideBySide => card.flex_1().min_w(px(0.)),
                    ChartArrangement::Stacked => card.w_full(),
                });

        if matches!(self.state.rules.tree_state(), LoadState::Failed(_)) {
            return card
                .child(
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .w(px(180.))
                        .h(px(28.)),
                )
                .child(
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .w(gpui_kit::relative(0.6))
                        .h(px(14.)),
                )
                .child(ui.skeleton_block(SkeletonTone::Subtle).w_full().h(px(120.)))
                .into_any_element();
        }
        let Some(node) = self.state.rules.selected_node() else {
            return card
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesDetailSelectPrompt)),
                )
                .into_any_element();
        };

        let detail_meta = match self.state.rules.detail_state() {
            LoadState::Ready(detail) => Some(detail),
            LoadState::Loading | LoadState::Failed(_) | LoadState::Stale => None,
        };

        let header = self.render_detail_header(ui, node, detail_meta, cx);
        let notices = self.render_detail_notices(ui, node, cx);

        let body = match self.state.rules.detail_state() {
            LoadState::Loading => div()
                .flex()
                .flex_col()
                .gap(space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(shell_formatter.text(Msg::RulesDetailLoading)),
                )
                .children((0..SKELETON_DETAIL_ROWS).map(|_| {
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .h(px(SKELETON_DETAIL_HEIGHT))
                        .w_full()
                        .rounded(ui.metrics.radius.control)
                }))
                .into_any_element(),
            LoadState::Failed(error) => self
                .render_rules_error_block(
                    ui,
                    crate::app::shell::pages::rules::view::RulesErrorText {
                        title: Msg::RulesDetailFailedTitle,
                        message: if error.is_busy() {
                            Msg::DayBusy
                        } else {
                            Msg::RulesDetailFailedMessage
                        },
                    },
                    error,
                    "retry-rules-detail",
                    cx.listener(|this, _, _, cx| this.retry_rule_set_detail(cx)),
                    cx,
                )
                .into_any_element(),
            LoadState::Stale => self
                .render_rules_stale_block(ui, "reload-stale-detail", cx)
                .into_any_element(),
            LoadState::Ready(detail) => self
                .render_detail_entries(ui, node, detail, cx)
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.card_gap)
            .when(
                !matches!(self.state.rules.detail_state(), LoadState::Failed(_)),
                |column| column.child(card.child(header).children(notices)),
            )
            .child(body)
            .into_any_element()
    }

    pub(in crate::app::shell::pages::rules) fn render_detail_header(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        detail: Option<&RuleSetDetail>,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let busy = self.state.rules.mutating() == MutationActivity::Busy;
        let version = detail.map_or(node.version, |detail| detail.version);
        let key = node.key.clone();
        let kind = node.kind;
        let edit = (node.source == RuleSetSource::User).then(|| {
            let content = ButtonContent::IconLabel(
                IconName::Pencil,
                shell_formatter.text(Msg::RulesActionEdit),
            );
            if busy || version == 0 {
                ui.disabled_button("rules-edit", Density::Standard, content)
            } else {
                ui.button("rules-edit", Density::Standard, content)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_edit_rule_set(key.clone(), kind, version, cx)
                    }))
            }
        });
        let menu_key = node.key.clone();
        let more = ui
            .subtle_button(
                "rules-more",
                Density::Standard,
                ButtonContent::Icon(IconName::Ellipsis),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.state.rules_menu = Some(RulesMenu::RuleSet {
                    key: menu_key.clone(),
                    position: window.mouse_position(),
                });
                cx.notify();
            }));
        let diff = format!(
            "+{} {} · ~{} {} · −{} {}",
            node.counts.added,
            shell_formatter.text(Msg::RulesEntryKindRule),
            node.counts.overridden,
            shell_formatter.text(Msg::RulesEntryKindOverride),
            node.counts.disabled,
            shell_formatter.text(Msg::RulesEntryKindDisable)
        );
        let metadata = [
            (
                Msg::RulesMetaSource,
                shell_formatter.text(if node.source == RuleSetSource::Builtin {
                    Msg::RulesSourceBuiltin
                } else {
                    Msg::RulesSourceUser
                }),
            ),
            (
                Msg::RulesMetaKind,
                shell_formatter.text(rule_kind_msg(node.kind)),
            ),
            (Msg::RulesMetaVersion, format!("v{version}")),
            (
                Msg::RulesEditorParentLabel,
                node.parent.clone().unwrap_or_else(|| "—".into()),
            ),
            (Msg::RulesMetaDiff, diff),
        ];
        div()
            .flex()
            .flex_col()
            .gap(space.l)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(space.s)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(space.xxs)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space.s)
                                    .child(div().ramp(ui, Ramp::Subtitle).child(
                                        shell_formatter.rule_set_name(
                                            &node.key,
                                            detail.map_or(node.name.as_str(), |d| d.name.as_str()),
                                        ),
                                    ))
                                    .child(ui.chip(
                                        if node.enablement.is_effective() {
                                            ChipTone::Success
                                        } else {
                                            ChipTone::Muted
                                        },
                                        shell_formatter.text(if node.enablement.is_effective() {
                                            Msg::RulesEntryStateEffective
                                        } else {
                                            Msg::RulesBadgeDisabled
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(ui.palette.text_secondary)
                                    .child(node.key.clone()),
                            ),
                    )
                    .children(edit)
                    .child(more),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(space.xxl)
                    .gap_y(space.s)
                    .children(metadata.into_iter().map(|(label, value)| {
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_secondary)
                                    .child(shell_formatter.text(label)),
                            )
                            .child(
                                div()
                                    .ramp(
                                        ui,
                                        if label == Msg::RulesEditorParentLabel {
                                            Ramp::Caption
                                        } else {
                                            Ramp::Body
                                        },
                                    )
                                    .when(label == Msg::RulesEditorParentLabel, |value| {
                                        value.font(ui.mono_font())
                                    })
                                    .child(value),
                            )
                    })),
            )
    }

    pub(in crate::app::shell::pages::rules) fn render_detail_notices(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let mut notices = Vec::new();

        if let DeleteConfirmation::Pending { key } = self.state.rules.delete_confirmation()
            && key == &node.key
        {
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            let confirm_key = node.key.clone();
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .flex_1()
                            .min_w(px(0.))
                            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                            .child(div().ramp(ui, Ramp::BodyStrong).child(
                                shell_formatter.text_with(
                                    Msg::RulesActionDeleteConfirmPrompt,
                                    &[Arg::Name.with(&node.key)],
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .child(
                                ui.accent_button(
                                    "rules-delete-confirm",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Check,
                                        shell_formatter.text(Msg::RulesActionDeleteConfirm),
                                    ),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.confirm_rule_set_delete(&confirm_key, cx);
                                    },
                                )),
                            )
                            .child(
                                ui.button(
                                    "rules-delete-cancel",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Close,
                                        shell_formatter.text(Msg::RulesActionCancel),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_rule_set_delete(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(notice) = self.state.rules.mutation_notice() {
            let message = match notice.error.code() {
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetReadOnly { .. }) => {
                    Msg::RulesMutationFailedReadonly
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetHasChildren { .. }) => {
                    Msg::RulesMutationFailedHasChildren
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetNotFound { .. }) => {
                    Msg::RulesMutationFailedNotFound
                }
                _ => Msg::RulesMutationFailedGeneric,
            };
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(space.xxs)
                            .child(
                                div()
                                    .ramp(ui, Ramp::Body)
                                    .child(shell_formatter.text(message)),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(colors.secondary)
                                    .child(notice.error.code().to_string()),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if node.source == RuleSetSource::Builtin {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesDetailBuiltinReadonly))
                    .into_any_element(),
            );
        }

        if node.enablement == NodeEnablement::DisabledByParent {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesDetailDisabledByParent))
                    .into_any_element(),
            );
        }

        if node.source == RuleSetSource::User && !node.children.is_empty() {
            notices.push(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesActionDeleteHasChildren))
                    .into_any_element(),
            );
        }

        notices
    }

    pub(in crate::app::shell::pages::rules) fn render_detail_entries(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        detail: &RuleSetDetail,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let mut container = ui.card().flex().flex_col().gap(space.xs).p(space.xs).child(
            div()
                .px(space.m)
                .py(space.s)
                .ramp(ui, Ramp::BodyStrong)
                .text_color(ui.palette.text_primary)
                .child(shell_formatter.text(Msg::RulesDetailEntriesHeading)),
        );

        container = container.child(
            div()
                .px(space.m)
                .ramp(ui, Ramp::Caption)
                .text_color(ui.palette.text_secondary)
                .child(shell_formatter.text(Msg::RulesEntriesHelp)),
        );
        if detail.truncated {
            container = container.child(
                crate::app::shell::pages::rules::view::render_truncated_notice(
                    shell_formatter,
                    ui,
                    Msg::RulesDetailTruncated,
                    detail.entries.len(),
                ),
            );
        }

        if detail.entries.is_empty() {
            return container.child(
                div()
                    .py(space.m)
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::RulesDetailEmpty)),
            );
        }

        container.children(
            detail
                .entries
                .iter()
                .enumerate()
                .map(|(index, entry)| self.render_entry_row(ui, node, index, entry, cx)),
        )
    }

    pub(in crate::app::shell::pages::rules) fn render_entry_row(
        &self,
        ui: &Widgets<'_>,
        node: &RuleTreeNode,
        index: usize,
        entry: &RuleEntryDetail,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let palette = ui.palette;
        let inactive = !matches!(entry.state, RuleEntryState::Effective);
        let label_color = if inactive {
            palette.text_secondary
        } else {
            palette.text_primary
        };

        let (kind_msg, _kind_tone) = match entry.entry_kind {
            RuleEntryKind::Rule => (Msg::RulesEntryKindRule, BadgeTone::Neutral),
            RuleEntryKind::Override => (Msg::RulesEntryKindOverride, BadgeTone::Caution),
            RuleEntryKind::Disable => (Msg::RulesEntryKindDisable, BadgeTone::Neutral),
        };
        let (state_msg, _state_tone) = match entry.state {
            RuleEntryState::Effective => (Msg::RulesEntryStateEffective, BadgeTone::Accent),
            RuleEntryState::Disabled => (Msg::RulesEntryStateDisabled, BadgeTone::Neutral),
            RuleEntryState::Overridden => (Msg::RulesEntryStateOverridden, BadgeTone::Caution),
            RuleEntryState::TargetMissing => {
                (Msg::RulesEntryStateTargetMissing, BadgeTone::Critical)
            }
        };

        let category_chip = entry.category.as_ref().map(|uuid| {
            if matches!(
                self.categories.read(cx).model().categories_state(),
                LoadState::Loading
            ) {
                return ui
                    .skeleton_block(SkeletonTone::Subtle)
                    .w(px(SKELETON_CHIP_WIDTH))
                    .h(px(SKELETON_CHIP_HEIGHT))
                    .rounded(ui.metrics.radius.control)
                    .into_any_element();
            }
            match self
                .categories
                .read(cx)
                .model()
                .resolve_entry_category(uuid)
            {
                ResolvedCategory::Active { name, color } => div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.xs)
                    .px(px(BADGE_PADDING_X))
                    .py(px(BADGE_PADDING_Y))
                    .rounded(ui.metrics.radius.control)
                    .bg(palette.fill_subtle_hover)
                    .when(palette.contrast == ContrastMode::High, |chip| {
                        chip.border_1().border_color(palette.stroke_card)
                    })
                    .child(ui.category_mark(ui.swatch(palette.category(color)), color))
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_primary)
                            .child(shell_formatter.category_name(&name)),
                    )
                    .into_any_element(),
                ResolvedCategory::Missing => {
                    let fg = if palette.contrast == ContrastMode::High {
                        palette.text_on_accent
                    } else {
                        palette.status_caution
                    };
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(space.xxs)
                        .px(px(BADGE_PADDING_X))
                        .py(px(BADGE_PADDING_Y))
                        .rounded(ui.metrics.radius.control)
                        .bg(palette.status_caution_bg)
                        .when(palette.contrast == ContrastMode::High, |chip| {
                            chip.border_1().border_color(palette.stroke_card)
                        })
                        .child(ui.icon(IconName::TriangleAlert, Density::Compact, fg))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(fg)
                                .child(shell_formatter.text(Msg::RulesEntryCategoryMissing)),
                        )
                        .into_any_element()
                }
            }
        });

        let override_child_btn = (node.source == RuleSetSource::Builtin
            && entry.entry_kind == RuleEntryKind::Rule)
            .then(|| entry.qualified_target(&node.key))
            .flatten()
            .map(|target| {
                let parent_key = node.key.clone();
                let kind = node.kind;
                let rule_id = entry.rule_id.clone().unwrap_or_else(|| target.clone());
                ui.button(
                    ("rules-override-child", index),
                    Density::Compact,
                    ButtonContent::Label(shell_formatter.text(Msg::RulesActionOverrideInChild)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_override_child_rule_set(
                        parent_key.clone(),
                        kind,
                        rule_id.clone(),
                        target.clone(),
                        cx,
                    );
                }))
            });

        let status_text = if entry.state == RuleEntryState::TargetMissing {
            shell_formatter.text(state_msg)
        } else if entry.entry_kind == RuleEntryKind::Disable {
            shell_formatter.text(Msg::RulesDisabledByThisSet)
        } else if entry.entry_kind == RuleEntryKind::Override {
            entry
                .target
                .as_deref()
                .map(|target| {
                    shell_formatter.text_with(
                        Msg::RulesOverrideTarget,
                        &[Arg::Name.with(&shell_formatter.rule_target_name(target))],
                    )
                })
                .unwrap_or_else(|| shell_formatter.text(kind_msg))
        } else {
            shell_formatter.text(kind_msg)
        };
        let status = ui.chip(
            if inactive {
                ChipTone::Muted
            } else if entry.entry_kind == RuleEntryKind::Rule {
                ChipTone::Accent
            } else {
                ChipTone::Neutral
            },
            status_text,
        );
        let source = entry
            .provenance
            .last()
            .map_or(node.key.as_str(), |source| source.key.as_str());
        let priority = entry
            .priority
            .map(|priority| {
                shell_formatter.text_with(
                    Msg::RulesEntryPriority,
                    &[Arg::Priority.with(&priority.to_string())],
                )
            })
            .unwrap_or_default();
        div()
            .id(("rules-entry", index))
            .flex()
            .flex_wrap()
            .items_start()
            .gap(space.s)
            .px(space.m)
            .py(px(10.))
            .hover(ui.subtle_hover())
            .when(inactive, |row| row.opacity(0.7))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .flex_1()
                    .min_w(px(180.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space.s)
                            .child(
                                div()
                                    .ramp(ui, Ramp::BodyStrong)
                                    .text_color(label_color)
                                    .child(shell_formatter.rule_entry_label(&entry.label)),
                            )
                            .child(status),
                    )
                    .child(self.render_readable_conditions(ui, index, &entry.summary, cx))
                    .children(override_child_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(space.xs)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space.s)
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(palette.text_tertiary)
                                    .child("→"),
                            )
                            .children(category_chip),
                    )
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .font(ui.mono_font())
                            .text_color(palette.text_secondary)
                            .child(format!("{priority} · {source}")),
                    ),
            )
    }

    pub(in crate::app::shell::pages::rules) fn render_readable_conditions(
        &self,
        ui: &Widgets<'_>,
        entry_index: usize,
        summary: &crate::model::rules::EntryConditionSummary,
        cx: &Context<Self>,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        use crate::model::rules::EntryConditionSummary;
        let EntryConditionSummary::Conditions {
            combinator,
            items,
            privacy: None,
        } = summary
        else {
            return div().ramp(ui, Ramp::Body).child(
                shell_formatter.entry_condition_summary(
                    summary,
                    self.categories.read(cx).model().categories(),
                ),
            );
        };
        if let Some(first) = items.first()
            && *combinator == quartz_schema::rules::RuleMatch::Any
            && items.len() > 1
            && matches!(
                first.op,
                quartz_schema::RuleOperator::Equals | quartz_schema::RuleOperator::DomainSuffix
            )
            && items.iter().all(|item| {
                item.field == first.field
                    && item.op == first.op
                    && item.polarity == crate::model::rules::ConditionPolarity::Positive
            })
        {
            let (field, raw, operator) = shell_formatter.readable_rule_condition(first);
            let operator = if first.op == quartz_schema::RuleOperator::DomainSuffix {
                operator
            } else {
                shell_formatter.text(Msg::RulesOpIn)
            };
            let value = format!(
                "[{}]",
                items
                    .iter()
                    .map(|item| item.value.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.s)
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_tertiary)
                        .child(shell_formatter.text(Msg::RulesMatchAll)),
                )
                .child(
                    div()
                        .id(format!("rule-list-field-{entry_index}"))
                        .ramp(ui, Ramp::Body)
                        .border_b_1()
                        .border_color(ui.palette.text_tertiary)
                        .tooltip(move |_, cx| {
                            cx.new(|_| gpui_kit::component::tooltip::Tooltip::new(raw.clone()))
                                .into()
                        })
                        .child(field),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Body)
                        .text_color(ui.palette.text_secondary)
                        .child(operator),
                )
                .child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .font(ui.mono_font())
                        .whitespace_nowrap()
                        .child(value),
                );
        }
        div()
            .flex()
            .items_start()
            .gap(ui.metrics.space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_tertiary)
                    .child(shell_formatter.text(
                        if *combinator == quartz_schema::rules::RuleMatch::All {
                            Msg::RulesMatchAll
                        } else {
                            Msg::RulesMatchAny
                        },
                    )),
            )
            .child(div().flex().flex_col().gap(ui.metrics.space.xxs).children(
                items.iter().enumerate().map(|(index, condition)| {
                    let (field, raw, operator) = shell_formatter.readable_rule_condition(condition);
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(ui.metrics.space.xs)
                        .ramp(ui, Ramp::Body)
                        .child(
                            div()
                                .id(format!("rule-field-{entry_index}-{index}"))
                                .border_b_1()
                                .border_color(ui.palette.text_tertiary)
                                .tooltip(move |_, cx| {
                                    cx.new(|_| {
                                        gpui_kit::component::tooltip::Tooltip::new(raw.clone())
                                    })
                                    .into()
                                })
                                .child(field),
                        )
                        .child(div().text_color(ui.palette.text_secondary).child(operator))
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .font(ui.mono_font())
                                .px(ui.metrics.space.xs)
                                .rounded(ui.metrics.radius.control)
                                .bg(ui.palette.fill_subtle_hover)
                                .child(condition.value.clone()),
                        )
                }),
            ))
    }
}
