use crate::app::{metrics::Density, shell::pages::today::TodayScreen, widgets::Widgets};
use gpui_kit::{Context, Div, Hsla, assets::IconName};
use quartz_protocol::query::ApplicationId;

impl TodayScreen {
    pub(super) fn application_icon(
        &self,
        ui: &Widgets<'_>,
        id: Option<ApplicationId>,
        fallback: IconName,
        density: Density,
        color: Hsla,
        cx: &Context<Self>,
    ) -> Div {
        self.app_icons
            .read(cx)
            .application_icon(ui, id, fallback, density, color)
    }
}
