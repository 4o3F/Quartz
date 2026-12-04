pub(super) use quartz_core::core::app::selfreg::toast::{Action, Activation};
use quartz_core::core::app::{
    SelfregAction, SelfregPort,
    selfreg::toast::{Call, ForwardRequest},
};
use std::{
    ffi::c_void,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_BUSY, ERROR_TIMEOUT, WAIT_FAILED, WAIT_TIMEOUT},
        System::Com::{
            CLSCTX_LOCAL_SERVER, CoRegisterClassObject, CoRevokeClassObject, IClassFactory,
            IClassFactory_Impl, REGCLS_MULTIPLEUSE,
        },
        UI::{
            Notifications::{
                INotificationActivationCallback, INotificationActivationCallback_Impl,
                NOTIFICATION_USER_INPUT_DATA,
            },
            WindowsAndMessaging::{
                DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
                PeekMessageW, QS_ALLINPUT, TranslateMessage,
            },
        },
    },
    core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement},
};

type Sink = Arc<dyn Fn(Activation) -> Result<()> + Send + Sync>;
const ACTIVATOR: GUID = GUID::from_u128(0x9c725cad_5d03_4c8e_9fd1_62e3d241a078);
fn invalid() -> Error {
    Error::from_hresult(HRESULT(0x80070057u32 as i32))
}

fn receive(aumid: &str, arguments: &str, sink: &Sink) -> Result<()> {
    if aumid != super::AUMID {
        return Err(invalid());
    }
    sink(arguments.parse().map_err(|_| invalid())?)
}

unsafe fn bounded_string(value: PCWSTR, limit: usize) -> Result<String> {
    if value.is_null() {
        return Err(invalid());
    }
    for len in 0..=limit {
        // SAFETY: COM supplies a readable terminated UTF-16 string for the duration of Activate.
        if unsafe { *value.0.add(len) } == 0 {
            // SAFETY: The preceding scan verified every unit through the terminator.
            return String::from_utf16(unsafe { std::slice::from_raw_parts(value.0, len) })
                .map_err(|_| invalid());
        }
    }
    Err(invalid())
}

#[implement(INotificationActivationCallback)]
struct Callback {
    sink: Sink,
}
impl INotificationActivationCallback_Impl for Callback_Impl {
    fn Activate(
        &self,
        appusermodelid: &PCWSTR,
        invokedargs: &PCWSTR,
        _data: *const NOTIFICATION_USER_INPUT_DATA,
        count: u32,
    ) -> Result<()> {
        if count != 0 {
            return Err(invalid());
        }
        // SAFETY: Both strings are marshalled COM input parameters, borrowed only during this call.
        let (aumid, arguments) = unsafe {
            (
                bounded_string(*appusermodelid, 128)?,
                bounded_string(*invokedargs, 512)?,
            )
        };
        receive(&aumid, &arguments, &self.sink)
    }
}

#[implement(IClassFactory)]
struct Factory {
    sink: Sink,
}
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> Result<()> {
        if result.is_null() || iid.is_null() {
            return Err(invalid());
        }
        // SAFETY: COM supplied a writable output pointer, initialized before every failure path.
        unsafe { *result = std::ptr::null_mut() };
        if outer.as_ref().is_some() {
            return Err(Error::from_hresult(HRESULT(0x80040110u32 as i32)));
        }
        let callback: INotificationActivationCallback = Callback {
            sink: self.sink.clone(),
        }
        .into();
        // SAFETY: iid and result are COM arguments; QueryInterface adds a reference on success.
        unsafe { callback.query(iid, result) }.ok()
    }
    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

trait ClassRegistrar {
    fn register(&mut self, sink: Sink) -> Result<u32>;
    fn revoke(&mut self, cookie: u32);
}
struct WindowsClasses;
impl ClassRegistrar for WindowsClasses {
    fn register(&mut self, sink: Sink) -> Result<u32> {
        let factory: IClassFactory = Factory { sink }.into();
        // SAFETY: The current apartment is initialized; COM retains the factory until revocation.
        unsafe {
            CoRegisterClassObject(
                &ACTIVATOR,
                &factory,
                CLSCTX_LOCAL_SERVER,
                REGCLS_MULTIPLEUSE,
            )
        }
    }
    fn revoke(&mut self, cookie: u32) {
        // SAFETY: The cookie was returned by this registrar and is revoked exactly once.
        if let Err(error) = unsafe { CoRevokeClassObject(cookie) } {
            tracing::warn!(%error, "could not revoke toast class registration");
        }
    }
}
struct Registration<P: ClassRegistrar> {
    port: P,
    cookie: u32,
}
impl<P: ClassRegistrar> Registration<P> {
    fn new(mut port: P, sink: Sink) -> Result<Self> {
        let cookie = port.register(sink)?;
        Ok(Self { port, cookie })
    }
}
impl<P: ClassRegistrar> Drop for Registration<P> {
    fn drop(&mut self) {
        self.port.revoke(self.cookie);
    }
}

