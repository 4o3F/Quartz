//! Shared category state, requests and editor controls.
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, anchored,
    assets::IconName,
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use quartz_protocol::{ErrorKind, Uuid};

use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::rules::view::{BadgeTone, MAX_INDENT_DEPTH, badge},
        tokens::ContrastMode,
        widgets::{
            ButtonContent, ChipTone, ControlState, InfoBarOptions, InfoBarStyle, MenuItem,
            RampExt as _, Segment, SkeletonTone, Widgets,
        },
    },
    format::{Arg, Formatter, Msg},
    layout::ChartArrangement,
    link::{Link, LoadDataError, LoadDataErrorCode, RequestCoreError},
    model::{
        ArchiveConfirmation, ArchivedVisibility, CategoryCatalog, CategoryColor,
        CategoryEditorDraft, CategoryEditorMode, CategoryItem, CategoryMutation, CategoryName,
        CategoryOrigin, LoadState, MutationActivity, ReorderDirection, Tendency,
        ValidateCategoryNameError,
        categories::{Categories, CategoryEffect, CategoryGeneration},
    },
};
use gpui_kit::{Entity, EventEmitter, FocusHandle, component::ActiveTheme as _};

mod panel;

#[derive(Debug)]
pub(in crate::app::shell) enum CategoryEvent {
    Changed,
    Panel(bool),
}
impl EventEmitter<CategoryEvent> for CategoryStore {}
#[derive(Debug, Clone)]
enum CategoryMenu {
    Category {
        uuid: Uuid,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    },
}
/// Shared category catalog, requests and editor. Both pages observe this entity.
#[derive(Debug)]
pub(in crate::app::shell) struct CategoryStore {
    model: Categories,
    category_name_focused: bool,
    category_name_input: Option<Entity<InputState>>,
    category_drag_gap: Option<(Uuid, bool)>,
    menu: Option<CategoryMenu>,
    tokens: std::rc::Rc<crate::app::tokens::Tokens>,
    mode: gpui_kit::component::ThemeMode,
    text_scale: crate::text_scale::TextScale,
    arrangement: ChartArrangement,
    formatter: Formatter,
    link: Option<Link>,
    active: bool,
    panel_focus: FocusHandle,
    #[cfg(feature = "preview")]
    preview: bool,
}
impl CategoryStore {
    pub(in crate::app::shell) fn sync_layout(
        &mut self,
        text_scale: crate::text_scale::TextScale,
        arrangement: ChartArrangement,
        cx: &mut Context<Self>,
    ) {
        let tokens = crate::app::system_theme::SystemTheme::tokens(cx);
        let mode = cx.theme().mode;
        if self.text_scale != text_scale
            || self.arrangement != arrangement
            || !std::rc::Rc::ptr_eq(&self.tokens, &tokens)
            || self.mode != mode
        {
            self.tokens = tokens;
            self.mode = mode;
            self.text_scale = text_scale;
            self.arrangement = arrangement;
            cx.notify();
        }
    }

    #[cfg(feature = "preview")]
    pub(in crate::app::shell) fn load_preview(
        &mut self,
        response: quartz_protocol::categories::CategoriesListResponse,
        cx: &mut Context<Self>,
    ) {
        let CategoryEffect::LoadCategories { generation } = self.model.reload_categories() else {
            unreachable!("reload categories");
        };
        self.model.apply_categories_loaded(generation, Ok(response));
        self.preview = true;
        cx.emit(CategoryEvent::Changed);
        cx.notify();
    }
    #[cfg(feature = "preview")]
    pub(in crate::app::shell) fn preview_edit(
        &mut self,
        edit: impl FnOnce(&mut Categories),
        cx: &mut Context<Self>,
    ) {
        edit(&mut self.model);
        cx.notify();
    }

