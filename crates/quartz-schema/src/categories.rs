//! Category editing bodies and metadata-versioned list responses.

use crate::{BuiltinCategory, CategoryColor, CategoryTendency, Uuid, query::QueryVersions};
use serde::{Deserialize, Serialize};

/// Maximum categories returned in a single `categories.list` response.
pub const CATEGORIES_MAX_ENTITIES: usize = 500;

/// Category selection for hierarchy listing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoriesListRequest {
    #[serde(default)]
    pub include_archived: bool,
}

/// Complete editable values, with a client-supplied durable identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoryEdit {
    pub uuid: Uuid,
    pub parent_uuid: Option<Uuid>,
    pub name: Option<String>,
    pub color: CategoryColor,
    pub tendency: CategoryTendency,
}
/// New category values; the tendency defaults to neutral.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCategory {
    pub uuid: Uuid,
    pub parent_uuid: Option<Uuid>,
    pub name: Option<String>,
    pub color: CategoryColor,
    #[serde(default = "NewCategory::neutral")]
    pub tendency: CategoryTendency,
}
impl NewCategory {
    fn neutral() -> CategoryTendency {
        CategoryTendency::Neutral
    }
}
impl From<NewCategory> for CategoryEdit {
    fn from(entity: NewCategory) -> Self {
        Self {
            uuid: entity.uuid,
            parent_uuid: entity.parent_uuid,
            name: entity.name,
            color: entity.color,
            tendency: entity.tendency,
        }
    }
}
/// Creates a category or returns the original entity on a UUID retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoriesCreateRequest {
    pub entity: NewCategory,
}
/// Replaces the complete editable values of an existing category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoriesUpdateRequest {
    pub entity: CategoryEdit,
}
/// Sets the complete sibling order, keeping archived siblings in their existing slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoriesReorderRequest {
    pub parent_uuid: Option<Uuid>,
    pub uuids: Vec<Uuid>,
}
/// Sets one category's final archive state without changing descendants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoriesArchiveRequest {
    pub uuid: Uuid,
    pub archived: bool,
}
/// Stored category metadata for editing; database row identifiers stay private.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditableCategory {
    pub uuid: Uuid,
    pub builtin_key: Option<BuiltinCategory>,
    pub parent_uuid: Option<Uuid>,
    pub name: Option<String>,
    pub color: CategoryColor,
    pub tendency: CategoryTendency,
    pub sort_order: i64,
    pub archived: bool,
}
/// Stored entity returned after create, update, or archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryResponse {
    pub entity: EditableCategory,
}
/// Hierarchy preorder listing bound to the current metadata version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoriesListResponse {
    pub entities: Vec<EditableCategory>,
    pub versions: QueryVersions,
    pub truncated: bool,
}
