//! Category request execution and shared read/write wire conversion.

use super::{ExecuteCategoryCommandError, Store};
use crate::error::{DataError, DataErrorKind};
use crate::store::diagnostics::WriteFailure;
use quartz_domain::categories::{self as domain, CategoryArchiveState};
use quartz_schema as wire;

/// Response from a category mutation, before transport serialization.
#[derive(Debug)]
pub enum CategoryWriteResponse {
    Category(wire::categories::CategoryResponse),
    Accepted,
}

/// Converts a stored category into its editable wire representation.
pub(crate) fn category_entity(
    entity: domain::CategoryEntity,
) -> Result<wire::categories::EditableCategory, DataError> {
    Ok(wire::categories::EditableCategory {
        uuid: entity
            .uuid
            .0
            .parse()
            .map_err(|_| WriteFailure::Identity.into_data_error())?,
        builtin_key: entity.builtin_key,
        parent_uuid: entity
            .values
            .parent_uuid
            .map(|uuid| uuid.0.parse())
            .transpose()
            .map_err(|_| WriteFailure::Identity.into_data_error())?,
        name: entity.values.name.map(String::from),
        color: entity.values.color,
        tendency: entity.values.tendency,
        sort_order: entity.sort_order,
        archived: entity.archive_state == CategoryArchiveState::Archived,
    })
}
/// Classifies category read and mutation failures for the calling application.
pub(crate) fn category_error(error: ExecuteCategoryCommandError) -> DataError {
    let kind = match error {
        ExecuteCategoryCommandError::Validation { source } => match source {
            domain::EditCategoryError::NotFound => DataErrorKind::CategoryNotFound,
            domain::EditCategoryError::BuiltinIdentityViolation => DataErrorKind::Forbidden,
            domain::EditCategoryError::OrderOverflow => DataErrorKind::VersionExhausted,
            domain::EditCategoryError::BlankName
            | domain::EditCategoryError::NameTooLong
            | domain::EditCategoryError::ReservedName
            | domain::EditCategoryError::MissingName
            | domain::EditCategoryError::InvalidParent
            | domain::EditCategoryError::Cycle
            | domain::EditCategoryError::ReorderSetMismatch => DataErrorKind::BadRequest,
        },
        ExecuteCategoryCommandError::Database { source } => {
            return WriteFailure::database(&source).into_data_error();
        }
        ExecuteCategoryCommandError::Version { source } => {
            return WriteFailure::version(&source).into_data_error();
        }
        ExecuteCategoryCommandError::InvalidStoredCategory => {
            return WriteFailure::StoredCategory.into_data_error();
        }
    };
    DataError::new(kind)
}

/// Category transaction or snapshot selected by the IPC operation.
#[derive(Debug)]
pub enum CategoryMutation {
    Create(wire::categories::CategoriesCreateRequest),
    Update(wire::categories::CategoriesUpdateRequest),
    Reorder(wire::categories::CategoriesReorderRequest),
    Archive(wire::categories::CategoriesArchiveRequest),
}
impl CategoryMutation {
    /// Commits the requested category edit and converts its response.
    ///
    /// # Errors
    /// Returns category validation, storage, version, or stored-identity failures.
    pub fn execute(self, store: &mut Store) -> Result<CategoryWriteResponse, DataError> {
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
                return Ok(CategoryWriteResponse::Accepted);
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
    fn values(entity: wire::categories::CategoryEdit) -> Result<domain::CategoryValues, DataError> {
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
    fn response(entity: domain::CategoryEntity) -> Result<CategoryWriteResponse, DataError> {
        category_entity(entity).map(|entity| {
            CategoryWriteResponse::Category(wire::categories::CategoryResponse { entity })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataDirectory;
    use crate::error::DataErrorKind as ErrorKind;
    use quartz_domain::categories::IncludeArchivedCategories;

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
            let create = CategoryMutation::Create(wire::categories::CategoriesCreateRequest {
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
            let rename = CategoryMutation::Update(wire::categories::CategoriesUpdateRequest {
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
        crate::store::test_support::set_category_name(&mut store, &uuid, "builtin:development")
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
        CategoryMutation::Update(wire::categories::CategoriesUpdateRequest {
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
