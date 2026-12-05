use super::*;
use quartz_schema::{
    BuiltinCategory as WireBuiltinCategory, CategoryTendency, Uuid,
    categories::{CategoriesListResponse, EditableCategory},
    query::QueryVersions,
};
fn uuid(suffix: u16) -> Uuid {
    format!("00000000-0000-4000-8000-{suffix:012}")
        .parse()
        .expect("valid test UUID")
}

fn editable_category(
    suffix: u16,
    parent: Option<u16>,
    builtin_key: Option<WireBuiltinCategory>,
    name: Option<&str>,
    color: &str,
    tendency: CategoryTendency,
    archived: bool,
) -> EditableCategory {
    EditableCategory {
        uuid: uuid(suffix),
        builtin_key,
        parent_uuid: parent.map(uuid),
        name: name.map(str::to_owned),
        color: color.parse().expect("valid category color"),
        tendency,
        sort_order: i64::from(suffix),
        archived,
    }
}

fn loaded_categories_page() -> Categories {
    let mut page = Categories::new();
    let CategoryEffect::LoadCategories {
        generation: categories_generation,
    } = page.reload_categories()
    else {
        panic!("opening the page must request categories");
    };
    let response = CategoriesListResponse {
        entities: vec![
            editable_category(
                1,
                None,
                Some(WireBuiltinCategory::Development),
                None,
                "cat.8",
                CategoryTendency::Focus,
                false,
            ),
            editable_category(
                2,
                Some(1),
                None,
                Some("Backend"),
                "cat.2",
                CategoryTendency::Focus,
                false,
            ),
            editable_category(
                3,
                None,
                None,
                Some("Old client"),
                "cat.9",
                CategoryTendency::Neutral,
                true,
            ),
            editable_category(
                4,
                None,
                Some(WireBuiltinCategory::Learning),
                Some("Deep study"),
                "cat.1",
                CategoryTendency::Focus,
                false,
            ),
        ],
        versions: QueryVersions("categories.v1:4".to_owned()),
        truncated: false,
    };
    page.apply_categories_loaded(categories_generation, Ok(response));
    page
}

#[test]
fn category_list_mapping_and_archived_filtering() {
    let mut page = loaded_categories_page();
    assert_eq!(page.archived_visibility(), ArchivedVisibility::Hidden);
    assert_eq!(page.archived_category_count(), 1);

    let active = page.active_categories();
    assert_eq!(active.len(), 3);
    let dev = active.first().expect("development");
    assert_eq!(
        dev.origin,
        CategoryOrigin::Builtin(BuiltinCategory::Development)
    );
    assert_eq!(
        dev.display_name,
        CategoryName::Builtin(BuiltinCategory::Development)
    );
    assert_eq!(dev.color, CategoryColor::Palette(PaletteSlot::numbered(8)));
    assert_eq!(dev.tendency, Tendency::Focus);
    assert_eq!(dev.depth, 0);

    let backend = active.get(1).expect("backend child");
    assert_eq!(backend.origin, CategoryOrigin::User);
    assert_eq!(
        backend.display_name,
        CategoryName::Custom("Backend".to_owned())
    );
    assert_eq!(backend.depth, 1);

    let learning = active.get(2).expect("renamed builtin");
    assert_eq!(
        learning.origin,
        CategoryOrigin::Builtin(BuiltinCategory::Learning)
    );
    assert_eq!(
        learning.display_name,
        CategoryName::Custom("Deep study".to_owned())
    );
    assert_eq!(learning.custom_name.as_deref(), Some("Deep study"));
    assert!(!page.categories().expect("catalog").truncated);

    assert!(
        page.visible_archived_categories().is_empty(),
        "archived categories stay hidden until toggled visible"
    );
    page.toggle_archived_visibility();
    assert_eq!(page.archived_visibility(), ArchivedVisibility::Visible);
    let archived = page.visible_archived_categories();
    assert_eq!(archived.len(), 1);
    assert_eq!(
        archived.first().expect("archived").display_name,
        CategoryName::Custom("Old client".to_owned())
    );
}

