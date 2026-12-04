//! Shared rule-validation fixture.
use super::*;
#[derive(Debug)]
pub struct ValidationFixture {
    pub directory: tempfile::TempDir,
    pub store: Store,
    pub registry: RegistryShell,
}
impl ValidationFixture {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().expect("isolated validation database");
        let mut store = Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
            .expect("store");
        store.seed_categories().expect("categories");
        let registry = RegistryShell::open(&mut store, UtcInstant::try_from(0).expect("UTC"))
            .expect("registry");
        Self {
            directory,
            store,
            registry,
        }
    }
    pub fn validate(
        &self,
        key: &str,
        base_version: u32,
        text: &str,
    ) -> Result<wire::rules::RulesTextValidateResponse, DataError> {
        RuleMutation::validate(
            wire::rules::RulesTextValidateRequest {
                key: key.into(),
                base_version,
                text: text.into(),
            },
            &self.registry,
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        )
    }
    pub fn edit(&mut self, key: &str, base_version: u32, text: &str) {
        RuleMutation::Edit(wire::rules::RuleSetsEditRequest {
            key: key.into(),
            base_version,
            text: text.into(),
        })
        .execute(
            &mut self.registry,
            &mut self.store,
            UtcInstant::try_from(0).expect("UTC"),
            crate::store::test_support::QUERY_LIMITS.max_rule_response_bytes,
        )
        .expect("edit");
    }
}

impl Default for ValidationFixture {
    fn default() -> Self {
        Self::new()
    }
}
