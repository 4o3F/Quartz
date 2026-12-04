mod render;
use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::settings::{SettingsScreen, host::SettingsEvent},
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
impl<Focus> SettingsScreen<Focus> {
    pub(in crate::app::shell) fn observe_selfreg_snapshot(
        &mut self,
        snapshot: &wire::selfreg::SelfregSnapshot,
    ) {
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

    pub(in crate::app::shell) fn close_source_dialog_state(&mut self) -> bool {
        if !self.selfreg_settings.can_close_dialog() {
            return false;
        }
        self.selfreg_settings.close_dialog();
        self.selfreg_inputs.name = None;
        self.selfreg_inputs.rate = None;
        true
    }

    pub(in crate::app::shell::pages::settings) fn apply_selfreg_catalogs(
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

impl SettingsScreen {
    pub(in crate::app::shell) fn load_selfreg_settings(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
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
    pub(in crate::app::shell) fn accept_selfreg_settings(
        &mut self,
        values: wire::settings::SelfregSettings,
        cx: &mut Context<Self>,
    ) {
        let enabled = bool::from(values.enabled);
        self.selfreg_settings.apply_settings(values);
        if !matches!(self.selfreg_settings.dialog, SourceDialog::Create(_)) {
            cx.emit(SettingsEvent::SourcePanel(false));
        }
        cx.emit(SettingsEvent::Enabled(self.selfreg_settings.enabled()));
        let Some(link) = self.link.clone() else {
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
    pub(in crate::app::shell::pages::settings) fn save_selfreg_settings(
        &mut self,
        request: wire::settings::SettingsSetRequest,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_settings.saving {
            return;
        }
        let Some(link) = self.link.clone() else {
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
                        cx.emit(SettingsEvent::CatalogError(error.code()));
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
        let Some(link) = self.link.clone() else {
            return;
        };
        self.selfreg_inputs.data_generation = self.selfreg_inputs.data_generation.wrapping_add(1);
        let generation = self.selfreg_inputs.data_generation;
        self.selfreg_settings.sources_loading = true;
        cx.emit(SettingsEvent::CatalogLoading);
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
                        this.apply_selfreg_catalogs(&chains, policies, sources, this.formatter);
                        cx.emit(SettingsEvent::Chains(chains));
                    }
                    Err(error) => {
                        cx.emit(SettingsEvent::CatalogError(error.code()));
                        this.selfreg_settings.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::app::shell::pages::settings) fn selfreg_settings_write_error(
        &mut self,
        error: LoadDataError,
        cx: &mut Context<Self>,
    ) {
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
    pub(in crate::app::shell) fn handle_page_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(action) = self.selfreg_settings.capture {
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
        false
    }
    pub(in crate::app::shell) fn open_source_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SettingsEvent::SourcePanel(true));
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
    #[cfg(feature = "preview")]
    pub(in crate::app::shell) fn configure_source_draft_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.formatter.text(Msg::SampleFocusPhoneSource);
        if let Some(input) = &self.selfreg_inputs.name {
            input.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        }
        if let Some(input) = &self.selfreg_inputs.rate {
            input.update(cx, |input, cx| input.set_value("6", window, cx));
        }
        if let SourceDialog::Create(draft) = &mut self.selfreg_settings.dialog {
            draft.name = name;
            draft.rate = "6".into();
            draft.kinds = vec![
                wire::selfreg::ExternalSignalKind::Start,
                wire::selfreg::ExternalSignalKind::Reserve,
                wire::selfreg::ExternalSignalKind::Report,
            ];
            draft.objects = self
                .selfreg_settings
                .objects
                .iter()
                .skip(1)
                .map(|(id, _)| id.clone())
                .collect();
        }
    }
    pub(in crate::app::shell) fn close_source_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.close_source_dialog_state() {
            return;
        }
        cx.emit(SettingsEvent::SourcePanel(false));
        cx.notify();
    }
    pub(in crate::app::shell::pages::settings) fn create_source(&mut self, cx: &mut Context<Self>) {
        if self.selfreg_settings.saving {
            return;
        }
        let Some(uuid) = request_uuid() else {
            return;
        };
        let Some(request) = self.selfreg_settings.create_request(uuid) else {
            return;
        };
        let Some(link) = self.link.clone() else {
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
                    Ok(response) => {
                        this.selfreg_settings.apply_secret(response, epoch);
                        if !matches!(this.selfreg_settings.dialog, SourceDialog::Create(_)) {
                            cx.emit(SettingsEvent::SourcePanel(false));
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
    pub(in crate::app::shell::pages::settings) fn confirm_source_action(
        &mut self,
        cx: &mut Context<Self>,
    ) {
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
        let Some(link) = self.link.clone() else {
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
    wire::Uuid::new_v4()
        .ok()
        .map(wire::selfreg::SelfregRequestUuid)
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
