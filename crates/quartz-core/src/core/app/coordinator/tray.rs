//! Tray appearance and self-regulation priority decisions.

use super::super::SelfregPublication;
use crate::tray_tooltip::SelfregIndicator;
use quartz_domain::selfreg::ctdp;
use quartz_protocol::settings::SelfregEnabled;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconState {
    Normal,
    Grey,
    Private,
    Warning,
}
use crate::tray_tooltip::TrayTooltip;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayState {
    pub badge: crate::tray_tooltip::SelfregBadge,
    pub icon: TrayIconState,
    pub tooltip: TrayTooltip,
    pub timed: quartz_protocol::timed::TimedPolicies,
}
impl Default for TrayState {
    fn default() -> Self {
        Self {
            badge: Default::default(),
            icon: TrayIconState::Normal,
            tooltip: TrayTooltip::Ready,
            timed: quartz_protocol::timed::TimedPolicies::default(),
        }
    }
}
impl TrayState {
    pub fn with_timed(
        mut self,
        timed: quartz_protocol::timed::TimedPolicies,
        locale: Option<quartz_protocol::state::LocaleSettings>,
    ) -> Self {
        self.timed = timed;
        if self.icon != TrayIconState::Warning {
            if let Some(until_utc_ms) = timed.pause_until_utc_ms {
                self.tooltip = TrayTooltip::Paused {
                    until_utc_ms,
                    hour_cycle: locale.map(|value| value.hour_cycle),
                };
                self.icon = TrayIconState::Grey;
            } else if self.icon != TrayIconState::Grey && timed.privacy_mode.is_some() {
                self.icon = TrayIconState::Private;
            }
        }
        self
    }

    pub fn from_status(
        reason: Option<quartz_protocol::status::StopReason>,
        normal: TrayTooltip,
    ) -> Self {
        use quartz_protocol::status::StopReason;
        let tooltip = match reason {
            Some(StopReason::PersistenceFailed) => TrayTooltip::PersistenceFailed,
            Some(StopReason::SessionUnavailable) => TrayTooltip::SessionUnavailable,
            Some(StopReason::CaptureGap) => TrayTooltip::CaptureGap,
            None
            | Some(
                StopReason::Starting
                | StopReason::Locked
                | StopReason::Disconnected
                | StopReason::Suspended
                | StopReason::Paused
                | StopReason::NoForeground
                | StopReason::Ended,
            ) => {
                return Self {
                    badge: Default::default(),
                    icon: if matches!(
                        reason,
                        Some(
                            StopReason::Paused
                                | StopReason::Locked
                                | StopReason::Suspended
                                | StopReason::Disconnected
                        )
                    ) {
                        TrayIconState::Grey
                    } else {
                        TrayIconState::Normal
                    },
                    tooltip: normal,
                    timed: quartz_protocol::timed::TimedPolicies::default(),
                };
            }
        };
        Self {
            badge: Default::default(),
            icon: TrayIconState::Warning,
            tooltip,
            timed: quartz_protocol::timed::TimedPolicies::default(),
        }
    }
}

pub fn indicator(publication: Option<&SelfregPublication>) -> SelfregIndicator {
    let Some(publication) = publication
        .filter(|p| p.settings.enabled == SelfregEnabled::Enabled && p.snapshot.is_some())
    else {
        return SelfregIndicator::None;
    };
    if publication.pending_count > 0 {
        return SelfregIndicator::Pending {
            count: publication.pending_count,
        };
    }
    let snapshot = publication.snapshot.as_ref().expect("snapshot");
    let reserved = snapshot
        .ctdp
        .reservations()
        .values()
        .filter(|r| {
            r.status == ctdp::DefinitionStatus::Active
                && snapshot
                    .ctdp
                    .chains()
                    .get(&r.definition.target_chain)
                    .is_some_and(|c| c.status == ctdp::DefinitionStatus::Active)
        })
        .filter_map(|r| match &r.phase {
            ctdp::ReservationPhase::Waiting(active)
            | ctdp::ReservationPhase::AwaitingJudgment(active) => {
                Some(active.deadline.map(|at| at.get()))
            }
            _ => None,
        })
        .min();
    if let Some(deadline) = reserved {
        return SelfregIndicator::Reserved { deadline };
    }
    snapshot
        .ctdp
        .chains()
        .values()
        .filter(|chain| chain.status == ctdp::DefinitionStatus::Active)
        .find_map(|chain| match &chain.phase {
            ctdp::ChainPhase::Running(task) | ctdp::ChainPhase::AwaitingJudgment(task) => {
                Some(SelfregIndicator::Focus {
                    deadline: task.deadline.map(|at| at.get()),
                    started: task.started_at.get(),
                })
            }
            ctdp::ChainPhase::Ready => None,
        })
        .unwrap_or_default()
}

