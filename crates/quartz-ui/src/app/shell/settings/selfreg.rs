use super::super::{AppShell, settings_screen::SettingsScreen, side_panel::SidePanel};
use crate::{
    app::{
        metrics::{Density, Ramp},
        widgets::{
            ButtonContent, ChipTone, ChoiceOptions, ControlState, FieldOptions, HeaderOptions,
            InfoBarOptions, InfoBarStyle, InputOptions, RampExt as _, SettingOptions,
            ToggleOptions, Widgets,
        },
    },
    format::{Arg, Msg},
    layout::PanelPlacement,
    link::{Link, LoadDataError, LoadDataErrorCode, RequestCoreError},
    model::selfreg::settings::{
        SelfregSettingsCard, SourceAction, SourceDialog, binding_label, capture_binding,
    },
};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, Styled as _,
    Window,
    assets::IconName,
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(in crate::app::shell) struct SelfregInputs {
    name: Option<Entity<InputState>>,
    rate: Option<Entity<InputState>>,
    choosing_chain: bool,
    source_menu: Option<usize>,
    choosing_source_objects: bool,
    settings_generation: u64,
    data_generation: u64,
}
impl SettingsScreen {
    fn observe_selfreg_snapshot(&mut self, snapshot: &wire::selfreg::SelfregSnapshot) {
        if let Some(values) = &mut self.selfreg_settings.values {
            values.hotkey_status = snapshot.hotkey_status.clone();
            values.enabled = snapshot.enabled.into();
        }
        if !snapshot.enabled {
            self.selfreg_settings.source_version = wire::selfreg::SelfregVersion::default();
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
    }

    pub(in crate::app::shell) fn close_source_dialog(&mut self) -> bool {
        if !self.selfreg_settings.can_close_dialog() {
            return false;
        }
        self.selfreg_settings.close_dialog();
        self.selfreg_inputs.name = None;
        self.selfreg_inputs.rate = None;
        true
    }

    fn apply_selfreg_catalogs(
        &mut self,
        chains: &wire::selfreg::FocusChainsResponse,
        policies: wire::selfreg::PolicyLibraryResponse,
        sources: wire::selfreg::SignalSourcesListResponse,
        formatter: crate::format::Formatter,
    ) {
        self.selfreg_settings.chains = chains
            .chains
            .iter()
            .filter_map(|s| match &s.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition } if !s.archived => {
                    Some((definition.id.clone(), definition.name.clone()))
                }
                _ => None,
            })
            .collect();
        self.selfreg_settings.objects = chains
            .chains
            .iter()
            .filter(|s| !s.archived)
            .map(|s| match &s.definition {
                wire::selfreg::FocusDefinitionView::Chain { definition } => {
                    (definition.id.clone(), definition.name.clone())
                }
                wire::selfreg::FocusDefinitionView::Reservation { definition } => (
                    definition.id.clone(),
                    format!(
                        "{} · {}",
                        formatter.text(Msg::SelfregReserve),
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
        if sources.version >= self.selfreg_settings.source_version {
            self.selfreg_settings.source_version = sources.version;
            self.selfreg_settings.sources = sources.sources;
        }
    }
}

impl AppShell {
    pub(in crate::app::shell) fn load_selfreg_settings(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.settings_screen.selfreg_inputs.settings_generation = self
            .settings_screen
            .selfreg_inputs
            .settings_generation
            .wrapping_add(1);
        let generation = self.settings_screen.selfreg_inputs.settings_generation;
        cx.spawn(async move |this, cx| {
            let result = link.get_settings().await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.settings_screen.selfreg_inputs.settings_generation {
                    return;
                }
                match result {
                    Ok(response) => {
                        this.accept_selfreg_settings(response.selfreg.unwrap_or_default(), cx)
                    }
                    Err(error) => {
                        this.settings_screen.selfreg_settings.loading = false;
                        this.settings_screen.selfreg_settings.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn accept_selfreg_settings(
        &mut self,
        values: wire::settings::SelfregSettings,
        cx: &mut Context<Self>,
    ) {
        let enabled = bool::from(values.enabled);
        self.settings_screen.selfreg_settings.apply_settings(values);
        if self.side_panel == Some(SidePanel::SignalSourceCreate)
            && !matches!(
                self.settings_screen.selfreg_settings.dialog,
                SourceDialog::Create(_)
            )
        {
            self.side_panel = None;
        }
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
                    this.settings_screen.selfreg_settings.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
        if enabled {
            self.load_selfreg_data(cx);
        } else {
            self.settings_screen.selfreg_inputs.data_generation = self
                .settings_screen
                .selfreg_inputs
                .data_generation
                .wrapping_add(1);
            self.settings_screen.selfreg_settings.sources_loading = false;
        }
    }
    fn save_selfreg_settings(
        &mut self,
        request: wire::settings::SettingsSetRequest,
        cx: &mut Context<Self>,
    ) {
        if self.settings_screen.selfreg_settings.saving {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.settings_screen.selfreg_settings.saving = true;
        self.settings_screen.selfreg_settings.error = None;
        self.settings_screen.selfreg_settings.conflicted = false;
        self.settings_screen.selfreg_inputs.settings_generation = self
            .settings_screen
            .selfreg_inputs
            .settings_generation
            .wrapping_add(1);
        let generation = self.settings_screen.selfreg_inputs.settings_generation;
        cx.spawn(async move |this, cx| {
            let result = link.set_settings(request).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.settings_screen.selfreg_inputs.settings_generation {
                    return;
                }
                this.settings_screen.selfreg_settings.saving = false;
                match result {
                    Ok(response) => {
                        this.accept_selfreg_settings(response.selfreg.unwrap_or_default(), cx)
                    }
                    Err(error) => {
                        this.selfreg_screen.selfreg.loading = false;
                        this.selfreg_screen.selfreg.error = Some(error.code());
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
        if !self.settings_screen.selfreg_settings.enabled() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.settings_screen.selfreg_inputs.data_generation = self
            .settings_screen
            .selfreg_inputs
            .data_generation
            .wrapping_add(1);
        let generation = self.settings_screen.selfreg_inputs.data_generation;
        self.settings_screen.selfreg_settings.sources_loading = true;
        self.selfreg_screen.selfreg.loading = true;
        cx.spawn(async move |this, cx| {
            let result = load_catalogs(&link).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.settings_screen.selfreg_inputs.data_generation
                    || !this.settings_screen.selfreg_settings.enabled()
                {
                    return;
                }
                this.settings_screen.selfreg_settings.sources_loading = false;
                match result {
                    Ok((chains, policies, sources)) => {
                        this.settings_screen.apply_selfreg_catalogs(
                            &chains,
                            policies,
                            sources,
                            this.formatter,
                        );
                        this.selfreg_screen.selfreg.apply_chains(chains);
                    }
                    Err(error) => {
                        this.selfreg_screen.selfreg.loading = false;
                        this.selfreg_screen.selfreg.error = Some(error.code());
                        this.settings_screen.selfreg_settings.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn selfreg_changed(
        &mut self,
        snapshot: wire::selfreg::SelfregSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .is_some_and(|old| {
                old.instance_id == snapshot.instance_id && old.version > snapshot.version
            })
        {
            return;
        }
        self.settings_screen.observe_selfreg_snapshot(&snapshot);
        if !snapshot.enabled && self.side_panel == Some(SidePanel::SignalSourceCreate) {
            self.side_panel = None;
        }
        self.selfreg_screen
            .observe_toast_feedback(snapshot.toast_feedback);
        self.selfreg_screen.selfreg.apply_snapshot(snapshot);
        self.on_selfreg_snapshot(cx);
        cx.notify();
    }
    pub(crate) fn selfreg_conflict(&mut self, cx: &mut Context<Self>) {
        if self.page == super::super::Page::SelfReg {
            self.selfreg_screen.selfreg.version_conflict();
        }
        self.load_selfreg_data(cx);
        if self.page == super::super::Page::SelfReg {
            self.open_selfreg_page(cx);
        }
        cx.notify();
    }
    fn selfreg_settings_write_error(&mut self, error: LoadDataError, cx: &mut Context<Self>) {
        if self.settings_screen.selfreg_settings.enabled()
            && matches!(
                error.code(),
                LoadDataErrorCode::Protocol(
                    wire::ErrorKind::VersionConflict { .. } | wire::ErrorKind::SelfregStale { .. }
                )
            )
        {
            self.settings_screen.selfreg_settings.conflicted = true;
            self.load_selfreg_data(cx);
        }
        self.settings_screen.selfreg_settings.error = Some(error);
    }
    pub(in crate::app::shell) fn handle_selfreg_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != super::super::Page::Settings {
            self.settings_screen.selfreg_settings.capture = None;
        }
        if let Some(action) = self.settings_screen.selfreg_settings.capture {
            if event.keystroke.key == "escape" {
                self.settings_screen.selfreg_settings.capture = None;
                cx.notify();
                return true;
            }
            let m = event.keystroke.modifiers;
            let modifiers = u8::from(m.alt)
                | (u8::from(m.control) * 2)
                | (u8::from(m.shift) * 4)
                | (u8::from(m.platform) * 8);
            if let Some(binding) = capture_binding(&event.keystroke.key, modifiers) {
                self.settings_screen.selfreg_settings.capture = None;
                self.save_selfreg_settings(
                    SelfregSettingsCard::binding_update(action, Some(binding)),
                    cx,
                );
            }
            return true;
        }
        if event.keystroke.key == "escape"
            && !matches!(
                self.settings_screen.selfreg_settings.dialog,
                SourceDialog::Closed
            )
        {
            if self.side_panel == Some(SidePanel::SignalSourceCreate) {
                self.handle_side_panel_escape(window, cx);
            } else {
                self.close_source_dialog(cx);
            }
            return true;
        }
        false
    }
    pub(in crate::app::shell) fn open_source_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_side_panel(SidePanel::SignalSourceCreate, cx) {
            return;
        }
        self.settings_screen.selfreg_settings.open_create();
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregSourceName))
        });
        cx.subscribe(&name, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let SourceDialog::Create(d) = &mut this.settings_screen.selfreg_settings.dialog {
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
                if let SourceDialog::Create(d) = &mut this.settings_screen.selfreg_settings.dialog {
                    d.rate = input.read(cx).value().to_string();
                }
                cx.notify();
            }
        })
        .detach();
        window.focus(&name.read(cx).focus_handle(cx), cx);
        self.settings_screen.selfreg_inputs.name = Some(name);
        self.settings_screen.selfreg_inputs.rate = Some(rate);
        cx.notify();
    }
    #[cfg(feature = "preview")]
    pub(in crate::app::shell) fn configure_source_draft_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.formatter.text(Msg::SampleFocusPhoneSource);
        if let Some(input) = &self.settings_screen.selfreg_inputs.name {
            input.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        }
        if let Some(input) = &self.settings_screen.selfreg_inputs.rate {
            input.update(cx, |input, cx| input.set_value("6", window, cx));
        }
        if let SourceDialog::Create(draft) = &mut self.settings_screen.selfreg_settings.dialog {
            draft.name = name;
            draft.rate = "6".into();
            draft.kinds = vec![
                wire::selfreg::ExternalSignalKind::Start,
                wire::selfreg::ExternalSignalKind::Reserve,
                wire::selfreg::ExternalSignalKind::Report,
            ];
            draft.objects = self
                .settings_screen
                .selfreg_settings
                .objects
                .iter()
                .skip(1)
                .map(|(id, _)| id.clone())
                .collect();
        }
    }
    pub(in crate::app::shell) fn close_source_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.settings_screen.close_source_dialog() {
            return;
        }
        if self.side_panel == Some(SidePanel::SignalSourceCreate) {
            self.side_panel = None;
        }
        cx.notify();
    }
    fn create_source(&mut self, cx: &mut Context<Self>) {
        if self.settings_screen.selfreg_settings.saving {
            return;
        }
        let Some(uuid) = request_uuid() else {
            return;
        };
        let Some(request) = self.settings_screen.selfreg_settings.create_request(uuid) else {
            return;
        };
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let epoch = self.settings_screen.selfreg_settings.epoch();
        self.settings_screen.selfreg_settings.saving = true;
        self.settings_screen.selfreg_settings.error = None;
        self.settings_screen.selfreg_settings.conflicted = false;
        cx.spawn(async move |this, cx| {
            let result = link.signal_sources_create(request).await;
            let _ = this.update(cx, |this, cx| {
                this.settings_screen.selfreg_settings.saving = false;
                match result {
                    Ok(response) => {
                        this.settings_screen
                            .selfreg_settings
                            .apply_secret(response, epoch);
                        if !matches!(
                            this.settings_screen.selfreg_settings.dialog,
                            SourceDialog::Create(_)
                        ) && this.side_panel == Some(SidePanel::SignalSourceCreate)
                        {
                            this.side_panel = None;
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
    fn confirm_source_action(&mut self, cx: &mut Context<Self>) {
        if self.settings_screen.selfreg_settings.saving {
            return;
        }
        let SourceDialog::Confirm { source, action } =
            &self.settings_screen.selfreg_settings.dialog
        else {
            return;
        };
        let action = *action;
        let Some(source) = self
            .settings_screen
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
        let version = self.settings_screen.selfreg_settings.source_version;
        let epoch = self.settings_screen.selfreg_settings.epoch();
        self.settings_screen.selfreg_settings.saving = true;
        self.settings_screen.selfreg_settings.error = None;
        self.settings_screen.selfreg_settings.conflicted = false;
        cx.spawn(async move |this, cx| {
            let result = match action {
                SourceAction::Rotate => link
                    .signal_sources_rotate(wire::selfreg::SignalSourcesRotateRequest {
                        request_uuid,
                        expected_version: version,
                        source_id: source.id.clone(),
                        expected_generation: source.generation,
                    })
                    .await
                    .map(SourceResult::Secret),
                SourceAction::Toggle => link
                    .signal_sources_update(wire::selfreg::SignalSourcesUpdateRequest {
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
                    .signal_sources_delete(wire::selfreg::SignalSourcesDeleteRequest {
                        request_uuid,
                        expected_version: version,
                        source_id: source.id.clone(),
                        expected_generation: source.generation,
                    })
                    .await
                    .map(|r| SourceResult::Deleted(source.id, r)),
            };
            let _ = this.update(cx, |this, cx| {
                this.settings_screen.selfreg_settings.saving = false;
                match result {
                    Ok(SourceResult::Secret(response)) => this
                        .settings_screen
                        .selfreg_settings
                        .apply_secret(response, epoch),
                    Ok(SourceResult::Updated(response)) => {
                        this.settings_screen.selfreg_settings.source_version =
                            response.receipt.state_version;
                        this.settings_screen
                            .selfreg_settings
                            .upsert(response.source);
                        if this.settings_screen.selfreg_settings.epoch() == epoch {
                            this.close_source_dialog(cx);
                        }
                    }
                    Ok(SourceResult::Deleted(id, receipt)) => {
                        this.settings_screen.selfreg_settings.source_version =
                            receipt.state_version;
                        this.settings_screen
                            .selfreg_settings
                            .sources
                            .retain(|s| s.id != id);
                        if this.settings_screen.selfreg_settings.epoch() == epoch {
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
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let busy = self.settings_screen.selfreg_settings.saving
            || self.settings_screen.selfreg_settings.loading;
        let enabled = self.settings_screen.selfreg_settings.enabled();
        let state = if busy || !enabled {
            ControlState::Disabled
        } else {
            ControlState::Rest
        };
        let label = self.formatter.text(if enabled {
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
                        title: &self.formatter.text(Msg::SelfregEnabled),
                        description: Some(&self.formatter.text(Msg::SelfregEnabledHelp)),
                        ..Default::default()
                    },
                    ui.toggle(
                        "selfreg-enabled",
                        ToggleOptions {
                            on: enabled,
                            label: Some(&label),
                            busy: self.settings_screen.selfreg_settings.saving,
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
                                (!this.settings_screen.selfreg_settings.enabled()).into(),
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
        if let Some(values) = &self.settings_screen.selfreg_settings.values {
            let chain = values
                .hotkey_chain
                .as_ref()
                .and_then(|id| {
                    self.settings_screen
                        .selfreg_settings
                        .chains
                        .iter()
                        .find(|(candidate, _)| candidate == id)
                })
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| self.formatter.text(Msg::SelfregNoChain));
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
                            title: &self.formatter.text(Msg::SelfregHotkeys),
                            description: Some(&self.formatter.text(Msg::SelfregChainHelp)),
                            ..Default::default()
                        },
                        ui.select("selfreg-chain", Density::Standard, &chain, state)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.settings_screen.selfreg_settings.enabled()
                                    && !this.settings_screen.selfreg_settings.saving
                                {
                                    this.settings_screen.selfreg_inputs.choosing_chain =
                                        !this.settings_screen.selfreg_inputs.choosing_chain;
                                    cx.notify();
                                }
                            })),
                    ),
                );
            if self.settings_screen.selfreg_inputs.choosing_chain && enabled {
                let mut choices = ui.menu().child(
                    ui.button(
                        "selfreg-chain-none",
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregNoChain)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_screen.selfreg_inputs.choosing_chain = false;
                        this.save_selfreg_settings(SelfregSettingsCard::chain_update(None), cx);
                    })),
                );
                for (index, (id, name)) in self
                    .settings_screen
                    .selfreg_settings
                    .chains
                    .iter()
                    .enumerate()
                {
                    let id = id.clone();
                    choices = choices.child(
                        ui.button(
                            ("selfreg-chain-option", index),
                            Density::Compact,
                            ButtonContent::Label(name.clone()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_screen.selfreg_inputs.choosing_chain = false;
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
                let captured = self.settings_screen.selfreg_settings.capture == Some(action);
                let binding = values.hotkeys.binding(action);
                let failed = self
                    .settings_screen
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
                                .child(self.formatter.text(Msg::SelfregPress)),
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
                            .child(self.formatter.text(Msg::SelfregNoShortcut))
                            .into_any_element()
                    });
                    control = control.child(
                        ui.button_in_state(
                            ("selfreg-key", index),
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::SelfregChange)),
                            crate::app::widgets::ButtonStyle::Standard,
                            state,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.settings_screen.selfreg_settings.enabled()
                                && !this.settings_screen.selfreg_settings.saving
                            {
                                this.settings_screen.selfreg_settings.capture = Some(action);
                                cx.notify();
                            }
                        })),
                    );
                    if binding.is_some() {
                        control = control.child(
                            ui.button_in_state(
                                ("selfreg-clear", index),
                                Density::Compact,
                                ButtonContent::Label(self.formatter.text(Msg::SelfregClear)),
                                crate::app::widgets::ButtonStyle::Subtle,
                                state,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.settings_screen.selfreg_settings.enabled()
                                        && !this.settings_screen.selfreg_settings.saving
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
                            title: &self.formatter.text(action_message(action)),
                            error: failed
                                .then(|| self.formatter.text(Msg::SelfregConflict))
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
        if self.settings_screen.selfreg_settings.conflicted {
            card = card.child(self.formatter.text(Msg::SelfregStale));
        }
        if let Some(error) = &self.settings_screen.selfreg_settings.error {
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
            .overflow_hidden()
            .child(
                ui.setting(
                    SettingOptions {
                        icon: Some(IconName::Bot),
                        title: &self.formatter.text(Msg::SelfregSources),
                        description: Some(&self.formatter.text(Msg::SelfregSourcesHelp)),
                        ..Default::default()
                    },
                    ui.button_in_state(
                        "selfreg-source-add",
                        Density::Standard,
                        ButtonContent::IconLabel(
                            IconName::Plus,
                            self.formatter.text(Msg::SelfregSourceAdd),
                        ),
                        crate::app::widgets::ButtonStyle::Standard,
                        if self.side_panel == Some(SidePanel::SignalSourceCreate) {
                            ControlState::Disabled
                        } else {
                            state
                        },
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.settings_screen.selfreg_settings.enabled()
                            && !this.settings_screen.selfreg_settings.saving
                        {
                            this.open_source_dialog(window, cx);
                        }
                    })),
                ),
            );
        if !enabled {
            sources = sources.child(self.formatter.text(Msg::SelfregSourcesDisabled));
        } else if self.settings_screen.selfreg_settings.sources_loading {
            sources = sources.child(
                ui.skeleton_block(crate::app::widgets::SkeletonTone::Subtle)
                    .h(px(52.)),
            );
        } else if self.settings_screen.selfreg_settings.sources.is_empty() {
            sources = sources.child(
                div()
                    .p(space.l)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::SelfregSourcesEmpty)),
            );
        }
        for (index, source) in self
            .settings_screen
            .selfreg_settings
            .sources
            .iter()
            .enumerate()
        {
            let scope = source
                .scopes
                .objects
                .iter()
                .map(|id| {
                    self.settings_screen
                        .selfreg_settings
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
                .map(|kind| self.formatter.text(kind_message(*kind)))
                .collect::<Vec<_>>()
                .join(
                    if self.formatter.language() == quartz_i18n::Language::SimplifiedChinese {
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
                .unwrap_or_else(|| self.formatter.text(Msg::SelfregSourceNever));
            let summary = if source.rate.window_seconds.get() == 60 {
                self.formatter.text_with(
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
                    self.formatter.text_with(
                        Msg::SelfregSourceRateStatus,
                        &[
                            Arg::Count.with(&source.rate.max_requests.to_string()),
                            Arg::Value.with(&source.rate.window_seconds.to_string())
                        ]
                    )
                )
            };
            let secret_status = self.formatter.text_with(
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
                    if !this.settings_screen.selfreg_settings.saving {
                        if this.side_panel == Some(SidePanel::SignalSourceCreate) {
                            this.side_panel = None;
                        }
                        this.settings_screen.selfreg_settings.dialog = SourceDialog::Confirm {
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
                    this.settings_screen.selfreg_inputs.source_menu =
                        if this.settings_screen.selfreg_inputs.source_menu == Some(index) {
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
                                    self.formatter.text(if source.enabled {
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
            if self.settings_screen.selfreg_inputs.source_menu == Some(index) {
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
                            ButtonContent::Label(self.formatter.text(message)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_screen.selfreg_inputs.source_menu = None;
                            if this.side_panel == Some(SidePanel::SignalSourceCreate) {
                                this.side_panel = None;
                            }
                            this.settings_screen.selfreg_settings.dialog = SourceDialog::Confirm {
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
        if matches!(
            self.settings_screen.selfreg_settings.dialog,
            SourceDialog::Closed
        ) {
            return None;
        }
        let space = &ui.metrics.space;
        let mut content = div().flex().flex_col().gap(space.m);
        let title;
        let action_button;
        match &self.settings_screen.selfreg_settings.dialog {
            SourceDialog::Closed => return None,
            SourceDialog::Create(draft) => {
                if self.side_panel != Some(SidePanel::SignalSourceCreate) {
                    return None;
                }
                title = Msg::SelfregSourceAdd;
                content = content.child(ui.info_bar(
                    InfoBarOptions {
                        style: InfoBarStyle::Info,
                        title: None,
                        body: &self.formatter.text(Msg::SelfregSourcePermissions),
                        code: None,
                        page: false,
                    },
                    None,
                    None,
                ));
                let control_state = if self.settings_screen.selfreg_settings.saving {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                };
                if let Some(input) = &self.settings_screen.selfreg_inputs.name {
                    content = content.child(
                        ui.field(
                            FieldOptions {
                                label: Some(&self.formatter.text(Msg::SelfregSourceName)),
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
                                    .disabled(self.settings_screen.selfreg_settings.saving)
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
                                label: Some(&self.formatter.text(kind_message(kind))),
                                ..Default::default()
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.settings_screen.selfreg_settings.saving
                                && let SourceDialog::Create(draft) =
                                    &mut this.settings_screen.selfreg_settings.dialog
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
                        label: Some(&self.formatter.text(Msg::SelfregSourceKinds)),
                        ..Default::default()
                    },
                    signals,
                ));
                let selected = self
                    .settings_screen
                    .selfreg_settings
                    .objects
                    .iter()
                    .filter(|(id, _)| draft.objects.contains(id))
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(
                        if self.formatter.language() == quartz_i18n::Language::SimplifiedChinese {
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
                        this.settings_screen.selfreg_inputs.choosing_source_objects =
                            !this.settings_screen.selfreg_inputs.choosing_source_objects;
                        cx.notify();
                    })),
                );
                if self.settings_screen.selfreg_inputs.choosing_source_objects {
                    for (index, (id, name)) in self
                        .settings_screen
                        .selfreg_settings
                        .objects
                        .iter()
                        .enumerate()
                    {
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
                                    if !this.settings_screen.selfreg_settings.saving
                                        && let SourceDialog::Create(draft) =
                                            &mut this.settings_screen.selfreg_settings.dialog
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
                        label: Some(&self.formatter.text(Msg::SelfregSourceObjects)),
                        help: Some(&self.formatter.text(Msg::SelfregSourceObjectsHelp)),
                        ..Default::default()
                    },
                    objects,
                ));
                if let Some(input) = &self.settings_screen.selfreg_inputs.rate {
                    content = content.child(
                        ui.field(
                            FieldOptions {
                                label: Some(&self.formatter.text(Msg::SelfregSourceRate)),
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
                                    .disabled(self.settings_screen.selfreg_settings.saving)
                                    .ramp(ui, Ramp::Body),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_tertiary)
                                    .child(self.formatter.text(Msg::SelfregSourceRateUnit)),
                            )
                            .w(px(96.)),
                        ),
                    );
                }
                let valid = self.settings_screen.selfreg_settings.can_create()
                    && !self.settings_screen.selfreg_settings.saving;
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
                action_button =
                    Some(button.on_click(cx.listener(|this, _, _, cx| this.create_source(cx))));
            }
            SourceDialog::Confirm { source, action } => {
                let message = match action {
                    SourceAction::Toggle => {
                        if self
                            .settings_screen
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
                        ButtonContent::Label(self.formatter.text(Msg::SelfregConfirm)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_source_action(cx))),
                );
            }
            SourceDialog::Secret { source, secret } => {
                title = Msg::SelfregSourceSecret;
                let name = self
                    .settings_screen
                    .selfreg_settings
                    .sources
                    .iter()
                    .find(|item| item.id == *source)
                    .map(|item| {
                        self.formatter.text_with(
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
                                                self.formatter.text(Msg::SelfregSourceCopy),
                                            ),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if let SourceDialog::Secret { secret, .. } =
                                                    &this.settings_screen.selfreg_settings.dialog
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
                        let text = self
                            .formatter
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
                                on: self.settings_screen.selfreg_settings.secret_saved,
                                label: Some(&self.formatter.text(Msg::SelfregSecretSaved)),
                                ..Default::default()
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings_screen.selfreg_settings.secret_saved =
                                !this.settings_screen.selfreg_settings.secret_saved;
                            cx.notify();
                        })),
                    );
                action_button = Some(
                    ui.button_in_state(
                        "selfreg-secret-close",
                        Density::Standard,
                        ButtonContent::Label(self.formatter.text(Msg::SelfregSecretClose)),
                        crate::app::widgets::ButtonStyle::Accent,
                        if self.settings_screen.selfreg_settings.secret_saved {
                            ControlState::Rest
                        } else {
                            ControlState::Disabled
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.close_source_dialog(cx))),
                );
            }
        }
        if let Some(error) = &self.settings_screen.selfreg_settings.error {
            content = content.child(self.render_inline_error(ui, Msg::SelfregFailed, error));
        }
        let label = ButtonContent::Label(self.formatter.text(
            if matches!(
                self.settings_screen.selfreg_settings.dialog,
                SourceDialog::Secret { .. }
            ) {
                Msg::SelfregClose
            } else {
                Msg::SelfregCancel
            },
        ));
        let close = if self.settings_screen.selfreg_settings.saving {
            ui.disabled_button("selfreg-source-close", Density::Standard, label)
        } else {
            ui.button("selfreg-source-close", Density::Standard, label)
                .on_click(cx.listener(|this, _, _, cx| this.close_source_dialog(cx)))
        };

        if self.side_panel == Some(SidePanel::SignalSourceCreate) {
            let head = ui.panel_head(
                HeaderOptions {
                    title: &self.formatter.text(title),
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
        let secret = matches!(
            self.settings_screen.selfreg_settings.dialog,
            SourceDialog::Secret { .. }
        );
        Some(
            ui.dialog_smoke(
                ui.dialog(
                    &self.formatter.text(title),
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
#[derive(Debug)]
enum SourceResult {
    Secret(wire::selfreg::SignalSourcesSecretResponse),
    Updated(wire::selfreg::SignalSourcesUpdateResponse),
    Deleted(
        wire::selfreg::ExternalSourceId,
        wire::selfreg::SelfregReceipt,
    ),
}
fn action_message(action: wire::settings::HotkeyAction) -> Msg {
    match action {
        wire::settings::HotkeyAction::Reserve => Msg::SelfregReserve,
        wire::settings::HotkeyAction::Start => Msg::SelfregStart,
        wire::settings::HotkeyAction::Immediate => Msg::SelfregImmediate,
        wire::settings::HotkeyAction::Report => Msg::SelfregReport,
    }
}
fn kind_message(kind: wire::selfreg::ExternalSignalKind) -> Msg {
    match kind {
        wire::selfreg::ExternalSignalKind::Start => Msg::SelfregSourceTrigger,
        wire::selfreg::ExternalSignalKind::Reserve => Msg::SelfregReserve,
        wire::selfreg::ExternalSignalKind::Immediate => Msg::SelfregImmediate,
        wire::selfreg::ExternalSignalKind::Report => Msg::SelfregSourceReport,
        wire::selfreg::ExternalSignalKind::PolicyEvidence => Msg::SelfregPolicyEvidence,
        wire::selfreg::ExternalSignalKind::Heartbeat => Msg::SelfregHeartbeat,
    }
}
fn request_uuid() -> Option<wire::selfreg::SelfregRequestUuid> {
    windows::core::GUID::new()
        .ok()
        .and_then(|id| format!("{id:?}").parse().ok())
}
async fn load_catalogs(
    link: &Link,
) -> Result<
    (
        wire::selfreg::FocusChainsResponse,
        wire::selfreg::PolicyLibraryResponse,
        wire::selfreg::SignalSourcesListResponse,
    ),
    LoadDataError,
> {
    let mut chains = link
        .focus_chains(wire::selfreg::FocusChainsRequest {
            archived: Some(wire::selfreg::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = chains.next.take() {
        let next = link
            .focus_chains(wire::selfreg::FocusChainsRequest {
                archived: Some(wire::selfreg::FocusArchiveFilter::Active),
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
        .policy_library(wire::selfreg::PolicyLibraryRequest {
            archived: Some(wire::selfreg::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = policies.next.take() {
        let next = link
            .policy_library(wire::selfreg::PolicyLibraryRequest {
                archived: Some(wire::selfreg::FocusArchiveFilter::Active),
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
        .signal_sources_list(wire::selfreg::SignalSourcesListRequest {
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = sources.next.take() {
        let next = link
            .signal_sources_list(wire::selfreg::SignalSourcesListRequest {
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