pub(super) struct Server {
    _registration: Registration<WindowsClasses>,
    _apartment: super::Apartment,
}
impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastServer").finish_non_exhaustive()
    }
}
impl Server {
    fn start(sink: Sink) -> Result<Self> {
        let apartment = super::Apartment::initialize()?;
        let registration = Registration::new(WindowsClasses, sink)?;
        Ok(Self {
            _registration: registration,
            _apartment: apartment,
        })
    }
    pub(super) fn core(port: SelfregPort) -> Result<Self> {
        Self::start(Arc::new(move |activation| {
            port.submit(SelfregAction::Toast(Box::new(Call {
                activation,
                reply: None,
            })))
            .map(|_| ())
            .map_err(|_| Error::from_hresult(ERROR_BUSY.to_hresult()))
        }))
    }
}

trait Forwarder {
    fn forward(&mut self, activation: Activation) -> Result<()>;
}
struct PipeForwarder;
impl Forwarder for PipeForwarder {
    fn forward(&mut self, activation: Activation) -> Result<()> {
        quartz_pipe::CoreClient::connect()
            .and_then(|mut core| {
                core.call(&ForwardRequest {
                    toast: activation.arguments(),
                })
            })
            .map(|_| ())
            .map_err(|error| Error::new(HRESULT(0x80004005u32 as i32), error.to_string()))
    }
}
fn forward_one(
    receiver: &crossbeam_channel::Receiver<Activation>,
    port: &mut impl Forwarder,
) -> Result<bool> {
    match receiver.try_recv() {
        Ok(activation) => {
            port.forward(activation)?;
            Ok(true)
        }
        Err(crossbeam_channel::TryRecvError::Empty) => Ok(false),
        Err(crossbeam_channel::TryRecvError::Disconnected) => Err(invalid()),
    }
}

pub(in crate::platform::windows) fn forward_embedding() -> Result<()> {
    let (sender, receiver) = crossbeam_channel::bounded(8);
    let _server = Server::start(Arc::new(move |activation| {
        sender.try_send(activation).map_err(|_| invalid())
    }))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut message = MSG::default();
        // SAFETY: This thread owns the COM apartment and drains only its own message queue.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: The message was retrieved from this thread's queue.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if forward_one(&receiver, &mut PipeForwarder)? {
            return Ok(());
        }
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(30000) as u32;
        if remaining == 0 {
            return Err(Error::from_hresult(ERROR_TIMEOUT.to_hresult()));
        }
        // SAFETY: The empty handle set waits for COM's message-loop delivery, with a finite timeout.
        let wait = unsafe {
            MsgWaitForMultipleObjectsEx(None, remaining, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if wait == WAIT_FAILED {
            return Err(Error::from_thread());
        }
        if wait == WAIT_TIMEOUT {
            return Err(Error::from_hresult(ERROR_TIMEOUT.to_hresult()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn fake_class_registration_revokes_once_and_callback_checks_aumid_and_parameters() {
        struct Classes(Arc<Mutex<Vec<u32>>>);
        impl ClassRegistrar for Classes {
            fn register(&mut self, _sink: Sink) -> Result<u32> {
                self.0.lock().expect("calls").push(1);
                Ok(42)
            }
            fn revoke(&mut self, cookie: u32) {
                self.0.lock().expect("calls").push(cookie);
            }
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sink: Sink = Arc::new(|_| Ok(()));
        {
            let _registration =
                Registration::new(Classes(calls.clone()), sink.clone()).expect("register");
        }
        assert_eq!(*calls.lock().expect("calls"), [1, 42]);
        assert!(receive("other.app", "", &sink).is_err());
        assert!(receive(super::super::AUMID, "action=judge_fail", &sink).is_err());
        assert_eq!(
            format!("{{{ACTIVATOR:?}}}").to_ascii_lowercase(),
            super::super::CLSID.to_ascii_lowercase()
        );
    }

    #[test]
    fn cold_embedding_handoff_uses_the_same_arguments_without_opening_a_pipe() {
        struct MemoryForwarder(Vec<Activation>);
        impl Forwarder for MemoryForwarder {
            fn forward(&mut self, activation: Activation) -> Result<()> {
                self.0.push(activation);
                Ok(())
            }
        }
        let (sender, receiver) = crossbeam_channel::bounded(1);
        let mut port = MemoryForwarder(Vec::new());
        assert!(!forward_one(&receiver, &mut port).expect("empty"));
        let activation: Activation = "action=open_adjudicate&v=1&vid=10000000-0000-0000-0000-000000000001&cid=20000000-0000-0000-0000-000000000001&gen=2&ver=7".parse().expect("arguments");
        sender.try_send(activation.clone()).expect("activation");
        assert!(forward_one(&receiver, &mut port).expect("forwarded"));
        assert_eq!(port.0, [activation]);
    }
}
