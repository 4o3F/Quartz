use quartz_schema as wire;
use std::num::NonZeroU32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceAction {
    Toggle,
    Rotate,
    Delete,
}
#[derive(Debug)]
pub(crate) enum SourceDialog {
    Closed,
    Create(SourceDraft),
    Confirm {
        source: wire::selfreg::ExternalSourceId,
        action: SourceAction,
    },
    Secret {
        source: wire::selfreg::ExternalSourceId,
        secret: wire::selfreg::OneTimeSourceSecret,
    },
}
#[derive(Debug, Default)]
pub(crate) struct SourceDraft {
    pub name: String,
    pub kinds: Vec<wire::selfreg::ExternalSignalKind>,
    pub objects: Vec<wire::selfreg::ProtocolObjectId>,
    pub rate: String,
}
#[derive(Debug)]
pub(crate) struct SelfregSettingsCard {
    pub values: Option<wire::settings::SelfregSettings>,
    pub loading: bool,
    pub saving: bool,
    pub error: Option<crate::request::LoadDataError>,
    pub conflicted: bool,
    pub capture: Option<wire::settings::HotkeyAction>,
    pub sources: Vec<wire::selfreg::ExternalSource>,
    pub source_version: wire::selfreg::SelfregVersion,
    pub objects: Vec<(wire::selfreg::ProtocolObjectId, String)>,
    pub chains: Vec<(wire::selfreg::ProtocolObjectId, String)>,
    pub dialog: SourceDialog,
    pub sources_loading: bool,
    pub secret_saved: bool,
    epoch: u64,
    shown_secrets: Vec<wire::selfreg::SelfregRequestUuid>,
}
impl Default for SelfregSettingsCard {
    fn default() -> Self {
        Self {
            values: None,
            loading: true,
            saving: false,
            error: None,
            conflicted: false,
            capture: None,
            sources: vec![],
            source_version: wire::selfreg::SelfregVersion::default(),
            objects: vec![],
            chains: vec![],
            dialog: SourceDialog::Closed,
            sources_loading: false,
            secret_saved: false,
            epoch: 0,
            shown_secrets: vec![],
        }
    }
}
impl SelfregSettingsCard {
    pub fn enabled(&self) -> bool {
        self.values.as_ref().is_some_and(|v| bool::from(v.enabled))
    }
    pub fn apply_settings(&mut self, values: wire::settings::SelfregSettings) {
        self.loading = false;
        self.saving = false;
        self.error = None;
        if values.enabled == wire::settings::SelfregEnabled::Disabled {
            self.source_version = wire::selfreg::SelfregVersion::default();
            self.conflicted = false;
            self.sources.clear();
            self.force_close_dialog();
            self.capture = None;
        }
        self.values = Some(values);
    }
    pub fn enabled_update(
        enabled: wire::settings::SelfregEnabled,
    ) -> wire::settings::SettingsSetRequest {
        wire::settings::SettingsSetRequest {
            selfreg: Some(wire::settings::SelfregUpdate {
                enabled: Some(enabled),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    pub fn binding_update(
        action: wire::settings::HotkeyAction,
        binding: Option<wire::settings::HotkeyBinding>,
    ) -> wire::settings::SettingsSetRequest {
        let mut hotkeys = wire::settings::HotkeyBindingsUpdate::default();
        match action {
            wire::settings::HotkeyAction::Reserve => hotkeys.reserve = Some(binding),
            wire::settings::HotkeyAction::Start => hotkeys.start = Some(binding),
            wire::settings::HotkeyAction::Immediate => hotkeys.immediate = Some(binding),
            wire::settings::HotkeyAction::Report => hotkeys.report = Some(binding),
        }
        wire::settings::SettingsSetRequest {
            selfreg: Some(wire::settings::SelfregUpdate {
                hotkeys: Some(hotkeys),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    pub fn chain_update(
        chain: Option<wire::selfreg::ProtocolObjectId>,
    ) -> wire::settings::SettingsSetRequest {
        wire::settings::SettingsSetRequest {
            selfreg: Some(wire::settings::SelfregUpdate {
                hotkey_chain: Some(chain),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    pub fn conflicts(&self) -> impl Iterator<Item = &wire::settings::HotkeyRegistration> {
        self.values
            .iter()
            .flat_map(|v| &v.hotkey_status)
            .filter(|r| {
                matches!(
                    r.result,
                    wire::settings::HotkeyRegistrationResult::Failed { .. }
                )
            })
    }
    pub fn can_close_dialog(&self) -> bool {
        !self.saving && (!matches!(self.dialog, SourceDialog::Secret { .. }) || self.secret_saved)
    }
    pub fn close_dialog(&mut self) {
        if self.saving {
            return;
        }
        self.force_close_dialog();
    }
    pub fn force_close_dialog(&mut self) {
        self.dialog = SourceDialog::Closed;
        self.secret_saved = false;
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub fn open_create(&mut self) {
        if self.saving {
            return;
        }
        self.close_dialog();
        self.dialog = SourceDialog::Create(SourceDraft {
            rate: "60".into(),
            ..Default::default()
        });
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn can_create(&self) -> bool {
        let SourceDialog::Create(draft) = &self.dialog else {
            return false;
        };
        !draft.name.trim().is_empty()
            && !draft.kinds.is_empty()
            && draft.rate.trim().parse::<NonZeroU32>().is_ok()
            && (draft
                .kinds
                .iter()
                .all(|k| *k == wire::selfreg::ExternalSignalKind::Heartbeat)
                || !draft.objects.is_empty())
    }
    pub fn create_request(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<wire::selfreg::SignalSourcesCreateRequest> {
        let SourceDialog::Create(draft) = &self.dialog else {
            return None;
        };
        let max_requests = draft.rate.trim().parse::<NonZeroU32>().ok()?;
        if draft.name.trim().is_empty()
            || draft.kinds.is_empty()
            || (draft
                .kinds
                .iter()
                .any(|k| *k != wire::selfreg::ExternalSignalKind::Heartbeat)
                && draft.objects.is_empty())
        {
            return None;
        }
        Some(wire::selfreg::SignalSourcesCreateRequest {
            request_uuid,
            expected_version: wire::selfreg::SELFREG_CREATE_VERSION,
            name: draft.name.trim().into(),
            scopes: wire::selfreg::ExternalSourceScope {
                kinds: draft.kinds.clone(),
                objects: draft.objects.clone(),
            },
            rate: wire::selfreg::ExternalSourceRate {
                max_requests,
                window_seconds: NonZeroU32::new(60)?,
            },
        })
    }
    pub fn apply_secret(
        &mut self,
        response: wire::selfreg::SignalSourcesSecretResponse,
        epoch: u64,
    ) {
        if response.receipt.state_version < self.source_version {
            self.saving = false;
            return;
        }
        self.source_version = response.receipt.state_version;
        self.upsert(response.source.clone());
        self.saving = false;
        let seen = self.shown_secrets.contains(&response.receipt.request_uuid);
        if !seen {
            self.shown_secrets.push(response.receipt.request_uuid);
        }
        if epoch == self.epoch && !seen && self.enabled() {
            self.secret_saved = false;
            self.dialog = match response.secret {
                Some(secret) => SourceDialog::Secret {
                    source: response.source.id,
                    secret,
                },
                None => SourceDialog::Closed,
            };
        }
    }
    pub fn upsert(&mut self, source: wire::selfreg::ExternalSource) {
        if let Some(old) = self.sources.iter_mut().find(|s| s.id == source.id) {
            *old = source;
        } else {
            self.sources.push(source);
        }
    }
}

pub(crate) fn capture_binding(key: &str, modifiers: u8) -> Option<wire::settings::HotkeyBinding> {
    let key = if key.len() == 1 {
        let key = key.as_bytes().first()?.to_ascii_uppercase();
        (key.is_ascii_alphanumeric()).then_some(key)?
    } else {
        match key {
            "space" => 0x20,
            "enter" => 0x0d,
            "tab" => 0x09,
            "backspace" => 0x08,
            "delete" => 0x2e,
            "insert" => 0x2d,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" => 0x21,
            "pagedown" => 0x22,
            "left" => 0x25,
            "up" => 0x26,
            "right" => 0x27,
            "down" => 0x28,
            _ => {
                let number = key
                    .strip_prefix('f')
                    .and_then(|n| n.parse::<u8>().ok())
                    .filter(|n| (1..=24).contains(n))?;
                0x6f_u8.checked_add(number)?
            }
        }
    };
    (modifiers & !15 == 0 && (modifiers != 0 || (0x70..=0x87).contains(&key)))
        .then_some(wire::settings::HotkeyBinding { modifiers, key })
}
pub(crate) fn binding_label(binding: wire::settings::HotkeyBinding) -> String {
    let mut parts = vec![];
    for (mask, name) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
        if binding.modifiers & mask != 0 {
            parts.push(name.to_owned());
        }
    }
    parts.push(match binding.key {
        b'0'..=b'9' | b'A'..=b'Z' => char::from(binding.key).to_string(),
        0x70..=0x87 => format!("F{}", binding.key - 0x6f),
        0x20 => "Space".into(),
        0x0d => "Enter".into(),
        0x09 => "Tab".into(),
        0x08 => "Backspace".into(),
        0x2e => "Delete".into(),
        0x2d => "Insert".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        key => format!("0x{key:02X}"),
    });
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response() -> wire::selfreg::SignalSourcesSecretResponse {
        serde_json::from_value(serde_json::json!({
            "source": {
                "id": "00000000-0000-4000-8000-000000000001",
                "name": "AHK",
                "scopes": {
                    "kinds": [
                        "heartbeat"
                    ],
                    "objects": []
                },
                "rate": {
                    "max_requests": 60,
                    "window_seconds": 60
                },
                "enabled": true,
                "generation": 1,
                "created_at": 0,
                "rotated_at": null,
                "last_seen": null
            },
            "receipt": {
                "request_uuid": "00000000-0000-4000-8000-000000000002",
                "event_ids": [],
                "state_version": 7
            },
            "secret": "secret-once"
        }))
        .expect("response")
    }
    #[test]
    fn secret_close_requires_acknowledgment_and_resets_for_next_secret() {
        let mut model = SelfregSettingsCard::default();
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
        model.open_create();
        let epoch = model.epoch();
        model.apply_secret(response(), epoch);
        assert!(!model.can_close_dialog());
        model.secret_saved = true;
        assert!(model.can_close_dialog());
        model.saving = true;
        assert!(!model.can_close_dialog());
        model.saving = false;
        model.close_dialog();
        assert!(!model.secret_saved);
        model.open_create();
        let epoch = model.epoch();
        let mut next = response();
        next.receipt.request_uuid = "00000000-0000-4000-8000-000000000004"
            .parse()
            .expect("request id");
        model.apply_secret(next, epoch);
        assert!(!model.can_close_dialog());
    }

    #[test]
    fn hotkey_changes_and_conflicts() {
        let mut model = SelfregSettingsCard::default();
        let mut values = wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        };
        values
            .hotkey_status
            .push(wire::settings::HotkeyRegistration {
                action: wire::settings::HotkeyAction::Reserve,
                binding: capture_binding("r", 7).expect("binding"),
                result: wire::settings::HotkeyRegistrationResult::Failed { code: 1409 },
            });
        model.apply_settings(values);
        assert!(model.enabled());
        assert_eq!(model.conflicts().count(), 1);
        assert_eq!(
            binding_label(capture_binding("s", 7).expect("binding")),
            "Ctrl+Alt+Shift+S"
        );
        assert!(capture_binding("shift", 4).is_none());
        let req = SelfregSettingsCard::binding_update(wire::settings::HotkeyAction::Start, None);
        assert_eq!(
            req.selfreg.expect("update").hotkeys.expect("keys").start,
            Some(None)
        );
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Disabled,
            ..Default::default()
        });
        assert!(!model.enabled());
    }
    #[test]
    fn hotkey_capture_requires_modifiers_except_for_function_keys() {
        for key in [
            "a",
            "0",
            "space",
            "enter",
            "tab",
            "backspace",
            "delete",
            "insert",
            "home",
            "end",
            "pageup",
            "pagedown",
            "left",
            "up",
            "right",
            "down",
        ] {
            assert!(capture_binding(key, 0).is_none(), "{key}");
            for modifier in [1, 2, 4, 8] {
                assert!(
                    capture_binding(key, modifier).is_some(),
                    "{key}: {modifier}"
                );
            }
        }
        for number in 1..=24 {
            let key = format!("f{number}");
            assert!(capture_binding(&key, 0).is_some(), "{key}");
            assert!(capture_binding(&key, 15).is_some(), "{key}");
            assert!(capture_binding(&key, 16).is_none(), "{key}");
        }
        for key in ["f0", "f25", "escape", "shift", "é"] {
            assert!(capture_binding(key, 0).is_none(), "{key}");
            assert!(capture_binding(key, 2).is_none(), "{key}");
        }
        assert!(capture_binding("a", 16).is_none());
    }
    #[test]
    fn secret_is_not_reopened_on_retry_or_after_dialog_close() {
        let mut model = SelfregSettingsCard::default();
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
        model.open_create();
        let epoch = model.epoch();
        model.apply_secret(response(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Secret { .. }));
        assert!(!format!("{model:?}").contains("secret-once"));
        model.close_dialog();
        model.apply_secret(response(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Closed));
        model.open_create();
        let epoch = model.epoch();
        model.close_dialog();
        let mut res = response();
        res.receipt.request_uuid = "00000000-0000-4000-8000-000000000003".parse().expect("id");
        model.apply_secret(res, epoch);
        assert!(matches!(model.dialog, SourceDialog::Closed));
    }
    #[test]
    fn saving_preserves_dialog_epoch_and_the_returned_secret() {
        let mut model = SelfregSettingsCard::default();
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
        model.open_create();
        let epoch = model.epoch();
        model.saving = true;
        model.close_dialog();
        model.open_create();
        assert_eq!(model.epoch(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Create(_)));
        model.apply_secret(response(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Secret { .. }));
        assert!(!model.saving);
        model.close_dialog();
        assert!(matches!(model.dialog, SourceDialog::Closed));
        assert_ne!(model.epoch(), epoch);
    }
    #[test]
    fn disabling_during_save_closes_the_dialog_and_invalidates_the_secret_response() {
        for apply_settings in [false, true] {
            let mut model = SelfregSettingsCard::default();
            let enabled = wire::settings::SelfregSettings {
                enabled: wire::settings::SelfregEnabled::Enabled,
                ..Default::default()
            };
            model.apply_settings(enabled.clone());
            model.open_create();
            let epoch = model.epoch();
            model.saving = true;
            if apply_settings {
                model.apply_settings(wire::settings::SelfregSettings {
                    enabled: wire::settings::SelfregEnabled::Disabled,
                    ..Default::default()
                });
            } else {
                model.values.as_mut().expect("settings").enabled =
                    wire::settings::SelfregEnabled::Disabled;
                model.force_close_dialog();
            }
            assert!(matches!(model.dialog, SourceDialog::Closed));
            assert_ne!(model.epoch(), epoch);
            model.apply_settings(enabled);
            model.apply_secret(response(), epoch);
            assert!(matches!(model.dialog, SourceDialog::Closed));
        }
    }
    #[test]
    fn sources_use_create_version_and_explicit_scopes() {
        let mut model = SelfregSettingsCard {
            source_version: wire::selfreg::SelfregVersion(9),
            ..Default::default()
        };
        model.open_create();
        let SourceDialog::Create(d) = &mut model.dialog else {
            panic!("draft")
        };
        d.name = "AHK".into();
        d.kinds.push(wire::selfreg::ExternalSignalKind::Start);
        let id = "00000000-0000-4000-8000-000000000003".parse().expect("id");
        assert!(model.create_request(id).is_none());
        let SourceDialog::Create(d) = &mut model.dialog else {
            panic!("draft")
        };
        d.objects
            .push("00000000-0000-4000-8000-000000000001".parse().expect("id"));
        let id = "00000000-0000-4000-8000-000000000003".parse().expect("id");
        let request = model.create_request(id).expect("request");
        assert_eq!(
            request.expected_version,
            wire::selfreg::SELFREG_CREATE_VERSION
        );
        assert_eq!(
            request.scopes.kinds,
            vec![wire::selfreg::ExternalSignalKind::Start]
        );
        assert_eq!(request.scopes.objects.len(), 1);
        assert_eq!(model.source_version, wire::selfreg::SelfregVersion(9));
    }
    #[test]
    fn disabled_protocol_drops_secrets_and_old_receipts_cannot_restore_them() {
        let mut model = SelfregSettingsCard::default();
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
        model.open_create();
        let epoch = model.epoch();
        model.apply_secret(response(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Secret { .. }));
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Disabled,
            ..Default::default()
        });
        assert!(matches!(model.dialog, SourceDialog::Closed));
        model.apply_secret(response(), epoch);
        assert!(matches!(model.dialog, SourceDialog::Closed));
        assert_eq!(
            serde_json::to_value(SelfregSettingsCard::enabled_update(
                wire::settings::SelfregEnabled::Enabled
            ))
            .expect("json")
            .get("selfreg")
            .expect("selfreg")
            .get("enabled")
            .expect("enabled"),
            true
        );
    }
    #[test]
    fn rotated_source_is_not_replaced_by_an_older_receipt() {
        let mut model = SelfregSettingsCard::default();
        model.apply_settings(wire::settings::SelfregSettings {
            enabled: wire::settings::SelfregEnabled::Enabled,
            ..Default::default()
        });
        model.open_create();
        let epoch = model.epoch();
        let mut newer = response();
        newer.source.generation = wire::selfreg::ExternalSourceGeneration(2);
        newer.receipt.state_version = wire::selfreg::SelfregVersion(8);
        model.apply_secret(newer, epoch);
        model.close_dialog();
        model.apply_secret(response(), epoch);
        assert_eq!(
            model.sources.first().expect("source").generation,
            wire::selfreg::ExternalSourceGeneration(2)
        );
        assert!(matches!(model.dialog, SourceDialog::Closed));
    }
    #[test]
    fn source_dialog_cannot_close_until_its_save_finishes() {
        let mut model = SelfregSettingsCard::default();
        model.open_create();
        model.saving = true;
        assert!(!model.can_close_dialog());
        model.close_dialog();
        assert!(matches!(model.dialog, SourceDialog::Create(_)));
        model.saving = false;
        assert!(model.can_close_dialog());
        model.close_dialog();
        assert!(matches!(model.dialog, SourceDialog::Closed));
    }
}
