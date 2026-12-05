use super::TodayScreen;
use crate::{
    app::{measure::TextMeasure, shell::Frame, widgets::Widgets},
    timeline_scale::ScaleFactor,
};
use gpui_kit::{
    AnyElement, App, Bounds, Canvas, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, Window, canvas, component::ActiveTheme as _,
    div,
};

pub(in crate::app::shell) struct TodayLayerCx<'a> {
    pub(super) page: &'a TodayScreen,
    pub(super) entity: &'a Entity<TodayScreen>,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) window: &'a Window,
    pub(super) app: &'a App,
}
impl std::fmt::Debug for TodayLayerCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TodayLayerCx")
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}
impl TodayLayerCx<'_> {
    pub(in crate::app::shell) fn with_ui<R>(
        &self,
        build: impl FnOnce(&Widgets<'_>, &TextMeasure<'_>, ScaleFactor) -> R,
    ) -> R {
        let tokens = crate::app::system_theme::SystemTheme::tokens(self.app);
        let theme = self.app.theme();
        let ui = Widgets::new(
            &tokens,
            theme.mode,
            self.page.context.env.read(self.app).text_scale,
        );
        let measure = TextMeasure::new(self.window, ui, theme.font_family.clone());
        let scale = ScaleFactor::try_new(self.window.scale_factor())
            .expect("GPUI reports a positive, finite window scale factor");
        build(&ui, &measure, scale)
    }
    pub(in crate::app::shell) fn listen<E>(
        &self,
        handler: impl Fn(&mut TodayScreen, &E, &mut Window, &mut Context<TodayScreen>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.window.listener_for(self.entity, handler)
    }
}
impl Render for TodayScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell_tokens = self.context.env.read(cx).tokens.clone();
        let shell_mode = self.context.env.read(cx).mode;
        let shell_text_scale = self.context.env.read(cx).text_scale;
        let shell_arrangement = self.context.nav.read(cx).arrangement;

        let tokens = shell_tokens;
        let ui = Widgets::new(&tokens, shell_mode, shell_text_scale);
        let measure = TextMeasure::new(window, ui, cx.theme().font_family.clone());
        let frame = Frame {
            measure: &measure,
            arrangement: shell_arrangement,
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.root_focus)
            .child(self.render_today(&ui, &frame, cx))
    }
}

pub(in crate::app::shell) fn page_bounds_layer(
    cx: &Context<TodayScreen>,
    build: impl FnOnce(&TodayLayerCx<'_>) -> AnyElement + 'static,
) -> Canvas<AnyElement> {
    let entity = cx.entity();
    canvas(
        move |bounds, window, app| {
            let mut element = build(&TodayLayerCx {
                page: entity.read(app),
                entity: &entity,
                bounds,
                window,
                app,
            });
            element.prepaint_as_root(bounds.origin, bounds.size.into(), window, app);
            element
        },
        |_, mut element, window, app| element.paint(window, app),
    )
    .absolute()
    .size_full()
}
