pub(super) mod activation;
mod registration;
#[cfg(test)]
mod tests;
mod xml;

#[cfg(test)]
use quartz_core::core::app::SelfregIntent;
use quartz_core::core::app::{SelfregPort, SelfregPublication};
#[cfg(test)]
use quartz_domain::selfreg::{
    ctdp,
    signal::{ObjectId, RequestId},
};
use quartz_i18n::Language;
use quartz_protocol::settings::SelfregEnabled;
use registration::Registry;
use std::{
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
    notifications: quartz_core::core::app::coordinator::notifications::Notifications,
}
impl<R: Registry, N: Notifier> Toasts<R, N> {
    fn new(registry: R, notifier: N) -> Self {
        Self {
            registry,
            notifier,
            registered: None,
            notifications: Default::default(),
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
            self.notifications
                .completed(quartz_core::core::app::coordinator::notifications::Notification::Clear);
            return Ok(());
        }
        if self.registered.as_deref() != Some(executable) {
            registration::repair(&mut self.registry, executable)?;
            self.registered = Some(executable.into());
        }
        use quartz_core::core::app::coordinator::notifications::Notification;
        for effect in self.notifications.plan(publication) {
            match &effect {
                Notification::Reset(notice) => {
                    self.notifier.show(&xml::reset(notice, language))?;
                }
                Notification::Violation { target, content } => {
                    self.notifier.show(&xml::violation(
                        target,
                        &xml::Content {
                            chain: &content.chain,
                            task_started: content.task_started,
                            occurred: content.occurred,
                            observation: content.observation.as_ref(),
                        },
                        language,
                    ))?;
                }
                Notification::Remember(_) | Notification::Retain(_) | Notification::Clear => {}
            }
            self.notifications.completed(effect);
        }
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
            self.notifications
                .notifications
                .completed(quartz_core::core::app::coordinator::notifications::Notification::Clear);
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
