//! Small read-only operations admitted independently of user writes.
use crate::budget::fit_single_list;
use crate::error::{DataError, DataErrorKind};
use crate::store::categories::{category_entity, category_error};
use crate::{
    rules::registry::RegistryShell,
    store::{Store, diagnostics::WriteFailure},
};
use quartz_domain::categories::IncludeArchivedCategories;
use quartz_schema as wire;

/// System defaults, autostart state, and current hotkey registration for a settings read.
#[derive(Debug, Clone)]
pub struct SettingsReadContext {
    pub system: wire::settings::EffectiveUiSettings,
    pub autostart: wire::settings::AutostartEnabled,
    pub hotkey_status: Vec<wire::settings::HotkeyRegistration>,
}

/// Read-only IPC work admitted through the existing query channel.
#[derive(Debug)]
pub enum ReadRequest {
    SettingsGet,
    Categories(wire::categories::CategoriesListRequest),
    DataInfo,
    RuleValidation(wire::rules::RulesTextValidateRequest),
}
/// Original response bodies, serialized without an additional variant tag.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ReadResponse {
    Settings(wire::settings::SettingsResponse),
    Categories(wire::categories::CategoriesListResponse),
    DataInfo(wire::data::DataInfoResponse),
    RuleValidation(wire::rules::RulesTextValidateResponse),
}
impl ReadRequest {
    pub fn execute(
        self,
        limits: super::QueryLimits,
        store: &mut Store,
        registry: &RegistryShell,
        settings: Option<SettingsReadContext>,
    ) -> Result<ReadResponse, DataError> {
        match self {
            Self::SettingsGet => {
                let context = settings.ok_or_else(|| DataError::new(DataErrorKind::Internal))?;
                let mut reader = store
                    .take_query_reader()
                    .ok_or_else(|| DataError::new(DataErrorKind::Internal))?;
                let result = reader
                    .settings_response(context.system, context.autostart)
                    .map(|mut response| {
                        if let Some(selfreg) = &mut response.selfreg {
                            selfreg.hotkey_status = context.hotkey_status;
                        }
                        ReadResponse::Settings(response)
                    })
                    .map_err(|error| WriteFailure::setting(&error).into_data_error());
                store.return_query_reader(reader);
                result
            }
            Self::Categories(request) => {
                let mut reader = store
                    .take_query_reader()
                    .ok_or_else(|| DataError::new(DataErrorKind::Internal))?;
                let result = list_categories(limits.max_response_bytes, &mut reader, request)
                    .map(ReadResponse::Categories);
                store.return_query_reader(reader);
                result
            }
            Self::DataInfo => store
                .data_info()
                .map(ReadResponse::DataInfo)
                .map_err(|error| WriteFailure::data_info(&error).into_data_error()),
            Self::RuleValidation(request) => crate::rules::write::RuleMutation::validate(
                request,
                registry,
                limits.max_rule_response_bytes,
            )
            .map(ReadResponse::RuleValidation),
        }
    }
}
fn list_categories(
    max_response_bytes: usize,
    store: &mut crate::store::ReadOnlyStore,
    request: wire::categories::CategoriesListRequest,
) -> Result<wire::categories::CategoriesListResponse, DataError> {
    let selection = if request.include_archived {
        IncludeArchivedCategories::Include
    } else {
        IncludeArchivedCategories::Exclude
    };
    let listing = store.category_listing(selection).map_err(category_error)?;
    let versions =
        wire::query::QueryVersions(format!("categories.v1:{}", listing.metadata_version));
    let truncated = listing.entities.len() > wire::categories::CATEGORIES_MAX_ENTITIES;
    let entities = listing
        .entities
        .into_iter()
        .take(wire::categories::CATEGORIES_MAX_ENTITIES)
        .map(category_entity)
        .collect::<Result<Vec<_>, _>>()?;
    let response = wire::categories::CategoriesListResponse {
        entities,
        versions,
        truncated,
    };
    fit_single_list(
        response,
        max_response_bytes,
        |r| &mut r.entities,
        |r| r.truncated = true,
    )
    .map_err(|_| DataError::new(DataErrorKind::Internal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        data_directory::DataDirectory,
        store::settings::{SettingKey, Settings},
    };

    #[test]
    fn rule_validation_uses_the_supplied_rule_budget() {
        let mut fixture = crate::store::query::test_support::QueryFixture::new(0);
        let registry = RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let result = ReadRequest::RuleValidation(wire::rules::RulesTextValidateRequest {
            key: "user.budget".into(),
            base_version: 0,
            text: "invalid TOML".into(),
        })
        .execute(
            super::super::QueryLimits {
                max_rule_response_bytes: 0,
                ..crate::store::test_support::QUERY_LIMITS
            },
            &mut fixture.store,
            &registry,
            None,
        );
        assert_eq!(
            result.expect_err("rule budget").kind,
            DataErrorKind::BadRequest
        );
    }
    #[test]
    fn settings_get_returns_reader_after_corrupt_settings_without_repairing_them() {
        let directory = tempfile::tempdir().expect("settings database");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("builtin categories");
        let registry = RegistryShell::open(
            &mut store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let context = SettingsReadContext {
            system: wire::settings::EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: wire::state::UiLanguage::English,
                locale: None,
            },
            autostart: Default::default(),
            hotkey_status: Vec::new(),
        };
        Settings::new(&mut store.writer)
            .corrupt(SettingKey::UiLanguage, "invalid")
            .expect("corrupt settings");
        for _ in 0..2 {
            assert_eq!(
                ReadRequest::SettingsGet
                    .execute(
                        crate::store::test_support::QUERY_LIMITS,
                        &mut store,
                        &registry,
                        Some(context.clone())
                    )
                    .expect_err("invalid stored setting")
                    .kind,
                DataErrorKind::Internal
            );
            let reader = store
                .take_query_reader()
                .expect("failed read returns the reader");
            store.return_query_reader(reader);
        }
        Settings::new(&mut store.writer)
            .corrupt(SettingKey::UiLanguage, r#""en""#)
            .expect("restore valid settings");
        assert!(
            matches!(
                ReadRequest::SettingsGet.execute(
                    crate::store::test_support::QUERY_LIMITS,
                    &mut store,
                    &registry,
                    Some(context)
                ),
                Ok(ReadResponse::Settings(_))
            ),
            "the reader remains usable after failure"
        );
    }
    #[test]
    fn category_read_uses_the_supplied_response_budget() {
        let mut fixture = crate::store::query::test_support::QueryFixture::new(0);
        let registry = RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let request = || {
            ReadRequest::Categories(wire::categories::CategoriesListRequest {
                include_archived: false,
            })
        };
        let full = request()
            .execute(
                crate::store::test_support::QUERY_LIMITS,
                &mut fixture.store,
                &registry,
                None,
            )
            .expect("category listing");
        let budget = crate::budget::JsonBytes::measure(&full).expect("category JSON") - 1;
        let bounded = request()
            .execute(
                super::super::QueryLimits {
                    max_response_bytes: budget,
                    ..crate::store::test_support::QUERY_LIMITS
                },
                &mut fixture.store,
                &registry,
                None,
            )
            .expect("bounded categories");
        assert!(crate::budget::JsonBytes::measure(&bounded).expect("bounded JSON") <= budget);
        let (ReadResponse::Categories(full), ReadResponse::Categories(bounded)) = (full, bounded)
        else {
            panic!("category response");
        };
        assert!(bounded.truncated);
        assert!(bounded.entities.len() < full.entities.len());
        assert_eq!(bounded.versions, full.versions);
    }
}
