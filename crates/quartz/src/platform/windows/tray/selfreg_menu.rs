use super::icon::{Menu, ShowTrayMenuError};
use crate::{
    core::app::{
        SelfregPublication,
        selfreg::{
            toast::{self, Activation},
            tray::{Action, Target},
        },
    },
    tray_tooltip::SelfregIndicator,
};
use quartz_domain::selfreg::{ctdp, signal::ObjectId};
use quartz_i18n::{Language, MessageKey};
use quartz_protocol::{selfreg::ProtocolObjectId, settings::SelfregEnabled};
use std::num::NonZeroU32;
use windows::Win32::UI::WindowsAndMessaging::{MF_CHECKED, MF_GRAYED, MF_POPUP, MF_STRING};

const FIRST_COMMAND: usize = 0x4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::platform::windows) enum Command {
    Write(Target),
    Review(Activation),
    SwitchChain(quartz_protocol::selfreg::ProtocolObjectId),
}
#[derive(Debug)]
enum Entry {
    Label(String),
    Item {
        label: String,
        command: Command,
        checked: bool,
    },
    Submenu {
        label: String,
        entries: Vec<Entry>,
        checked: bool,
    },
}
#[derive(Debug, Default)]
pub(super) struct Model {
    entries: Vec<Entry>,
}
impl Model {
    pub(super) fn build(
        publication: Option<&SelfregPublication>,
        now: i64,
        language: Language,
    ) -> Self {
        let Some(publication) = publication
            .filter(|p| p.settings.enabled == SelfregEnabled::Enabled && p.snapshot.is_some())
        else {
            return Self::default();
        };
        let snapshot = publication.snapshot.as_ref().expect("enabled snapshot");
        let text = |key| MessageKey::new(key).in_language(language).into_owned();
        let mut entries = Vec::new();
        if publication.pending_count > 0 {
            let pending = snapshot
                .ctdp
                .chains()
                .keys()
                .chain(snapshot.ctdp.reservations().keys())
                .find_map(|id| {
                    snapshot
                        .ctdp
                        .pending(id)
                        .ok()?
                        .into_iter()
                        .next()
                        .map(|p| (id, p))
                });
            if let Some((object, pending)) = pending {
                entries.push(Entry::Item {
                    label: SelfregIndicator::Pending {
                        count: publication.pending_count,
                    }
                    .text(now, language)
                    .expect("pending label"),
                    checked: false,
                    command: Command::Review(Activation {
                        action: toast::Action::OpenReview,
                        event: pending.id.as_str().parse().expect("canonical suspect uuid"),
                        chain: object.clone(),
                        generation: pending.generation,
                        version: snapshot.last_event_id,
                    }),
                });
            }
        }
        let chains: Vec<_> = snapshot
            .ctdp
            .chains()
            .iter()
            .filter(|(_, c)| c.status == ctdp::DefinitionStatus::Active)
            .collect();
        let primary = chains
            .iter()
            .find(|(id, _)| {
                publication
                    .settings
                    .hotkey_chain
                    .as_ref()
                    .is_some_and(|hotkey| hotkey.to_string() == id.as_str())
            })
            .or_else(|| chains.first());
        if let Some((id, chain)) = primary {
            entries.extend(chain_entries(publication, id, chain, now, language));
        }
        if !chains.is_empty() {
            let mut chain_menu: Vec<_> = chains
                .iter()
                .map(|(id, chain)| Entry::Submenu {
                    label: MessageKey::new("tray.selfreg.chain").format(
                        language,
                        &[quartz_i18n::MessageArgument::new(
                            "name",
                            &safe_name(&chain.definition.name),
                        )],
                    ),
                    entries: chain_actions(publication, id, chain, now, language),
                    checked: publication
                        .settings
                        .hotkey_chain
                        .as_ref()
                        .is_some_and(|hotkey| hotkey.to_string() == id.as_str()),
                })
                .collect();
            chain_menu.push(Entry::Submenu {
                label: text("tray.selfreg.switch_chain"),
                entries: chains
                    .iter()
                    .map(|(id, chain)| {
                        let object = ProtocolObjectId((*id).clone().into());
                        Entry::Item {
                            label: safe_name(&chain.definition.name),
                            checked: publication.settings.hotkey_chain.as_ref() == Some(&object),
                            command: Command::SwitchChain(object),
                        }
                    })
                    .collect(),
                checked: false,
            });
            entries.push(Entry::Submenu {
                label: text("tray.selfreg.section"),
                entries: chain_menu,
                checked: false,
            });
        }
        if chains.is_empty() {
            entries.push(Entry::Label(text("tray.selfreg.no_chains")));
        }
        Self { entries }
    }
    pub(super) fn append(&self, menu: &Menu) -> Result<Vec<Command>, ShowTrayMenuError> {
        let mut commands = Vec::new();
        if self.entries.is_empty() {
            return Ok(commands);
        }
        append_entries(menu, &self.entries, &mut commands)?;
        menu.separator()?;
        Ok(commands)
    }
    pub(super) fn selected(commands: &[Command], id: usize) -> Option<Command> {
        commands.get(id.checked_sub(FIRST_COMMAND)?).cloned()
    }
}