impl From<TrayIconState> for crate::tray_mark::TrayBase {
    fn from(state: TrayIconState) -> Self {
        match state {
            TrayIconState::Normal => Self::Recording,
            TrayIconState::Grey => Self::Paused,
            TrayIconState::Private => Self::Privacy,
            TrayIconState::Warning => Self::Error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn published_stop_reasons_preserve_tray_appearance() {
        use quartz_protocol::status::StopReason;
        for reason in [
            None,
            Some(StopReason::Starting),
            Some(StopReason::Locked),
            Some(StopReason::Disconnected),
            Some(StopReason::Suspended),
            Some(StopReason::Paused),
            Some(StopReason::NoForeground),
            Some(StopReason::Ended),
        ] {
            for tooltip in [TrayTooltip::Ready, TrayTooltip::Opening] {
                let state = TrayState::from_status(reason, tooltip);
                assert_eq!(
                    state.icon,
                    if matches!(
                        reason,
                        Some(
                            StopReason::Paused
                                | StopReason::Locked
                                | StopReason::Suspended
                                | StopReason::Disconnected
                        )
                    ) {
                        TrayIconState::Grey
                    } else {
                        TrayIconState::Normal
                    }
                );
                assert_eq!(state.tooltip, tooltip);
            }
        }
        for reason in [
            StopReason::PersistenceFailed,
            StopReason::SessionUnavailable,
            StopReason::CaptureGap,
        ] {
            let state = TrayState::from_status(Some(reason), TrayTooltip::Opening);
            assert_eq!(state.icon, TrayIconState::Warning);
            let expected = match reason {
                StopReason::PersistenceFailed => TrayTooltip::PersistenceFailed,
                StopReason::SessionUnavailable => TrayTooltip::SessionUnavailable,
                StopReason::CaptureGap => TrayTooltip::CaptureGap,
                _ => unreachable!("warning fixtures"),
            };
            assert_eq!(state.tooltip, expected);
        }
    }

    #[test]
    fn timed_tray_mapping_prioritizes_warning_then_grey_then_privacy() {
        use quartz_protocol::{
            state::{HourCycle, LocaleSettings, Weekday},
            status::StopReason,
            timed::{PrivacyMode, TimedPolicies, TimedPrivacyMode},
        };
        let locale = Some(LocaleSettings {
            hour_cycle: HourCycle::H12,
            first_day_of_week: Weekday::Monday,
        });
        let private = TimedPolicies {
            privacy_mode: Some(TimedPrivacyMode {
                mode: PrivacyMode::Private,
                until_utc_ms: 200,
            }),
            ..Default::default()
        };
        let paused = TimedPolicies {
            pause_until_utc_ms: Some(100),
            ..private
        };
        assert_eq!(
            TrayState::from_status(None, TrayTooltip::Ready)
                .with_timed(private, locale)
                .icon,
            TrayIconState::Private
        );
        assert_eq!(
            TrayState::from_status(Some(StopReason::Locked), TrayTooltip::Ready)
                .with_timed(private, locale)
                .icon,
            TrayIconState::Grey
        );
        let state = TrayState::from_status(Some(StopReason::Paused), TrayTooltip::Ready)
            .with_timed(paused, locale);
        assert_eq!(state.icon, TrayIconState::Grey);
        assert_eq!(
            state.tooltip,
            TrayTooltip::Paused {
                until_utc_ms: 100,
                hour_cycle: Some(HourCycle::H12)
            }
        );
        for reason in [
            StopReason::PersistenceFailed,
            StopReason::SessionUnavailable,
            StopReason::CaptureGap,
        ] {
            let state =
                TrayState::from_status(Some(reason), TrayTooltip::Ready).with_timed(paused, locale);
            assert_eq!(state.icon, TrayIconState::Warning);
            assert!(!matches!(state.tooltip, TrayTooltip::Paused { .. }));
            assert_eq!(state.timed, paused);
        }
    }
}
