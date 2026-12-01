//! Procedural rasterizer for the Quartz "相位 Phase" tray icon and status slots.
//!
//! Geometry and colours follow `docs/design/redesign/src/quartz/brand.tsx` (`PhaseMark`,
//! `TrayMark`, `geo`, `opticalGap`) and `docs/design/redesign/src/quartz/docs/tray.tsx`.

use std::f64::consts::FRAC_1_SQRT_2;

use crate::tray_tooltip::SelfregBadge;

/// Coordinate space of the Phase mark (`docs/design/redesign/src/quartz/brand.tsx`).
const GRID_SIZE: f64 = 24.0;
/// Centre `m` of the 24-unit grid (`docs/design/redesign/src/quartz/brand.tsx`, `geo`).
const GRID_CENTER: f64 = 12.0;
/// Circle radius `R` of the vesica piscis (`docs/design/redesign/src/quartz/brand.tsx`, `R`).
const MARK_RADIUS: f64 = 7.5;
/// Half-offset along the 45° diagonal at `t = 1` (`docs/design/redesign/src/quartz/brand.tsx`, `geo`).
const DIAGONAL_OFFSET: f64 = MARK_RADIUS * FRAC_1_SQRT_2 / 2.0;
/// Lower-left circle centre `c1` (`docs/design/redesign/src/quartz/brand.tsx`, `geo`).
const CENTER_LOWER_LEFT: (f64, f64) =
    (GRID_CENTER - DIAGONAL_OFFSET, GRID_CENTER + DIAGONAL_OFFSET);
/// Upper-right circle centre `c2` (`docs/design/redesign/src/quartz/brand.tsx`, `geo`).
const CENTER_UPPER_RIGHT: (f64, f64) =
    (GRID_CENTER + DIAGONAL_OFFSET, GRID_CENTER - DIAGONAL_OFFSET);

/// Maximum pixel side using the small optical channel (`docs/design/redesign/src/quartz/brand.tsx`, `opticalGap`).
const OPTICAL_SMALL_MAX_SIDE: u32 = 16;
/// Maximum pixel side using the text optical channel (`docs/design/redesign/src/quartz/brand.tsx`, `opticalGap`).
const OPTICAL_TEXT_MAX_SIDE: u32 = 32;
/// Channel width `g` for icons ≤ 16 px (`docs/design/redesign/src/quartz/brand.tsx`, `opticalGap`).
const OPTICAL_GAP_SMALL: f64 = 1.8;
/// Channel width `g` for icons 17..=32 px (`docs/design/redesign/src/quartz/brand.tsx`, `opticalGap`).
const OPTICAL_GAP_TEXT: f64 = 1.2;
/// Channel width `g` for icons > 32 px (`docs/design/redesign/src/quartz/brand.tsx`, `opticalGap`).
const OPTICAL_GAP_DISPLAY: f64 = 0.8;

/// Outline stroke width in paused state (`docs/design/redesign/src/quartz/brand.tsx`, `PhaseMark`).
const PAUSED_STROKE_WIDTH: f64 = 1.6;
/// Half of the paused outline stroke width (`docs/design/redesign/src/quartz/brand.tsx`, `PhaseMark`).
const PAUSED_HALF_STROKE: f64 = PAUSED_STROKE_WIDTH / 2.0;

/// Top-left system-state slot centre (`docs/design/redesign/src/quartz/brand.tsx`, `SLOT_TL`).
const SLOT_TL: (f64, f64) = (4.0, 4.0);
/// Top-left slot knock-out radius (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const SLOT_TL_CUT_RADIUS: f64 = 4.6;

