use quartz_data::store::{
    DeleteSubject, annotation_commands as annotations, settings_commands as settings,
};
use quartz_schema::{annotations as wire_annotations, settings as wire_settings};

pub(crate) struct StoreInput<T>(pub(crate) T);

impl From<wire_settings::ResidentUpdate> for StoreInput<settings::ResidentPatch> {
    fn from(value: wire_settings::ResidentUpdate) -> Self {
        Self(settings::ResidentPatch {
            enabled: value.enabled.map(bool::from),
        })
    }
}
impl From<wire_settings::PrewarmUpdate> for StoreInput<settings::PrewarmPatch> {
    fn from(value: wire_settings::PrewarmUpdate) -> Self {
        Self(settings::PrewarmPatch {
            enabled: value.enabled.map(bool::from),
            on_battery: value.on_battery.map(bool::from),
        })
    }
}
impl From<wire_settings::HotkeyBindingsUpdate> for StoreInput<settings::HotkeyBindingsPatch> {
    fn from(value: wire_settings::HotkeyBindingsUpdate) -> Self {
        Self(settings::HotkeyBindingsPatch {
            reserve: value.reserve,
            start: value.start,
            immediate: value.immediate,
            report: value.report,
        })
    }
}
impl From<wire_settings::SelfregUpdate> for StoreInput<settings::SelfregSettingsPatch> {
    fn from(value: wire_settings::SelfregUpdate) -> Self {
        Self(settings::SelfregSettingsPatch {
            enabled: value.enabled.map(bool::from),
            hotkey_chain: value.hotkey_chain.map(|id| id.map(|id| id.0)),
            hotkeys: value.hotkeys.map(|value| StoreInput::from(value).0),
        })
    }
}
impl From<wire_settings::McpUpdate> for StoreInput<settings::McpPatch> {
    fn from(value: wire_settings::McpUpdate) -> Self {
        Self(settings::McpPatch {
            enabled: value.enabled,
            privacy: value.privacy,
            allow_write: value.allow_write,
        })
    }
}
impl From<wire_settings::SettingsSetRequest> for StoreInput<settings::SettingsPatch> {
    fn from(value: wire_settings::SettingsSetRequest) -> Self {
        Self(settings::SettingsPatch {
            mcp: value.mcp.map(|value| StoreInput::from(value).0),
            title_retention: value.title_retention,
            resident: value.resident.map(|value| StoreInput::from(value).0),
            prewarm: value.prewarm.map(|value| StoreInput::from(value).0),
            language: value.language,
            hour_cycle: value.hour_cycle,
            first_day_of_week: value.first_day_of_week,
            selfreg: value.selfreg.map(|value| StoreInput::from(value).0),
        })
    }
}
impl From<wire_annotations::CreateAnnotation> for StoreInput<annotations::CreateAnnotation> {
    fn from(value: wire_annotations::CreateAnnotation) -> Self {
        Self(annotations::CreateAnnotation {
            uuid: value.uuid,
            kind: value.kind,
            values: value.values,
        })
    }
}
impl From<wire_annotations::UpdateAnnotation> for StoreInput<annotations::UpdateAnnotation> {
    fn from(value: wire_annotations::UpdateAnnotation) -> Self {
        Self(annotations::UpdateAnnotation {
            uuid: value.uuid,
            kind: value.kind,
            values: value.values,
        })
    }
}
impl From<wire_annotations::AnnotationsCreateRequest>
    for StoreInput<annotations::CreateAnnotations>
{
    fn from(value: wire_annotations::AnnotationsCreateRequest) -> Self {
        Self(annotations::CreateAnnotations {
            entities: value
                .entities
                .into_iter()
                .map(|value| StoreInput::from(value).0)
                .collect(),
        })
    }
}
impl From<wire_annotations::AnnotationsUpdateRequest>
    for StoreInput<annotations::UpdateAnnotations>
{
    fn from(value: wire_annotations::AnnotationsUpdateRequest) -> Self {
        Self(annotations::UpdateAnnotations {
            entities: value
                .entities
                .into_iter()
                .map(|value| StoreInput::from(value).0)
                .collect(),
        })
    }
}
impl From<wire_annotations::AnnotationsDeleteRequest>
    for StoreInput<annotations::DeleteAnnotations>
{
    fn from(value: wire_annotations::AnnotationsDeleteRequest) -> Self {
        Self(annotations::DeleteAnnotations { uuids: value.uuids })
    }
}
impl From<quartz_schema::data::DataDeleteSubject> for StoreInput<DeleteSubject> {
    fn from(value: quartz_schema::data::DataDeleteSubject) -> Self {
        Self(match value {
            quartz_schema::data::DataDeleteSubject::App { exe } => DeleteSubject::App { exe },
            quartz_schema::data::DataDeleteSubject::Domain { domain } => {
                DeleteSubject::Domain { domain }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_commands_preserve_final_values_and_optional_kind() {
        let request: wire_annotations::AnnotationsCreateRequest =
            serde_json::from_value(serde_json::json!({"entities":[{
                "uuid":"ABCDEF00-0000-4000-8000-000000000001",
                "kind":"note", "start_utc_ms":-100, "end_utc_ms":200,
                "category":{"kind":"builtin","key":"learning"},
                "label_preset":"rest", "label":"", "note":"会议"
            }]}))
            .expect("create request");
        let expected = request.entities[0].clone();
        let command = StoreInput::from(request).0;
        let entity = &command.entities[0];
        assert_eq!(entity.uuid, expected.uuid);
        assert_eq!(entity.kind, expected.kind);
        assert_eq!(entity.values.start_utc_ms, -100);
        assert_eq!(entity.values.end_utc_ms, 200);
        assert_eq!(
            entity.values.category,
            Some(quartz_types::AnnotationCategory::Builtin {
                key: quartz_types::BuiltinCategory::Learning
            })
        );
        assert_eq!(entity.values.label_preset, expected.values.label_preset);
        assert_eq!(entity.values.label.as_deref(), Some(""));
        assert_eq!(entity.values.note.as_deref(), Some("会议"));
        let request: wire_annotations::AnnotationsUpdateRequest =
            serde_json::from_value(serde_json::json!({"entities":[{
                "uuid":expected.uuid, "start_utc_ms":10,"end_utc_ms":20
            }]}))
            .expect("update request");
        let update = StoreInput::from(request).0;
        assert_eq!(update.entities[0].uuid, expected.uuid);
        assert_eq!(update.entities[0].kind, None);
        assert_eq!(update.entities[0].values.category, None);
        assert_eq!(update.entities[0].values.label, None);
        let delete = StoreInput::from(wire_annotations::AnnotationsDeleteRequest {
            uuids: vec![expected.uuid.clone(), expected.uuid.clone()],
        })
        .0;
        assert_eq!(delete.uuids, vec![expected.uuid.clone(), expected.uuid]);
    }

    #[test]
    fn subject_commands_preserve_exact_app_and_domain_strings() {
        for (wire, expected) in [
            (
                quartz_schema::data::DataDeleteSubject::App {
                    exe: "Editor.EXE".into(),
                },
                DeleteSubject::App {
                    exe: "Editor.EXE".into(),
                },
            ),
            (
                quartz_schema::data::DataDeleteSubject::Domain {
                    domain: "Example.COM".into(),
                },
                DeleteSubject::Domain {
                    domain: "Example.COM".into(),
                },
            ),
        ] {
            assert_eq!(StoreInput::from(wire).0, expected);
        }
    }
}
