use super::*;

impl SettingsScreen {
    pub(in crate::app::shell) fn render_selfreg_cards(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let busy = self.selfreg_settings.saving || self.selfreg_settings.loading;
        let enabled = self.selfreg_settings.enabled();
        let state = if busy || !enabled {
            ControlState::Disabled
        } else {
            ControlState::Rest
        };
        let label = shell_formatter.text(if enabled {
            Msg::SettingsOn
        } else {
            Msg::SettingsOff
        });
        let enable = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(
                ui.setting(
                    SettingOptions {
                        icon: Some(IconName::Target),
                        title: &shell_formatter.text(Msg::SelfregEnabled),
                        description: Some(&shell_formatter.text(Msg::SelfregEnabledHelp)),
                        ..Default::default()
                    },
                    ui.toggle(
                        "selfreg-enabled",
                        ToggleOptions {
                            on: enabled,
                            label: Some(&label),
                            busy: self.selfreg_settings.saving,
                            state: if busy {
                                ControlState::Disabled
                            } else {
                                ControlState::Rest
                            },
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_selfreg_settings(
                            SelfregSettingsCard::enabled_update(
                                (!this.selfreg_settings.enabled()).into(),
                            ),
                            cx,
                        );
                    })),
                ),
            );
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(ui.metrics.rhythm.card_inner_gap)
            .child(enable);
        if let Some(values) = &self.selfreg_settings.values {
            let chain = values
                .hotkey_chain
                .as_ref()
                .and_then(|id| {
                    self.selfreg_settings
                        .chains
                        .iter()
                        .find(|(candidate, _)| candidate == id)
                })
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| shell_formatter.text(Msg::SelfregNoChain));
            let mut hotkeys = ui
                .card()
                .flex()
                .flex_col()
                .w_full()
                .overflow_hidden()
                .child(
                    ui.setting(
                        SettingOptions {
                            icon: Some(IconName::Keyboard),
                            title: &shell_formatter.text(Msg::SelfregHotkeys),
                            description: Some(&shell_formatter.text(Msg::SelfregChainHelp)),
                            ..Default::default()
                        },
                        ui.select("selfreg-chain", Density::Standard, &chain, state)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.selfreg_settings.enabled() && !this.selfreg_settings.saving
                                {
                                    this.selfreg_inputs.choosing_chain =
                                        !this.selfreg_inputs.choosing_chain;
                                    cx.notify();
                                }
                            })),
                    ),
                );
            if self.selfreg_inputs.choosing_chain && enabled {
                let mut choices = ui.menu().child(
                    ui.button(
                        "selfreg-chain-none",
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregNoChain)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_inputs.choosing_chain = false;
                        this.save_selfreg_settings(SelfregSettingsCard::chain_update(None), cx);
                    })),
                );
                for (index, (id, name)) in self.selfreg_settings.chains.iter().enumerate() {
                    let id = id.clone();
                    choices = choices.child(
                        ui.button(
                            ("selfreg-chain-option", index),
                            Density::Compact,
                            ButtonContent::Label(name.clone()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selfreg_inputs.choosing_chain = false;
                            this.save_selfreg_settings(
                                SelfregSettingsCard::chain_update(Some(id.clone())),
                                cx,
                            );
                        })),
                    );
                }
                hotkeys = hotkeys.child(choices);
            }
            for (index, action) in wire::settings::HotkeyAction::ALL.into_iter().enumerate() {
                let captured = self.selfreg_settings.capture == Some(action);
                let binding = values.hotkeys.binding(action);
                let failed = self
                    .selfreg_settings
                    .conflicts()
                    .any(|conflict| conflict.action == action);
                let mut control = div().flex().items_center().gap(space.s);
                if captured {
                    control = control.child(
                        ui.input(
                            ("selfreg-capture", index),
                            InputOptions {
                                active: true,
                                ..Default::default()
                            },
                            div()
                                .flex()
                                .items_center()
                                .gap(space.s)
                                .child(ui.icon(
                                    IconName::Keyboard,
                                    Density::Standard,
                                    ui.palette.text_secondary,
                                ))
                                .child(shell_formatter.text(Msg::SelfregPress)),
                        )
                        .min_w(px(220.)),
                    );
                } else {
                    control = control.child(if let Some(binding) = binding {
                        ui.kbd(&binding_label(binding))
                            .when(failed, |keys| keys.opacity(0.6))
                            .into_any_element()
                    } else {
                        div()
                            .text_color(ui.palette.text_tertiary)
                            .child(shell_formatter.text(Msg::SelfregNoShortcut))
                            .into_any_element()
                    });
                    control = control.child(
                        ui.button_in_state(
                            ("selfreg-key", index),
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(Msg::SelfregChange)),
                            crate::app::widgets::ButtonStyle::Standard,
                            state,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.selfreg_settings.enabled() && !this.selfreg_settings.saving {
                                this.selfreg_settings.capture = Some(action);
                                cx.notify();
                            }
                        })),
                    );
                    if binding.is_some() {
                        control = control.child(
                            ui.button_in_state(
                                ("selfreg-clear", index),
                                Density::Compact,
                                ButtonContent::Label(shell_formatter.text(Msg::SelfregClear)),
                                crate::app::widgets::ButtonStyle::Subtle,
                                state,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.selfreg_settings.enabled()
                                        && !this.selfreg_settings.saving
                                    {
                                        this.save_selfreg_settings(
                                            SelfregSettingsCard::binding_update(action, None),
                                            cx,
                                        );
                                    }
                                },
                            )),
                        );
                    }
                }
                hotkeys = hotkeys.child(
                    ui.setting(
                        SettingOptions {
                            title: &shell_formatter.text(action_message(action)),
                            error: failed
                                .then(|| shell_formatter.text(Msg::SelfregConflict))
                                .as_deref(),
                            sub: true,
                            ..Default::default()
                        },
                        control,
                    )
                    .min_h(px(52.))
                    .border_t(ui.metrics.layout.divider)
                    .border_color(ui.palette.stroke_divider),
                );
            }
            card = card.child(hotkeys);
        }
        if self.selfreg_settings.conflicted {
            card = card.child(shell_formatter.text(Msg::SelfregStale));
        }
        if let Some(error) = &self.selfreg_settings.error {
            card = card
                .child(self.render_inline_error(ui, Msg::SelfregFailed, error, cx))
                .child(
                    ui.button(
                        "selfreg-retry",
                        Density::Compact,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregRetry)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.load_selfreg_settings(cx))),
                );
        }
        let mut sources = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(
                ui.setting(
                    SettingOptions {
                        icon: Some(IconName::Bot),
                        title: &shell_formatter.text(Msg::SelfregSources),
                        description: Some(&shell_formatter.text(Msg::SelfregSourcesHelp)),
                        ..Default::default()
                    },
                    ui.button_in_state(
                        "selfreg-source-add",
                        Density::Standard,
                        ButtonContent::IconLabel(
                            IconName::Plus,
                            shell_formatter.text(Msg::SelfregSourceAdd),
                        ),
                        crate::app::widgets::ButtonStyle::Standard,
                        if matches!(self.selfreg_settings.dialog, SourceDialog::Create(_)) {
                            ControlState::Disabled
                        } else {
                            state
                        },
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.selfreg_settings.enabled() && !this.selfreg_settings.saving {
                            this.open_source_dialog(window, cx);
                        }
                    })),
                ),
            );
        if !enabled {
            sources = sources.child(shell_formatter.text(Msg::SelfregSourcesDisabled));
        } else if self.selfreg_settings.sources_loading {
            sources = sources.child(
                ui.skeleton_block(crate::app::widgets::SkeletonTone::Subtle)
                    .h(px(52.)),
            );
        } else if self.selfreg_settings.sources.is_empty() {
            sources = sources.child(
                div()
                    .p(space.l)
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::SelfregSourcesEmpty)),
            );
        }
        for (index, source) in self.selfreg_settings.sources.iter().enumerate() {
            let scope = source
                .scopes
                .objects
                .iter()
                .map(|id| {
                    self.selfreg_settings
                        .objects
                        .iter()
                        .find(|(object, _)| object == id)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| id.to_string())
                })
                .collect::<Vec<_>>()
                .join(" · ");
            let kinds = source
                .scopes
                .kinds
                .iter()
                .map(|kind| shell_formatter.text(kind_message(*kind)))
                .collect::<Vec<_>>()
                .join(
                    if shell_formatter.language() == quartz_i18n::Language::SimplifiedChinese {
                        "、"
                    } else {
                        ", "
                    },
                );
            let last_seen = source
                .last_seen
                .and_then(|at| {
                    let zone = self.backup_time_zone()?;
                    let at = jiff::Timestamp::from_millisecond(at)
                        .ok()?
                        .to_zoned_datetime(zone);
                    Some(format!("{:02}:{:02}", at.hour(), at.minute()))
                })
                .unwrap_or_else(|| shell_formatter.text(Msg::SelfregSourceNever));
            let summary = if source.rate.window_seconds.get() == 60 {
                shell_formatter.text_with(
                    Msg::SelfregSourceSummary,
                    &[
                        Arg::Name.with(&kinds),
                        Arg::Value.with(&scope),
                        Arg::Count.with(&source.rate.max_requests.to_string()),
                    ],
                )
            } else {
                format!(
                    "{kinds} · {scope} · {}",
                    shell_formatter.text_with(
                        Msg::SelfregSourceRateStatus,
                        &[
                            Arg::Count.with(&source.rate.max_requests.to_string()),
                            Arg::Value.with(&source.rate.window_seconds.to_string())
                        ]
                    )
                )
            };
            let secret_status = shell_formatter.text_with(
                Msg::SelfregSourceSecretStatus,
                &[
                    Arg::Count.with(&source.generation.0.to_string()),
                    Arg::Value.with(&last_seen),
                ],
            );
            let id = source.id.clone();
            let mut actions = div().flex().items_center().gap(space.s).child(
                ui.toggle(
                    ("selfreg-source-toggle", index),
                    ToggleOptions {
                        on: source.enabled,
                        state,
                        ..Default::default()
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.selfreg_settings.saving {
                        if matches!(this.selfreg_settings.dialog, SourceDialog::Create(_)) {
                            cx.emit(SettingsEvent::SourcePanel(false));
                        }
                        this.selfreg_settings.dialog = SourceDialog::Confirm {
                            source: id.clone(),
                            action: SourceAction::Toggle,
                        };
                        cx.notify();
                    }
                })),
            );
            actions = actions.child(
                ui.subtle_button(
                    ("selfreg-source-more", index),
                    Density::Standard,
                    ButtonContent::Icon(IconName::Ellipsis),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selfreg_inputs.source_menu =
                        if this.selfreg_inputs.source_menu == Some(index) {
                            None
                        } else {
                            Some(index)
                        };
                    cx.notify();
                })),
            );
            sources = sources.child(
                ui.setting_with_title(
                    SettingOptions {
                        title: &source.name,
                        sub: true,
                        ..Default::default()
                    },
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(space.s)
                                .child(source.name.clone())
                                .child(ui.chip(
                                    if source.enabled {
                                        ChipTone::Success
                                    } else {
                                        ChipTone::Neutral
                                    },
                                    shell_formatter.text(if source.enabled {
                                        Msg::SelfregSourceOn
                                    } else {
                                        Msg::SelfregSourceOff
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(summary),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space.xs)
                                .ramp(ui, Ramp::Caption)
                                .text_color(ui.palette.text_secondary)
                                .child(
                                    ui.icon(
                                        IconName::Key,
                                        Density::Standard,
                                        ui.palette.text_secondary,
                                    )
                                    .size(px(12.)),
                                )
                                .child(secret_status),
                        ),
                    actions,
                )
                .items_start()
                .border_t(ui.metrics.layout.divider)
                .border_color(ui.palette.stroke_divider),
            );
            if self.selfreg_inputs.source_menu == Some(index) {
                for (action, message) in [
                    (SourceAction::Rotate, Msg::SelfregSourceRotate),
                    (SourceAction::Delete, Msg::SelfregSourceDelete),
                ] {
                    let id = source.id.clone();
                    sources = sources.child(
                        ui.button(
                            (
                                if action == SourceAction::Rotate {
                                    "selfreg-source-rotate"
                                } else {
                                    "selfreg-source-delete"
                                },
                                index,
                            ),
                            Density::Compact,
                            ButtonContent::Label(shell_formatter.text(message)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selfreg_inputs.source_menu = None;
                            if matches!(this.selfreg_settings.dialog, SourceDialog::Create(_)) {
                                cx.emit(SettingsEvent::SourcePanel(false));
                            }
                            this.selfreg_settings.dialog = SourceDialog::Confirm {
                                source: id.clone(),
                                action,
                            };
                            cx.notify();
                        })),
                    );
                }
            }
        }
        card.child(sources).into_any_element()
    }
    pub(in crate::app::shell) fn render_source_dialog(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        if matches!(self.selfreg_settings.dialog, SourceDialog::Closed) {
            return None;
        }
        let space = &ui.metrics.space;
        let mut content = div().flex().flex_col().gap(space.m);
        let title;
        let action_button;
        match &self.selfreg_settings.dialog {
            SourceDialog::Closed => return None,
            SourceDialog::Create(draft) => {
                title = Msg::SelfregSourceAdd;
                content = content.child(ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Info,
                        title: None,
                        body: &shell_formatter.text(Msg::SelfregSourcePermissions),
                        code: None,
                        page: false,
                    },
                    None,
                    None,
                ));
                let control_state = if self.selfreg_settings.saving {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                };
                if let Some(input) = &self.selfreg_inputs.name {
                    content = content.child(
                        ui.field(
                            FieldOptions {
                                label: Some(&shell_formatter.text(Msg::SelfregSourceName)),
                                required: true,
                                ..Default::default()
                            },
                            ui.input(
                                "selfreg-source-name",
                                InputOptions {
                                    active: true,
                                    state: control_state,
                                    ..Default::default()
                                },
                                Input::new(input)
                                    .appearance(false)
                                    .small()
                                    .h(ui.line_height(Ramp::Body))
                                    .bordered(false)
                                    .p_0()
                                    .disabled(self.selfreg_settings.saving)
                                    .ramp(ui, Ramp::Body),
                            ),
                        ),
                    );
                }
                let mut signals = div().flex().flex_col();
                for (index, kind) in [
                    wire::selfreg::ExternalSignalKind::Start,
                    wire::selfreg::ExternalSignalKind::Reserve,
                    wire::selfreg::ExternalSignalKind::Immediate,
                    wire::selfreg::ExternalSignalKind::Report,
                    wire::selfreg::ExternalSignalKind::PolicyEvidence,
                    wire::selfreg::ExternalSignalKind::Heartbeat,
                ]
                .into_iter()
                .enumerate()
                {
                    signals = signals.child(
                        ui.check(
                            ("selfreg-kind", index),
                            ChoiceOptions {
                                on: draft.kinds.contains(&kind),
                                state: control_state,
                                label: Some(&shell_formatter.text(kind_message(kind))),
                                ..Default::default()
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.selfreg_settings.saving
                                && let SourceDialog::Create(draft) =
                                    &mut this.selfreg_settings.dialog
                            {
                                if draft.kinds.contains(&kind) {
                                    draft.kinds.retain(|candidate| *candidate != kind);
                                } else {
                                    draft.kinds.push(kind);
                                }
                                cx.notify();
                            }
                        })),
                    );
                }
                content = content.child(ui.field(
                    FieldOptions {
                        label: Some(&shell_formatter.text(Msg::SelfregSourceKinds)),
                        ..Default::default()
                    },
                    signals,
                ));
                let selected = self
                    .selfreg_settings
                    .objects
                    .iter()
                    .filter(|(id, _)| draft.objects.contains(id))
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(
                        if shell_formatter.language() == quartz_i18n::Language::SimplifiedChinese {
                            "、"
                        } else {
                            ", "
                        },
                    );
                let mut objects = div().flex().flex_col().gap(space.s).child(
                    ui.select(
                        "selfreg-source-objects",
                        Density::Standard,
                        &selected,
                        control_state,
                    )
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_inputs.choosing_source_objects =
                            !this.selfreg_inputs.choosing_source_objects;
                        cx.notify();
                    })),
                );
                if self.selfreg_inputs.choosing_source_objects {
                    for (index, (id, name)) in self.selfreg_settings.objects.iter().enumerate() {
                        let id = id.clone();
                        objects = objects.child(
                            ui.check(
                                ("selfreg-object", index),
                                ChoiceOptions {
                                    on: draft.objects.contains(&id),
                                    state: control_state,
                                    label: Some(name),
                                    ..Default::default()
                                },
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if !this.selfreg_settings.saving
                                        && let SourceDialog::Create(draft) =
                                            &mut this.selfreg_settings.dialog
                                    {
                                        if draft.objects.contains(&id) {
                                            draft.objects.retain(|candidate| *candidate != id);
                                        } else {
                                            draft.objects.push(id.clone());
                                        }
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                }
                content = content.child(ui.field(
                    FieldOptions {
                        label: Some(&shell_formatter.text(Msg::SelfregSourceObjects)),
                        help: Some(&shell_formatter.text(Msg::SelfregSourceObjectsHelp)),
                        ..Default::default()
                    },
                    objects,
                ));
                if let Some(input) = &self.selfreg_inputs.rate {
                    content = content.child(
                        ui.field(
                            FieldOptions {
                                label: Some(&shell_formatter.text(Msg::SelfregSourceRate)),
                                ..Default::default()
                            },
                            ui.input(
                                "selfreg-source-rate",
                                InputOptions {
                                    state: control_state,
                                    ..Default::default()
                                },
                                Input::new(input)
                                    .appearance(false)
                                    .small()
                                    .h(ui.line_height(Ramp::Body))
                                    .bordered(false)
                                    .p_0()
                                    .disabled(self.selfreg_settings.saving)
                                    .ramp(ui, Ramp::Body),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_tertiary)
                                    .child(shell_formatter.text(Msg::SelfregSourceRateUnit)),
                            )
                            .w(px(96.)),
                        ),
                    );
                }
                let valid = self.selfreg_settings.can_create() && !self.selfreg_settings.saving;
                let button = if valid {
                    ui.accent_button(
                        "selfreg-source-create",
                        Density::Standard,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregSourceSave)),
                    )
                } else {
                    ui.disabled_button(
                        "selfreg-source-create",
                        Density::Standard,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregSourceSave)),
                    )
                };
                action_button =
                    Some(button.on_click(cx.listener(|this, _, _, cx| this.create_source(cx))));
            }
            SourceDialog::Confirm { source, action } => {
                let message = match action {
                    SourceAction::Toggle => {
                        if self
                            .selfreg_settings
                            .sources
                            .iter()
                            .find(|s| &s.id == source)
                            .is_some_and(|s| s.enabled)
                        {
                            Msg::SelfregSourceConfirmDisable
                        } else {
                            Msg::SelfregSourceConfirmEnable
                        }
                    }
                    SourceAction::Rotate => Msg::SelfregSourceConfirmRotate,
                    SourceAction::Delete => Msg::SelfregSourceConfirmDelete,
                };
                title = message;
                content = content.child(source.to_string());
                action_button = Some(
                    ui.button(
                        "selfreg-source-confirm",
                        Density::Standard,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregConfirm)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_source_action(cx))),
                );
            }
            SourceDialog::Secret { source, secret } => {
                title = Msg::SelfregSourceSecret;
                let name = self
                    .selfreg_settings
                    .sources
                    .iter()
                    .find(|item| item.id == *source)
                    .map(|item| {
                        shell_formatter.text_with(
                            Msg::SelfregSecretIdentity,
                            &[
                                Arg::Name.with(&item.name),
                                Arg::Count.with(&item.generation.0.to_string()),
                            ],
                        )
                    })
                    .unwrap_or_else(|| source.to_string());
                content = content
                    .child(div().text_color(ui.palette.text_secondary).child(name))
                    .child(
                        div()
                            .bg(ui.palette.fill_card_secondary)
                            .rounded(ui.metrics.radius.control)
                            .p(space.s)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space.s)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .font(ui.mono_font())
                                            .child(secret.0.clone()),
                                    )
                                    .child(
                                        ui.button(
                                            "selfreg-source-copy",
                                            Density::Standard,
                                            ButtonContent::IconLabel(
                                                IconName::Copy,
                                                shell_formatter.text(Msg::SelfregSourceCopy),
                                            ),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if let SourceDialog::Secret { secret, .. } =
                                                    &this.selfreg_settings.dialog
                                                {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(secret.0.clone()),
                                                    );
                                                }
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child({
                        let command = "quartz signal --secret-file";
                        let text = shell_formatter
                            .text_with(Msg::SelfregSourceSecretHelp, &[Arg::Value.with(command)]);
                        let start = text.find(command).unwrap_or(0);
                        let style = window.text_style();
                        let mut code = style.to_run(command.len());
                        code.font = ui.mono_font();
                        code.color = ui.palette.text_primary;
                        let mut prefix = style.to_run(start);
                        prefix.color = ui.palette.text_primary;
                        let mut suffix =
                            style.to_run(text.len().saturating_sub(start + command.len()));
                        suffix.color = ui.palette.text_primary;
                        gpui_kit::StyledText::new(text).with_runs(vec![prefix, code, suffix])
                    })
                    .child(
                        ui.check(
                            "selfreg-secret-saved",
                            ChoiceOptions {
                                on: self.selfreg_settings.secret_saved,
                                label: Some(&shell_formatter.text(Msg::SelfregSecretSaved)),
                                ..Default::default()
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selfreg_settings.secret_saved =
                                !this.selfreg_settings.secret_saved;
                            cx.notify();
                        })),
                    );
                action_button = Some(
                    ui.button_in_state(
                        "selfreg-secret-close",
                        Density::Standard,
                        ButtonContent::Label(shell_formatter.text(Msg::SelfregSecretClose)),
                        crate::app::widgets::ButtonStyle::Accent,
                        if self.selfreg_settings.secret_saved {
                            ControlState::Rest
                        } else {
                            ControlState::Disabled
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.close_source_dialog(cx))),
                );
            }
        }
        if let Some(error) = &self.selfreg_settings.error {
            content = content.child(self.render_inline_error(ui, Msg::SelfregFailed, error, cx));
        }
        let label = ButtonContent::Label(shell_formatter.text(
            if matches!(self.selfreg_settings.dialog, SourceDialog::Secret { .. }) {
                Msg::SelfregClose
            } else {
                Msg::SelfregCancel
            },
        ));
        let close = if self.selfreg_settings.saving {
            ui.disabled_button("selfreg-source-close", Density::Standard, label)
        } else {
            ui.button("selfreg-source-close", Density::Standard, label)
                .on_click(cx.listener(|this, _, _, cx| this.close_source_dialog(cx)))
        };

        if matches!(self.selfreg_settings.dialog, SourceDialog::Create(_)) {
            let head = ui.panel_head(
                HeaderOptions {
                    title: &shell_formatter.text(title),
                    description: None,
                    meta: None,
                },
                None,
                None,
                None,
                ui.subtle_button(
                    "selfreg-source-panel-close",
                    Density::Compact,
                    ButtonContent::Icon(IconName::Close),
                )
                .on_click(cx.listener(|this, _, _, cx| this.close_source_dialog(cx))),
            );
            return Some(
                ui.panel(
                    "selfreg-source-panel",
                    placement,
                    head,
                    ui.panel_content("selfreg-source-panel-content")
                        .child(content),
                    Some(
                        div()
                            .flex()
                            .w_full()
                            .justify_end()
                            .gap(space.s)
                            .child(close)
                            .children(action_button)
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        let secret = matches!(self.selfreg_settings.dialog, SourceDialog::Secret { .. });
        Some(
            ui.dialog_smoke(
                ui.dialog(
                    &shell_formatter.text(title),
                    content,
                    (!secret).then_some(close).into_iter().chain(action_button),
                )
                .when(secret, |dialog| dialog.max_w(px(520.))),
            )
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .into_any_element(),
        )
    }
}
