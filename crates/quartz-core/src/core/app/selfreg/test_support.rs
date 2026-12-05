//! Configurable self-regulation port for IPC and runtime tests.
#[cfg(test)]
use super::calls;
use super::port::{SELFREG_REQUEST_CAPACITY, SelfregPort};
#[cfg(test)]
use super::port::{SelfregAction, SelfregRequest};
use crate::core::app::CaptureLife;
#[cfg(test)]
use crate::core::app::selfreg::adapters::signal;
#[cfg(test)]
use quartz_protocol::ProtocolError;
#[cfg(test)]
use quartz_schema::selfreg as wire;

#[cfg(test)]
type Handler<Request, Response> = Box<dyn FnMut(Request) -> Result<Response, ProtocolError> + Send>;

/// Runs the registered handlers on one test worker.
#[cfg(test)]
pub(crate) struct SelfregPortBuilder {
    read: Handler<calls::ReadRequest, calls::ReadResponse>,
    focus: Option<Handler<calls::focus::WriteRequest, calls::focus::Response>>,
    focus_preview: Option<Handler<wire::FocusPreviewAllowRequest, wire::FocusPreviewAllowResponse>>,
    policy: Option<Handler<calls::policy::WriteRequest, wire::SelfregReceipt>>,
    policy_evaluate: Option<Handler<wire::PolicyEvaluateRequest, wire::PolicyEvaluateResponse>>,
    external: Option<Handler<signal::Request, signal::Response>>,
}

#[cfg(test)]
impl std::fmt::Debug for SelfregPortBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregPortBuilder").finish_non_exhaustive()
    }
}

impl SelfregPort {
    pub fn unavailable() -> Self {
        let (sender, _) = crossbeam_channel::bounded(SELFREG_REQUEST_CAPACITY);
        Self {
            queries: crate::persistence::query_dispatch::QueryChannel::new().port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }

    /// Starts a test port configuration with its read handler.
    #[cfg(test)]
    pub(crate) fn test_builder(
        read: impl FnMut(calls::ReadRequest) -> Result<calls::ReadResponse, ProtocolError>
        + Send
        + 'static,
    ) -> SelfregPortBuilder {
        SelfregPortBuilder {
            read: Box::new(read),
            focus: None,
            focus_preview: None,
            policy: None,
            policy_evaluate: None,
            external: None,
        }
    }

    pub fn notify_test_readers(&self) {
        self.updates.send_replace(());
    }
}

#[cfg(test)]
impl SelfregPortBuilder {
    pub fn focus(
        mut self,
        handler: impl FnMut(calls::focus::WriteRequest) -> Result<calls::focus::Response, ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        self.focus = Some(Box::new(handler));
        self
    }

    pub fn focus_preview(
        mut self,
        handler: impl FnMut(
            wire::FocusPreviewAllowRequest,
        ) -> Result<wire::FocusPreviewAllowResponse, ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        self.focus_preview = Some(Box::new(handler));
        self
    }

    pub fn policy(
        mut self,
        handler: impl FnMut(calls::policy::WriteRequest) -> Result<wire::SelfregReceipt, ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        self.policy = Some(Box::new(handler));
        self
    }

    pub fn policy_evaluate(
        mut self,
        handler: impl FnMut(
            wire::PolicyEvaluateRequest,
        ) -> Result<wire::PolicyEvaluateResponse, ProtocolError>
        + Send
        + 'static,
    ) -> Self {
        self.policy_evaluate = Some(Box::new(handler));
        self
    }

    pub fn external(
        mut self,
        handler: impl FnMut(signal::Request) -> Result<signal::Response, ProtocolError> + Send + 'static,
    ) -> Self {
        self.external = Some(Box::new(handler));
        self
    }

    pub fn build(mut self) -> SelfregPort {
        let (sender, receiver) =
            crossbeam_channel::bounded::<SelfregRequest>(SELFREG_REQUEST_CAPACITY);
        let queries = crate::persistence::query_dispatch::QueryChannel::new();
        std::thread::spawn(move || {
            loop {
                let request = crossbeam_channel::select! {
                    recv(queries.receiver) -> command => match command {
                        Ok(crate::persistence::query_dispatch::QueryCommand::Selfreg { request, reply }) => {
                            let _ = reply.send((self.read)(request));
                            continue;
                        }
                        _ => break,
                    },
                    recv(receiver) -> request => match request {
                        Ok(request) => request,
                        Err(_) => break,
                    },
                };
                match request.action {
                    SelfregAction::Focus(call) => {
                        if let Some(handler) = &mut self.focus {
                            let _ = call.reply.send(handler(call.request));
                        }
                    }
                    SelfregAction::FocusPreview(call) => {
                        if let Some(handler) = &mut self.focus_preview {
                            let _ = call.reply.send(handler(call.request));
                        }
                    }
                    SelfregAction::Policy(call) => {
                        if let Some(handler) = &mut self.policy {
                            let _ = call.reply.send(handler(call.request));
                        }
                    }
                    SelfregAction::PolicyEvaluate(call) => {
                        if let Some(handler) = &mut self.policy_evaluate {
                            let _ = call.reply.send(handler(call.request));
                        }
                    }
                    SelfregAction::External(call) => {
                        if let Some(handler) = &mut self.external {
                            let _ = call.reply.send(handler(call.request));
                        }
                    }
                    _ => {}
                }
            }
        });
        SelfregPort {
            queries: queries.port,
            sender,
            life: CaptureLife::default(),
            updates: tokio::sync::watch::channel(()).0,
            hotkey_status: Default::default(),
        }
    }
}