    pub(in crate::app::shell) fn new(formatter: Formatter, cx: &mut Context<Self>) -> Self {
        Self {
            model: Categories::new(),
            category_name_focused: false,
            category_name_input: None,
            category_drag_gap: None,
            menu: None,
            formatter,
            tokens: crate::app::system_theme::SystemTheme::tokens(cx),
            mode: cx.theme().mode,
            text_scale: crate::text_scale::TextScale::UNSCALED,
            arrangement: ChartArrangement::Stacked,
            link: None,
            active: false,
            panel_focus: cx.focus_handle(),
            #[cfg(feature = "preview")]
            preview: false,
        }
    }
    pub(in crate::app::shell) fn model(&self) -> &Categories {
        &self.model
    }
    pub(in crate::app::shell) fn focus(&self) -> &FocusHandle {
        &self.panel_focus
    }
    pub(in crate::app::shell) fn sync_context(
        &mut self,
        formatter: Formatter,
        link: Option<Link>,
        active: bool,
        cx: &mut Context<Self>,
    ) {
        if self.formatter != formatter || self.active != active {
            cx.notify();
        }
        self.formatter = formatter;
        self.link = link;
        self.active = active;
    }
    pub(in crate::app::shell) fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        let effect = self.model.ensure_categories_loaded();
        self.run_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_categories(cx);
    }
    pub(in crate::app::shell) fn open(&mut self, cx: &mut Context<Self>) {
        let effect = self.model.open();
        self.run_effect(effect, cx);
        cx.notify();
    }
    pub(in crate::app::shell) fn close_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.model.category_mutating() == MutationActivity::Busy {
            return false;
        }
        self.close_category_editor(cx);
        true
    }
    pub(in crate::app::shell) fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        let effect = self.model.cancel();
        self.run_effect(effect, cx);
        self.category_editor_finished(cx);
        cx.notify();
    }
    fn category_editor_finished(&mut self, cx: &mut Context<Self>) {
        if self.model.category_editor().is_none() {
            cx.emit(CategoryEvent::Panel(false));
        }
    }
    pub(in crate::app::shell) fn dismiss_transient(&mut self, cx: &mut Context<Self>) -> bool {
        if self.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if matches!(
            self.model.archive_confirmation(),
            ArchiveConfirmation::Pending { .. }
        ) || self.model.category_editor().is_some()
        {
            self.cancel_editor(cx);
            return true;
        }
        false
    }
    fn reload_categories(&mut self, cx: &mut Context<Self>) {
        let effect = self.model.reload_categories();
        self.run_effect(effect, cx);
        cx.notify();
    }

    fn toggle_archived_categories(&mut self, cx: &mut Context<Self>) {
        self.model.toggle_archived_visibility();
        cx.notify();
    }

    pub(in crate::app::shell) fn sync_category_name_input(
        &mut self,
        initial: &str,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.category_name_input.clone() {
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                state.set_value(initial.to_owned(), window, cx);
                state.focus(window, cx);
            });
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx);
            state.focus(window, cx);
        });
        cx.subscribe(&input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                this.category_name_focused = matches!(event, InputEvent::Focus);
                cx.notify();
            }
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value().to_string();
                this.model.set_category_editor_name(value);
                cx.notify();
            }
        })
        .detach();
        self.category_name_input = Some(input);
        self.category_name_focused = true;
    }

    pub(in crate::app::shell) fn open_create_category(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model.category_mutating() == MutationActivity::Busy {
            return;
        }
        let Some(uuid) = generate_category_uuid() else {
            return;
        };
        cx.emit(CategoryEvent::Panel(true));
        self.model.begin_create_category(uuid);
        let placeholder = self
            .formatter
            .text(Msg::RulesCategoriesEditorNamePlaceholder);
        self.sync_category_name_input("", placeholder, window, cx);
        cx.notify();
    }

    fn open_edit_category(&mut self, uuid: &Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.category_mutating() == MutationActivity::Busy
            || self
                .model
                .categories()
                .and_then(|catalog| catalog.find(uuid))
                .is_none()
        {
            return;
        }
        cx.emit(CategoryEvent::Panel(true));
        self.model.begin_edit_category(uuid);
        let Some(draft) = self.model.category_editor() else {
            return;
        };
        let initial = draft.name_input().to_owned();
        let placeholder = match draft.mode() {
            CategoryEditorMode::Edit {
                origin: CategoryOrigin::Builtin(builtin),
                ..
            } => self
                .formatter
                .category_name(&CategoryName::Builtin(*builtin)),
            CategoryEditorMode::Edit {
                origin: CategoryOrigin::User,
                ..
            }
            | CategoryEditorMode::Create { .. } => self
                .formatter
                .text(Msg::RulesCategoriesEditorNamePlaceholder),
        };
        self.sync_category_name_input(&initial, placeholder, window, cx);
        cx.notify();
    }

    fn close_category_editor(&mut self, cx: &mut Context<Self>) {
        self.model.close_category_editor();
        self.category_editor_finished(cx);
        cx.notify();
    }

    fn reset_builtin_category_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.reset_builtin_editor_name();
        if let Some(input) = self.category_name_input.clone() {
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        }
        cx.notify();
    }

    fn set_category_editor_color(&mut self, color: CategoryColor, cx: &mut Context<Self>) {
        self.model.set_category_editor_color(color);
        cx.notify();
    }

    fn set_category_editor_tendency(&mut self, tendency: Tendency, cx: &mut Context<Self>) {
        self.model.set_category_editor_tendency(tendency);
        cx.notify();
    }

    fn submit_category_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.category_name_input.as_ref() {
            let value = input.read(cx).value().to_string();
            self.model.set_category_editor_name(value);
        }
        let effect = self.model.submit_category_editor();
        self.run_effect(effect, cx);
        cx.notify();
    }

    fn request_archive_category(&mut self, uuid: &Uuid, cx: &mut Context<Self>) {
        self.model.request_archive_category(uuid);
        cx.notify();
    }

    fn cancel_archive_category(&mut self, cx: &mut Context<Self>) {
        self.model.cancel_archive_category();
        cx.notify();
    }

    fn confirm_archive_category(&mut self, uuid: &Uuid, cx: &mut Context<Self>) {
        let effect = self.model.confirm_archive_category(uuid);
        self.run_effect(effect, cx);
        cx.notify();
    }

    fn restore_category(&mut self, uuid: &Uuid, cx: &mut Context<Self>) {
        let effect = self.model.restore_category(uuid);
        self.run_effect(effect, cx);
        cx.notify();
    }

    fn reorder_category(
        &mut self,
        uuid: &Uuid,
        direction: ReorderDirection,
        cx: &mut Context<Self>,
    ) {
        let effect = self.model.reorder_category(uuid, direction);
        self.run_effect(effect, cx);
        cx.notify();
    }

    fn spawn_load_categories(&mut self, generation: CategoryGeneration, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            self.model.apply_categories_loaded(
                generation,
                Err(LoadDataError::from(RequestCoreError::Disconnected)),
            );
            cx.emit(CategoryEvent::Changed);
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = link.list_categories().await;
            let _ = this.update(cx, |this, cx| {
                this.model.apply_categories_loaded(generation, result);
                cx.emit(CategoryEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_effect(&mut self, effect: CategoryEffect, cx: &mut Context<Self>) {
        cx.emit(CategoryEvent::Changed);
        match effect {
            CategoryEffect::None => {}
            CategoryEffect::LoadCategories { generation } => {
                self.spawn_load_categories(generation, cx);
            }
            CategoryEffect::MutateCategory {
                mutation,
                generation,
            } => {
                let Some(link) = self.link.clone() else {
                    let _ = self.model.apply_category_mutation_finished(
                        generation,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = match mutation {
                        CategoryMutation::Create(request) => {
                            link.create_category(request).await.map(|_| ())
                        }
                        CategoryMutation::Update(request) => {
                            link.update_category(request).await.map(|_| ())
                        }
                        CategoryMutation::Archive(request) => {
                            link.archive_category(request).await.map(|_| ())
                        }
                        CategoryMutation::Reorder(request) => {
                            link.reorder_categories(request).await.map(|_| ())
                        }
                    };
                    let _ = this.update(cx, |this, cx| {
                        let next = this
                            .model
                            .apply_category_mutation_finished(generation, result);
                        this.category_editor_finished(cx);
                        this.run_effect(next, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
}
fn generate_category_uuid() -> Option<Uuid> {
    match quartz_protocol::Uuid::new_v4() {
        Ok(uuid) => Some(uuid),
        Err(error) => {
            tracing::warn!(%error, "could not create identity");
            None
        }
    }
}

#[derive(Clone)]
struct DraggedCategory {
    uuid: Uuid,
    label: String,
}

impl gpui_kit::Render for DraggedCategory {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.label.clone())
    }
}

impl gpui_kit::Render for CategoryStore {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Widgets::new(&self.tokens, self.mode, self.text_scale);
        self.render_categories_section(&ui, self.arrangement, cx)
    }
}
