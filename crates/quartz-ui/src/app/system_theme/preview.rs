//! Fixed appearance inputs and optional preview diagnostics.
use super::*;

impl SystemTheme {
    pub(super) fn diagnose_next_frame(window: &Window) {
        let Some(path) = std::env::var_os("QUARTZ_PREVIEW_DIAGNOSTICS") else {
            return;
        };
        window.on_next_frame(move |window, cx| {
            let report = PreviewDiagnostics::capture(window, cx);
            if let Err(error) = report.write(&std::path::PathBuf::from(path)) {
                tracing::warn!(%error,"could not write preview diagnostics");
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewTheme {
    #[default]
    System,
    Fallback,
    HighContrast,
}
impl Global for PreviewTheme {}
impl PreviewTheme {
    pub(super) fn load_colors() -> SystemColors {
        serde_json::from_str(include_str!("../../../themes/preview-high-contrast.json"))
            .expect("preview-only high contrast colors")
    }
}

#[derive(Debug, serde::Serialize)]
struct PaintLayer {
    name: &'static str,
    color: Hsla,
    alpha: f32,
    paint_transparent: bool,
}
impl PaintLayer {
    fn color(name: &'static str, color: Hsla) -> Self {
        Self {
            name,
            color,
            alpha: color.a,
            paint_transparent: color.a == 0.,
        }
    }
}
#[derive(Debug, serde::Serialize)]
struct PreviewDiagnostics {
    active: bool,
    material: &'static str,
    bg_base: Hsla,
    frame_extended: bool,
    layers: [PaintLayer; 6],
}
#[derive(Debug, Snafu)]
enum WritePreviewDiagnosticsError {
    #[snafu(display("could not encode preview diagnostics"))]
    EncodeDiagnostics { source: serde_json::Error },
    #[snafu(display("could not write preview diagnostics"))]
    WriteDiagnostics { source: std::io::Error },
}
impl PreviewDiagnostics {
    fn capture(window: &Window, cx: &App) -> Self {
        let theme = Theme::global(cx);
        let state = cx.global::<SystemTheme>();
        let palette = state.tokens.palette(theme.mode);
        let root = PaintLayer {
            name: "gpui-component Root",
            color: theme.tokens.background.color,
            alpha: theme.tokens.background.color.a,
            paint_transparent: theme.tokens.background.background.is_transparent(),
        };
        Self {
            active: window.is_window_active(),
            material: match state.material {
                Material::Mica => "Mica",
                Material::Solid => "Solid",
            },
            bg_base: palette.bg_base,
            frame_extended: state.material == Material::Mica,
            layers: [
                PaintLayer::color("Quartz root / custom TitleBar", palette.window_background),
                root,
                PaintLayer::color("component theme.background", theme.background),
                PaintLayer::color("component theme.title_bar", theme.title_bar),
                PaintLayer::color("component theme.sidebar", theme.sidebar),
                PaintLayer::color(
                    "gpui-base background",
                    gpui_kit::base::Theme::global(cx).tokens.colors.background,
                ),
            ],
        }
    }
    fn write(&self, path: &std::path::Path) -> Result<(), WritePreviewDiagnosticsError> {
        let bytes = serde_json::to_vec_pretty(self).context(EncodeDiagnosticsSnafu)?;
        std::fs::write(path, bytes).context(WriteDiagnosticsSnafu)
    }
}

pub(super) fn install(cx: &mut App) {
    let theme = *cx.global::<PreviewTheme>();
    let state = cx.global_mut::<SystemTheme>();
    match theme {
        PreviewTheme::System => {}
        PreviewTheme::Fallback => state.preferred_material = Some(Material::Solid),
        PreviewTheme::HighContrast => state.contrast = Some(PreviewTheme::load_colors()),
    }
}
