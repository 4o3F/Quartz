//! Fluent UI System Icons, embedded without the bundled Lucide asset source (11 section 7).

use super::metrics::Density;
use gpui_kit::{AssetSource, SharedString, assets::IconName, component::ThemeMode};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconVariant {
    Regular,
    Selected,
}

/// Selected and regular 20 px navigation glyphs from `shell.tsx::Sidebar`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum NavigationIcon {
    CalendarToday,
    CalendarWorkWeek,
    TargetArrow,
    TagMultiple,
    Settings,
}
impl NavigationIcon {
    /// Embedded 20 px Regular/Filled pair used by `shell.tsx::Sidebar`.
    pub(crate) fn path(self, variant: IconVariant) -> SharedString {
        let style = match variant {
            IconVariant::Regular => "regular",
            IconVariant::Selected => "filled",
        };
        format!("fluent/{self:?}-20-{style}.svg").into()
    }
}

const NAVIGATION_ASSETS: &[(&str, &[u8])] = &[
    (
        "fluent/CalendarToday-20-regular.svg",
        include_bytes!("../../assets/icons/CalendarToday-20-regular.svg"),
    ),
    (
        "fluent/CalendarToday-20-filled.svg",
        include_bytes!("../../assets/icons/CalendarToday-20-filled.svg"),
    ),
    (
        "fluent/CalendarWorkWeek-20-regular.svg",
        include_bytes!("../../assets/icons/CalendarWorkWeek-20-regular.svg"),
    ),
    (
        "fluent/CalendarWorkWeek-20-filled.svg",
        include_bytes!("../../assets/icons/CalendarWorkWeek-20-filled.svg"),
    ),
    (
        "fluent/TagMultiple-20-regular.svg",
        include_bytes!("../../assets/icons/TagMultiple-20-regular.svg"),
    ),
    (
        "fluent/TagMultiple-20-filled.svg",
        include_bytes!("../../assets/icons/TagMultiple-20-filled.svg"),
    ),
    (
        "fluent/TargetArrow-20-regular.svg",
        include_bytes!("../../assets/icons/TargetArrow-20-regular.svg"),
    ),
    (
        "fluent/TargetArrow-20-filled.svg",
        include_bytes!("../../assets/icons/TargetArrow-20-filled.svg"),
    ),
];

const TODAY_ICON_ASSETS: &[(&str, &[u8])] = &[
    (
        "fluent/Hand-16-regular.svg",
        include_bytes!("../../assets/icons/Hand-16-regular.svg"),
    ),
    (
        "fluent/Hand-20-regular.svg",
        include_bytes!("../../assets/icons/Hand-20-regular.svg"),
    ),
    (
        "fluent/CursorClick-16-regular.svg",
        include_bytes!("../../assets/icons/CursorClick-16-regular.svg"),
    ),
    (
        "fluent/CursorClick-20-regular.svg",
        include_bytes!("../../assets/icons/CursorClick-20-regular.svg"),
    ),
    (
        "fluent/ZoomOut-16-regular.svg",
        include_bytes!("../../assets/icons/ZoomOut-16-regular.svg"),
    ),
    (
        "fluent/ZoomOut-20-regular.svg",
        include_bytes!("../../assets/icons/ZoomOut-20-regular.svg"),
    ),
    (
        "fluent/ZoomIn-16-regular.svg",
        include_bytes!("../../assets/icons/ZoomIn-16-regular.svg"),
    ),
    (
        "fluent/ZoomIn-20-regular.svg",
        include_bytes!("../../assets/icons/ZoomIn-20-regular.svg"),
    ),
    (
        "fluent/NoteEdit-16-regular.svg",
        include_bytes!("../../assets/icons/NoteEdit-16-regular.svg"),
    ),
    (
        "fluent/NoteEdit-20-regular.svg",
        include_bytes!("../../assets/icons/NoteEdit-20-regular.svg"),
    ),
    (
        "fluent/Play-16-regular.svg",
        include_bytes!("../../assets/icons/Play-16-regular.svg"),
    ),
    (
        "fluent/Play-20-regular.svg",
        include_bytes!("../../assets/icons/Play-20-regular.svg"),
    ),
];

