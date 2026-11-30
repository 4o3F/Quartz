//! Shell notification icon and localized popup menu on the main thread.

use std::fmt;

use snafu::{ResultExt, Snafu};
use windows::Win32::{
    Foundation::{LPARAM, POINT, WPARAM},
    UI::{
        Shell::{
            self, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
        },
        WindowsAndMessaging::{self, HMENU, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL},
    },
};

use super::window::{AppMessage, Window};
use crate::tray_tooltip::{FormatTrayTooltipError, TrayTooltipText};

// A single notification icon is identified by this ID together with its window handle.
const ICON_ID: u32 = 1;

/// Failures while preparing and adding a version 4 notification icon.
#[derive(Debug, Snafu)]
pub(in crate::platform::windows) enum AddTrayIconError {
    #[snafu(display("could not generate tray icon variants"))]
    GenerateIcons {
        source: super::variants::GenerateTrayIconsError,
    },
    #[snafu(display("could not encode initial tray tooltip"))]
    FormatInitialTooltip { source: FormatTrayTooltipError },
    // Shell_NotifyIconW documents BOOL success without an extended GetLastError value.
    #[snafu(display("could not add tray icon (Shell_NotifyIconW, NIM_ADD)"))]
    NotifyAdd,
    #[snafu(display("could not set tray icon version 4 (Shell_NotifyIconW, NIM_SETVERSION)"))]
    SetVersion,
}

/// Failures while encoding or applying a notification icon's tooltip.
#[derive(Debug, Snafu)]
pub(in crate::platform::windows) enum UpdateTrayTooltipError {
    #[snafu(display("could not encode tray tooltip"))]
    FormatTooltip { source: FormatTrayTooltipError },
    #[snafu(display("could not generate tray icon"))]
    GenerateIcon {
        source: super::variants::GenerateTrayIconsError,
    },
    #[snafu(display("could not update tray tooltip (Shell_NotifyIconW, NIM_MODIFY)"))]
    NotifyModify,
}

/// Failures while constructing and positioning the localized tray menu.
#[derive(Debug, Snafu)]
pub(in crate::platform::windows) enum ShowTrayMenuError {
    #[snafu(display("could not create tray menu (CreatePopupMenu)"))]
    CreatePopupMenu { source: windows::core::Error },
    #[snafu(display("could not append tray menu item {item} (AppendMenuW)"))]
    AppendMenu {
        item: MenuItemLabel,
        source: windows::core::Error,
    },
    #[snafu(display("tray menu command exceeds the supported range"))]
    MenuCommand { source: std::num::TryFromIntError },
    #[snafu(display("could not locate tray menu cursor (GetCursorPos)"))]
    GetCursorPosition { source: windows::core::Error },
    #[snafu(display("could not set default tray menu item (SetMenuDefaultItem)"))]
    SetDefault { source: windows::core::Error },
}

/// Static menu identities for diagnostics; never carries rendered user text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform::windows) enum MenuItemLabel {
    Catalog(quartz_i18n::MessageKey<'static>),
    Categories,
    Separator,
}
impl fmt::Display for MenuItemLabel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Catalog(key) => key.fmt(formatter),
            Self::Categories => formatter.write_str("summary categories"),
            Self::Separator => formatter.write_str("separator"),
        }
    }
}
impl From<quartz_i18n::MessageKey<'static>> for MenuItemLabel {
    fn from(key: quartz_i18n::MessageKey<'static>) -> Self {
        Self::Catalog(key)
    }
}

/// Tray commands with their Windows menu IDs and translation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
#[derive(num_enum::IntoPrimitive)]
pub(super) enum TrayMenuItem {
    Open = 1,
    Exit = 2,
    Pause15 = 3,
    PauseHour = 4,
    PauseTomorrow = 5,
    Resume = 6,
    Keep30 = 7,
    KeepHour = 8,
    Private15 = 9,
    PrivateHour = 10,
    PrivateTomorrow = 11,
    PrivateOff = 12,
    Settings = 13,
    Rest = 14,
    Meeting = 15,
    Reading = 16,
    Ignore = 17,
}