fn safe_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect::<String>()
        .replace('&', "&&")
}
fn active_reservation<'a>(
    publication: &'a SelfregPublication,
    id: &ObjectId,
) -> Option<&'a ctdp::ReservationState> {
    publication
        .snapshot
        .as_ref()?
        .ctdp
        .reservations()
        .values()
        .find(|r| {
            r.status == ctdp::DefinitionStatus::Active
                && &r.definition.target_chain == id
                && !matches!(r.phase, ctdp::ReservationPhase::Ready)
        })
}
fn chain_status(
    publication: &SelfregPublication,
    id: &ObjectId,
    chain: &ctdp::ChainState,
) -> SelfregIndicator {
    let snapshot = publication.snapshot.as_ref().expect("snapshot");
    let mut pending = snapshot.ctdp.pending(id).map_or(0, |p| p.len());
    for reservation in snapshot
        .ctdp
        .reservations()
        .values()
        .filter(|r| &r.definition.target_chain == id)
    {
        pending += snapshot
            .ctdp
            .pending(&reservation.definition.id)
            .map_or(0, |p| p.len());
    }
    if pending > 0 {
        return SelfregIndicator::Pending { count: pending };
    }
    if let Some(reservation) = active_reservation(publication, id) {
        match &reservation.phase {
            ctdp::ReservationPhase::Waiting(active)
            | ctdp::ReservationPhase::AwaitingJudgment(active) => {
                return SelfregIndicator::Reserved {
                    deadline: active.deadline.map(|v| v.get()),
                };
            }
            ctdp::ReservationPhase::Ready => {}
        }
    }
    match &chain.phase {
        ctdp::ChainPhase::Running(task) | ctdp::ChainPhase::AwaitingJudgment(task) => {
            SelfregIndicator::Focus {
                deadline: task.deadline.map(|v| v.get()),
                started: task.started_at.get(),
            }
        }
        ctdp::ChainPhase::Ready => SelfregIndicator::None,
    }
}
pub(in crate::platform::windows) fn indicator(
    publication: Option<&SelfregPublication>,
) -> SelfregIndicator {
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
fn chain_label(
    publication: &SelfregPublication,
    id: &ObjectId,
    chain: &ctdp::ChainState,
    now: i64,
    language: Language,
) -> String {
    if let Some(reservation) = active_reservation(publication, id)
        && let ctdp::ReservationPhase::Waiting(active)
        | ctdp::ReservationPhase::AwaitingJudgment(active) = &reservation.phase
    {
        let deadline = active
            .deadline
            .and_then(|deadline| {
                Some(
                    jiff::Timestamp::from_millisecond(deadline.get())
                        .ok()?
                        .to_zoned_datetime(jiff::tz::TimeZone::try_system().ok()?)
                        .time(),
                )
            })
            .map(|time| format!("{:02}:{:02}", time.hour(), time.minute()));
        return MessageKey::new(if deadline.is_some() {
            "tray.selfreg.reservation_stage"
        } else {
            "tray.selfreg.reservation_stage_open"
        })
        .format(
            language,
            &[
                quartz_i18n::MessageArgument::new("name", &safe_name(&chain.definition.name)),
                quartz_i18n::MessageArgument::new(
                    "stage",
                    &active.stage.saturating_add(1).to_string(),
                ),
                quartz_i18n::MessageArgument::new(
                    "total",
                    &active.definition.stages.len().to_string(),
                ),
                quartz_i18n::MessageArgument::new("time", deadline.as_deref().unwrap_or("")),
            ],
        );
    }
    let status = chain_status(publication, id, chain)
        .text(now, language)
        .unwrap_or_else(|| {
            MessageKey::new("tray.selfreg.ready")
                .in_language(language)
                .into_owned()
        });
    format!(
        "{} #{} · {status}",
        safe_name(&chain.definition.name),
        chain.nodes.saturating_add(1)
    )
}

pub(super) fn tooltip_line(
    publication: Option<&SelfregPublication>,
    now: i64,
    language: Language,
) -> Option<String> {
    let publication = publication.filter(|p| p.settings.enabled == SelfregEnabled::Enabled)?;
    if publication.pending_count > 0 {
        return Some(MessageKey::new("tray.selfreg.pending_tooltip").format(
            language,
            &[quartz_i18n::MessageArgument::new(
                "count",
                &publication.pending_count.to_string(),
            )],
        ));
    }
    let snapshot = publication.snapshot.as_ref()?;
    let active = |(id, chain): &(&ObjectId, &ctdp::ChainState)| {
        chain.status == ctdp::DefinitionStatus::Active
            && chain_status(publication, id, chain).badge()
                != crate::tray_tooltip::SelfregBadge::None
    };
    let chain = snapshot
        .ctdp
        .chains()
        .iter()
        .filter(active)
        .find(|(id, _)| {
            publication
                .settings
                .hotkey_chain
                .as_ref()
                .is_some_and(|hotkey| hotkey.to_string() == id.as_str())
        })
        .or_else(|| snapshot.ctdp.chains().iter().find(active))?;
    let label = chain_label(publication, chain.0, chain.1, now, language).replace("&&", "&");
    let node = chain.1.nodes.saturating_add(1);
    Some(label.replacen(&format!("#{node} · "), &format!("#{node} "), 1))
}
fn chain_entries(
    publication: &SelfregPublication,
    id: &ObjectId,
    chain: &ctdp::ChainState,
    now: i64,
    language: Language,
) -> Vec<Entry> {
    let mut entries = vec![Entry::Label(chain_label(
        publication,
        id,
        chain,
        now,
        language,
    ))];
    entries.extend(chain_actions(publication, id, chain, now, language));
    entries
}
fn chain_actions(
    publication: &SelfregPublication,
    id: &ObjectId,
    chain: &ctdp::ChainState,
    now: i64,
    language: Language,
) -> Vec<Entry> {
    let snapshot = publication.snapshot.as_ref().expect("snapshot");
    let mut entries = Vec::new();
    let mut item = |action, object: &ObjectId, generation, key| {
        entries.push(Entry::Item {
            label: MessageKey::new(key).in_language(language).into_owned(),
            checked: false,
            command: Command::Write(Target {
                action,
                object: object.clone(),
                generation,
                version: snapshot.last_event_id,
            }),
        })
    };
    match &chain.phase {
        ctdp::ChainPhase::Running(task) => {
            if task.deadline.is_none_or(|d| d.get() <= now) {
                item(
                    Action::Complete,
                    id,
                    chain.generation,
                    "tray.selfreg.complete",
                );
            }
            item(Action::Report, id, chain.generation, "tray.selfreg.report");
            item(
                Action::Abandon,
                id,
                chain.generation,
                "tray.selfreg.abandon",
            );
        }
        ctdp::ChainPhase::AwaitingJudgment(_) => {
            item(Action::Report, id, chain.generation, "tray.selfreg.report");
            item(
                Action::Abandon,
                id,
                chain.generation,
                "tray.selfreg.abandon",
            );
        }
        ctdp::ChainPhase::Ready => match active_reservation(publication, id) {
            Some(reservation) => {
                if let ctdp::ReservationPhase::Waiting(active) = &reservation.phase
                    && active.deadline.is_none_or(|d| d.get() >= now)
                {
                    match active.definition.stages[active.stage].signal {
                        ctdp::StageSignal::Immediate => item(
                            Action::Immediate,
                            &reservation.definition.id,
                            reservation.generation,
                            "tray.selfreg.immediate",
                        ),
                        ctdp::StageSignal::StartTask => item(
                            Action::Start,
                            id,
                            chain.generation,
                            "tray.selfreg.start_now",
                        ),
                    }
                }
                item(
                    Action::Report,
                    &reservation.definition.id,
                    reservation.generation,
                    "tray.selfreg.report",
                );
            }
            None => {
                if let Some(reservation) = snapshot.ctdp.reservations().values().find(|r| {
                    r.status == ctdp::DefinitionStatus::Active
                        && &r.definition.target_chain == id
                        && matches!(r.phase, ctdp::ReservationPhase::Ready)
                }) {
                    item(
                        Action::Reserve {
                            count: reservation.definition.per_count.map(|_| NonZeroU32::MIN),
                        },
                        &reservation.definition.id,
                        reservation.generation,
                        if reservation.definition.per_count.is_some() {
                            "tray.selfreg.reserve_one"
                        } else {
                            "tray.selfreg.reserve"
                        },
                    );
                }
                item(Action::Start, id, chain.generation, "tray.selfreg.start");
            }
        },
    }
    if entries.is_empty() {
        entries.push(Entry::Label(
            MessageKey::new("tray.selfreg.review_required")
                .in_language(language)
                .into_owned(),
        ));
    }
    entries
}
fn append_entries(
    menu: &Menu,
    entries: &[Entry],
    commands: &mut Vec<Command>,
) -> Result<(), ShowTrayMenuError> {
    let diagnostic = MessageKey::new("tray.selfreg.section").into();
    for entry in entries {
        match entry {
            Entry::Label(label) => menu.append_text(diagnostic, label, 0, MF_STRING | MF_GRAYED)?,
            Entry::Item {
                label,
                command,
                checked,
            } => {
                let id = FIRST_COMMAND + commands.len();
                menu.append_text(
                    diagnostic,
                    label,
                    id,
                    if *checked {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    },
                )?;
                commands.push(command.clone());
            }
            Entry::Submenu {
                label,
                entries,
                checked,
            } => {
                let submenu = Menu::new()?;
                append_entries(&submenu, entries, commands)?;
                menu.append_text(
                    diagnostic,
                    label,
                    submenu.0.0.addr(),
                    if *checked {
                        MF_POPUP | MF_CHECKED
                    } else {
                        MF_POPUP
                    },
                )?;
                std::mem::forget(submenu);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