/// Optical size variants of the two-colour Quartz Phase mark, pre-rendered at 2x by
/// `scripts/brand-marks.py` into `crates/quartz-ui/assets/brand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrandMarkSize {
    /// Wide channel for the 16 px title bar mark.
    Small,
    /// Tight channel for the 48 px startup and failure tile.
    Display,
}

/// Every embedded brand mark: size, theme and file under `assets/brand`.
const BRAND_MARKS: &[(BrandMarkSize, ThemeMode, &str, &[u8])] = &[
    (
        BrandMarkSize::Small,
        ThemeMode::Light,
        "QuartzMark-small-light.png",
        include_bytes!("../../assets/brand/QuartzMark-small-light.png"),
    ),
    (
        BrandMarkSize::Small,
        ThemeMode::Dark,
        "QuartzMark-small-dark.png",
        include_bytes!("../../assets/brand/QuartzMark-small-dark.png"),
    ),
    (
        BrandMarkSize::Display,
        ThemeMode::Light,
        "QuartzMark-display-light.png",
        include_bytes!("../../assets/brand/QuartzMark-display-light.png"),
    ),
    (
        BrandMarkSize::Display,
        ThemeMode::Dark,
        "QuartzMark-display-dark.png",
        include_bytes!("../../assets/brand/QuartzMark-display-dark.png"),
    ),
];

#[derive(Debug)]
struct IconAsset {
    name: IconName,
    compact: &'static [u8],
    standard: &'static [u8],
    filled_compact: Option<&'static [u8]>,
    filled_standard: Option<&'static [u8]>,
}

macro_rules! filled {
    ($name:ident, $size:literal) => {
        None
    };
    ($name:ident, $size:literal, filled) => {
        Some(include_bytes!(concat!(
            "../../assets/icons/",
            stringify!($name),
            "-",
            $size,
            "-filled.svg"
        )))
    };
}
macro_rules! fluent_icons {
    ($($name:ident $(=> $filled:ident)?),* $(,)?) => {
        const ICONS: &[IconAsset] = &[$(IconAsset {
            name: IconName::$name,
            compact: include_bytes!(concat!("../../assets/icons/", stringify!($name), "-16-regular.svg")),
            standard: include_bytes!(concat!("../../assets/icons/", stringify!($name), "-20-regular.svg")),
            filled_compact: filled!($name, "16" $(, $filled)?),
            filled_standard: filled!($name, "20" $(, $filled)?),
        }),*];
    };
}
fluent_icons! {
    Key,
    ChevronUp,
    ShieldLock,
    TimerReset,
    Target,
    FolderOpen,
    Power,
    AppWindow,
    Languages,
    Bot,
    Database,
    Download,
    Keyboard,
    ClipboardPaste,

    Undo,
    Archive,

    RefreshCw,
    Pencil,
    ArrowLeft,
    Lock,
    Eye,

    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    WindowClose,
    Menu,
    Calendar => filled,
    CalendarRange => filled,
    Settings => filled,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    Plus,
    Close,
    Clock,
    ChartColumn,
    Check,
    Shield => filled,
    Trash,
    Code,
    Globe,
    MessageCircle,
    Send,
    SquareTerminal,
    FileText,
    Copy,
    CircleAlert => filled,
    Info => filled,
    CircleCheck => filled,
    Search,
    Ellipsis,
    TriangleAlert => filled,
    CircleX => filled,
}