impl TrayMenuItem {
    const ALL: [Self; 17] = [
        Self::Open,
        Self::Exit,
        Self::Pause15,
        Self::PauseHour,
        Self::PauseTomorrow,
        Self::Resume,
        Self::Keep30,
        Self::KeepHour,
        Self::Private15,
        Self::PrivateHour,
        Self::PrivateTomorrow,
        Self::PrivateOff,
        Self::Settings,
        Self::Rest,
        Self::Meeting,
        Self::Reading,
        Self::Ignore,
    ];

    pub(super) fn label_key(self) -> quartz_i18n::MessageKey<'static> {
        quartz_i18n::MessageKey::new(match self {
            Self::Open => "tray.open",
            Self::Settings => "tray.settings",
            Self::Rest => "tray.rest",
            Self::Meeting => "tray.meeting",
            Self::Reading => "tray.reading",
            Self::Ignore => "tray.ignore",
            Self::Exit => "tray.exit",
            Self::Pause15 | Self::Private15 => "tray.minutes_15",
            Self::Keep30 => "tray.minutes_30",
            Self::PauseHour | Self::KeepHour | Self::PrivateHour => "tray.hour_1",
            Self::PauseTomorrow | Self::PrivateTomorrow => "tray.until_tomorrow",
            Self::Resume => "tray.resume",
            Self::PrivateOff => "tray.privacy_off",
        })
    }

    fn from_command(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|item| usize::from(*item) == id)
    }
}

