//! Category wire conversion and database-actor execution.

use super::dispatch::WriteResponse;
use quartz_data::store::{ExecuteCategoryCommandError, Store};
use quartz_domain::categories::{self as domain, CategoryArchiveState};
use quartz_protocol::ProtocolError;
use quartz_schema as wire;
fn category_error(error: ExecuteCategoryCommandError) -> ProtocolError {
    super::data_error::data_error(quartz_data::query::read::category_error(error))
}
fn category_entity(
    entity: domain::CategoryEntity,
) -> Result<wire::categories::EditableCategory, ProtocolError> {
    quartz_data::query::read::category_entity(entity).map_err(super::data_error::data_error)
}

/// Category transaction or snapshot selected by the IPC operation.
#[derive(Debug)]
pub enum CategoryRequest {
    Create(wire::categories::CategoriesCreateRequest),
    Update(wire::categories::CategoriesUpdateRequest),
    Reorder(wire::categories::CategoriesReorderRequest),
    Archive(wire::categories::CategoriesArchiveRequest),
}
impl CategoryRequest {
    pub(crate) fn execute(self, store: &mut Store) -> Result<WriteResponse, ProtocolError> {
        let entity = match self {
            Self::Create(request) => {
                let uuid = domain::CategoryUuid(request.entity.uuid.to_string());
                // Preserve UUID retry semantics before validating replacement values.
                if let Some(entity) = store.category(&uuid).map_err(category_error)? {
                    return Self::response(entity);
                }
                let values = Self::values(request.entity.into())?;
                store.create_category(domain::CreateCategory { uuid, values })
            }
            Self::Update(request) => {
                let uuid = domain::CategoryUuid(request.entity.uuid.to_string());
                let values = Self::values(request.entity)?;
                store.update_category(domain::UpdateCategory { uuid, values })
            }
            Self::Reorder(request) => {
                store
                    .reorder_categories(domain::ReorderCategories {
                        parent_uuid: request
                            .parent_uuid
                            .map(|uuid| domain::CategoryUuid(uuid.to_string())),
                        uuids: request
                            .uuids
                            .into_iter()
                            .map(|uuid| domain::CategoryUuid(uuid.to_string()))
                            .collect(),
                    })
                    .map_err(category_error)?;
                return Ok(WriteResponse::Accepted(wire::status::AcceptedBody));
            }
            Self::Archive(request) => store.archive_category(domain::ArchiveCategory {
                uuid: domain::CategoryUuid(request.uuid.to_string()),
                state: if request.archived {
                    CategoryArchiveState::Archived
                } else {
                    CategoryArchiveState::Active
                },
            }),
        }
        .map_err(category_error)?;
        Self::response(entity)
    }
    fn values(
        entity: wire::categories::CategoryEdit,
    ) -> Result<domain::CategoryValues, ProtocolError> {
        Ok(domain::CategoryValues {
            parent_uuid: entity
                .parent_uuid
                .map(|uuid| domain::CategoryUuid(uuid.to_string())),
            name: entity
                .name
                .map(|name| name.parse())
                .transpose()
                .map_err(|source| {
                    category_error(ExecuteCategoryCommandError::Validation { source })
                })?,
            color: entity.color,
            tendency: entity.tendency,
        })
    }
    fn response(entity: domain::CategoryEntity) -> Result<WriteResponse, ProtocolError> {
        category_entity(entity)
            .map(|entity| WriteResponse::Category(wire::categories::CategoryResponse { entity }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_data::DataDirectory;
    use quartz_domain::categories::IncludeArchivedCategories;
    use quartz_protocol::ErrorKind;

    #[test]
    fn create_and_rename_reject_reserved_names_as_bad_request() {
        let directory = tempfile::tempdir().expect("isolated database");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("builtins");
        for name in [
            "builtin:development",
            "builtin:future",
            "71f5a800-423a-4000-8000-000000000001",
        ] {
            let create = CategoryRequest::Create(wire::categories::CategoriesCreateRequest {
                entity: wire::categories::NewCategory {
                    uuid: "00000000-0000-4000-8000-000000000001"
                        .parse()
                        .expect("UUID"),
                    parent_uuid: None,
                    name: Some(name.into()),
                    color: "neutral".parse().expect("valid category color"),
                    tendency: wire::CategoryTendency::Neutral,
                },
            });
            let rename = CategoryRequest::Update(wire::categories::CategoriesUpdateRequest {
                entity: wire::categories::CategoryEdit {
                    uuid: quartz_domain::categories::builtin_uuid(
                        domain::BuiltinCategory::Development,
                    )
                    .0
                    .parse()
                    .expect("UUID"),
                    parent_uuid: None,
                    name: Some(name.into()),
                    color: "neutral".parse().expect("valid category color"),
                    tendency: wire::CategoryTendency::Neutral,
                },
            });
            for command in [create, rename] {
                let before = store
                    .category_listing(IncludeArchivedCategories::Include)
                    .expect("before");
                let error = command.execute(&mut store).expect_err("reserved name");
                assert_eq!(error.kind, ErrorKind::BadRequest);
                let after = store
                    .category_listing(IncludeArchivedCategories::Include)
                    .expect("after");
                assert_eq!(after.entities, before.entities);
                assert_eq!(after.metadata_version, before.metadata_version);
            }
        }
    }

    #[test]
    fn legacy_reserved_names_remain_readable_and_can_be_renamed() {
        let directory = tempfile::tempdir().expect("isolated database");
        let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("builtins");
        let uuid = quartz_domain::categories::builtin_uuid(domain::BuiltinCategory::Learning);
        quartz_data::store::test_support::set_category_name(
            &mut store,
            &uuid,
            "builtin:development",
        )
        .expect("legacy name");
        let listed = store
            .list_categories(IncludeArchivedCategories::Include)
            .expect("legacy names can be read");
        assert_eq!(
            listed
                .iter()
                .find(|entity| entity.uuid == uuid)
                .expect("learning")
                .values
                .name
                .as_ref()
                .expect("legacy name")
                .as_str(),
            "builtin:development"
        );
        CategoryRequest::Update(wire::categories::CategoriesUpdateRequest {
            entity: wire::categories::CategoryEdit {
                uuid: uuid.0.parse().expect("UUID"),
                parent_uuid: None,
                name: Some("Renamed".into()),
                color: "neutral".parse().expect("valid category color"),
                tendency: wire::CategoryTendency::Neutral,
            },
        })
        .execute(&mut store)
        .expect("rename legacy name");
        let listed = store
            .list_categories(IncludeArchivedCategories::Include)
            .expect("renamed categories");
        assert_eq!(
            listed
                .iter()
                .find(|entity| entity.uuid == uuid)
                .expect("learning")
                .values
                .name
                .as_ref()
                .expect("name")
                .as_str(),
            "Renamed"
        );
    }

    #[test]
    fn store_error_maps_not_found_forbidden_and_order_overflow_specifically() {
        let map = |source: domain::EditCategoryError| {
            category_error(ExecuteCategoryCommandError::Validation { source }).kind
        };
        assert_eq!(
            map(domain::EditCategoryError::NotFound),
            ErrorKind::CategoryNotFound
        );
        assert_eq!(
            map(domain::EditCategoryError::BuiltinIdentityViolation),
            ErrorKind::Forbidden
        );
        assert_eq!(
            map(domain::EditCategoryError::OrderOverflow),
            ErrorKind::VersionExhausted
        );
        assert_eq!(
            map(domain::EditCategoryError::BlankName),
            ErrorKind::BadRequest
        );
        assert_eq!(
            map(domain::EditCategoryError::ReorderSetMismatch),
            ErrorKind::BadRequest
        );
    }
}