/// Fluent glyphs used by `docs/design/redesign/src/quartz/docs/components.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesignIcon {
    Branch,
    TreeDeciduous,
    Lightbulb,
    QuestionCircle,
    Circle,
    ArrowRight,

    Hand,
    CursorClick,
    ZoomOut,
    ZoomIn,
    NoteEdit,
    Play,
    Bed,
    Keyboard,
    Target,
    Handle,
    Edit,
    Gavel,
    Desktop,
    PersonWalking,
    CalendarClock,
}
impl DesignIcon {
    pub(crate) fn path(self, density: Density) -> SharedString {
        let size = match density {
            Density::Compact => "16",
            Density::Standard => "20",
        };
        format!("fluent/{self:?}-{size}-regular.svg").into()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct AppAssets;

impl IconAsset {
    fn path(&self, density: Density, variant: IconVariant) -> SharedString {
        let size = match density {
            Density::Compact => "16",
            Density::Standard => "20",
        };
        let style = match variant {
            IconVariant::Regular => "regular",
            IconVariant::Selected => "filled",
        };
        format!("fluent/{:?}-{size}-{style}.svg", self.name).into()
    }

    fn bytes(&self, density: Density, variant: IconVariant) -> Option<&'static [u8]> {
        match variant {
            IconVariant::Regular => Some(match density {
                Density::Compact => self.compact,
                Density::Standard => self.standard,
            }),
            IconVariant::Selected => match density {
                Density::Compact => self.filled_compact,
                Density::Standard => self.filled_standard,
            },
        }
    }
}

impl AppAssets {
    pub(crate) fn progress_track_path() -> SharedString {
        "quartz/ProgressTrack.svg".into()
    }
    pub(crate) fn progress_path() -> SharedString {
        "quartz/ProgressRing.svg".into()
    }
    pub(crate) fn brand_mark_path(size: BrandMarkSize, mode: ThemeMode) -> SharedString {
        let (_, _, file, _) = BRAND_MARKS
            .iter()
            .find(|(s, m, _, _)| *s == size && *m == mode)
            .expect("every brand mark size has both themes");
        format!("quartz/{file}").into()
    }
    pub(crate) fn status_path(severity: crate::failure::Severity) -> SharedString {
        match severity {
            crate::failure::Severity::Recoverable => "fluent/TriangleAlert-20-filled.svg",
            crate::failure::Severity::Unrecoverable => "fluent/CircleX-20-filled.svg",
        }
        .into()
    }

