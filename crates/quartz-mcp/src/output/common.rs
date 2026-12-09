use quartz_schema::{
    query::{Activity, ApplicationId, ApplicationRef, CategoryRef, WorkEntity},
    settings::McpPrivacy,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::detailed;

#[derive(Debug, Serialize)]
pub(super) struct CategoryOutput {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin_key: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tendency: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}
pub(super) fn category(value: &CategoryRef, privacy: McpPrivacy) -> CategoryOutput {
    match value {
        CategoryRef::Unclassified => CategoryOutput {
            kind: "unclassified",
            uuid: None,
            builtin_key: None,
            tendency: None,
            name: None,
        },
        CategoryRef::Classified { category: c } => CategoryOutput {
            kind: "classified",
            uuid: Some(c.uuid.0.clone()),
            builtin_key: Some(json!(c.builtin_key)),
            tendency: Some(json!(c.tendency)),
            name: if detailed(privacy) {
                c.name.clone()
            } else {
                None
            },
        },
    }
}
#[derive(Debug, Serialize)]
pub(super) struct AppOutput<'a> {
    id: ApplicationId,
    exe_name: &'a Option<String>,
    display_name: &'a str,
}
pub(super) fn app(value: &ApplicationRef) -> AppOutput<'_> {
    AppOutput {
        id: value.id,
        exe_name: &value.exe_name,
        display_name: &value.display_name,
    }
}
pub(super) fn work(value: &WorkEntity, privacy: McpPrivacy) -> Option<Value> {
    match value {
        WorkEntity::App {
            id,
            exe_name,
            display_name,
        } => Some(json!({
            "kind":"app",
            "id":id,
            "exe_name":exe_name,
            "display_name":display_name,
        })),
        WorkEntity::Document {
            app,
            document,
            project,
            profile,
            ..
        } if detailed(privacy) => Some(json!({
            "kind":"document",
            "app_id":app,
            "document":document,
            "project":project,
            "profile":profile,
        })),
        WorkEntity::Website { domain } if detailed(privacy) => Some(json!({
            "kind":"website",
            "domain":domain,
        })),
        _ => None,
    }
}

pub(super) fn activity(value: &Activity) -> Value {
    match value {
        Activity::Active => json!({"kind":"active"}),
        Activity::ActiveOverride { .. } => json!({"kind":"active_override"}),
        Activity::OfflineActivity { .. } => json!({"kind":"offline_activity"}),
        Activity::Idle => json!({"kind":"idle"}),
        Activity::NoForeground => json!({"kind":"no_foreground"}),
        Activity::Excluded => json!({"kind":"excluded"}),
        Activity::Stopped { reasons } => json!({
            "kind":"stopped",
            "reasons":reasons,
        }),
        Activity::Gap { reason } => json!({
            "kind":"gap",
            "reason":reason,
        }),
    }
}
