//! Hollow focus rings from `docs/design/redesign/src/quartz/components.css`.

use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Corners, Div, Edges, FocusHandle, Hsla,
    InteractiveElement, Interactivity, IntoElement, PaintQuad, ParentElement, Pixels, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, ViewElement,
    Window, base::Button as NativeButton, canvas, outline, px,
};

use super::{ControlState, Widgets};

pub(crate) type Button = Control<NativeButton>;
pub(crate) type ControlDiv = Control<Stateful<Div>>;

/// Keeps focus drawing separate from the translucent control background.
pub(crate) struct Control<E> {
    body: E,
    focus: Option<FocusRing>,
}

impl<E> std::fmt::Debug for Control<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy)]
struct FocusRing {
    outer: Hsla,
    inner: Hsla,
    outer_width: Pixels,
    inner_width: Pixels,
    forced: bool,
}

impl FocusRing {
    fn quads(self, bounds: Bounds<Pixels>, corners: Corners<Pixels>) -> [PaintQuad; 2] {
        [
            (
                self.inner_width + self.outer_width,
                self.outer_width,
                self.outer,
            ),
            (self.inner_width, self.inner_width, self.inner),
        ]
        .map(|(spread, width, color)| {
            let mut quad = outline(bounds.dilate(spread), color, Default::default())
                .corner_radii(corners.map(|radius| *radius + spread));
            quad.border_widths = Edges::all(width);
            quad
        })
    }
}

/// Both underlying controls retain their existing focus and activation behavior.
pub(crate) trait ControlBody:
    'static + Styled + ParentElement + StatefulInteractiveElement + IntoElement
{
    fn bind_focus(self, handle: &FocusHandle) -> Self;
}
impl ControlBody for NativeButton {
    fn bind_focus(self, handle: &FocusHandle) -> Self {
        self.track_focus(handle)
    }
}
impl ControlBody for Stateful<Div> {
    fn bind_focus(self, handle: &FocusHandle) -> Self {
        self.track_focus(handle).focusable()
    }
}

impl<E> Control<E> {
    pub(super) fn plain(body: E) -> Self {
        Self { body, focus: None }
    }
}

impl<E: ControlBody> IntoElement for Control<E> {
    type Element = ViewElement<Self>;
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl<E: ControlBody> RenderOnce for Control<E> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(ring) = self.focus {
            let visible = if let Some(id) = self.body.interactivity().element_id.clone() {
                let focus = window
                    .use_keyed_state(id, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone();
                let visible =
                    ring.forced || (focus.is_focused(window) && window.last_input_was_keyboard());
                self.body = self.body.bind_focus(&focus);
                visible
            } else {
                ring.forced
            };
            if visible {
                let rem = window.rem_size();
                let style = self.body.style();
                let corners = Corners {
                    top_left: style
                        .corner_radii
                        .top_left
                        .unwrap_or_default()
                        .to_pixels(rem),
                    top_right: style
                        .corner_radii
                        .top_right
                        .unwrap_or_default()
                        .to_pixels(rem),
                    bottom_right: style
                        .corner_radii
                        .bottom_right
                        .unwrap_or_default()
                        .to_pixels(rem),
                    bottom_left: style
                        .corner_radii
                        .bottom_left
                        .unwrap_or_default()
                        .to_pixels(rem),
                };
                let border = Edges {
                    top: style.border_widths.top.unwrap_or_default().to_pixels(rem),
                    right: style.border_widths.right.unwrap_or_default().to_pixels(rem),
                    bottom: style
                        .border_widths
                        .bottom
                        .unwrap_or_default()
                        .to_pixels(rem),
                    left: style.border_widths.left.unwrap_or_default().to_pixels(rem),
                };
                self.body = self.body.relative().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            for quad in ring.quads(bounds, corners) {
                                window.paint_quad(quad);
                            }
                        },
                    )
                    .absolute()
                    .top(-border.top)
                    .right(-border.right)
                    .bottom(-border.bottom)
                    .left(-border.left),
                );
            }
        }
        self.body
    }
}

impl<E: Styled> Styled for Control<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.body.style()
    }
}
impl<E: ParentElement> ParentElement for Control<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}
impl<E: InteractiveElement> InteractiveElement for Control<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.body.interactivity()
    }
    fn hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.body = self.body.hover(f);
        self
    }
    fn group_hover(
        mut self,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.body = self.body.group_hover(group, f);
        self
    }
}
impl<E: StatefulInteractiveElement> StatefulInteractiveElement for Control<E> {
    fn active(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.body = self.body.active(f);
        self
    }
    fn group_active(
        mut self,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.body = self.body.group_active(group, f);
        self
    }
}

impl Control<NativeButton> {
    pub(crate) fn on_click(
        mut self,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.body = self.body.on_click(action);
        self
    }
    pub(crate) fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.body = self.body.accessibility_label(label);
        self
    }
}

impl Widgets<'_> {
    pub(super) fn control<E: ControlBody>(&self, body: E, state: ControlState) -> Control<E> {
        Control {
            body,
            focus: (state != ControlState::Disabled).then_some(FocusRing {
                outer: self.palette.stroke_focus_outer,
                inner: self.palette.stroke_focus_inner,
                outer_width: self.metrics.space.xxs,
                inner_width: self.metrics.layout.divider,
                forced: state == ControlState::Focus,
            }),
        }
    }
}

