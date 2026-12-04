//! Category list, menu, palette and editor rendering.
use super::*;
/// Horizontal indentation per category hierarchy level.
const CATEGORY_INDENT_STEP: f32 = 16.;
/// Side of the category color swatch in the categories list (mockup `.cat-sw`).
const CATEGORY_SWATCH_SIZE: f32 = 16.;
/// Corner radius of the category color swatch.
const CATEGORY_SWATCH_RADIUS: f32 = 4.;
/// Width of one clickable swatch button inside the palette tray.
const PALETTE_SWATCH_WIDTH: f32 = 32.;
/// Height of one clickable swatch button inside the palette tray (mockup `.swatch-btn`).
const PALETTE_SWATCH_HEIGHT: f32 = 32.;
/// Border thickness of the selected swatch button in the palette tray.
const PALETTE_SWATCH_SELECTED_BORDER: f32 = 2.;
/// Fixed width of the tendency column in the categories list.
const CATEGORY_TENDENCY_COL_WIDTH: f32 = 40.;
/// Static skeleton row count while loading the category catalog.
const SKELETON_CATEGORY_ROWS: usize = 6;
/// Height of one static category skeleton placeholder.
const SKELETON_CATEGORY_HEIGHT: f32 = 40.;

impl CategoryStore {
    pub(in crate::app::shell) fn render_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.active {
            return None;
        }
        let menu = self.menu.clone()?;
        let (position, actions) = match &menu {
            CategoryMenu::Category { uuid, position } => {
                let catalog = self.model.categories()?;
                let idle = self.model.category_mutating() == MutationActivity::Idle;
                (
                    *position,
                    vec![
                        (
                            Msg::RulesCategoriesActionMoveUp,
                            idle && catalog.can_reorder(uuid, ReorderDirection::Up),
                        ),
                        (
                            Msg::RulesCategoriesActionMoveDown,
                            idle && catalog.can_reorder(uuid, ReorderDirection::Down),
                        ),
                        (Msg::RulesCategoriesActionArchive, idle),
                    ],
                )
            }
        };
        Some(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.menu()
                        .id("rules-action-menu")
                        .w(px(200.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.menu = None;
                                cx.notify();
                            },
                        ))
                        .children(actions.into_iter().enumerate().map(
                            |(index, (label, enabled))| {
                                let action = menu.clone();
                                ui.menu_item(
                                    format!("rules-menu-{index}"),
                                    MenuItem {
                                        label: &self.formatter.text(label),
                                        state: if enabled {
                                            ControlState::Rest
                                        } else {
                                            ControlState::Disabled
                                        },
                                        ..Default::default()
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.menu = None;
                                        if !enabled {
                                            cx.notify();
                                            return;
                                        }
                                        match &action {
                                            CategoryMenu::Category { uuid, .. } => match index {
                                                0 => this.reorder_category(
                                                    uuid,
                                                    ReorderDirection::Up,
                                                    cx,
                                                ),
                                                1 => this.reorder_category(
                                                    uuid,
                                                    ReorderDirection::Down,
                                                    cx,
                                                ),
                                                _ => this.request_archive_category(uuid, cx),
                                            },
                                        }
                                    },
                                ))
                            },
                        )),
                )
                .into_any_element(),
        )
    }

    pub(in crate::app::shell) fn render_categories_section(
        &self,
        ui: &Widgets<'_>,
        arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.rhythm.card_gap)
            .child(self.render_categories_card(ui, arrangement, cx))
            .when(self.model.categories().is_some(), |section| {
                section.child(self.render_archived_section(ui, cx))
            })
            .into_any_element()
    }

    fn render_categories_card(
        &self,
        ui: &Widgets<'_>,
        _arrangement: ChartArrangement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let body = match self.model.categories_state() {
            LoadState::Loading => div()
                .flex()
                .flex_col()
                .gap(space.xs)
                .children((0..SKELETON_CATEGORY_ROWS).map(|_| {
                    ui.skeleton_block(SkeletonTone::Subtle)
                        .h(px(SKELETON_CATEGORY_HEIGHT))
                        .w_full()
                        .rounded(ui.metrics.radius.control)
                }))
                .into_any_element(),
            LoadState::Failed(error) => self
                .render_error_block(
                    ui,
                    Msg::RulesCategoriesLoadFailedTitle,
                    if error.is_busy() {
                        Msg::DayBusy
                    } else {
                        Msg::RulesCategoriesLoadFailedMessage
                    },
                    error,
                    "retry-categories-list",
                    cx.listener(|this, _, _, cx| this.reload_categories(cx)),
                )
                .into_any_element(),
            LoadState::Stale => self
                .render_categories_stale_block(ui, cx)
                .into_any_element(),
            LoadState::Ready(catalog) => self
                .render_categories_list(ui, catalog, cx)
                .into_any_element(),
        };

        ui.card_with(
            "rules-categories-card",
            crate::app::widgets::CardOptions {
                title: Some(&self.formatter.text(Msg::RulesCategoriesHeading)),
                description: Some(&self.formatter.text(Msg::RulesCategoryOrderHelp)),
                list: true,
                ..Default::default()
            },
            None,
        )
        .w_full()
        .child(div().px(space.xs).pb(space.xs).child(body))
        .into_any_element()
    }

    fn render_categories_list(
        &self,
        ui: &Widgets<'_>,
        catalog: &CategoryCatalog,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let active = self.model.active_categories();
        let notices = self.render_categories_notices(ui, catalog, cx);
        let mut container = div()
            .flex()
            .flex_col()
            .gap(space.xxs)
            .children(notices)
            .on_drag_move(cx.listener(
                |this, event: &gpui_kit::DragMoveEvent<DraggedCategory>, _, cx| {
                    if !event.bounds.contains(&event.event.position)
                        && this.category_drag_gap.take().is_some()
                    {
                        cx.notify();
                    }
                },
            ));

        if catalog.truncated() {
            container = container.child(
                crate::app::shell::pages::rules::view::render_truncated_notice(
                    self.formatter,
                    ui,
                    Msg::RulesCategoriesTruncated,
                    catalog.items().len(),
                ),
            );
        }

        if active.is_empty() {
            container = container.child(
                div()
                    .py(space.m)
                    .px(space.s)
                    .ramp(ui, Ramp::Body)
                    .text_color(palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesCategoriesEmpty)),
            );
        } else {
            container = container.children(active.into_iter().enumerate().map(|(index, item)| {
                self.render_active_category_row(ui, catalog, index, item, cx)
            }));
        }

        container
    }

    fn render_categories_notices(
        &self,
        ui: &Widgets<'_>,
        catalog: &CategoryCatalog,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let space = &ui.metrics.space;
        let mut notices = Vec::new();

        if let ArchiveConfirmation::Pending { uuid } = self.model.archive_confirmation()
            && let Some(item) = catalog.find(uuid)
        {
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            let display_name = self.formatter.category_name(&item.display_name);
            let confirm_uuid = item.uuid.clone();
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .flex_1()
                            .min_w(px(0.))
                            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                            .child(div().ramp(ui, Ramp::BodyStrong).child(
                                self.formatter.text_with(
                                    Msg::RulesCategoriesArchiveConfirmPrompt,
                                    &[Arg::Name.with(&display_name)],
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(space.s)
                            .child(
                                ui.accent_button(
                                    "category-archive-confirm",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Check,
                                        self.formatter.text(Msg::RulesCategoriesArchiveConfirm),
                                    ),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.confirm_archive_category(&confirm_uuid, cx);
                                    },
                                )),
                            )
                            .child(
                                ui.button(
                                    "category-archive-cancel",
                                    Density::Compact,
                                    ButtonContent::IconLabel(
                                        IconName::Close,
                                        self.formatter.text(Msg::RulesActionCancel),
                                    ),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_archive_category(cx);
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(notice) = self.model.category_mutation_notice() {
            let message = match notice.error.code() {
                LoadDataErrorCode::Protocol(ErrorKind::BadRequest) => {
                    Msg::RulesCategoriesMutationFailedInvalid
                }
                LoadDataErrorCode::Protocol(
                    ErrorKind::Forbidden | ErrorKind::RuleSetReadOnly { .. },
                ) => Msg::RulesCategoriesMutationFailedReadonly,
                LoadDataErrorCode::Protocol(ErrorKind::Busy) => {
                    Msg::RulesCategoriesMutationFailedBusy
                }
                LoadDataErrorCode::Protocol(ErrorKind::CategoryNotFound) => {
                    Msg::RulesCategoriesMutationFailedNotFound
                }
                _ => Msg::RulesCategoriesMutationFailedGeneric,
            };
            let colors = ui.info_bar_colors(InfoBarStyle::Critical);
            notices.push(
                ui.card()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(space.s)
                    .p(space.m)
                    .bg(colors.background)
                    .border_color(colors.border)
                    .text_color(colors.foreground)
                    .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(space.xxs)
                            .child(
                                div()
                                    .ramp(ui, Ramp::Body)
                                    .child(self.formatter.text(message)),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(colors.secondary)
                                    .child(notice.error.code().to_string()),
                            ),
                    )
                    .into_any_element(),
            );
        }

        notices
    }

    fn render_active_category_row(
        &self,
        ui: &Widgets<'_>,
        catalog: &CategoryCatalog,
        index: usize,
        item: &CategoryItem,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = self.model.category_mutating() == MutationActivity::Busy;
        let is_editing = matches!(
            self.model.category_editor().map(|draft| draft.mode()),
            Some(CategoryEditorMode::Edit { uuid, .. }) if uuid == &item.uuid
        );
        let clamped_depth = item.depth.min(MAX_INDENT_DEPTH);
        let indent = f32::from(u16::try_from(clamped_depth).unwrap_or(0)) * CATEGORY_INDENT_STEP;
        let row_height = ui.metrics.density(Density::Standard).row_height;
        #[cfg(not(feature = "preview"))]
        let (preview_hover, preview_selected) = (false, false);
        #[cfg(feature = "preview")]
        let preview_hover = self.preview
            && item.origin == CategoryOrigin::Builtin(crate::model::BuiltinCategory::Learning);
        #[cfg(feature = "preview")]
        let preview_selected = self.preview
            && self.model.category_editor().is_none()
            && item.display_name == CategoryName::Custom("Research".into());

        let edit_btn = if busy {
            ui.disabled_button(
                ("category-edit", index),
                Density::Compact,
                ButtonContent::Icon(IconName::Pencil),
            )
        } else {
            let uuid = item.uuid.clone();
            ui.subtle_button(
                ("category-edit", index),
                Density::Compact,
                ButtonContent::Icon(IconName::Pencil),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_edit_category(&uuid, window, cx);
            }))
        };

        let menu_uuid = item.uuid.clone();
        let more_btn = ui
            .subtle_button(
                ("category-more", index),
                Density::Compact,
                ButtonContent::Icon(IconName::Ellipsis),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.menu = Some(CategoryMenu::Category {
                    uuid: menu_uuid.clone(),
                    position: window.mouse_position(),
                });
                cx.notify();
            }));
        let origin_badge = match item.origin {
            CategoryOrigin::Builtin(_) => badge(
                ui,
                self.formatter.text(Msg::RulesSourceBuiltin),
                BadgeTone::Neutral,
            ),
            CategoryOrigin::User => {
                ui.chip(ChipTone::Accent, self.formatter.text(Msg::RulesSourceUser))
            }
        };
        let renamed_badge = (matches!(item.origin, CategoryOrigin::Builtin(_))
            && item.custom_name.is_some())
        .then(|| {
            badge(
                ui,
                self.formatter.text(Msg::RulesCategoriesBadgeRenamed),
                BadgeTone::Caution,
            )
        });

        let swatch = ui.category_mark(
            div()
                .flex_shrink_0()
                .size(px(CATEGORY_SWATCH_SIZE))
                .rounded(px(CATEGORY_SWATCH_RADIUS))
                .border_1()
                .border_color(palette.stroke_control),
            item.color,
        );

        let target_uuid = item.uuid.clone();
        let drop_uuid = item.uuid.clone();
        let dragged = DraggedCategory {
            uuid: item.uuid.clone(),
            label: self.formatter.category_name(&item.display_name),
        };
        let can_drag = !busy && !catalog.truncated();
        let valid_sources: Vec<_> = catalog
            .active_items()
            .into_iter()
            .filter(|candidate| candidate.parent_uuid == item.parent_uuid)
            .map(|candidate| candidate.uuid.clone())
            .collect();
        let gap_after = self
            .category_drag_gap
            .as_ref()
            .filter(|_| cx.has_active_drag())
            .and_then(|(uuid, after)| {
                catalog
                    .drop_anchor(uuid, *after)
                    .filter(|anchor| anchor.uuid == item.uuid)
                    .map(|_| *after)
            });
        div()
            .id(("category-row", index))
            .can_drop(move |value, _, _| {
                can_drag
                    && value
                        .downcast_ref::<DraggedCategory>()
                        .is_some_and(|drag| valid_sources.contains(&drag.uuid))
            })
            .on_drag_move(cx.listener(
                move |this, event: &gpui_kit::DragMoveEvent<DraggedCategory>, _, cx| {
                    if !event.bounds.contains(&event.event.position) {
                        return;
                    }
                    let after = event.event.position.y > event.bounds.center().y;
                    let drag = event.drag(cx);
                    let gap = this
                        .model
                        .categories()
                        .and_then(|catalog| catalog.drop_request(&drag.uuid, &target_uuid, after))
                        .map(|_| (target_uuid.clone(), after));
                    if this.category_drag_gap != gap {
                        this.category_drag_gap = gap;
                        cx.notify();
                    }
                },
            ))
            .on_drop(cx.listener(move |this, drag: &DraggedCategory, _, cx| {
                if let Some((_, after)) = this
                    .category_drag_gap
                    .take()
                    .filter(|(uuid, _)| uuid == &drop_uuid)
                {
                    let effect = this.model.drop_category(&drag.uuid, &drop_uuid, after);
                    this.run_effect(effect, cx);
                }
                cx.notify();
            }))
            .when_some(gap_after, |row, after| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .map(|line| if after { line.bottom_0() } else { line.top_0() })
                        .bg(palette.accent_fill),
                )
            })
            .group("category-row")
            .relative()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(space.s)
            .min_h(row_height)
            .pl(px(indent) + space.s)
            .pr(space.s)
            .py(space.xxs)
            .rounded(ui.metrics.radius.control)
            .when(is_editing || preview_selected, |row| {
                row.bg(palette.fill_subtle_hover)
                    .child(ui.indicator_bar(palette.accent_fill, row_height))
            })
            .when(preview_hover, |row| row.bg(palette.fill_subtle_hover))
            .when(!is_editing, |row| row.hover(ui.subtle_hover()))
            .child(
                div()
                    .id(("category-drag-handle", index))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.category_drag_gap = None;
                            cx.notify();
                        }),
                    )
                    .when(can_drag, |handle| {
                        handle.cursor_grab().on_drag(dragged, |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| drag.clone())
                        })
                    })
                    .w(px(16.))
                    .text_color(palette.text_tertiary)
                    .when(!preview_hover, |handle| handle.invisible())
                    .group_hover("category-row", |style| style.visible())
                    .child(ui.design_icon(
                        crate::app::icons::DesignIcon::Handle,
                        Density::Compact,
                        palette.text_tertiary,
                    )),
            )
            .child(swatch)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(space.xs)
                    .child(
                        div()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .ramp(ui, Ramp::Body)
                            .text_color(palette.text_primary)
                            .child(self.formatter.category_name(&item.display_name)),
                    )
                    .children(renamed_badge),
            )
            .child(
                div()
                    .w(px(CATEGORY_TENDENCY_COL_WIDTH))
                    .flex_shrink_0()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_secondary)
                    .child(self.formatter.tendency(item.tendency)),
            )
            .child(div().w(px(40.)).flex_shrink_0().child(origin_badge))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.xs)
                    .child(
                        div()
                            .when(!preview_hover, |action| action.invisible())
                            .group_hover("category-row", |style| style.visible())
                            .child(edit_btn),
                    )
                    .child(more_btn),
            )
    }

    fn render_archived_section(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        let visible = self.model.archived_visibility() == ArchivedVisibility::Visible;
        let heading = self.formatter.text_with(
            Msg::RulesArchivedHeading,
            &[Arg::Count.with(&self.model.archived_category_count().to_string())],
        );
        ui.card()
            .flex()
            .flex_col()
            .p(space.xs)
            .child(
                div()
                    .id("categories-toggle-archived")
                    .flex()
                    .items_center()
                    .gap(space.m)
                    .px(space.m)
                    .py(space.s)
                    .cursor_pointer()
                    .hover(ui.subtle_hover())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_archived_categories(cx)))
                    .child(ui.icon(
                        if visible {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        Density::Compact,
                        ui.palette.text_secondary,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .child(div().ramp(ui, Ramp::Body).child(heading))
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .text_color(ui.palette.text_secondary)
                                    .child(self.formatter.text(Msg::RulesCategoriesArchivedInfo)),
                            ),
                    ),
            )
            .when(visible, |card| {
                card.children(
                    self.model
                        .visible_archived_categories()
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            self.render_archived_category_row(ui, index, item, cx)
                        }),
                )
            })
    }

    fn render_archived_category_row(
        &self,
        ui: &Widgets<'_>,
        index: usize,
        item: &CategoryItem,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let content = ButtonContent::IconLabel(
            IconName::Undo,
            self.formatter.text(Msg::RulesCategoriesActionRestore),
        );
        let restore = if self.model.category_mutating() == MutationActivity::Busy {
            ui.disabled_button(("category-restore", index), Density::Compact, content)
        } else {
            let uuid = item.uuid.clone();
            ui.button(("category-restore", index), Density::Compact, content)
                .on_click(cx.listener(move |this, _, _, cx| this.restore_category(&uuid, cx)))
        };
        div()
            .id(("category-archived-row", index))
            .flex()
            .items_center()
            .gap(ui.metrics.space.s)
            .pl(px(40.))
            .pr(ui.metrics.space.m)
            .py(ui.metrics.space.s)
            .child(
                ui.category_mark(
                    div()
                        .size(px(16.))
                        .rounded(ui.metrics.radius.control)
                        .opacity(0.6),
                    item.color,
                ),
            )
            .child(
                div()
                    .flex_1()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.category_name(&item.display_name)),
            )
            .child(restore)
    }

    pub(in crate::app::shell) fn render_category_editor_pane(
        &self,
        ui: &Widgets<'_>,
        draft: &CategoryEditorDraft,
        placement: crate::layout::PanelPlacement,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let busy = self.model.category_mutating() == MutationActivity::Busy;
        let (title_msg, submit_msg, origin_badge, is_builtin) = match draft.mode() {
            CategoryEditorMode::Create { .. } => (
                Msg::RulesCategoriesEditorCreateTitle,
                Msg::RulesCategoriesEditorCreateSubmit,
                None,
                false,
            ),
            CategoryEditorMode::Edit { origin, .. } => {
                let badge = match origin {
                    CategoryOrigin::Builtin(_) => Msg::RulesSourceBuiltin,
                    CategoryOrigin::User => Msg::RulesSourceUser,
                };
                (
                    Msg::RulesCategoriesEditorEditTitle,
                    Msg::RulesCategoriesEditorSaveSubmit,
                    Some(badge),
                    matches!(origin, CategoryOrigin::Builtin(_)),
                )
            }
        };

        let reset_default_btn = (is_builtin && !draft.name_input().trim().is_empty()).then(|| {
            let label = self.formatter.text(Msg::RulesCategoriesEditorResetDefault);
            if busy {
                ui.disabled_button(
                    "category-reset-name",
                    Density::Standard,
                    ButtonContent::Label(label),
                )
            } else {
                ui.button(
                    "category-reset-name",
                    Density::Standard,
                    ButtonContent::Label(label),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_builtin_category_name(window, cx);
                }))
            }
        });

        let name_control = match (&self.category_name_input, busy) {
            (Some(input_state), false) => ui
                .input(
                    "category-name-chrome",
                    crate::app::widgets::InputOptions {
                        active: {
                            #[cfg(feature = "preview")]
                            {
                                self.preview || self.category_name_focused
                            }
                            #[cfg(not(feature = "preview"))]
                            {
                                self.category_name_focused
                            }
                        },
                        ..Default::default()
                    },
                    Input::new(input_state)
                        .small()
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .h(ui.line_height(Ramp::Body))
                        .ramp(ui, Ramp::Body),
                )
                .into_any_element(),
            _ => div()
                .w_full()
                .min_h(ui.metrics.density(Density::Standard).control_height)
                .px(space.s)
                .py(space.xs)
                .rounded(ui.metrics.radius.control)
                .bg(palette.fill_control_disabled)
                .border_1()
                .border_color(palette.stroke_control)
                .ramp(ui, Ramp::Body)
                .text_color(palette.text_disabled)
                .child(draft.name_input().to_owned())
                .into_any_element(),
        };

        let validation_notice = draft.validation_error().map(|error| {
            let msg = match error {
                ValidateCategoryNameError::Blank => Msg::RulesCategoriesValidationBlank,
                ValidateCategoryNameError::TooLong => Msg::RulesCategoriesValidationTooLong,
                ValidateCategoryNameError::Reserved => Msg::RulesCategoriesValidationReserved,
            };
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.status_critical)
                .child(self.formatter.text(msg))
        });

        let builtin_hint = is_builtin.then(|| {
            div()
                .ramp(ui, Ramp::Caption)
                .text_color(palette.text_secondary)
                .child(self.formatter.text(Msg::RulesCategoriesEditorBuiltinHint))
        });

        let palette_tray = div()
            .w(px(8. * PALETTE_SWATCH_WIDTH + 7. * 4.))
            .max_w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(space.xs)
            .children(
                CategoryColor::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, color)| {
                        let selected = draft.color() == color;
                        let used = self.model.categories().is_some_and(|catalog| catalog.items().iter().any(|item| item.color == color && !matches!(draft.mode(), CategoryEditorMode::Edit { uuid, .. } if uuid == &item.uuid)));
                        let swatch = ui
                            .category_mark(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .relative()
                                    .w(px(PALETTE_SWATCH_WIDTH))
                                    .h(px(PALETTE_SWATCH_HEIGHT))
                                    .rounded(ui.metrics.radius.control)
                                    .border(if selected {
                                        px(PALETTE_SWATCH_SELECTED_BORDER)
                                    } else {
                                        ui.metrics.layout.divider
                                    })
                                    .border_color(palette.bg_flyout)
                                    .when(selected, |swatch| swatch.child(ui.outside_outline(palette.accent_fill, px(2.), ui.metrics.radius.control))),
                                color,
                            )
                            .id(("category-swatch", index))
                            .when(used, |item| item.child(div().size(px(6.)).rounded_full().bg(if palette.contrast == ContrastMode::High { palette.text_on(palette.category(color)) } else { palette.bg_flyout })));
                        if busy {
                            swatch.cursor_default().into_any_element()
                        } else {
                            swatch
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_category_editor_color(color, cx);
                                }))
                                .into_any_element()
                        }
                    }),
            );

        let tendency_control = ui.segmented(
            "category-editor-tendency",
            [
                Segment {
                    id: "category-tendency-focus",
                    label: self.formatter.tendency(Tendency::Focus),
                    value: Tendency::Focus,
                },
                Segment {
                    id: "category-tendency-neutral",
                    label: self.formatter.tendency(Tendency::Neutral),
                    value: Tendency::Neutral,
                },
                Segment {
                    id: "category-tendency-distraction",
                    label: self.formatter.tendency(Tendency::Distraction),
                    value: Tendency::Distraction,
                },
            ],
            draft.tendency(),
            |tendency| {
                cx.listener(move |this, _, _, cx| {
                    if this.model.category_mutating() == MutationActivity::Idle {
                        this.set_category_editor_tendency(tendency, cx);
                    }
                })
            },
        );

        let submit_content = ButtonContent::Label(self.formatter.text(submit_msg));
        let submit_btn = if busy {
            ui.disabled_button("category-editor-submit", Density::Standard, submit_content)
        } else {
            ui.accent_button("category-editor-submit", Density::Standard, submit_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.submit_category_editor(cx);
                }))
        };

        let cancel_content = ButtonContent::Label(self.formatter.text(Msg::RulesActionCancel));
        let cancel_btn = if busy {
            ui.disabled_button("category-editor-cancel", Density::Standard, cancel_content)
        } else {
            ui.button("category-editor-cancel", Density::Standard, cancel_content)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_category_editor(cx);
                }))
        };

        let close_btn = if busy {
            ui.disabled_button(
                "category-editor-close",
                Density::Standard,
                ButtonContent::Icon(IconName::Close),
            )
        } else {
            ui.button(
                "category-editor-close",
                Density::Standard,
                ButtonContent::Icon(IconName::Close),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_category_editor(cx);
            }))
        };

        let head = ui.panel_head(
            crate::app::widgets::HeaderOptions {
                title: &self.formatter.text(title_msg),
                description: origin_badge
                    .map(|_| {
                        self.formatter.text_with(
                            if is_builtin {
                                Msg::RulesCategoryBuiltinSubtitle
                            } else {
                                Msg::RulesCategoryUserSubtitle
                            },
                            &[Arg::Name.with(draft.name_input())],
                        )
                    })
                    .as_deref(),
                meta: None,
            },
            None,
            None,
            None,
            close_btn,
        );
        let content = ui
            .panel_content("category-editor-scroll")
            .child(
                ui.field(
                    crate::app::widgets::FieldOptions {
                        label: Some(&self.formatter.text(Msg::RulesCategoriesEditorNameLabel)),
                        required: true,
                        ..Default::default()
                    },
                    div()
                        .flex()
                        .flex_col()
                        .gap(space.xs)
                        .child(name_control)
                        .children(reset_default_btn)
                        .children(validation_notice)
                        .children(builtin_hint),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .child(self.formatter.text(Msg::RulesCategoriesEditorColorLabel)),
                    )
                    .child(palette_tray)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(self.formatter.text(Msg::RulesCategoryColorHelp)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.xs)
                    .child(
                        div()
                            .ramp(ui, Ramp::Body)
                            .child(self.formatter.text(Msg::RulesCategoriesEditorTendencyLabel)),
                    )
                    .child(tendency_control)
                    .child(
                        div()
                            .ramp(ui, Ramp::Caption)
                            .text_color(palette.text_secondary)
                            .child(self.formatter.text(Msg::RulesCategoryTendencyHelp)),
                    ),
            );
        let archive = match draft.mode() {
            CategoryEditorMode::Edit { uuid, .. } => {
                let uuid = uuid.clone();
                let content = ButtonContent::IconLabel(
                    IconName::Archive,
                    self.formatter.text(Msg::RulesCategoriesActionArchive),
                );
                Some(if busy {
                    ui.disabled_button("category-panel-archive", Density::Standard, content)
                } else {
                    ui.button("category-panel-archive", Density::Standard, content)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_category_editor(cx);
                            this.request_archive_category(&uuid, cx)
                        }))
                })
            }
            _ => None,
        };
        let footer = div()
            .flex()
            .items_center()
            .w_full()
            .gap(space.s)
            .children(archive)
            .child(div().flex_1())
            .child(cancel_btn)
            .child(submit_btn);
        ui.panel(
            "rules-category-editor",
            placement,
            head,
            content,
            Some(footer.into_any_element()),
        )
    }

    fn render_categories_stale_block(&self, ui: &Widgets<'_>, cx: &Context<Self>) -> Div {
        let space = &ui.metrics.space;
        div()
            .flex()
            .flex_col()
            .gap(space.s)
            .p(space.s)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(space.s)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        ui.palette.status_caution,
                    ))
                    .child(
                        div()
                            .ramp(ui, Ramp::BodyStrong)
                            .text_color(ui.palette.text_primary)
                            .child(self.formatter.text(Msg::RulesCategoriesStaleTitle)),
                    ),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Body)
                    .text_color(ui.palette.text_secondary)
                    .child(self.formatter.text(Msg::RulesCategoriesStaleMessage)),
            )
            .child(
                div().child(
                    ui.button(
                        "reload-stale-categories",
                        Density::Compact,
                        ButtonContent::Label(self.formatter.text(Msg::RulesActionReload)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.reload_categories(cx))),
                ),
            )
    }
    fn render_error_block<L>(
        &self,
        ui: &Widgets<'_>,
        title: Msg,
        message: Msg,
        error: &LoadDataError,
        retry_id: &'static str,
        on_retry: L,
    ) -> Div
    where
        L: Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    {
        ui.info_bar(
            InfoBarOptions {
                style: InfoBarStyle::Critical,
                title: Some(&self.formatter.text(title)),
                body: &self.formatter.text(message),
                code: Some(&error.code().to_string()),
                page: false,
            },
            Some(
                div()
                    .child(
                        ui.button(
                            retry_id,
                            Density::Compact,
                            ButtonContent::Label(self.formatter.text(Msg::RetryDay)),
                        )
                        .on_click(on_retry),
                    )
                    .into_any_element(),
            ),
            None,
        )
    }
}
