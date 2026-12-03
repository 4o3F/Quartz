//! Small read-only operations admitted independently of user writes.
use super::{QUERY_MAX_RESPONSE_BYTES, fit_single_list};
use crate::{
    rules::registry::RegistryShell,
    store::{Store, categories::ExecuteCategoryCommandError, diagnostics::WriteFailure},
};
use quartz_domain::categories::{self as domain, CategoryArchiveState, IncludeArchivedCategories};
use quartz_protocol::{self as wire, ErrorKind, ProtocolError};

/// Read-only IPC work admitted through the existing query channel.
#[derive(Debug)]
pub enum ReadRequest {
    Categories(wire::categories::CategoriesListRequest),
    DataInfo,
    RuleValidation(wire::rules::RulesTextValidateRequest),
}
/// Original response bodies, serialized without an additional variant tag.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ReadResponse {
    Categories(wire::categories::CategoriesListResponse),
    DataInfo(wire::data::DataInfoResponse),
    RuleValidation(wire::rules::RulesTextValidateResponse),
}
impl ReadRequest {
    pub fn decode(op: wire::Op, body: serde_json::Value) -> Result<Self, serde_json::Error> {
        match op {
            wire::Op::CategoriesList => serde_json::from_value(body).map(Self::Categories),
            wire::Op::RulesTextValidate => serde_json::from_value(body).map(Self::RuleValidation),
            wire::Op::DataInfo => {
                serde_json::from_value::<wire::data::DataInfoRequest>(body).map(|_| Self::DataInfo)
            }
            _ => unreachable!("read decoding follows operation dispatch"),
        }
    }
    pub fn execute(
        self,
        store: &mut Store,
        registry: &RegistryShell,
    ) -> Result<ReadResponse, ProtocolError> {
        match self {
            Self::Categories(request) => {
                let mut reader = store
                    .take_query_reader()
                    .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
                let result = list_categories(&mut reader, request).map(ReadResponse::Categories);
                store.return_query_reader(reader);
                result
            }
            Self::DataInfo => store
                .data_info()
                .map(ReadResponse::DataInfo)
                .map_err(|error| WriteFailure::data_info(&error).into_protocol_error()),
            Self::RuleValidation(request) => {
                crate::rules::write::RuleMutation::validate(request, registry)
                    .map(ReadResponse::RuleValidation)
            }
        }
    }
}
/// Converts a stored category into its editable wire representation.
pub fn category_entity(
    entity: domain::CategoryEntity,
) -> Result<wire::categories::EditableCategory, ProtocolError> {
    Ok(wire::categories::EditableCategory {
        uuid: entity
            .uuid
            .0
            .parse()
            .map_err(|_| WriteFailure::Identity.into_protocol_error())?,
        builtin_key: entity.builtin_key,
        parent_uuid: entity
            .values
            .parent_uuid
            .map(|uuid| uuid.0.parse())
            .transpose()
            .map_err(|_| WriteFailure::Identity.into_protocol_error())?,
        name: entity.values.name.map(String::from),
        color: entity.values.color,
        tendency: entity.values.tendency,
        sort_order: entity.sort_order,
        archived: entity.archive_state == CategoryArchiveState::Archived,
    })
}
/// Maps category read and mutation failures to their existing protocol errors.
pub fn category_error(error: ExecuteCategoryCommandError) -> ProtocolError {
    let kind = match error {
        ExecuteCategoryCommandError::Validation { source } => match source {
            domain::EditCategoryError::NotFound => ErrorKind::CategoryNotFound,
            domain::EditCategoryError::BuiltinIdentityViolation => ErrorKind::Forbidden,
            domain::EditCategoryError::OrderOverflow => ErrorKind::VersionExhausted,
            domain::EditCategoryError::BlankName
            | domain::EditCategoryError::NameTooLong
            | domain::EditCategoryError::ReservedName
            | domain::EditCategoryError::MissingName
            | domain::EditCategoryError::InvalidParent
            | domain::EditCategoryError::Cycle
            | domain::EditCategoryError::ReorderSetMismatch => ErrorKind::BadRequest,
        },
        ExecuteCategoryCommandError::Database { source } => {
            return WriteFailure::database(&source).into_protocol_error();
        }
        ExecuteCategoryCommandError::Version { source } => {
            return WriteFailure::version(&source).into_protocol_error();
        }
        ExecuteCategoryCommandError::InvalidStoredCategory => {
            return WriteFailure::StoredCategory.into_protocol_error();
        }
    };
    ProtocolError::new(kind)
}
fn list_categories(
    store: &mut crate::store::ReadOnlyStore,
    request: wire::categories::CategoriesListRequest,
) -> Result<wire::categories::CategoriesListResponse, ProtocolError> {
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
        QUERY_MAX_RESPONSE_BYTES,
        |r| &mut r.entities,
        |r| r.truncated = true,
    )
    .map_err(|_| ProtocolError::new(ErrorKind::Internal))
}