    pub(crate) fn icon_path(
        name: IconName,
        density: Density,
        variant: IconVariant,
    ) -> SharedString {
        ICONS
            .iter()
            .find(|asset| asset.name == name)
            .expect("used IconName has a Fluent asset")
            .path(density, variant)
    }
}

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = NAVIGATION_ASSETS
            .iter()
            .chain(TODAY_ICON_ASSETS)
            .find(|(name, _)| *name == path)
        {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some((_, _, _, bytes)) = BRAND_MARKS
            .iter()
            .find(|(_, _, file, _)| path.strip_prefix("quartz/") == Some(*file))
        {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        match path {
            "fluent/Branch-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Branch-16-regular.svg"
                ))));
            }
            "fluent/Branch-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Branch-20-regular.svg"
                ))));
            }
            "fluent/TreeDeciduous-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/TreeDeciduous-16-regular.svg"
                ))));
            }
            "fluent/TreeDeciduous-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/TreeDeciduous-20-regular.svg"
                ))));
            }
            "fluent/Lightbulb-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Lightbulb-16-regular.svg"
                ))));
            }
            "fluent/Lightbulb-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Lightbulb-20-regular.svg"
                ))));
            }
            "fluent/QuestionCircle-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/QuestionCircle-16-regular.svg"
                ))));
            }
            "fluent/QuestionCircle-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/QuestionCircle-20-regular.svg"
                ))));
            }
            "fluent/Circle-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Circle-16-regular.svg"
                ))));
            }
            "fluent/Circle-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Circle-20-regular.svg"
                ))));
            }
            "fluent/ArrowRight-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/ArrowRight-16-regular.svg"
                ))));
            }
            "fluent/ArrowRight-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/ArrowRight-20-regular.svg"
                ))));
            }

            "quartz/ProgressTrack.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/ProgressTrack.svg"
                ))));
            }
            "quartz/ProgressRing.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/ProgressRing.svg"
                ))));
            }
            "fluent/TriangleAlert-28-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/TriangleAlert-28-regular.svg"
                ))));
            }
            "fluent/CircleX-28-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/CircleX-28-regular.svg"
                ))));
            }
            _ => {}
        }
        match path {
            "fluent/Desktop-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Desktop-16-regular.svg"
                ))));
            }
            "fluent/Desktop-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Desktop-20-regular.svg"
                ))));
            }
            "fluent/PersonWalking-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/PersonWalking-16-regular.svg"
                ))));
            }
            "fluent/PersonWalking-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/PersonWalking-20-regular.svg"
                ))));
            }
            "fluent/CalendarClock-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/CalendarClock-16-regular.svg"
                ))));
            }
            "fluent/CalendarClock-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/CalendarClock-20-regular.svg"
                ))));
            }
            "fluent/Gavel-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Gavel-16-regular.svg"
                ))));
            }
            "fluent/Gavel-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Gavel-20-regular.svg"
                ))));
            }
            "fluent/Bed-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Bed-16-regular.svg"
                ))));
            }
            "fluent/Bed-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Bed-20-regular.svg"
                ))));
            }
            "fluent/Keyboard-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Keyboard-16-regular.svg"
                ))));
            }
            "fluent/Keyboard-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Keyboard-20-regular.svg"
                ))));
            }
            "fluent/Target-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Target-16-regular.svg"
                ))));
            }
            "fluent/Target-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Target-20-regular.svg"
                ))));
            }
            "fluent/Handle-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Handle-16-regular.svg"
                ))));
            }
            "fluent/Handle-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Handle-20-regular.svg"
                ))));
            }
            "fluent/Edit-16-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Edit-16-regular.svg"
                ))));
            }
            "fluent/Edit-20-regular.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/Edit-20-regular.svg"
                ))));
            }
            _ => {}
        }
        for asset in ICONS {
            // gpui-component's title bar resolves the same IconName paths at compact density.
            if asset.name.path().as_ref() == path {
                return Ok(Some(Cow::Borrowed(asset.compact)));
            }
            for density in [Density::Compact, Density::Standard] {
                for variant in [IconVariant::Regular, IconVariant::Selected] {
                    if asset.path(density, variant).as_ref() == path {
                        return asset
                            .bytes(density, variant)
                            .map(|bytes| Some(Cow::Borrowed(bytes)))
                            .ok_or_else(|| anyhow::anyhow!("missing Fluent icon variant {path}"));
                    }
                }
            }
        }
        Err(anyhow::anyhow!("missing Fluent icon asset {path}"))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = vec![
            Self::progress_path(),
            Self::progress_track_path(),
            Self::status_path(crate::failure::Severity::Recoverable),
            Self::status_path(crate::failure::Severity::Unrecoverable),
        ];
        for icon in [
            DesignIcon::Bed,
            DesignIcon::Keyboard,
            DesignIcon::Target,
            DesignIcon::Handle,
            DesignIcon::Edit,
            DesignIcon::Gavel,
            DesignIcon::Desktop,
            DesignIcon::PersonWalking,
            DesignIcon::CalendarClock,
        ] {
            for density in [Density::Compact, Density::Standard] {
                paths.push(icon.path(density));
            }
        }
        for asset in ICONS {
            paths.push(asset.name.path());
            for density in [Density::Compact, Density::Standard] {
                for variant in [IconVariant::Regular, IconVariant::Selected] {
                    if asset.bytes(density, variant).is_some() {
                        paths.push(asset.path(density, variant));
                    }
                }
            }
        }
        paths.extend(
            BRAND_MARKS
                .iter()
                .map(|(size, mode, _, _)| Self::brand_mark_path(*size, *mode)),
        );
        paths.extend(
            NAVIGATION_ASSETS
                .iter()
                .map(|(name, _)| SharedString::from(*name)),
        );
        paths.retain(|entry| entry.starts_with(path));
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    fn check_source(path: &Path) {
        for entry in fs::read_dir(path).expect("source directory") {
            let path = entry.expect("source entry").path();
            if path.is_dir() {
                check_source(&path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).expect("Rust source");
                for tail in source.split("IconName::").skip(1) {
                    let name: String = tail
                        .chars()
                        .take_while(|character| character.is_ascii_alphanumeric())
                        .collect();
                    if name
                        .chars()
                        .next()
                        .is_some_and(|character| character.is_ascii_uppercase())
                    {
                        assert!(
                            ICONS
                                .iter()
                                .any(|asset| format!("{:?}", asset.name) == name),
                            "{} uses missing Fluent icon {name}",
                            path.display()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn manifest_covers_every_embedded_svg_including_error_glyphs() {
        #[derive(serde::Deserialize)]
        struct Manifest {
            icons: Vec<Entry>,
            custom_icons: Vec<CustomEntry>,
        }
        #[derive(serde::Deserialize)]
        struct Entry {
            name: String,
            size: u16,
            style: String,
            file: String,
        }
        #[derive(serde::Deserialize)]
        struct CustomEntry {
            file: String,
            path: String,
        }
        let manifest: Manifest =
            serde_json::from_str(include_str!("../../assets/icons/manifest.json"))
                .expect("manifest");
        let mut declared = std::collections::BTreeSet::new();
        for entry in manifest.icons {
            let path = format!("fluent/{}-{}-{}.svg", entry.name, entry.size, entry.style);
            let embedded = AppAssets
                .load(&path)
                .expect("registered path")
                .expect("SVG");
            assert!(
                declared.insert(entry.file.clone()),
                "duplicate manifest entry"
            );
            assert_eq!(
                embedded.as_ref(),
                fs::read(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("assets/icons")
                        .join(entry.file)
                )
                .expect("SVG file")
            );
        }
        for entry in manifest.custom_icons {
            let embedded = AppAssets
                .load(&entry.path)
                .expect("custom path")
                .expect("SVG");
            assert!(declared.insert(entry.file.clone()));
            assert_eq!(
                embedded.as_ref(),
                fs::read(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("assets/icons")
                        .join(entry.file)
                )
                .expect("custom SVG")
            );
        }
        let files = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons"))
            .expect("icons");
        for entry in files {
            let path = entry.expect("entry").path();
            if path.extension().is_some_and(|extension| extension == "svg") {
                assert!(
                    declared.contains(path.file_name().expect("filename").to_str().expect("UTF-8")),
                    "undeclared {path:?}"
                );
            }
        }
    }

    #[test]
    fn every_used_icon_and_registered_variant_has_an_asset() {
        check_source(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        for path in AppAssets.list("").expect("icon paths") {
            assert!(AppAssets.load(&path).expect("embedded SVG").is_some());
        }
        assert!(AppAssets.load("icons/missing.svg").is_err());
        for name in [
            IconName::Calendar,
            IconName::CalendarRange,
            IconName::Settings,
            IconName::Shield,
        ] {
            for density in [Density::Compact, Density::Standard] {
                let path = AppAssets::icon_path(name, density, IconVariant::Selected);
                assert!(
                    AppAssets
                        .load(&path)
                        .expect("selected sidebar icon")
                        .is_some()
                );
            }
        }
    }

    #[test]
    fn brand_marks_embed_every_brand_png_verbatim() {
        let mut declared = std::collections::BTreeSet::new();
        for size in [BrandMarkSize::Small, BrandMarkSize::Display] {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let path = AppAssets::brand_mark_path(size, mode);
                let embedded = AppAssets
                    .load(&path)
                    .expect("registered brand mark")
                    .expect("brand PNG");
                let file = path.strip_prefix("quartz/").expect("brand namespace");
                assert!(declared.insert(file.to_owned()));
                assert_eq!(
                    embedded.as_ref(),
                    fs::read(
                        Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("assets/brand")
                            .join(file)
                    )
                    .expect("brand PNG file")
                );
            }
        }
        let files = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brand"))
            .expect("brand directory");
        for entry in files {
            let path = entry.expect("brand entry").path();
            assert!(
                declared.contains(path.file_name().expect("filename").to_str().expect("UTF-8")),
                "undeclared brand asset {path:?}"
            );
        }
    }
}
