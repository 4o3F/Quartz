use quartz_core::core::app::{
    SelfregAction, SelfregAdmissionError, SelfregPort,
    selfreg::{Snapshot, hotkeys::HotkeyRequest},
};
use quartz_domain::selfreg::{
    ctdp::DefinitionStatus,
    signal::{ObjectId, RequestId},
};
use quartz_protocol::{
    selfreg::ProtocolObjectId,
    settings::{
        HotkeyAction, HotkeyBinding, HotkeyRegistration, HotkeyRegistrationResult, SelfregEnabled,
        SelfregSettings,
    },
};
use std::collections::BTreeMap;
use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    },
};

pub(super) trait RegistrationPort {
    fn register(&mut self, id: i32, binding: HotkeyBinding) -> Result<(), u32>;
    fn unregister(&mut self, id: i32);
}
pub(super) struct WindowsPort(HWND);
impl WindowsPort {
    pub(super) fn new(window: HWND) -> Self {
        Self(window)
    }
}
impl RegistrationPort for WindowsPort {
    fn register(&mut self, id: i32, binding: HotkeyBinding) -> Result<(), u32> {
        // SAFETY: 托盘线程持有该窗口，标识固定且组合键已校验。
        unsafe {
            RegisterHotKey(
                Some(self.0),
                id,
                native_modifiers(binding),
                u32::from(binding.key),
            )
        }
        .map_err(|e| e.code().0 as u32 & 0xffff)
    }
    fn unregister(&mut self, id: i32) {
        // SAFETY: 注册和注销都在窗口所属线程执行。
        if let Err(error) = unsafe { UnregisterHotKey(Some(self.0), id) } {
            tracing::warn!(id, %error, "could not unregister hotkey");
        }
    }
}
fn native_modifiers(binding: HotkeyBinding) -> HOT_KEY_MODIFIERS {
    HOT_KEY_MODIFIERS(u32::from(binding.modifiers) | MOD_NOREPEAT.0)
}
fn id(action: HotkeyAction) -> i32 {
    match action {
        HotkeyAction::Reserve => 0x5a10,
        HotkeyAction::Start => 0x5a11,
        HotkeyAction::Immediate => 0x5a12,
        HotkeyAction::Report => 0x5a13,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Message {
    pub action: HotkeyAction,
    pub binding: HotkeyBinding,
}
impl Message {
    pub(super) fn from_raw(wparam: usize, lparam: isize) -> Option<Self> {
        let action = HotkeyAction::ALL
            .into_iter()
            .find(|a| usize::try_from(id(*a)).ok() == Some(wparam))?;
        let raw = lparam as usize;
        let modifiers = (raw & 0xffff) as u16 & !(MOD_NOREPEAT.0 as u16);
        let key = ((raw >> 16) & 0xffff) as u16;
        if modifiers & !15 != 0 || key == 0 || key > 255 {
            return None;
        }
        Some(Self {
            action,
            binding: HotkeyBinding {
                modifiers: modifiers as u8,
                key: key as u8,
            },
        })
    }
}
pub(super) trait Sink {
    fn request(&self, request: HotkeyRequest) -> Result<(), SelfregAdmissionError>;
    fn missing_chain(&self) -> Result<(), SelfregAdmissionError>;
}
impl Sink for SelfregPort {
    fn request(&self, request: HotkeyRequest) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::Hotkey(Box::new(request)))
            .map(|_| ())
    }
    fn missing_chain(&self) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::HotkeyHint).map(|_| ())
    }
}
pub(super) struct Hotkeys<P: RegistrationPort> {
    port: P,
    attempts: BTreeMap<HotkeyAction, HotkeyRegistration>,
    chain: Option<ProtocolObjectId>,
}
impl<P: RegistrationPort> Hotkeys<P> {
    pub(super) fn new(port: P) -> Self {
        Self {
            port,
            attempts: BTreeMap::new(),
            chain: None,
        }
    }
    pub(super) fn sync(
        &mut self,
        settings: &SelfregSettings,
        snapshot: Option<&Snapshot>,
    ) -> Vec<HotkeyRegistration> {
        let enabled = settings.enabled == SelfregEnabled::Enabled && snapshot.is_some();
        self.chain = settings
            .hotkey_chain
            .as_ref()
            .filter(|id| {
                snapshot.is_some_and(|s| {
                    s.ctdp
                        .chains()
                        .get(&ObjectId::from(id.0.clone()))
                        .is_some_and(|chain| chain.status == DefinitionStatus::Active)
                })
            })
            .cloned();
        for action in HotkeyAction::ALL {
            let desired = enabled.then(|| settings.hotkeys.binding(action)).flatten();
            if self
                .attempts
                .get(&action)
                .is_some_and(|attempt| Some(attempt.binding) == desired)
            {
                continue;
            }
            if let Some(previous) = self.attempts.remove(&action)
                && previous.result == HotkeyRegistrationResult::Registered
            {
                self.port.unregister(id(action));
            }
        }
        for action in HotkeyAction::ALL {
            if self.attempts.contains_key(&action) {
                continue;
            }
            if let Some(binding) = enabled.then(|| settings.hotkeys.binding(action)).flatten() {
                let result = match self.port.register(id(action), binding) {
                    Ok(()) => HotkeyRegistrationResult::Registered,
                    Err(code) => HotkeyRegistrationResult::Failed { code },
                };
                self.attempts.insert(
                    action,
                    HotkeyRegistration {
                        action,
                        binding,
                        result,
                    },
                );
            }
        }
        self.attempts.values().copied().collect()
    }
    pub(super) fn dispatch(
        &self,
        message: Message,
        uuid: RequestId,
        sink: &impl Sink,
    ) -> Result<(), SelfregAdmissionError> {
        if !self.attempts.get(&message.action).is_some_and(|r| {
            r.binding == message.binding && r.result == HotkeyRegistrationResult::Registered
        }) {
            return Ok(());
        }
        match &self.chain {
            Some(chain) => sink.request(HotkeyRequest {
                action: message.action,
                chain: chain.clone(),
                uuid,
            }),
            None => sink.missing_chain(),
        }
    }
    pub(super) fn clear(&mut self) {
        for registration in self.attempts.values() {
            if registration.result == HotkeyRegistrationResult::Registered {
                self.port.unregister(id(registration.action));
            }
        }
        self.attempts.clear();
        self.chain = None;
    }
}
impl<P: RegistrationPort> Drop for Hotkeys<P> {
    fn drop(&mut self) {
        self.clear();
    }
}
#[cfg(test)]
mod tests;
