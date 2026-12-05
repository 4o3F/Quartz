//! Week page events and shared context supplied by the shell.

use gpui_kit::{AppContext as _, Context, Entity, EventEmitter};

use crate::app::shell::{AppShell, pages::week::WeekScreen};

#[derive(Debug)]
pub(in crate::app::shell) enum WeekEvent {
    EnsureCategories,
}
impl EventEmitter<WeekEvent> for WeekScreen {}

impl AppShell {
    pub(in crate::app::shell) fn new_week(
        context: crate::app::shell::shell_context::PageContext,
        categories: Entity<crate::app::shell::pages::categories::CategoryStore>,
        cx: &mut Context<Self>,
    ) -> Entity<WeekScreen> {
        let page = cx.new(|cx| WeekScreen::new(context, categories, cx));
        cx.subscribe(&page, |this, page, event: &WeekEvent, cx| {
            match event {
                WeekEvent::EnsureCategories => {
                    this.ensure_rules_categories(cx);
                    page.update(cx, |page, cx| page.load_week(cx));
                }
            }
            cx.notify();
        })
        .detach();
        page
    }
}