#[test]
fn create_category_rejects_blank_and_reserved_names_without_request() {
    let mut page = loaded_categories_page();
    let new_id = uuid(99);
    page.begin_create_category(new_id.clone());
    assert_eq!(
        page.category_editor().expect("editor").color,
        CategoryColor::Palette(PaletteSlot::numbered(3)),
        "default color picks the first unused palette slot"
    );

    page.set_category_editor_name("   \t ".to_owned());
    assert_eq!(
        page.submit_category_editor(),
        CategoryEffect::None,
        "blank name must not emit a create request"
    );
    assert_eq!(
        page.category_editor().expect("editor").validation_error,
        Some(ValidateCategoryNameError::Blank)
    );

    page.set_category_editor_name("builtin:development".to_owned());
    assert_eq!(page.submit_category_editor(), CategoryEffect::None);
    assert_eq!(
        page.category_editor().expect("editor").validation_error,
        Some(ValidateCategoryNameError::Reserved)
    );

    page.set_category_editor_name("x".repeat(MAX_CATEGORY_NAME_SCALARS + 1));
    assert_eq!(page.submit_category_editor(), CategoryEffect::None);
    assert_eq!(
        page.category_editor().expect("editor").validation_error,
        Some(ValidateCategoryNameError::TooLong)
    );

    page.set_category_editor_name("  Research  ".to_owned());
    page.set_category_editor_color(CategoryColor::Palette(PaletteSlot::numbered(5)));
    page.set_category_editor_tendency(Tendency::Focus);
    let effect = page.submit_category_editor();
    assert!(matches!(
        effect,
        CategoryEffect::MutateCategory {
            mutation: CategoryMutation::Create(wire::categories::CategoriesCreateRequest {
                entity: wire::categories::NewCategory {
                    ref uuid,
                    parent_uuid: None,
                    ref name,
                    ref color,
                    tendency: CategoryTendency::Focus,
                }
            }),
            ..
        } if *uuid == new_id && name.as_deref() == Some("Research") && *color == CategoryColor::Palette(PaletteSlot::numbered(5))
    ));
}

#[test]
fn archive_category_requires_inline_confirmation() {
    let mut page = loaded_categories_page();
    let target = uuid(2);

    assert_eq!(
        page.confirm_archive_category(&target),
        CategoryEffect::None,
        "archive without prior confirmation request must do nothing"
    );
    assert_eq!(page.archive_confirmation(), &ArchiveConfirmation::Idle);

    page.request_archive_category(&target);
    assert_eq!(
        page.archive_confirmation(),
        &ArchiveConfirmation::Pending {
            uuid: target.clone()
        }
    );
    assert_eq!(
        page.confirm_archive_category(&uuid(1)),
        CategoryEffect::None,
        "confirming a different category must do nothing"
    );

    let effect = page.confirm_archive_category(&target);
    assert!(matches!(
        effect,
        CategoryEffect::MutateCategory {
            mutation: CategoryMutation::Archive(wire::categories::CategoriesArchiveRequest {
                ref uuid,
                archived: true,
            }),
            ..
        } if *uuid == target
    ));
    assert_eq!(page.archive_confirmation(), &ArchiveConfirmation::Idle);
}

