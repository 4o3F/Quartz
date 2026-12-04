//! Language selection, the single-instance mutex and GPUI startup.

use super::session::UiSession;
use crate::{
    app::{Appearance, CallGpuiError, LoadThemeError, ThemeBundle, run_gpui},
    failure::{Failure, FailureKind, Severity},
    format::Formatter,
    link::{ConnectionState, LinkBridge},
    text_scale::ReadTextScaleError,
};
use quartz_i18n::{Language, ParseLanguageError};
use quartz_protocol::startup_error::CoreError;
use snafu::{ResultExt as _, Snafu};
use std::{cell::RefCell, rc::Rc};

/// Selects an immediate window, a startup failure, or hidden GPUI prewarming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOptions {
    Open {
        language: &'static str,
    },
    CoreError {
        language: &'static str,
        error: CoreError,
    },
    Prewarm {
        language: &'static str,
    },
}
/// Failures that prevent creating any UI window.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum RunUiError {
    #[snafu(display("could not acquire UI instance"))]
    AcquireInstance {
        source: quartz_pipe::AcquireUiInstanceError,
    },
    #[snafu(display("could not select the interface language"))]
    SelectLanguage { source: ParseLanguageError },
    #[snafu(display("could not load the embedded theme"))]
    LoadTheme { source: LoadThemeError },
    #[snafu(display("could not read the text size"))]
    ReadTextScale { source: ReadTextScaleError },
    #[snafu(display("could not open UI window"))]
    OpenWindow { source: CallGpuiError },
}

impl RunOptions {
    fn instance_policy(&self) -> crate::instance::InstancePolicy {
        match self {
            Self::CoreError { .. } => crate::instance::InstancePolicy::CoreError,
            Self::Open { .. } | Self::Prewarm { .. } => crate::instance::InstancePolicy::Required,
        }
    }

    /// Initializes GPUI, optionally waits without a window, and exits when its UI lifecycle ends.
    ///
    /// # Errors
    /// Returns mutex, language, theme, text-scale or GPUI window failures.
    pub fn run(self) -> Result<(), RunUiError> {
        let policy = self.instance_policy();
        let initial = if matches!(self, Self::Prewarm { .. }) {
            InitialWindow::Hidden
        } else {
            InitialWindow::Visible
        };
        let code = match &self {
            Self::Open { language }
            | Self::Prewarm { language }
            | Self::CoreError { language, .. } => *language,
        };
        let failure = match self {
            Self::CoreError { error, .. } => Some(Failure::from_startup(error)),
            Self::Open { .. } | Self::Prewarm { .. } => None,
        };
        let language: Language = code.parse().context(SelectLanguageSnafu)?;
        // Startup error windows must be shown even while a normal UI holds the session mutex.
        let _instance = if matches!(policy, crate::instance::InstancePolicy::CoreError) {
            None
        } else {
            let outcome = quartz_pipe::UiInstance::acquire().context(AcquireInstanceSnafu)?;
            if crate::instance::InstanceDecision::from(&outcome).forward(|| {
                quartz_pipe::CoreClient::connect().and_then(|mut client| client.open_ui())
            }) == crate::instance::InstanceDecision::ForwardAndExit
            {
                return Ok(());
            }
            Some(outcome)
        };
        let formatter = Formatter::new(language);
        let theme = ThemeBundle::embedded().context(LoadThemeSnafu)?;
        let appearance = Appearance::System;
        let deferred_error = Rc::new(RefCell::new(None));
        let report = Rc::clone(&deferred_error);
        let result = run_gpui(
            language,
            appearance,
            theme,
            crate::app::WindowClosePolicy::Managed,
            move |cx| {
                let bridge = match &failure {
                    None => Some(match initial {
                        InitialWindow::Visible => LinkBridge::start(),
                        InitialWindow::Hidden => LinkBridge::prewarm(),
                    }),
                    Some(failure) if failure.severity() == Severity::Recoverable => {
                        Some(LinkBridge::for_failure())
                    }
                    Some(_) => None,
                };
                let mut connection = match failure {
                    Some(failure) => ConnectionState::Failed(failure),
                    None => ConnectionState::Connecting,
                };
                let bridge = match bridge {
                    Some(Ok(bridge)) => Some(bridge),
                    Some(Err(error)) => {
                        tracing::warn!(%error, "could not start UI pipe thread");
                        connection = ConnectionState::Failed(Failure::new(
                            FailureKind::InterfaceUnavailable,
                        ));
                        None
                    }
                    None => None,
                };

                let link = bridge.as_ref().map(|bridge| bridge.link.clone());
                let session =
                    UiSession::new(Rc::clone(&report), formatter, connection, link, policy);
                let closed = Rc::clone(&session);
                cx.on_window_closed(move |cx, _| {
                    let closed = Rc::clone(&closed);
                    cx.defer(move |cx| {
                        if cx.windows().is_empty() {
                            closed.borrow_mut().last_window_closed(cx);
                        }
                    });
                })
                .detach();
                if initial == InitialWindow::Visible {
                    session.borrow_mut().open(cx)?;
                } else if bridge.is_none() {
                    tracing::warn!("hidden UI link unavailable; exiting");
                    cx.quit();
                    return Ok(());
                }
                if let Some(mut bridge) = bridge {
                    cx.spawn(async move |cx| {
                        while let Some(event) = bridge.events.recv().await {
                            cx.update(|cx| {
                                if let Err(error) = session.borrow_mut().receive(event, cx) {
                                    tracing::error!(%error, "could not reopen UI window");
                                    *report.borrow_mut() = Some(error);
                                    cx.quit();
                                }
                            });
                        }
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
                Ok(())
            },
        );
        result?;
        let error = deferred_error.borrow_mut().take();
        error.map_or(Ok(()), Err)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitialWindow {
    Visible,
    Hidden,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn core_error_window_is_exempt_from_normal_ui_mutex() {
        use crate::instance::InstancePolicy;
        assert_eq!(
            RunOptions::Open { language: "en" }.instance_policy(),
            InstancePolicy::Required
        );
        assert_eq!(
            RunOptions::Prewarm { language: "en" }.instance_policy(),
            InstancePolicy::Required
        );
        assert_eq!(
            RunOptions::CoreError {
                language: "en",
                error: CoreError::new(
                    quartz_protocol::startup_error::CoreErrorCode::CoreStartFailed,
                    vec![]
                )
            }
            .instance_policy(),
            InstancePolicy::CoreError
        );
    }
    #[test]
    fn an_unknown_language_is_reported_before_any_window_opens() {
        assert!(matches!(
            RunOptions::Open { language: "fr" }.run(),
            Err(RunUiError::SelectLanguage { .. })
        ));
    }
}