/// Privacy redaction bar left edge (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const PRIVACY_BAR_LEFT: f64 = 0.8;
/// Privacy redaction bar right edge (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const PRIVACY_BAR_RIGHT: f64 = 7.2;
/// Privacy redaction bar corner radius and half-height (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const PRIVACY_BAR_RADIUS: f64 = 1.4;
/// Left centre of the privacy capsule (`PRIVACY_BAR_LEFT + PRIVACY_BAR_RADIUS`).
const PRIVACY_CAPSULE_MIN_X: f64 = PRIVACY_BAR_LEFT + PRIVACY_BAR_RADIUS;
/// Right centre of the privacy capsule (`PRIVACY_BAR_RIGHT - PRIVACY_BAR_RADIUS`).
const PRIVACY_CAPSULE_MAX_X: f64 = PRIVACY_BAR_RIGHT - PRIVACY_BAR_RADIUS;

/// Error warning triangle top vertex (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_TRIANGLE_TOP: (f64, f64) = (4.0, 0.6);
/// Error warning triangle bottom-right vertex (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_TRIANGLE_RIGHT: (f64, f64) = (7.6, 6.9);
/// Error warning triangle bottom-left vertex (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_TRIANGLE_LEFT: (f64, f64) = (0.4, 6.9);
/// Half-width of the error exclamation stroke (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_BAR_HALF_WIDTH: f64 = 0.5;
/// Top y-coordinate of the error exclamation stroke (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_BAR_TOP_Y: f64 = 3.0;
/// Bottom y-coordinate of the error exclamation stroke (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_BAR_BOTTOM_Y: f64 = 5.0;

/// Bottom-right self-control slot centre (`docs/design/redesign/src/quartz/brand.tsx`, `SLOT_BR`).
const SLOT_BR: (f64, f64) = (19.6, 19.6);
/// Bottom-right slot knock-out radius (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const SLOT_BR_CUT_RADIUS: f64 = 4.8;
/// Focus dot radius (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const FOCUS_DOT_RADIUS: f64 = 3.3;
/// Reserved ring radius (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const RESERVED_RING_RADIUS: f64 = 2.7;
/// Half of the reserved ring stroke width 1.5 (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const RESERVED_RING_HALF_STROKE: f64 = 0.75;
/// Pending/review diamond half-diagonal (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const REVIEW_DIAMOND_RADIUS: f64 = 3.5;
/// Half of the pending/review diamond stroke width 1.4 (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const REVIEW_DIAMOND_HALF_STROKE: f64 = 0.7;

/// Review diamond vertices in grid units (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const REVIEW_DIAMOND_VERTICES: [(f64, f64); 4] = [
    (SLOT_BR.0, SLOT_BR.1 - REVIEW_DIAMOND_RADIUS),
    (SLOT_BR.0 + REVIEW_DIAMOND_RADIUS, SLOT_BR.1),
    (SLOT_BR.0, SLOT_BR.1 + REVIEW_DIAMOND_RADIUS),
    (SLOT_BR.0 - REVIEW_DIAMOND_RADIUS, SLOT_BR.1),
];

/// Tray ink on light taskbars (`docs/design/redesign/src/quartz/docs/tray.tsx`).
const INK_LIGHT_TASKBAR: Rgb = Rgb(0x1A, 0x1A, 0x1A);
/// Tray ink on dark taskbars (`docs/design/redesign/src/quartz/docs/tray.tsx`).
const INK_DARK_TASKBAR: Rgb = Rgb(0xFF, 0xFF, 0xFF);
/// Upper-right crescent on light taskbars (`docs/design/redesign/src/quartz/brand.tsx`, `amethyst`).
const AMETHYST_LIGHT_TASKBAR: Rgb = Rgb(0x7A, 0x5C, 0xFA);
/// Upper-right crescent on dark taskbars (`docs/design/redesign/src/quartz/brand.tsx`, `amethystLight`).
const AMETHYST_DARK_TASKBAR: Rgb = Rgb(0xB4, 0xA2, 0xFF);
/// Warning triangle fill in both taskbar themes (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_WARNING_YELLOW: Rgb = Rgb(0xF7, 0xB5, 0x00);
/// Exclamation stroke inside the warning triangle (`docs/design/redesign/src/quartz/brand.tsx`, `TrayMark`).
const ERROR_BAR_BLACK: Rgb = Rgb(0x00, 0x00, 0x00);