#[test]
fn reorder_up_at_top_is_a_noop_and_preserves_archived_siblings() {
    let mut page = loaded_categories_page();
    let top_root = uuid(1);
    let second_active_root = uuid(4);
    let archived_root = uuid(3);
    let only_child = uuid(2);

    let catalog = page.categories().expect("catalog");
    assert!(!catalog.can_reorder(&top_root, ReorderDirection::Up));
    assert!(catalog.can_reorder(&top_root, ReorderDirection::Down));
    assert!(catalog.can_reorder(&second_active_root, ReorderDirection::Up));
    assert!(!catalog.can_reorder(&second_active_root, ReorderDirection::Down));

    assert_eq!(
        page.reorder_category(&top_root, ReorderDirection::Up),
        CategoryEffect::None,
        "moving up at the top of a sibling group is a no-op"
    );
    assert_eq!(
        page.reorder_category(&second_active_root, ReorderDirection::Down),
        CategoryEffect::None,
        "moving down at the bottom of a sibling group is a no-op"
    );
    assert_eq!(
        page.reorder_category(&only_child, ReorderDirection::Up),
        CategoryEffect::None
    );

    let effect = page.reorder_category(&second_active_root, ReorderDirection::Up);
    assert!(matches!(
        effect,
        CategoryEffect::MutateCategory {
            mutation: CategoryMutation::Reorder(wire::categories::CategoriesReorderRequest {
                parent_uuid: None,
                ref uuids,
            }),
            ..
        } if *uuids == vec![second_active_root.clone(), archived_root.clone(), top_root.clone()]
    ));
}

#[test]
fn category_drop_gap_math_preserves_archives_and_rejects_other_parents() {
    let page = loaded_categories_page();
    let catalog = page.categories().expect("catalog");
    assert_eq!(
        catalog
            .drop_anchor(&uuid(1), false)
            .expect("before parent")
            .uuid,
        uuid(1)
    );
    assert_eq!(
        catalog
            .drop_anchor(&uuid(1), true)
            .expect("after subtree")
            .uuid,
        uuid(2)
    );
    assert_eq!(
        catalog
            .drop_anchor(&uuid(4), true)
            .expect("after leaf")
            .uuid,
        uuid(4)
    );
    for (from, target, after) in [(1, 1, false), (1, 1, true), (1, 4, false), (4, 1, true)] {
        assert!(
            catalog
                .drop_request(&uuid(from), &uuid(target), after)
                .is_none()
        );
    }
    for (from, target, after) in [(1, 4, true), (4, 1, false)] {
        let request = catalog
            .drop_request(&uuid(from), &uuid(target), after)
            .expect("move");
        assert_eq!(request.uuids, vec![uuid(4), uuid(3), uuid(1)]);
    }
    for (from, target) in [(3, 1), (1, 3), (2, 1), (1, 2), (99, 1), (1, 99)] {
        assert!(
            catalog
                .drop_request(&uuid(from), &uuid(target), false)
                .is_none()
        );
    }
}

#[test]
fn category_drop_moves_across_multiple_siblings_in_one_request() {
    let page = loaded_categories_page();
    let mut catalog = page.categories().expect("catalog").clone();
    let template = catalog.find(&uuid(4)).expect("active root").clone();
    for id in [5, 6] {
        let mut item = template.clone();
        item.uuid = uuid(id);
        catalog.items.push(item);
    }
    for (from, target, after, expected) in [
        (1, 6, false, vec![4, 3, 5, 1, 6]),
        (1, 6, true, vec![4, 3, 5, 6, 1]),
        (6, 4, false, vec![1, 3, 6, 4, 5]),
        (6, 4, true, vec![1, 3, 4, 6, 5]),
    ] {
        let request = catalog
            .drop_request(&uuid(from), &uuid(target), after)
            .expect("move");
        assert_eq!(
            request.uuids,
            expected.into_iter().map(uuid).collect::<Vec<_>>()
        );
    }
    catalog.truncated = true;
    assert!(catalog.drop_request(&uuid(1), &uuid(6), true).is_none());
    let mut page = loaded_categories_page();
    assert!(matches!(
        page.drop_category(&uuid(1), &uuid(4), true),
        CategoryEffect::MutateCategory {
            mutation: CategoryMutation::Reorder(_),
            ..
        }
    ));
    assert_eq!(
        page.drop_category(&uuid(4), &uuid(1), false),
        CategoryEffect::None
    );
}

