//! Visible application icons, requested once and decoded once per UI session.
use super::{AppShell, rules_screen::RulesScreen};
use crate::app::{metrics::Density, widgets::Widgets};
use gpui_kit::{
    AnyElement, Context, Div, Hsla, Image, ImageFormat, IntoElement as _, ParentElement as _,
    RenderImage, Styled as _, WeakEntity, assets::IconName, canvas, div, img,
};
use quartz_protocol::{app_icon::AppIconRequest, query::ApplicationId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// At most one request is active, with a small queue of icons that have been painted.
const MAX_PENDING: usize = 64;
#[derive(Debug, Default)]
pub(super) struct AppIcons {
    view: Option<WeakEntity<AppShell>>,
    images: BTreeMap<ApplicationId, Option<Arc<RenderImage>>>,
    pending: BTreeSet<ApplicationId>,
    active: bool,
}
impl AppShell {
    pub(super) fn bind_icon_view(&mut self, cx: &Context<Self>) {
        self.app_icons.view = Some(cx.entity().downgrade());
    }
    pub(super) fn application_icon(
        &self,
        ui: &Widgets<'_>,
        id: Option<ApplicationId>,
        fallback: IconName,
        density: Density,
        color: Hsla,
    ) -> Div {
        let size = ui.metrics.density(density).icon_size;
        let image = id
            .and_then(|id| self.app_icons.images.get(&id))
            .and_then(Option::as_ref);
        let mut icon = icon_content(ui, image.cloned(), fallback, density, color);
        if self.live.is_some()
            && let Some(id) = id
            && !self.app_icons.images.contains_key(&id)
            && let Some(view) = self.app_icons.view.clone()
        {
            icon = icon.relative().child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        if bounds.intersects(&window.content_mask().bounds) {
                            window.defer(cx, move |_, cx| {
                                let _ = view.update(cx, |this, cx| this.request_icon(id, cx));
                            });
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size(size),
            );
        }
        icon
    }
    fn request_icon(&mut self, id: ApplicationId, cx: &mut Context<Self>) {
        if self.app_icons.images.contains_key(&id) || self.app_icons.pending.len() >= MAX_PENDING {
            return;
        }
        let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
            return;
        };
        self.app_icons.images.insert(id, None);
        self.app_icons.pending.insert(id);
        if self.app_icons.active {
            return;
        }
        self.app_icons.active = true;
        let svg_renderer = cx.svg_renderer();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(id) = this.update(cx, |this, _| {
                    let next = this.app_icons.pending.pop_first();
                    if next.is_none() {
                        this.app_icons.active = false;
                    }
                    next
                }) else {
                    return;
                };
                let Some(id) = id else {
                    return;
                };
                let png = link
                    .request(AppIconRequest { app_id: id })
                    .await
                    .ok()
                    .and_then(|reply| reply.png);
                let renderer = svg_renderer.clone();
                let image = cx
                    .background_executor()
                    .spawn(async move {
                        png.and_then(|bytes| {
                            Image::from_bytes(ImageFormat::Png, bytes)
                                .to_image_data(renderer)
                                .ok()
                        })
                    })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        this.app_icons.images.insert(id, image);
                        this.rules_page().update(cx, |_, cx| cx.notify());
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }
}
impl RulesScreen {
    pub(super) fn application_icon(
        &self,
        ui: &Widgets<'_>,
        id: Option<ApplicationId>,
        fallback: IconName,
        density: Density,
        color: Hsla,
        cx: &Context<Self>,
    ) -> Div {
        match self.icon_host.upgrade() {
            Some(shell) => shell
                .read(cx)
                .application_icon(ui, id, fallback, density, color),
            None => icon_content(ui, None, fallback, density, color),
        }
    }
}

fn icon_content(
    ui: &Widgets<'_>,
    image: Option<Arc<RenderImage>>,
    fallback: IconName,
    density: Density,
    color: Hsla,
) -> Div {
    let size = ui.metrics.density(density).icon_size;
    let content = icon_element(ui, image, fallback, density, color);
    div().size(size).flex_shrink_0().child(content)
}
fn icon_element(
    ui: &Widgets<'_>,
    image: Option<Arc<RenderImage>>,
    fallback: IconName,
    density: Density,
    color: Hsla,
) -> AnyElement {
    let size = ui.metrics.density(density).icon_size;
    match image {
        Some(image) => img(image).size(size).into_any_element(),
        None => ui.icon(fallback, density, color).into_any_element(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{runtime::ThemeBundle, widgets::Widgets},
        text_scale::TextScale,
    };
    #[test]
    fn icon_loading_none_and_preview_render_the_existing_glyph() {
        let theme = ThemeBundle::embedded().expect("theme");
        let tokens = theme.tokens();
        let palette = tokens.palette(gpui_kit::component::ThemeMode::Light);
        let ui = Widgets {
            palette,
            metrics: tokens.metrics(),
            text_scale: TextScale::UNSCALED,
        };
        for density in [Density::Compact, Density::Standard] {
            let mut element = icon_element(
                &ui,
                None,
                IconName::SquareTerminal,
                density,
                palette.text_primary,
            );
            assert!(
                element
                    .downcast_mut::<<gpui_kit::component::Icon as gpui_kit::IntoElement>::Element>()
                    .is_some(),
                "unavailable images retain the glyph"
            );
            let mut icon = icon_content(
                &ui,
                None,
                IconName::SquareTerminal,
                density,
                palette.text_primary,
            );
            assert_eq!(
                icon.style().size.width,
                Some(ui.metrics.density(density).icon_size.into())
            );
        }
    }
}