/// Subpixel grid dimension per axis for anti-aliasing (8×8 = 64 samples per pixel).
const SUPERSAMPLE_GRID: u32 = 8;
/// Total supersamples evaluated for each output pixel.
const SAMPLES_PER_PIXEL: u32 = SUPERSAMPLE_GRID * SUPERSAMPLE_GRID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

/// Base recording or system state encoded by the tray icon and top-left slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TrayBase {
    Recording,
    Paused,
    Privacy,
    Error,
}

/// Taskbar background polarity used to pick the tray ink and amethyst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TaskbarTheme {
    Light,
    Dark,
}

impl TaskbarTheme {
    const fn ink(self) -> Rgb {
        match self {
            Self::Light => INK_LIGHT_TASKBAR,
            Self::Dark => INK_DARK_TASKBAR,
        }
    }
    const fn amethyst(self) -> Rgb {
        match self {
            Self::Light => AMETHYST_LIGHT_TASKBAR,
            Self::Dark => AMETHYST_DARK_TASKBAR,
        }
    }
}

/// Renders the Phase tray mark at `side`×`side` pixels.
///
/// Returns straight (non-premultiplied) `0xAARRGGBB` pixels, row-major, top row first, with
/// `side * side` entries.
#[must_use]
pub(crate) fn render(
    side: u32,
    theme: TaskbarTheme,
    base: TrayBase,
    badge: SelfregBadge,
) -> Vec<u32> {
    if side == 0 {
        return Vec::new();
    }
    let side_usize = usize::try_from(side).expect("tray icon side fits usize");
    let total_pixels = side_usize
        .checked_mul(side_usize)
        .expect("tray icon pixel count fits usize");
    let spec = MarkSpec {
        ink: theme.ink(),
        amethyst: theme.amethyst(),
        base,
        badge,
        half_gap: optical_gap(side) / 2.0,
        cut_tl: matches!(base, TrayBase::Privacy | TrayBase::Error),
        cut_br: badge != SelfregBadge::None,
    };
    let step = GRID_SIZE / f64::from(side);
    let sub_step = step / f64::from(SUPERSAMPLE_GRID);

    let mut pixels = Vec::with_capacity(total_pixels);
    for py in 0..side {
        let base_y = f64::from(py) * step;
        for px in 0..side {
            let base_x = f64::from(px) * step;
            let mut covered = 0_u32;
            let mut sum_r = 0_u32;
            let mut sum_g = 0_u32;
            let mut sum_b = 0_u32;

            for sy in 0..SUPERSAMPLE_GRID {
                let y = base_y + (f64::from(sy) + 0.5) * sub_step;
                for sx in 0..SUPERSAMPLE_GRID {
                    let x = base_x + (f64::from(sx) + 0.5) * sub_step;
                    if let Some(Rgb(r, g, b)) = spec.sample((x, y)) {
                        covered += 1;
                        sum_r += u32::from(r);
                        sum_g += u32::from(g);
                        sum_b += u32::from(b);
                    }
                }
            }

            let pixel = if covered == 0 {
                0
            } else {
                let alpha = (covered * 255 + SAMPLES_PER_PIXEL / 2) / SAMPLES_PER_PIXEL;
                let r = (sum_r + covered / 2) / covered;
                let g = (sum_g + covered / 2) / covered;
                let b = (sum_b + covered / 2) / covered;
                (alpha << 24) | (r << 16) | (g << 8) | b
            };
            pixels.push(pixel);
        }
    }
    pixels
}

fn optical_gap(side: u32) -> f64 {
    if side <= OPTICAL_SMALL_MAX_SIDE {
        OPTICAL_GAP_SMALL
    } else if side <= OPTICAL_TEXT_MAX_SIDE {
        OPTICAL_GAP_TEXT
    } else {
        OPTICAL_GAP_DISPLAY
    }
}

