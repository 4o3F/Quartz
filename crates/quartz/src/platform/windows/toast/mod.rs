pub(super) mod activation;
mod registration;
#[cfg(test)]
mod tests;
mod xml;

use crate::core::app::{SelfregIntent, SelfregPort, SelfregPublication};
use activation::{Action, Activation};
use quartz_domain::selfreg::{
    ctdp,
    signal::{ObjectId, RequestId},
};
use quartz_i18n::Language;
use quartz_protocol::settings::SelfregEnabled;
use registration::Registry;
use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Result},
};

pub(super) const AUMID: &str = "4o3F.Quartz";
pub(super) const CLSID: &str = "{9C725CAD-5D03-4C8E-9FD1-62E3D241A078}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Sent,
    Suppressed,
}

trait Notifier {
    fn show(&mut self, xml: &str) -> Result<Delivery>;
}

struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    fn initialize() -> Result<Self> {
        // SAFETY: This non-Send guard confines the initialized apartment to its creating thread.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }?;
        Ok(Self(PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This non-Send guard balances initialization on its owning main thread.
        unsafe { RoUninitialize() };
    }
}
#[derive(Default)]
struct WindowsNotifier {
    apartment: Option<Apartment>,
}
impl Notifier for WindowsNotifier {
    fn show(&mut self, xml: &str) -> Result<Delivery> {
        if self.apartment.is_none() {
            self.apartment = Some(Apartment::initialize()?);
        }
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
        if notifier.Setting()? != NotificationSetting::Enabled {
            return Ok(Delivery::Suppressed);
        }
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        notifier.Show(&toast)?;
        Ok(Delivery::Sent)
    }
}

struct Toasts<R, N> {
    registry: R,
    notifier: N,
    registered: Option<PathBuf>,
    seen: BTreeSet<(ObjectId, RequestId)>,
    reset_generations: BTreeMap<ObjectId, u64>,
}
impl<R: Registry, N: Notifier> Toasts<R, N> {
    fn new(registry: R, notifier: N) -> Self {
        Self {
            registry,
            notifier,
            registered: None,
            seen: BTreeSet::new(),
            reset_generations: BTreeMap::new(),
        }
    }
    fn publish(
        &mut self,
        publication: &SelfregPublication,
        language: Language,
        executable: &Path,
    ) -> Result<()> {
        if publication.settings.enabled != SelfregEnabled::Enabled || publication.snapshot.is_none()
        {
            self.seen.clear();
            return Ok(());
        }
        if self.registered.as_deref() != Some(executable) {
            registration::repair(&mut self.registry, executable)?;
            self.registered = Some(executable.into());
        }
        let snapshot = publication
            .snapshot
            .as_ref()
            .expect("checked enabled snapshot");
        for notice in &publication.reset_notices {
            if self
                .reset_generations
                .get(&notice.object)
                .is_none_or(|generation| *generation < notice.generation)
            {
                self.notifier.show(&xml::reset(notice, language))?;
                self.reset_generations
                    .insert(notice.object.clone(), notice.generation);
            }
        }
        let mut pending = BTreeSet::new();
        for object in snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
        {
            for violation in snapshot
                .ctdp
                .pending(object)
                .expect("known protocol object")
            {
                let event: RequestId = violation
                    .id
                    .as_str()
                    .parse()
                    .expect("validated suspect uuid");
                let key = (object.clone(), event.clone());
                pending.insert(key.clone());
                if publication.intent == SelfregIntent::Notify && !self.seen.contains(&key) {
                    let chain = snapshot.ctdp.chains().get(object).or_else(|| {
                        snapshot
                            .ctdp
                            .reservations()
                            .get(object)
                            .and_then(|reservation| {
                                snapshot
                                    .ctdp
                                    .chains()
                                    .get(&reservation.definition.target_chain)
                            })
                    });
                    let task_started = chain.and_then(|chain| match &chain.phase {
                        ctdp::ChainPhase::Running(task)
                        | ctdp::ChainPhase::AwaitingJudgment(task) => Some(task.started_at.get()),
                        ctdp::ChainPhase::Ready => None,
                    });
                    let chain_name = chain.map_or("Quartz", |chain| chain.definition.name.as_str());
                    let target = Activation {
                        action: Action::OpenReview,
                        event,
                        chain: object.clone(),
                        generation: violation.generation,
                        version: snapshot.last_event_id,
                    };
                    let payload = xml::violation(
                        &target,
                        &xml::Content {
                            chain: chain_name,
                            task_started,
                            occurred: violation
                                .metadata
                                .signal_at
                                .unwrap_or(violation.metadata.context.at)
                                .get(),
                            observation: publication
                                .toast_observations
                                .get(&violation.metadata.request_uuid),
                        },
                        language,
                    );
                    self.notifier.show(&payload)?;
                    self.seen.insert(key);
                } else {
                    self.seen.insert(key);
                }
            }
        }
        self.seen.retain(|key| pending.contains(key));
        Ok(())
    }
}

pub(super) struct WindowsToasts {
    notifications: Toasts<registration::WindowsRegistry, WindowsNotifier>,
    server: Option<activation::Server>,
}
impl std::fmt::Debug for WindowsToasts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WindowsToasts")
            .finish_non_exhaustive()
    }
}
impl Default for WindowsToasts {
    fn default() -> Self {
        Self {
            notifications: Toasts::new(registration::WindowsRegistry, WindowsNotifier::default()),
            server: None,
        }
    }
}
impl WindowsToasts {
    pub(super) fn shutdown(&mut self) {
        self.server = None;
    }
    pub(super) fn enable_activation(&mut self, port: SelfregPort) -> Result<()> {
        if self.server.is_none() {
            self.server = Some(activation::Server::core(port)?);
        }
        Ok(())
    }
    pub(super) fn publish(
        &mut self,
        publication: &SelfregPublication,
        language: quartz_protocol::state::UiLanguage,
        port: &SelfregPort,
    ) {
        if publication.settings.enabled != SelfregEnabled::Enabled {
            self.notifications.seen.clear();
            return;
        }
        let language = match language {
            quartz_protocol::state::UiLanguage::English => Language::English,
            quartz_protocol::state::UiLanguage::SimplifiedChinese => Language::SimplifiedChinese,
        };
        let result = self.enable_activation(port.clone()).and_then(|()| {
            std::env::current_exe()
                .map_err(|error| {
                    windows::core::Error::new(
                        windows::core::HRESULT(0x80004005u32 as i32),
                        error.to_string(),
                    )
                })
                .and_then(|executable| {
                    self.notifications
                        .publish(publication, language, &executable)
                })
        });
        if let Err(error) = result {
            tracing::warn!(%error, "could not deliver selfreg notification");
        }
    }
}
