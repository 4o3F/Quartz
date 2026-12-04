//! Launch data retained while the window is hidden or being recreated.

use crate::{
    format::Formatter,
    link::{ConnectionState, Link},
};
use quartz_i18n::Language;
use quartz_protocol::state::{StateSnapshot, UiLanguage};
use std::fmt;

pub(super) struct LaunchState {
    formatter: Formatter,
    connection: ConnectionState,
    link: Option<Link>,
    snapshot: Option<StateSnapshot>,
}
impl fmt::Debug for LaunchState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchState")
            .field("formatter", &self.formatter)
            .field("connection", &self.connection)
            .field("link", &self.link)
            .field("has_snapshot", &self.snapshot.is_some())
            .finish()
    }
}

impl LaunchState {
    pub(super) fn new(
        formatter: Formatter,
        connection: ConnectionState,
        link: Option<Link>,
    ) -> Self {
        Self {
            formatter,
            connection,
            link,
            snapshot: None,
        }
    }
    pub(super) fn formatter(&self) -> Formatter {
        self.formatter
    }
    pub(super) fn connection(&self) -> &ConnectionState {
        &self.connection
    }
    pub(super) fn link(&self) -> Option<Link> {
        self.link.clone()
    }
    pub(super) fn snapshot(&self) -> Option<&StateSnapshot> {
        self.snapshot.as_ref()
    }
    pub(super) fn set_connection(&mut self, connection: ConnectionState) {
        self.connection = connection;
    }
    pub(super) fn apply_snapshot(&mut self, snapshot: StateSnapshot) {
        let language = match snapshot.ui_language {
            UiLanguage::English => Language::English,
            UiLanguage::SimplifiedChinese => Language::SimplifiedChinese,
        };
        #[cfg(debug_assertions)]
        let language = if self.formatter.language() == Language::PseudoEnglish {
            Language::PseudoEnglish
        } else {
            language
        };
        self.formatter = Formatter::new(language);
        self.snapshot = Some(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::failure::{Failure, FailureKind};
    use quartz_protocol::settings::ResidentEnabled;

    fn state(language: Language) -> LaunchState {
        LaunchState::new(Formatter::new(language), ConnectionState::Connecting, None)
    }
    fn snapshot() -> StateSnapshot {
        StateSnapshot {
            ui_resident: ResidentEnabled::Disabled,
            logical_date: jiff::civil::date(2026, 11, 21),
            timed_policies: Default::default(),
            foreground: None,
            recording: true,
            stop_reason: None,
            browser_streams: vec![],
            ui_language: UiLanguage::SimplifiedChinese,
            locale: None,
        }
    }
    #[test]
    fn snapshot_and_language_survive_disconnect_for_window_recreation() {
        let mut state = state(Language::English);
        let snapshot = snapshot();
        state.apply_snapshot(snapshot.clone());
        assert_eq!(state.formatter().language(), Language::SimplifiedChinese);
        state.set_connection(ConnectionState::Failed(Failure::new(
            FailureKind::CoreNotRunning,
        )));
        assert_eq!(state.snapshot(), Some(&snapshot));
        assert_eq!(
            state.snapshot().map(|snapshot| snapshot.ui_resident),
            Some(ResidentEnabled::Disabled)
        );
        let mut next = snapshot;
        next.ui_language = UiLanguage::English;
        next.logical_date = jiff::civil::date(2026, 11, 22);
        state.apply_snapshot(next.clone());
        assert_eq!(state.snapshot(), Some(&next));
        assert_eq!(state.formatter().language(), Language::English);
    }
    #[cfg(debug_assertions)]
    #[test]
    fn snapshot_keeps_the_explicit_pseudo_language() {
        let mut state = state(Language::PseudoEnglish);
        state.apply_snapshot(snapshot());
        assert_eq!(state.formatter().language(), Language::PseudoEnglish);
    }
    #[test]
    fn debug_omits_foreground_identity_and_title() {
        use quartz_protocol::state::{AppIdentity, ForegroundState};
        let mut state = state(Language::English);
        let mut snapshot = snapshot();
        snapshot.foreground = Some(ForegroundState {
            app: Some(AppIdentity::Exe("private-executable-path".into())),
            title: Some("private-window-title".into()),
            interval_start_utc_ms: 0,
        });
        state.apply_snapshot(snapshot);
        let debug = format!("{state:?}");
        assert!(!debug.contains("private-executable-path"));
        assert!(!debug.contains("private-window-title"));
    }
}