#[derive(Debug, Clone, Copy)]
struct MarkSpec {
    ink: Rgb,
    amethyst: Rgb,
    base: TrayBase,
    badge: SelfregBadge,
    half_gap: f64,
    cut_tl: bool,
    cut_br: bool,
}

impl MarkSpec {
    fn sample(self, point: (f64, f64)) -> Option<Rgb> {
        // Glyphs render above the mark.
        match self.base {
            TrayBase::Privacy if in_privacy_bar(point) => return Some(self.ink),
            TrayBase::Error => {
                if in_error_bar(point) {
                    return Some(ERROR_BAR_BLACK);
                }
                if in_error_triangle(point) {
                    return Some(ERROR_WARNING_YELLOW);
                }
            }
            TrayBase::Recording | TrayBase::Paused | TrayBase::Privacy => {}
        }

        if in_badge(point, self.badge) {
            return Some(self.ink);
        }

        // Slot knock-outs carve a channel out of the Phase mark only.
        if self.cut_tl && distance_sq(point, SLOT_TL) <= SLOT_TL_CUT_RADIUS * SLOT_TL_CUT_RADIUS {
            return None;
        }
        if self.cut_br && distance_sq(point, SLOT_BR) <= SLOT_BR_CUT_RADIUS * SLOT_BR_CUT_RADIUS {
            return None;
        }

        match in_mark(point, self.base == TrayBase::Paused, self.half_gap) {
            Some(Crescent::LowerLeft) => Some(self.ink),
            Some(Crescent::UpperRight) => Some(self.amethyst),
            None => None,
        }
    }
}

/// The two halves of the Phase mark: ink lower-left, amethyst upper-right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crescent {
    LowerLeft,
    UpperRight,
}

fn in_mark(point: (f64, f64), outline: bool, half_gap: f64) -> Option<Crescent> {
    let d1 = distance(point, CENTER_LOWER_LEFT);
    let d2 = distance(point, CENTER_UPPER_RIGHT);
    let (lower_left, upper_right) = if outline {
        (
            (d1 - MARK_RADIUS).abs() <= PAUSED_HALF_STROKE,
            (d2 - MARK_RADIUS).abs() <= PAUSED_HALF_STROKE,
        )
    } else {
        let cut = MARK_RADIUS + half_gap;
        (d1 <= MARK_RADIUS && d2 > cut, d2 <= MARK_RADIUS && d1 > cut)
    };
    if upper_right {
        Some(Crescent::UpperRight)
    } else if lower_left {
        Some(Crescent::LowerLeft)
    } else {
        None
    }
}

fn in_privacy_bar(point: (f64, f64)) -> bool {
    let clamped_x = point.0.clamp(PRIVACY_CAPSULE_MIN_X, PRIVACY_CAPSULE_MAX_X);
    distance_sq(point, (clamped_x, SLOT_TL.1)) <= PRIVACY_BAR_RADIUS * PRIVACY_BAR_RADIUS
}

fn in_error_bar(point: (f64, f64)) -> bool {
    (point.0 - SLOT_TL.0).abs() <= ERROR_BAR_HALF_WIDTH
        && (ERROR_BAR_TOP_Y..=ERROR_BAR_BOTTOM_Y).contains(&point.1)
}

fn in_error_triangle(point: (f64, f64)) -> bool {
    cross(ERROR_TRIANGLE_TOP, ERROR_TRIANGLE_RIGHT, point) >= 0.0
        && cross(ERROR_TRIANGLE_RIGHT, ERROR_TRIANGLE_LEFT, point) >= 0.0
        && cross(ERROR_TRIANGLE_LEFT, ERROR_TRIANGLE_TOP, point) >= 0.0
}

