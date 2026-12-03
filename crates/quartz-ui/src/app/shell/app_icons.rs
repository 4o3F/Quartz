//! Visible application icons, requested once and decoded once per UI session.
use super::{rules_screen::RulesScreen, today_screen::TodayScreen};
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
#[derive(Debug)]
pub(super) struct AppIcons {
    view: WeakEntity<AppIcons>,
    images: BTreeMap<ApplicationId, Option<Arc<RenderImage>>>,
    pending: BTreeSet<ApplicationId>,
    active: bool,
    pub(super) link: Option<crate::link::Link>,
}
impl AppIcons {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            view: cx.entity().downgrade(),
            images: BTreeMap::new(),
            pending: BTreeSet::new(),
            active: false,
            link: None,
        }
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
            .and_then(|id| self.images.get(&id))
            .and_then(Option::as_ref);
        let mut icon = icon_content(ui, image.cloned(), fallback, density, color);
        if self.link.is_some()
            && let Some(id) = id
            && !self.images.contains_key(&id)
        {
            let view = self.view.clone();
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
        if self.images.contains_key(&id) || self.pending.len() >= MAX_PENDING {
            return;
        }
        let Some(link) = self.link.clone() else {
            return;
        };
        self.images.insert(id, None);
        self.pending.insert(id);
        if self.active {
            return;
        }
        self.active = true;
        let svg_renderer = cx.svg_renderer();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(id) = this.update(cx, |this, _| {
                    let next = this.pending.pop_first();
                    if next.is_none() {
                        this.active = false;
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
                        this.images.insert(id, image);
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
        self.app_icons
            .read(cx)
            .application_icon(ui, id, fallback, density, color)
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
