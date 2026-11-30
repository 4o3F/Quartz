//! Six high contrast category patterns from `docs/design/redesign/src/quartz/components.css`.

use super::metrics::Pattern;
use crate::model::CategoryColor;
use gpui_kit::{
    Bounds, Canvas, ContentMask, Hsla, PathBuilder, Pixels, Point, Window, canvas, fill, outline,
    point, px,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataPattern {
    Solid,
    Diagonal,
    Neutral,
    CrossHatch,
    Horizontal,
    Vertical,
    Dots,
}

impl DataPattern {
    pub(crate) fn for_category(category: CategoryColor) -> Self {
        let slot = match category {
            CategoryColor::Palette(slot) => slot.ordinal(),
            CategoryColor::Neutral => return Self::Neutral,
        };
        // Builtin and sample categories use the pattern ids in data.ts.
        match slot {
            8 => Self::Solid,
            1 | 14 => Self::Diagonal,
            3 | 9 => Self::Vertical,
            13 => Self::Dots,
            10 => Self::Horizontal,
            2 => Self::CrossHatch,
            _ => match (slot - 1) % 6 {
                0 => Self::Solid,
                1 => Self::Diagonal,
                2 => Self::Vertical,
                3 => Self::Dots,
                4 => Self::Horizontal,
                _ => Self::CrossHatch,
            },
        }
    }

    pub(crate) fn canvas(
        self,
        surface: Hsla,
        highlight: Hsla,
        foreground: Hsla,
        metrics: Pattern,
    ) -> Canvas<()> {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                // Every mark has an opaque surface, including the spaces between pattern strokes.
                window.paint_quad(fill(
                    bounds,
                    if self == Self::Solid {
                        highlight
                    } else {
                        surface
                    },
                ));
                let interior = bounds.inset(px(metrics.outline));
                if interior.size.width > px(0.) && interior.size.height > px(0.) {
                    window.with_content_mask(Some(ContentMask { bounds: interior }), |window| {
                        self.paint(bounds, highlight, metrics, window)
                    });
                }
                // GPUI paints this border inside `bounds`, preserving the interval geometry and shared edges.
                let mut border = outline(bounds, foreground, Default::default());
                border.border_widths = gpui_kit::Edges::all(px(metrics.outline));
                window.paint_quad(border);
            },
        )
    }

    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, metrics: Pattern, window: &mut Window) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        match self {
            Self::Solid | Self::Neutral => {}
            Self::Dots => {
                let mut y = metrics.spacing / 2.;
                while y < height {
                    let mut x = metrics.spacing / 2.;
                    while x < width {
                        window.paint_quad(
                            fill(
                                Bounds {
                                    origin: bounds.origin
                                        + point(
                                            px(x - metrics.dot_radius),
                                            px(y - metrics.dot_radius),
                                        ),
                                    size: gpui_kit::size(
                                        px(metrics.dot_radius * 2.),
                                        px(metrics.dot_radius * 2.),
                                    ),
                                },
                                color,
                            )
                            .corner_radii(px(metrics.dot_radius)),
                        );
                        x += metrics.spacing;
                    }
                    y += metrics.spacing;
                }
            }
            Self::Horizontal => {
                let mut y = metrics.spacing / 2.;
                while y < height {
                    Self::line(
                        window,
                        bounds.origin + point(px(0.), px(y)),
                        bounds.origin + point(px(width), px(y)),
                        color,
                        px(metrics.stroke),
                    );
                    y += metrics.spacing;
                }
            }
            Self::Vertical => {
                let mut x = metrics.spacing / 2.;
                while x < width {
                    Self::line(
                        window,
                        bounds.origin + point(px(x), px(0.)),
                        bounds.origin + point(px(x), px(height)),
                        color,
                        px(metrics.stroke),
                    );
                    x += metrics.spacing;
                }
            }
            Self::Diagonal | Self::CrossHatch => {
                let mut x = -height;
                while x < width {
                    {
                        Self::line(
                            window,
                            bounds.origin + point(px(x), px(height)),
                            bounds.origin + point(px(x + height), px(0.)),
                            color,
                            px(if self == Self::CrossHatch {
                                metrics.cross_stroke
                            } else {
                                metrics.stroke
                            }),
                        );
                    }
                    if self != Self::Diagonal {
                        Self::line(
                            window,
                            bounds.origin + point(px(x), px(0.)),
                            bounds.origin + point(px(x + height), px(height)),
                            color,
                            px(if self == Self::CrossHatch {
                                metrics.cross_stroke
                            } else {
                                metrics.stroke
                            }),
                        );
                    }
                    x += metrics.spacing * std::f32::consts::SQRT_2;
                }
            }
        }
    }

    fn line(
        window: &mut Window,
        start: Point<Pixels>,
        end: Point<Pixels>,
        color: Hsla,
        stroke: Pixels,
    ) {
        let mut path = PathBuilder::stroke(stroke);
        path.move_to(start);
        path.line_to(end);
        match path.build() {
            Ok(path) => window.paint_path(path, color),
            Err(error) => tracing::warn!(%error,"could not draw high contrast pattern"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PaletteSlot;
    #[test]
    fn categories_match_the_six_web_patterns_and_neutral_is_outlined() {
        assert_eq!(
            DataPattern::for_category(CategoryColor::Neutral),
            DataPattern::Neutral
        );
        for (slot, expected) in [
            (8, DataPattern::Solid),
            (1, DataPattern::Diagonal),
            (3, DataPattern::Vertical),
            (13, DataPattern::Dots),
            (10, DataPattern::Horizontal),
            (2, DataPattern::CrossHatch),
            (14, DataPattern::Diagonal),
        ] {
            assert_eq!(
                DataPattern::for_category(CategoryColor::Palette(PaletteSlot::numbered(slot))),
                expected
            );
        }
    }
}