#[test]
fn category_mutation_success_reloads_list_and_errors_preserve_state() {
    let mut page = loaded_categories_page();
    page.begin_edit_category(&uuid(4));
    page.reset_builtin_editor_name();
    let CategoryEffect::MutateCategory {
        mutation,
        generation,
    } = page.submit_category_editor()
    else {
        panic!("resetting builtin name and saving emits update mutation");
    };
    assert!(matches!(
        mutation,
        CategoryMutation::Update(wire::categories::CategoriesUpdateRequest {
            entity: wire::categories::CategoryEdit { name: None, .. }
        })
    ));
    assert_eq!(page.category_mutating(), MutationActivity::Busy);

    let reload = page.apply_category_mutation_finished(generation, Ok(()));
    assert_eq!(page.category_mutating(), MutationActivity::Idle);
    assert!(page.category_editor().is_none());
    assert!(
        matches!(reload, CategoryEffect::LoadCategories { .. }),
        "successful category mutation must reload the category list"
    );
    assert!(matches!(page.categories_state(), LoadState::Loading));

    // Failed mutation surfaces an inline notice without wiping loaded categories.
    let mut failing_page = loaded_categories_page();
    let CategoryEffect::MutateCategory { generation, .. } = failing_page.restore_category(&uuid(3))
    else {
        panic!("restoring archived category emits mutation");
    };
    assert_eq!(
        failing_page.apply_category_mutation_finished(generation, Err(LoadDataError::InvalidData)),
        CategoryEffect::None
    );
    assert!(failing_page.category_mutation_notice().is_some());
    assert!(failing_page.categories().is_some());
}

#[test]
fn rule_entry_category_resolution_handles_active_archived_and_unknown() {
    let mut page = loaded_categories_page();
    assert_eq!(
        page.resolve_entry_category(&uuid(1)),
        ResolvedCategory::Active {
            name: CategoryName::Builtin(BuiltinCategory::Development),
            color: CategoryColor::Palette(PaletteSlot::numbered(8)),
        }
    );
    assert_eq!(
        page.resolve_entry_category(&uuid(2)),
        ResolvedCategory::Active {
            name: CategoryName::Custom("Backend".to_owned()),
            color: CategoryColor::Palette(PaletteSlot::numbered(2)),
        }
    );
    assert_eq!(
        page.resolve_entry_category(&uuid(3)),
        ResolvedCategory::Missing,
        "archived categories resolve as missing on rule entries"
    );
    assert_eq!(
        page.resolve_entry_category(&uuid(999)),
        ResolvedCategory::Missing,
        "unknown category UUIDs resolve as missing without raw UUID fallback"
    );

    page.begin_edit_category(&uuid(1));
    assert!(page.category_editor().is_some());
    assert_eq!(page.cancel(), CategoryEffect::None);
    assert!(page.category_editor().is_none());
}

#[test]
fn category_not_found_closes_editor_preserves_notice_and_reloads() {
    let mut page = loaded_categories_page();
    page.begin_edit_category(&uuid(2));
    page.set_category_editor_name("Renamed".to_owned());
    let CategoryEffect::MutateCategory { generation, .. } = page.submit_category_editor() else {
        panic!("expected category update mutation");
    };

    let not_found = LoadDataError::from(crate::request::RequestCoreError::Call {
        source: quartz_pipe::CallCoreError::Protocol {
            kind: ErrorKind::CategoryNotFound,
        },
    });
    let effect = page.apply_category_mutation_finished(generation, Err(not_found));
    assert!(matches!(effect, CategoryEffect::LoadCategories { .. }));
    assert!(page.category_editor().is_none());
    assert!(matches!(page.categories_state(), LoadState::Loading));
    assert_eq!(
        page.category_mutation_notice()
            .expect("not-found notice")
            .error
            .code(),
        LoadDataErrorCode::Protocol(ErrorKind::CategoryNotFound)
    );
}