impl From<super::TrayIconState> for crate::tray_mark::TrayBase {
    fn from(state: super::TrayIconState) -> Self {
        match state {
            super::TrayIconState::Normal => Self::Recording,
            super::TrayIconState::Grey => Self::Paused,
            super::TrayIconState::Private => Self::Privacy,
            super::TrayIconState::Warning => Self::Error,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Presentation {
    badge: crate::tray_tooltip::SelfregBadge,
    icon: super::TrayIconState,
    tooltip: TrayTooltipText,
    appearance: super::variants::TrayAppearance,
}
pub(super) enum MenuSelection {
    Standard(TrayMenuItem),
    Selfreg(super::selfreg_menu::Command),
}
#[derive(Default)]
struct PresentationCache(Option<Presentation>);
impl PresentationCache {
    fn apply<E>(
        &mut self,
        presentation: Presentation,
        notify: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        if self.0.as_ref() == Some(&presentation) {
            return Ok(());
        }
        notify()?;
        self.0 = Some(presentation);
        Ok(())
    }
}
struct TrayRegistration {
    data: NOTIFYICONDATAW,
}
impl TrayRegistration {
    fn apply_update(&mut self, update: NOTIFYICONDATAW) {
        self.data.szTip = update.szTip;
        self.data.hIcon = update.hIcon;
    }
}
pub(super) struct TrayIcon {
    pub(super) content: super::TrayContent,
    registration: TrayRegistration,
    language: quartz_i18n::Language,
    icons: super::variants::IconCache,
    last_icon: (
        crate::tray_mark::TrayBase,
        crate::tray_tooltip::SelfregBadge,
    ),
    presentation: PresentationCache,
    window: windows::Win32::Foundation::HWND,
}

impl fmt::Debug for TrayIcon {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TrayIcon")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

impl TrayIcon {
    /// Renders the initial Phase mark icon, encodes its tooltip, and registers version 4 callbacks.
    ///
    /// # Errors
    /// Returns icon generation, tooltip encoding, or Shell registration failures.
    pub(super) fn add(
        window: &Window,
        language: quartz_i18n::Language,
    ) -> Result<Self, AddTrayIconError> {
        let mut icons = super::variants::IconCache::for_window(window.raw());
        let initial_icon = (
            crate::tray_mark::TrayBase::Recording,
            crate::tray_tooltip::SelfregBadge::None,
        );
        let icon = icons
            .icon(initial_icon.0, initial_icon.1)
            .context(GenerateIconsSnafu)?;
        let mut tray = Self {
            content: super::TrayContent::default(),
            icons,
            last_icon: initial_icon,
            presentation: PresentationCache::default(),
            language,
            registration: TrayRegistration {
                data: NOTIFYICONDATAW {
                    cbSize: const { super::super::structure_size::<NOTIFYICONDATAW>() },
                    hWnd: window.raw(),
                    uID: ICON_ID,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
                    uCallbackMessage: u32::from(AppMessage::TrayCallback),
                    hIcon: icon,
                    szTip: TrayTooltipText::try_from(
                        quartz_i18n::MessageKey::new("app.name")
                            .in_language(language)
                            .as_ref(),
                    )
                    .context(FormatInitialTooltipSnafu)?
                    .into_buffer(),
                    Anonymous: NOTIFYICONDATAW_0 {
                        uVersion: NOTIFYICON_VERSION_4,
                    },
                    ..Default::default()
                },
            },
            window: window.raw(),
        };
        tray.readd()?;
        Ok(tray)
    }

    pub(super) fn language(&self) -> quartz_i18n::Language {
        self.language
    }

    pub(super) fn set_language(&mut self, language: quartz_i18n::Language) {
        self.language = language;
    }

    /// Re-registers the configured icon and callback version after Explorer restarts.
    ///
    /// # Errors
    /// Returns icon generation, Shell icon-addition, or version-selection failures.
    pub(super) fn readd(&mut self) -> Result<(), AddTrayIconError> {
        self.presentation.0 = None;
        self.icons.refresh(self.window);
        self.registration.data.hIcon = self
            .icons
            .icon(self.last_icon.0, self.last_icon.1)
            .context(GenerateIconsSnafu)?;
        // SAFETY: The initialized data references our live window and an icon owned by `self.icons`.
        if !unsafe { Shell::Shell_NotifyIconW(NIM_ADD, &self.registration.data) }.as_bool() {
            return NotifyAddSnafu.fail();
        }
        // SAFETY: NIM_ADD succeeded; the version field specifies the supported v4 callback format.
        if !unsafe { Shell::Shell_NotifyIconW(NIM_SETVERSION, &self.registration.data) }.as_bool() {
            return SetVersionSnafu.fail();
        }
        Ok(())
    }

    /// Re-reads DPI and taskbar theme and re-applies the current icon if either changed.
    ///
    /// # Errors
    /// Returns icon generation, tooltip encoding, or Shell update failures.
    pub(super) fn refresh_appearance(
        &mut self,
        state: super::TrayState,
    ) -> Result<(), UpdateTrayTooltipError> {
        if self.icons.refresh(self.window) {
            self.presentation.0 = None;
            self.update(state)?;
        }
        Ok(())
    }

    /// Replaces the icon and tooltip for the supplied tray state.
    ///
    /// # Errors
    /// Returns tooltip encoding, icon generation, or Shell update failures.
    pub(super) fn update(&mut self, state: super::TrayState) -> Result<(), UpdateTrayTooltipError> {
        let now = jiff::Timestamp::now().as_millisecond();
        let selfreg =
            super::selfreg_menu::tooltip_line(self.content.selfreg.as_ref(), now, self.language);
        let text = match (&self.content.summary, state.tooltip) {
            (Some(summary), tooltip) => summary
                .status_tooltip(tooltip, selfreg.as_deref(), self.language)
                .unwrap_or_else(|| {
                    if tooltip == crate::tray_tooltip::TrayTooltip::Ready {
                        summary.tooltip(self.content.foreground.as_ref(), now, self.language)
                    } else {
                        crate::tray_summary::TrayText::truncate(&format!(
                            "Quartz · {}\n{}",
                            tooltip.text(self.language),
                            summary.summary_text("tray.today_duration", self.language)
                        ))
                    }
                }),
            (None, tooltip) => crate::tray_summary::TrayText::truncate(&match selfreg {
                Some(line) => format!("{}\n{line}", tooltip.text(self.language)),
                None => tooltip.text(self.language),
            }),
        };
        let tooltip = TrayTooltipText::try_from(text.as_str()).context(FormatTooltipSnafu)?;
        let tip_buffer = tooltip.clone().into_buffer();
        let presentation = Presentation {
            badge: state.badge,
            icon: state.icon,
            tooltip,
            appearance: self.icons.appearance(),
        };
        let base = crate::tray_mark::TrayBase::from(state.icon);
        let badge = state.badge;
        let mut applied = None;
        let icons = &mut self.icons;
        let registration = &self.registration;
        let last_icon = &mut self.last_icon;
        self.presentation.apply(presentation, || {
            let hicon = icons.icon(base, badge).context(GenerateIconSnafu)?;
            *last_icon = (base, badge);
            let update = NOTIFYICONDATAW {
                uFlags: NIF_ICON | NIF_TIP | NIF_SHOWTIP,
                szTip: tip_buffer,
                hIcon: hicon,
                ..registration.data
            };
            // SAFETY: The update references the live icon owned by `self.icons` and a terminated tooltip.
            if !unsafe { Shell::Shell_NotifyIconW(NIM_MODIFY, &update) }.as_bool() {
                return NotifyModifySnafu.fail();
            }
            applied = Some(update);
            Ok(())
        })?;
        if let Some(update) = applied {
            self.registration.apply_update(update);
        }
        Ok(())
    }

    /// Shows the localized tray menu, returning None when dismissed.
    ///
    /// # Errors
    /// Returns menu creation, item insertion, or cursor lookup failures.
    pub(super) fn menu(
        &self,
        state: super::TrayState,
    ) -> Result<Option<MenuSelection>, ShowTrayMenuError> {
        // SAFETY: Creates an empty, uniquely owned menu without pointer arguments.
        let menu =
            Menu(unsafe { WindowsAndMessaging::CreatePopupMenu() }.context(CreatePopupMenuSnafu)?);
        let paused = matches!(
            state.tooltip,
            crate::tray_tooltip::TrayTooltip::Paused { .. }
        )
        .then_some(state.tooltip);
        menu.append_summary(&self.content, paused, self.language)?;
        let selfreg = super::selfreg_menu::Model::build(
            self.content.selfreg.as_ref(),
            jiff::Timestamp::now().as_millisecond(),
            self.language,
        );
        let commands = selfreg.append(&menu)?;
        menu.append(TrayMenuItem::Open, self.language)?;
        menu.set_default(TrayMenuItem::Open)?;
        menu.append_annotation(self.content.idle, self.language)?;
        menu.append_timed(state.timed, self.language)?;
        menu.separator()?;
        menu.append_browser_status(self.content.browser_count, self.language)?;
        menu.append(TrayMenuItem::Settings, self.language)?;
        menu.append(TrayMenuItem::Exit, self.language)?;
        let mut point = POINT::default();
        // SAFETY: point is writable storage for the screen-coordinate cursor position.
        unsafe { WindowsAndMessaging::GetCursorPos(&mut point) }.context(GetCursorPositionSnafu)?;
        // SAFETY: Our window is live on this thread. Foreground ownership lets clicking elsewhere
        // dismiss the menu; TPM_RETURNCMD returns the selection without borrowing callback state.
        let command = unsafe {
            // Focus restrictions may reject this advisory request; the menu can still be shown.
            let _ = WindowsAndMessaging::SetForegroundWindow(self.window);
            let command = WindowsAndMessaging::TrackPopupMenu(
                menu.0,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                self.window,
                None,
            );
            if let Err(error) =
                WindowsAndMessaging::PostMessageW(Some(self.window), WM_NULL, WPARAM(0), LPARAM(0))
            {
                tracing::warn!(%error, "could not post tray menu dismissal message");
            }
            usize::try_from(command.0).context(MenuCommandSnafu)?
        };
        Ok(super::selfreg_menu::Model::selected(&commands, command)
            .map(MenuSelection::Selfreg)
            .or_else(|| TrayMenuItem::from_command(command).map(MenuSelection::Standard)))
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // SAFETY: The window outlives the icon; deleting a missing icon is harmless after Explorer exits.
        // Best-effort teardown: Explorer may already have removed this icon.
        let _ = unsafe { Shell::Shell_NotifyIconW(NIM_DELETE, &self.registration.data) };
    }
}

pub(super) struct Menu(pub(super) HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: The popup menu is uniquely owned and TrackPopupMenu has returned.
        // Best-effort teardown: Drop cannot report menu destruction failures.
        let _ = unsafe { WindowsAndMessaging::DestroyMenu(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_state_maps_to_phase_base_and_combines_with_badges() {
        use crate::tray_mark::TrayBase;
        for (state, expected) in [
            (super::super::TrayIconState::Normal, TrayBase::Recording),
            (super::super::TrayIconState::Grey, TrayBase::Paused),
            (super::super::TrayIconState::Private, TrayBase::Privacy),
            (super::super::TrayIconState::Warning, TrayBase::Error),
        ] {
            assert_eq!(TrayBase::from(state), expected);
        }
    }

    #[test]
    fn presentation_update_preserves_callback_registration_for_explorer_readd() {
        let mut registration = TrayRegistration {
            data: NOTIFYICONDATAW {
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
                uCallbackMessage: u32::from(AppMessage::TrayCallback),
                ..Default::default()
            },
        };
        registration.apply_update(NOTIFYICONDATAW {
            uFlags: NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            szTip: TrayTooltipText::try_from("updated")
                .expect("tooltip")
                .into_buffer(),
            ..registration.data
        });
        assert!(
            registration.data.uFlags.contains(NIF_MESSAGE),
            "NIM_ADD must register callbacks after Explorer restarts"
        );
        assert_eq!(
            registration.data.uCallbackMessage,
            u32::from(AppMessage::TrayCallback)
        );
    }

    #[test]
    fn unchanged_successful_presentations_skip_native_notifications_and_failures_retry() {
        let mut cache = PresentationCache::default();
        let presentation = Presentation {
            badge: Default::default(),
            icon: super::super::TrayIconState::Normal,
            tooltip: TrayTooltipText::try_from("").expect("empty tooltip"),
            appearance: super::super::variants::TrayAppearance {
                side: 16,
                theme: crate::tray_mark::TaskbarTheme::Dark,
            },
        };
        let mut calls = 0;
        for _ in 0..20 {
            cache
                .apply(presentation.clone(), || {
                    calls += 1;
                    Ok::<_, ()>(())
                })
                .expect("apply");
        }
        assert_eq!(calls, 1);
        let warning = Presentation {
            icon: super::super::TrayIconState::Warning,
            ..presentation.clone()
        };
        assert!(
            cache
                .apply(warning.clone(), || {
                    calls += 1;
                    Err(())
                })
                .is_err()
        );
        cache
            .apply(warning.clone(), || {
                calls += 1;
                Ok::<_, ()>(())
            })
            .expect("retry failed native update");
        assert_eq!(calls, 3);
        let light = Presentation {
            appearance: super::super::variants::TrayAppearance {
                side: 16,
                theme: crate::tray_mark::TaskbarTheme::Light,
            },
            ..warning
        };
        cache
            .apply(light, || {
                calls += 1;
                Ok::<_, ()>(())
            })
            .expect("appearance change triggers native update");
        assert_eq!(calls, 4);
    }

    #[test]
    fn tray_menu_commands_round_trip_and_unknown_ids_are_absent() {
        for item in TrayMenuItem::ALL {
            assert_eq!(TrayMenuItem::from_command(usize::from(item)), Some(item));
        }
        for id in [0, 18, usize::MAX] {
            assert_eq!(TrayMenuItem::from_command(id), None, "unknown command {id}");
        }
        assert_eq!(TrayMenuItem::Open.label_key().as_str(), "tray.open");
        assert_eq!(TrayMenuItem::Exit.label_key().as_str(), "tray.exit");
    }
}
