use super::super::AppShell;
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{ButtonContent, RampExt as _, Widgets},
    },
    format::{Arg, Msg},
    link::{Link, LoadDataError, LoadDataErrorCode, RequestCoreError},
    model::selfreg::settings::{
        SelfregSettingsCard, SourceAction, SourceDialog, binding_label, capture_binding,
    },
};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        Disableable as _,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    div, px,
};
use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(in crate::app::shell) struct SelfregInputs {
    name: Option<Entity<InputState>>,
    rate: Option<Entity<InputState>>,
    choosing_chain: bool,
    settings_generation: u64,
    data_generation: u64,
}
impl AppShell {
    pub(in crate::app::shell) fn load_selfreg_settings(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_inputs.settings_generation =
            self.selfreg_inputs.settings_generation.wrapping_add(1);
        let generation = self.selfreg_inputs.settings_generation;
        cx.spawn(async move |this, cx| {
            let result = link.get_settings().await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_inputs.settings_generation {
                    return;
                }
                match result {
                    Ok(response) => {
                        this.accept_selfreg_settings(response.selfreg.unwrap_or_default(), cx)
                    }
                    Err(error) => {
                        this.selfreg_settings.loading = false;
                        this.selfreg_settings.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn accept_selfreg_settings(&mut self, values: wire::SelfregSettings, cx: &mut Context<Self>) {
        let enabled = bool::from(values.enabled);
        self.selfreg_settings.apply_settings(values);
        self.on_selfreg_snapshot(cx);
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = if enabled {
                link.subscribe_selfreg().await
            } else {
                link.unsubscribe_selfreg().await
            };
            if let Err(error) = result {
                let _ = this.update(cx, |this, cx| {
                    this.selfreg_settings.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
        if enabled {
            self.load_selfreg_data(cx);
        } else {
            self.selfreg_inputs.data_generation =
                self.selfreg_inputs.data_generation.wrapping_add(1);
            self.selfreg_settings.sources_loading = false;
        }
    }
    fn save_selfreg_settings(&mut self, request: wire::SettingsSetRequest, cx: &mut Context<Self>) {
        if self.selfreg_settings.saving {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_settings.saving = true;
        self.selfreg_settings.error = None;
        self.selfreg_settings.conflicted = false;
        self.selfreg_inputs.settings_generation =
            self.selfreg_inputs.settings_generation.wrapping_add(1);
        let generation = self.selfreg_inputs.settings_generation;
        cx.spawn(async move |this, cx| {
            let result = link.set_settings(request).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_inputs.settings_generation {
                    return;
                }
                this.selfreg_settings.saving = false;
                match result {
                    Ok(response) => {
                        this.accept_selfreg_settings(response.selfreg.unwrap_or_default(), cx)
                    }
                    Err(error) => {
                        this.selfreg.loading = false;
                        this.selfreg.error = Some(error.code());
                        this.selfreg_settings_write_error(error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(in crate::app::shell) fn load_selfreg_data(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_settings.enabled() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_inputs.data_generation = self.selfreg_inputs.data_generation.wrapping_add(1);
        let generation = self.selfreg_inputs.data_generation;
        self.selfreg_settings.sources_loading = true;
        self.selfreg.loading = true;
        cx.spawn(async move |this, cx| {
            let result = load_catalogs(&link).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_inputs.data_generation
                    || !this.selfreg_settings.enabled()
                {
                    return;
                }
                this.selfreg_settings.sources_loading = false;
                match result {
                    Ok((chains, policies, sources)) => {
                        this.selfreg_settings.chains = chains
                            .chains
                            .iter()
                            .filter_map(|s| match &s.definition {
                                wire::FocusDefinitionView::Chain { definition } if !s.archived => {
                                    Some((definition.id.clone(), definition.name.clone()))
                                }
                                _ => None,
                            })
                            .collect();
                        this.selfreg_settings.objects = chains
                            .chains
                            .iter()
                            .filter(|s| !s.archived)
                            .map(|s| match &s.definition {
                                wire::FocusDefinitionView::Chain { definition } => {
                                    (definition.id.clone(), definition.name.clone())
                                }
                                wire::FocusDefinitionView::Reservation { definition } => (
                                    definition.id.clone(),
                                    format!(
                                        "{} · {}",
                                        this.formatter.text(Msg::SelfregReserve),
                                        definition.id
                                    ),
                                ),
                            })
                            .chain(
                                policies
                                    .policies
                                    .into_iter()
                                    .filter(|p| !p.archived)
                                    .map(|p| (p.definition.id, p.definition.name)),
                            )
                            .collect();
                        if sources.version >= this.selfreg_settings.source_version {
                            this.selfreg_settings.source_version = sources.version;
                            this.selfreg_settings.sources = sources.sources;
                        }
                        this.selfreg.apply_chains(chains);
                    }
                    Err(error) => {
                        this.selfreg.loading = false;
                        this.selfreg.error = Some(error.code());
                        this.selfreg_settings.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn selfreg_changed(
        &mut self,
        snapshot: wire::SelfregSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg.snapshot.as_ref().is_some_and(|old| {
            old.instance_id == snapshot.instance_id && old.version > snapshot.version
        }) {
            return;
        }
        if let Some(values) = &mut self.selfreg_settings.values {
            values.hotkey_status = snapshot.hotkey_status.clone();
            values.enabled = snapshot.enabled.into();
        }
        if !snapshot.enabled {
            self.selfreg_settings.source_version = wire::SelfregVersion::default();
            self.selfreg_settings.conflicted = false;
            self.selfreg_settings.force_close_dialog();
            self.selfreg_inputs.name = None;
            self.selfreg_inputs.rate = None;
            self.selfreg_settings.capture = None;
            self.selfreg_settings.sources.clear();
            self.selfreg_inputs.data_generation =
                self.selfreg_inputs.data_generation.wrapping_add(1);
            self.selfreg_settings.sources_loading = false;
        }
        self.observe_toast_feedback(snapshot.toast_feedback);
        self.selfreg.apply_snapshot(snapshot);
        self.on_selfreg_snapshot(cx);
        cx.notify();
    }
    pub(crate) fn selfreg_conflict(&mut self, cx: &mut Context<Self>) {
        if self.page == super::super::Page::SelfReg {
            self.selfreg.version_conflict();
        }
        self.load_selfreg_data(cx);
        if self.page == super::super::Page::SelfReg {
            self.open_selfreg_page(cx);
        }
        cx.notify();
    }
    fn selfreg_settings_write_error(&mut self, error: LoadDataError, cx: &mut Context<Self>) {
        if self.selfreg_settings.enabled()
            && matches!(
                error.code(),
                LoadDataErrorCode::Protocol(
                    wire::ErrorKind::VersionConflict { .. } | wire::ErrorKind::SelfregStale { .. }
                )
            )
        {
            self.selfreg_settings.conflicted = true;
            self.load_selfreg_data(cx);
        }
        self.selfreg_settings.error = Some(error);
    }
    pub(in crate::app::shell) fn handle_selfreg_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != super::super::Page::Settings {
            self.selfreg_settings.capture = None;
        }
        if let Some(action) = self.selfreg_settings.capture {
            if event.keystroke.key == "escape" {
                self.selfreg_settings.capture = None;
                cx.notify();
                return true;
            }
            let m = event.keystroke.modifiers;
            let modifiers = u8::from(m.alt)
                | (u8::from(m.control) * 2)
                | (u8::from(m.shift) * 4)
                | (u8::from(m.platform) * 8);
            if let Some(binding) = capture_binding(&event.keystroke.key, modifiers) {
                self.selfreg_settings.capture = None;
                self.save_selfreg_settings(
                    SelfregSettingsCard::binding_update(action, Some(binding)),
                    cx,
                );
            }
            return true;
        }
        if event.keystroke.key == "escape"
            && !matches!(self.selfreg_settings.dialog, SourceDialog::Closed)
        {
            self.close_source_dialog(cx);
            return true;
        }
        false
    }
    fn open_source_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selfreg_settings.open_create();
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregSourceName))
        });
        cx.subscribe(&name, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let SourceDialog::Create(d) = &mut this.selfreg_settings.dialog {
                    d.name = input.read(cx).value().to_string();
                }
                cx.notify();
            }
        })
        .detach();
        let rate = cx.new(|cx| InputState::new(window, cx));
        rate.update(cx, |state, cx| state.set_value("60", window, cx));
        cx.subscribe(&rate, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let SourceDialog::Create(d) = &mut this.selfreg_settings.dialog {
                    d.rate = input.read(cx).value().to_string();
                }
                cx.notify();
            }
        })
        .detach();
        window.focus(&name.read(cx).focus_handle(cx), cx);
        self.selfreg_inputs.name = Some(name);
        self.selfreg_inputs.rate = Some(rate);
        cx.notify();
    }
    pub(in crate::app::shell) fn close_source_dialog(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_settings.saving {
            return;
        }
        self.selfreg_settings.close_dialog();
        self.selfreg_inputs.name = None;
        self.selfreg_inputs.rate = None;
        cx.notify();
    }
    fn create_source(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_settings.saving {
            return;
        }
        let Some(uuid) = request_uuid() else {
            return;
        };
        let Some(request) = self.selfreg_settings.create_request(uuid) else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let epoch = self.selfreg_settings.epoch();
        self.selfreg_settings.saving = true;
        self.selfreg_settings.error = None;
        self.selfreg_settings.conflicted = false;
        cx.spawn(async move |this, cx| {
            let result = link.signal_sources_create(request).await;
            let _ = this.update(cx, |this, cx| {
                this.selfreg_settings.saving = false;
                match result {
                    Ok(response) => this.selfreg_settings.apply_secret(response, epoch),
                    Err(error) => this.selfreg_settings_write_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn confirm_source_action(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_settings.saving {
            return;
        }
        let SourceDialog::Confirm { source, action } = &self.selfreg_settings.dialog else {
            return;
        };
        let action = *action;
        let Some(source) = self
            .selfreg_settings
            .sources
            .iter()
            .find(|s| &s.id == source)
            .cloned()
        else {
            return;
        };
        let Some(request_uuid) = request_uuid() else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let version = self.selfreg_settings.source_version;
        let epoch = self.selfreg_settings.epoch();
        self.selfreg_settings.saving = true;
        self.selfreg_settings.error = None;
        self.selfreg_settings.conflicted = false;
        cx.spawn(async move |this, cx| {
            let result = match action {
                SourceAction::Rotate => link
                    .signal_sources_rotate(wire::SignalSourcesRotateRequest {
                        request_uuid,
                        expected_version: version,
                        source_id: source.id.clone(),
                        expected_generation: source.generation,
                    })
                    .await
                    .map(SourceResult::Secret),
                SourceAction::Toggle => link
                    .signal_sources_update(wire::SignalSourcesUpdateRequest {
                        request_uuid,
                        expected_version: version,
                        source_id: source.id.clone(),
                        expected_generation: source.generation,
                        name: None,
                        enabled: Some(!source.enabled),
                        scopes: None,
                        rate: None,
                    })
                    .await
                    .map(SourceResult::Updated),
                SourceAction::Delete => link
                    .signal_sources_delete(wire::SignalSourcesDeleteRequest {
                        request_uuid,
                        expected_version: version,
                        source_id: source.id.clone(),
                        expected_generation: source.generation,
                    })
                    .await
                    .map(|r| SourceResult::Deleted(source.id, r)),
            };
            let _ = this.update(cx, |this, cx| {
                this.selfreg_settings.saving = false;
                match result {
                    Ok(SourceResult::Secret(response)) => {
                        this.selfreg_settings.apply_secret(response, epoch)
                    }
                    Ok(SourceResult::Updated(response)) => {
                        this.selfreg_settings.source_version = response.receipt.state_version;
                        this.selfreg_settings.upsert(response.source);
                        if this.selfreg_settings.epoch() == epoch {
                            this.close_source_dialog(cx);
                        }
                    }
                    Ok(SourceResult::Deleted(id, receipt)) => {
                        this.selfreg_settings.source_version = receipt.state_version;
                        this.selfreg_settings.sources.retain(|s| s.id != id);
                        if this.selfreg_settings.epoch() == epoch {
                            this.close_source_dialog(cx);
                        }
                    }
                    Err(error) => this.selfreg_settings_write_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(in crate::app::shell) fn render_selfreg_cards(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let space = &ui.metrics.space;
        let mut card = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .p(space.l)
            .gap(space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregGroup)),
            )
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::SelfregDescription)),
            );
        if self.selfreg_settings.loading {
            card = card.child(self.formatter.text(Msg::SelfregLoading));
        }
        let busy = self.selfreg_settings.saving || self.selfreg_settings.loading;
        card = card.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(self.formatter.text(Msg::SelfregEnabled))
                .child(
                    Switch::new("selfreg-enabled")
                        .checked(self.selfreg_settings.enabled())
                        .disabled(busy)
                        .accessibility_label(self.formatter.text(Msg::SelfregEnabled))
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.save_selfreg_settings(
                                SelfregSettingsCard::enabled_update((*checked).into()),
                                cx,
                            )
                        })),
                ),
        );
        if let Some(values) = &self.selfreg_settings.values {
            card = card.child(self.formatter.text(Msg::SelfregHotkeys));
            for (index, action) in wire::HotkeyAction::ALL.into_iter().enumerate() {
                let captured = self.selfreg_settings.capture == Some(action);
                let label = if captured {
                    self.formatter.text(Msg::SelfregPress)
                } else {
                    values
                        .hotkeys
                        .binding(action)
                        .map(binding_label)
                        .unwrap_or_else(|| self.formatter.text(Msg::SelfregNoShortcut))
                };
                let button = if busy || !self.selfreg_settings.enabled() {
                    Widgets::disabled_button
                } else {
                    Widgets::button
                };
                let change = button(
                    ui,
                    ("selfreg-key", index),
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregChange)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.selfreg_settings.saving && this.selfreg_settings.enabled() {
                        this.selfreg_settings.capture = Some(action);
                        cx.notify();
                    }
                }));
                let clear = button(
                    ui,
                    ("selfreg-clear", index),
                    Density::Compact,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregClear)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selfreg_settings.enabled() {
                        this.save_selfreg_settings(
                            SelfregSettingsCard::binding_update(action, None),
                            cx,
                        );
                    }
                }));
                card = card.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(space.s)
                        .child(
                            div()
                                .flex_1()
                                .child(self.formatter.text(action_message(action))),
                        )
                        .child(label)
                        .child(change)
                        .child(clear),
                );
            }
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
                .unwrap_or_else(|| self.formatter.text(Msg::SelfregNoChain));
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .child(div().child(self.formatter.text(Msg::SelfregChain)))
                    .child(
                        ui.button(
                            "selfreg-chain",
                            Density::Standard,
                            ButtonContent::Label(chain),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.selfreg_settings.enabled() && !this.selfreg_settings.saving {
                                this.selfreg_inputs.choosing_chain =
                                    !this.selfreg_inputs.choosing_chain;
                                cx.notify();
                            }
                        })),
                    ),
            );
            if self.selfreg_inputs.choosing_chain && self.selfreg_settings.enabled() {
                card = card.child(
                    ui.button(
                        "selfreg-chain-none",
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregNoChain)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selfreg_inputs.choosing_chain = false;
                        this.save_selfreg_settings(SelfregSettingsCard::chain_update(None), cx);
                    })),
                );
                for (index, (id, name)) in self.selfreg_settings.chains.iter().enumerate() {
                    let id = id.clone();
                    card = card.child(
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
            }
            card = card.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::SelfregChainHelp)),
            );
            for conflict in self.selfreg_settings.conflicts() {
                let wire::HotkeyRegistrationResult::Failed { code } = conflict.result else {
                    continue;
                };
                card = card.child(div().text_color(ui.palette.text_secondary).child(format!(
                    "{} · {} · {} ({code})",
                    self.formatter.text(action_message(conflict.action)),
                    binding_label(conflict.binding),
                    self.formatter.text(Msg::SelfregConflict)
                )));
            }
        }
        if self.selfreg_settings.conflicted {
            card = card.child(self.formatter.text(Msg::SelfregStale));
        }
        if let Some(error) = &self.selfreg_settings.error {
            card = card
                .child(self.render_inline_error(ui, Msg::SelfregFailed, error))
                .child(
                    ui.button(
                        "selfreg-retry",
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregRetry)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.load_selfreg_settings(cx))),
                );
        }
        let mut sources = ui
            .card()
            .flex()
            .flex_col()
            .w_full()
            .p(space.l)
            .gap(space.s)
            .child(
                div()
                    .ramp(ui, Ramp::Subtitle)
                    .child(self.formatter.text(Msg::SelfregSources)),
            )
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::SelfregSourcesHelp)),
            );
        if !self.selfreg_settings.enabled() {
            sources = sources.child(self.formatter.text(Msg::SelfregSourcesDisabled));
        } else {
            sources = sources.child(
                ui.button(
                    "selfreg-source-add",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SelfregSourceAdd)),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if !this.selfreg_settings.saving {
                        this.open_source_dialog(window, cx);
                    }
                })),
            );
            if self.selfreg_settings.sources_loading {
                sources = sources.child(self.formatter.text(Msg::SelfregLoading));
            } else if self.selfreg_settings.sources.is_empty() {
                sources = sources.child(self.formatter.text(Msg::SelfregSourcesEmpty));
            }
            for (index, source) in self.selfreg_settings.sources.iter().enumerate() {
                let status = self.formatter.text(if source.enabled {
                    Msg::SelfregSourceOn
                } else {
                    Msg::SelfregSourceOff
                });
                let last_seen = source
                    .last_seen
                    .map(|at| {
                        jiff::Timestamp::from_millisecond(at)
                            .map(|t| t.to_string())
                            .unwrap_or_else(|_| at.to_string())
                    })
                    .unwrap_or_else(|| self.formatter.text(Msg::SelfregSourceNever));
                let kinds = source
                    .scopes
                    .kinds
                    .iter()
                    .map(|k| self.formatter.text(kind_message(*k)))
                    .collect::<Vec<_>>()
                    .join(" · ");
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap(space.s)
                    .py(space.s)
                    .border_t_1()
                    .border_color(ui.palette.stroke_card)
                    .child(source.name.clone())
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(ui.palette.text_secondary)
                            .child(format!(
                                "{} · {status} · {} {} · {}: {last_seen}",
                                source.id,
                                self.formatter.text(Msg::SelfregSourceGeneration),
                                source.generation.0,
                                self.formatter.text(Msg::SelfregSourceLastSeen)
                            )),
                    )
                    .child(div().ramp(ui, Ramp::Caption).child(kinds));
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
                row = row.child(div().ramp(ui, Ramp::Caption).child(scope)).child(
                    div()
                        .ramp(ui, Ramp::Caption)
                        .text_color(ui.palette.text_secondary)
                        .child(self.formatter.text_with(
                            Msg::SelfregSourceRateStatus,
                            &[
                                Arg::Count.with(&source.rate.max_requests.to_string()),
                                Arg::Value.with(&source.rate.window_seconds.to_string()),
                            ],
                        )),
                );
                let mut actions = div().flex().flex_wrap().gap(space.s);
                for (action, message) in [
                    (
                        SourceAction::Toggle,
                        if source.enabled {
                            Msg::SelfregSourceDisable
                        } else {
                            Msg::SelfregSourceEnable
                        },
                    ),
                    (SourceAction::Rotate, Msg::SelfregSourceRotate),
                    (SourceAction::Delete, Msg::SelfregSourceDelete),
                ] {
                    let id = source.id.clone();
                    actions = actions.child(
                        ui.button(
                            (
                                match action {
                                    SourceAction::Toggle => "selfreg-source-toggle",
                                    SourceAction::Rotate => "selfreg-source-rotate",
                                    SourceAction::Delete => "selfreg-source-delete",
                                },
                                index,
                            ),
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(message)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.selfreg_settings.saving {
                                this.selfreg_settings.close_dialog();
                                this.selfreg_settings.dialog = SourceDialog::Confirm {
                                    source: id.clone(),
                                    action,
                                };
                                cx.notify();
                            }
                        })),
                    );
                }
                sources = sources.child(row.child(actions));
            }
        }
        vec![card.into_any_element(), sources.into_any_element()]
    }
    pub(in crate::app::shell) fn render_source_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if matches!(self.selfreg_settings.dialog, SourceDialog::Closed) {
            return None;
        }
        let space = &ui.metrics.space;
        let mut content = div().flex().flex_col().gap(space.m);
        match &self.selfreg_settings.dialog {
            SourceDialog::Closed => return None,
            SourceDialog::Create(draft) => {
                content = content
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .child(self.formatter.text(Msg::SelfregSourceAdd)),
                    )
                    .child(self.formatter.text(Msg::SelfregSourceName));
                if let Some(input) = &self.selfreg_inputs.name {
                    content = content.child(
                        Input::new(input)
                            .disabled(self.selfreg_settings.saving)
                            .ramp(ui, Ramp::Body),
                    );
                }
                content = content.child(self.formatter.text(Msg::SelfregSourceKinds));
                for (index, kind) in [
                    wire::ExternalSignalKind::Start,
                    wire::ExternalSignalKind::Reserve,
                    wire::ExternalSignalKind::Immediate,
                    wire::ExternalSignalKind::Report,
                    wire::ExternalSignalKind::PolicyEvidence,
                    wire::ExternalSignalKind::Heartbeat,
                ]
                .into_iter()
                .enumerate()
                {
                    content = content.child(
                        Checkbox::new(("selfreg-kind", index))
                            .label(self.formatter.text(kind_message(kind)))
                            .checked(draft.kinds.contains(&kind))
                            .disabled(self.selfreg_settings.saving)
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                if let SourceDialog::Create(d) = &mut this.selfreg_settings.dialog {
                                    d.kinds.retain(|k| *k != kind);
                                    if *checked {
                                        d.kinds.push(kind);
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
                content = content.child(self.formatter.text(Msg::SelfregSourceObjects));
                for (index, (id, name)) in self.selfreg_settings.objects.iter().enumerate() {
                    let id = id.clone();
                    content = content.child(
                        Checkbox::new(("selfreg-object", index))
                            .label(name.clone())
                            .checked(draft.objects.contains(&id))
                            .disabled(self.selfreg_settings.saving)
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                if let SourceDialog::Create(d) = &mut this.selfreg_settings.dialog {
                                    d.objects.retain(|o| *o != id);
                                    if *checked {
                                        d.objects.push(id.clone());
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
                content = content.child(self.formatter.text(Msg::SelfregSourceRate));
                if let Some(input) = &self.selfreg_inputs.rate {
                    content = content.child(
                        Input::new(input)
                            .disabled(self.selfreg_settings.saving)
                            .ramp(ui, Ramp::Body),
                    );
                }
                let valid = self.selfreg_settings.can_create() && !self.selfreg_settings.saving;
                let button = if valid {
                    ui.accent_button(
                        "selfreg-source-create",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregSourceSave)),
                    )
                } else {
                    ui.disabled_button(
                        "selfreg-source-create",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregSourceSave)),
                    )
                };
                content = content
                    .child(button.on_click(cx.listener(|this, _, _, cx| this.create_source(cx))));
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
                content = content
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .child(self.formatter.text(message)),
                    )
                    .child(source.to_string())
                    .child(
                        ui.button(
                            "selfreg-source-confirm",
                            Density::Standard,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregConfirm)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_source_action(cx))),
                    );
            }
            SourceDialog::Secret { source, secret } => {
                content = content
                    .child(
                        div()
                            .ramp(ui, Ramp::Subtitle)
                            .child(self.formatter.text(Msg::SelfregSourceSecret)),
                    )
                    .child(source.to_string())
                    .child(self.formatter.text(Msg::SelfregSourceSecretHelp))
                    .child(
                        div()
                            .id("selfreg-secret-value")
                            .overflow_x_scroll()
                            .font(ui.mono_font())
                            .child(secret.0.clone()),
                    )
                    .child(
                        ui.button(
                            "selfreg-source-copy",
                            Density::Standard,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregSourceCopy)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let SourceDialog::Secret { secret, .. } =
                                &this.selfreg_settings.dialog
                            {
                                cx.write_to_clipboard(ClipboardItem::new_string(secret.0.clone()));
                            }
                        })),
                    );
            }
        }
        if let Some(error) = &self.selfreg_settings.error {
            content = content.child(self.render_inline_error(ui, Msg::SelfregFailed, error));
        }
        let label = ButtonContent::Label(self.formatter.text(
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
        content = content.child(close);
        Some(
            div()
                .id("selfreg-source-modal")
                .absolute()
                .top(ui.metrics.layout.title_bar_height)
                .left(px(0.))
                .right(px(0.))
                .bottom(px(0.))
                .occlude()
                .bg(ui.palette.fill_smoke)
                .flex()
                .items_center()
                .justify_center()
                .p(space.l)
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("selfreg-source-dialog")
                        .w(px(480.))
                        .max_w_full()
                        .max_h_full()
                        .overflow_y_scroll()
                        .p(space.l)
                        .rounded(ui.metrics.radius.overlay)
                        .bg(ui.palette.bg_flyout)
                        .border_1()
                        .border_color(ui.palette.stroke_card)
                        .child(content),
                )
                .into_any_element(),
        )
    }
}
#[derive(Debug)]
enum SourceResult {
    Secret(wire::SignalSourcesSecretResponse),
    Updated(wire::SignalSourcesUpdateResponse),
    Deleted(wire::ExternalSourceId, wire::SelfregReceipt),
}
fn action_message(action: wire::HotkeyAction) -> Msg {
    match action {
        wire::HotkeyAction::Reserve => Msg::SelfregReserve,
        wire::HotkeyAction::Start => Msg::SelfregStart,
        wire::HotkeyAction::Immediate => Msg::SelfregImmediate,
        wire::HotkeyAction::Report => Msg::SelfregReport,
    }
}
fn kind_message(kind: wire::ExternalSignalKind) -> Msg {
    match kind {
        wire::ExternalSignalKind::Start => Msg::SelfregStart,
        wire::ExternalSignalKind::Reserve => Msg::SelfregReserve,
        wire::ExternalSignalKind::Immediate => Msg::SelfregImmediate,
        wire::ExternalSignalKind::Report => Msg::SelfregReport,
        wire::ExternalSignalKind::PolicyEvidence => Msg::SelfregPolicyEvidence,
        wire::ExternalSignalKind::Heartbeat => Msg::SelfregHeartbeat,
    }
}
fn request_uuid() -> Option<wire::SelfregRequestUuid> {
    windows::core::GUID::new()
        .ok()
        .and_then(|id| format!("{id:?}").parse().ok())
}
async fn load_catalogs(
    link: &Link,
) -> Result<
    (
        wire::FocusChainsResponse,
        wire::PolicyLibraryResponse,
        wire::SignalSourcesListResponse,
    ),
    LoadDataError,
> {
    let mut chains = link
        .focus_chains(wire::FocusChainsRequest {
            archived: Some(wire::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = chains.next.take() {
        let next = link
            .focus_chains(wire::FocusChainsRequest {
                archived: Some(wire::FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != chains.version {
            return Err(RequestCoreError::Busy.into());
        }
        chains.chains.extend(next.chains);
        chains.next = next.next;
    }
    let mut policies = link
        .policy_library(wire::PolicyLibraryRequest {
            archived: Some(wire::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = policies.next.take() {
        let next = link
            .policy_library(wire::PolicyLibraryRequest {
                archived: Some(wire::FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != policies.version {
            return Err(RequestCoreError::Busy.into());
        }
        policies.policies.extend(next.policies);
        policies.next = next.next;
    }
    let mut sources = link
        .signal_sources_list(wire::SignalSourcesListRequest {
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = sources.next.take() {
        let next = link
            .signal_sources_list(wire::SignalSourcesListRequest {
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != sources.version {
            return Err(RequestCoreError::Busy.into());
        }
        sources.sources.extend(next.sources);
        sources.next = next.next;
    }
    Ok((chains, policies, sources))
}
