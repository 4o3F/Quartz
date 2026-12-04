//! Category fixtures injected through the normal model transitions.
use super::*;

impl CategoryStore {
    pub(in crate::app::shell) fn load_preview(
        &mut self,
        response: quartz_protocol::categories::CategoriesListResponse,
        cx: &mut Context<Self>,
    ) {
        let CategoryEffect::LoadCategories { generation } = self.model.reload_categories() else {
            unreachable!("reload categories");
        };
        self.model.apply_categories_loaded(generation, Ok(response));
        self.hovered_category = self.model.categories().and_then(|catalog| {
            catalog
                .items()
                .iter()
                .find(|item| {
                    item.origin == CategoryOrigin::Builtin(crate::model::BuiltinCategory::Learning)
                })
                .map(|item| item.uuid.clone())
        });
        self.category_name_focused = true;
        cx.emit(CategoryEvent::Changed);
        cx.notify();
    }
    pub(in crate::app::shell) fn preview_edit(
        &mut self,
        edit: impl FnOnce(&mut Categories),
        cx: &mut Context<Self>,
    ) {
        edit(&mut self.model);
        cx.notify();
    }
}