fn in_badge(point: (f64, f64), badge: SelfregBadge) -> bool {
    match badge {
        SelfregBadge::None => false,
        SelfregBadge::Focus => distance_sq(point, SLOT_BR) <= FOCUS_DOT_RADIUS * FOCUS_DOT_RADIUS,
        SelfregBadge::Reserved => {
            (distance(point, SLOT_BR) - RESERVED_RING_RADIUS).abs() <= RESERVED_RING_HALF_STROKE
        }
        SelfregBadge::Review => {
            let [top, right, bottom, left] = REVIEW_DIAMOND_VERTICES;
            let segments = [(top, right), (right, bottom), (bottom, left), (left, top)];
            segments
                .into_iter()
                .any(|(a, b)| distance_to_segment(point, a, b) <= REVIEW_DIAMOND_HALF_STROKE)
        }
    }
}

fn cross(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

fn distance_sq(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    dx * dx + dy * dy
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let wx = p.0 - a.0;
    let wy = p.1 - a.1;
    let len_sq = vx * vx + vy * vy;
    let t = ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0);
    distance(p, (a.0 + t * vx, a.1 + t * vy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel_at(pixels: &[u32], side: u32, x: u32, y: u32) -> u32 {
        pixels[(y * side + x) as usize]
    }

    #[test]
    fn output_length_matches_side_squared() {
        assert!(
            render(
                0,
                TaskbarTheme::Dark,
                TrayBase::Recording,
                SelfregBadge::None
            )
            .is_empty()
        );
        for side in [16, 20, 24, 32, 48] {
            let pixels = render(
                side,
                TaskbarTheme::Dark,
                TrayBase::Recording,
                SelfregBadge::None,
            );
            assert_eq!(pixels.len(), (side * side) as usize, "side {side}");
        }
    }

    #[test]
    fn recording_mark_leaves_corners_and_lens_centre_transparent() {
        let side = 32;
        let pixels = render(
            side,
            TaskbarTheme::Dark,
            TrayBase::Recording,
            SelfregBadge::None,
        );
        for (x, y) in [(0, 0), (side - 1, 0), (0, side - 1), (side - 1, side - 1)] {
            assert_eq!(pixel_at(&pixels, side, x, y), 0, "corner ({x}, {y})");
        }
        // Grid (12, 12) sits on the shared corner of pixels (15, 15)..(16, 16) at side 32.
        for (x, y) in [(15, 15), (15, 16), (16, 15), (16, 16)] {
            assert_eq!(pixel_at(&pixels, side, x, y), 0, "lens centre ({x}, {y})");
        }
    }

    #[test]
    fn lower_left_crescent_interior_is_opaque_ink_for_recording_and_transparent_for_paused() {
        let side = 32;
        // Grid (6, 18) maps to pixel (8, 24) at side 32, deep inside the lower-left crescent.
        let (x, y) = (8, 24);
        for (theme, expected_ink) in [
            (TaskbarTheme::Light, 0xFF1A_1A1A),
            (TaskbarTheme::Dark, 0xFFFF_FFFF),
        ] {
            let recording = render(side, theme, TrayBase::Recording, SelfregBadge::None);
            assert_eq!(
                pixel_at(&recording, side, x, y),
                expected_ink,
                "recording interior for {theme:?}"
            );
            let paused = render(side, theme, TrayBase::Paused, SelfregBadge::None);
            assert_eq!(
                pixel_at(&paused, side, x, y),
                0,
                "paused interior for {theme:?}"
            );
        }
    }

    #[test]
    fn upper_right_crescent_interior_is_amethyst_in_both_themes() {
        let side = 32;
        // Grid (18, 6) mirrors the lower-left probe into the upper-right crescent.
        let (x, y) = (24, 8);
        for (theme, expected) in [
            (TaskbarTheme::Light, 0xFF7A_5CFA),
            (TaskbarTheme::Dark, 0xFFB4_A2FF),
        ] {
            let recording = render(side, theme, TrayBase::Recording, SelfregBadge::None);
            assert_eq!(pixel_at(&recording, side, x, y), expected, "{theme:?}");
        }
    }

    #[test]
    fn focus_badge_paints_slot_centre_and_knocks_out_ring_on_mark() {
        let side = 32;
        let plain = render(
            side,
            TaskbarTheme::Dark,
            TrayBase::Recording,
            SelfregBadge::None,
        );
        let focus = render(
            side,
            TaskbarTheme::Dark,
            TrayBase::Recording,
            SelfregBadge::Focus,
        );

        // Slot centre (19.6, 19.6) maps to pixel (26, 26) at side 32.
        assert_eq!(pixel_at(&focus, side, 26, 26), 0xFFFF_FFFF);

        // Pixel (20, 25) covers grid [15.0, 15.75] × [18.75, 19.5]: distance ~4.25 from SLOT_BR,
        // overlapping the lower-left crescent without a badge and strictly inside the 4.8 cut-out.
        assert_ne!(
            pixel_at(&plain, side, 20, 25),
            0,
            "ring pixel must overlap the unbadged mark"
        );
        assert_eq!(
            pixel_at(&focus, side, 20, 25),
            0,
            "ring pixel must be knocked out by the Focus slot"
        );
    }

    #[test]
    fn error_state_paints_warning_yellow_and_black_exclamation_in_both_themes() {
        let side = 32;
        for theme in [TaskbarTheme::Light, TaskbarTheme::Dark] {
            let pixels = render(side, theme, TrayBase::Error, SelfregBadge::None);
            // Pixel (5, 8) covers grid [3.75, 4.5] × [6.0, 6.75]: inside the triangle, below the
            // black exclamation stem (y = 3..5).
            assert_eq!(
                pixel_at(&pixels, side, 5, 8),
                0xFFF7_B500,
                "warning triangle fill for {theme:?}"
            );
            // Pixel (5, 5) covers grid [3.75, 4.5] × [3.75, 4.5]: inside the black exclamation stem.
            assert_eq!(
                pixel_at(&pixels, side, 5, 5),
                0xFF00_0000,
                "warning exclamation stem for {theme:?}"
            );
        }
    }

    #[test]
    fn render_is_deterministic() {
        let first = render(
            24,
            TaskbarTheme::Light,
            TrayBase::Privacy,
            SelfregBadge::Review,
        );
        let second = render(
            24,
            TaskbarTheme::Light,
            TrayBase::Privacy,
            SelfregBadge::Review,
        );
        assert_eq!(first, second);
    }

    #[test]
    #[ignore = "manual visual inspection helper; writes raw RGBA dumps under target/tray-marks"]
    fn dump_tray_marks() {
        let out_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("target/tray-marks");
        std::fs::create_dir_all(&out_dir).expect("create target/tray-marks directory");

        let themes = [("light", TaskbarTheme::Light), ("dark", TaskbarTheme::Dark)];
        let bases = [
            ("recording", TrayBase::Recording),
            ("paused", TrayBase::Paused),
            ("privacy", TrayBase::Privacy),
            ("error", TrayBase::Error),
        ];
        let badges = [
            ("none", SelfregBadge::None),
            ("review", SelfregBadge::Review),
            ("reserved", SelfregBadge::Reserved),
            ("focus", SelfregBadge::Focus),
        ];
        let sides = [16_u32, 20, 24, 32];

        for (theme_name, theme) in themes {
            for (base_name, base) in bases {
                for (badge_name, badge) in badges {
                    for side in sides {
                        let argb = render(side, theme, base, badge);
                        let mut rgba = Vec::with_capacity(argb.len() * 4);
                        for pixel in argb {
                            rgba.push(((pixel >> 16) & 0xff) as u8);
                            rgba.push(((pixel >> 8) & 0xff) as u8);
                            rgba.push((pixel & 0xff) as u8);
                            rgba.push(((pixel >> 24) & 0xff) as u8);
                        }
                        let filename = format!("{theme_name}-{base_name}-{badge_name}-{side}.rgba");
                        std::fs::write(out_dir.join(filename), rgba)
                            .expect("write raw RGBA tray mark");
                    }
                }
            }
        }
    }
}