/// Four disjoint rectangles exclude the control interior from a drop shadow.
fn shadow_regions(viewport: Bounds<Pixels>, control: Bounds<Pixels>) -> [Bounds<Pixels>; 4] {
    let left = control.left().clamp(viewport.left(), viewport.right());
    let right = control.right().clamp(left, viewport.right());
    let top = control.top().clamp(viewport.top(), viewport.bottom());
    let bottom = control.bottom().clamp(top, viewport.bottom());
    [
        Bounds::from_corners(viewport.origin, gpui_kit::point(viewport.right(), top)),
        Bounds::from_corners(
            gpui_kit::point(viewport.left(), bottom),
            viewport.bottom_right(),
        ),
        Bounds::from_corners(
            gpui_kit::point(viewport.left(), top),
            gpui_kit::point(left, bottom),
        ),
        Bounds::from_corners(
            gpui_kit::point(right, top),
            gpui_kit::point(viewport.right(), bottom),
        ),
    ]
}

impl Widgets<'_> {
    /// A spread-only border leaves the translucent segment fill untouched.
    pub(super) fn outside_outline(&self, color: Hsla, width: Pixels, radius: Pixels) -> Div {
        gpui_kit::div().absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let mut quad = outline(bounds.dilate(width), color, Default::default())
                        .corner_radii(radius + width);
                    quad.border_widths = Edges::all(width);
                    window.paint_quad(quad);
                },
            )
            .size_full(),
        )
    }

    /// Windows GPUI shadows include their caster; exclude it before compositing translucent fills.
    pub(super) fn outside_shadow(&self, layers: &[super::ShadowLayer], radius: Pixels) -> Div {
        let shadows = self.shadows(layers);
        let border = self.metrics.layout.divider;
        gpui_kit::div().absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let bounds = bounds.dilate(border);
                    for region in shadow_regions(window.content_mask().bounds, bounds) {
                        if region.size.width > px(0.) && region.size.height > px(0.) {
                            window.with_content_mask(
                                Some(gpui_kit::ContentMask { bounds: region }),
                                |window| {
                                    window.paint_drop_shadows(bounds, radius.into(), &shadows);
                                },
                            );
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{metrics::Density, runtime::ThemeBundle},
        text_scale::TextScale,
    };
    use gpui_kit::{component::ThemeMode, point, size};

    #[test]
    fn focus_rings_leave_the_control_interior_transparent() {
        let theme = ThemeBundle::embedded().expect("theme");
        let tokens = theme.tokens();
        let bounds = Bounds::new(point(px(20.), px(20.)), size(px(120.), px(32.)));
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let ui = Widgets::new(&tokens, mode, TextScale::UNSCALED);
            let ring = ui
                .control(gpui_kit::div().id("focus"), ControlState::Focus)
                .focus
                .expect("focus ring");
            let [outer, inner] = ring.quads(bounds, ui.metrics.radius.control.into());
            assert!(outer.background.is_transparent());
            assert!(inner.background.is_transparent());
            assert_eq!(outer.bounds, bounds.dilate(px(3.)));
            assert_eq!(outer.border_widths, Edges::all(px(2.)));
            assert_eq!(inner.bounds, bounds.dilate(px(1.)));
            assert_eq!(inner.border_widths, Edges::all(px(1.)));
            let mut button = ui.button_in_state(
                "button",
                Density::Standard,
                super::super::ButtonContent::Label("Button".into()),
                super::super::ButtonStyle::Standard,
                ControlState::Focus,
            );
            assert!(button.style().box_shadow.is_none());
            assert_eq!(
                button.style().background,
                Some(ui.palette.fill_control.into())
            );
        }
    }

    #[test]
    fn shadow_clips_never_cover_the_translucent_control() {
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
        for control in [
            Bounds::new(point(px(20.), px(20.)), size(px(120.), px(32.))),
            Bounds::new(point(px(-10.), px(-10.)), size(px(100.), px(100.))),
        ] {
            for region in shadow_regions(viewport, control) {
                assert!(
                    region.size.width == px(0.)
                        || region.size.height == px(0.)
                        || region.right() <= control.left()
                        || region.left() >= control.right()
                        || region.bottom() <= control.top()
                        || region.top() >= control.bottom()
                );
            }
        }
    }

    #[test]
    fn hovered_cards_keep_the_resting_translucent_fill() {
        let theme = ThemeBundle::embedded().expect("theme");
        let tokens = theme.tokens();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let ui = Widgets::new(&tokens, mode, TextScale::UNSCALED);
            for state in [ControlState::Rest, ControlState::Hover, ControlState::Focus] {
                let mut card = ui.card_with(
                    "card",
                    super::super::CardOptions {
                        clickable: true,
                        state,
                        ..Default::default()
                    },
                    None,
                );
                assert_eq!(card.style().background, Some(ui.palette.fill_card.into()));
                assert!(card.style().box_shadow.is_none());
            }
        }
    }
}
