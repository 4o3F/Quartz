//! Temporary database worker for real pipe tests; no production paths are used.

use super::*;
use crate::persistence::version_dispatch::{VersionPort, VersionPublisher};
use quartz_data::store::test_support::query::QueryFixture;
use std::thread::JoinHandle;

enum TestWrite {
    Append { reply: Sender<()> },
    Stop,
}
#[derive(Debug)]
pub struct TestDatabase {
    pub port: QueryPort,
    pub versions: VersionPort,
    writes: Sender<TestWrite>,
    thread: Option<JoinHandle<()>>,
}
impl TestDatabase {
    pub fn start() -> Self {
        Self::with_fixture(QueryFixture::new(4))
    }
    pub fn with_fixture(mut fixture: QueryFixture) -> Self {
        let channel = QueryChannel::new();
        let registry = quartz_data::rules::registry::RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules");
        let snapshots = registry.snapshots();
        let crate::persistence::version_dispatch::VersionChannel {
            mut publisher,
            port: versions,
        } = VersionPublisher::open(&mut fixture.store, snapshots.clone()).expect("versions");
        let (writes, receive) = bounded(QUERY_CHANNEL_CAPACITY);
        let thread = std::thread::spawn(move || {
            loop {
                crossbeam_channel::select_biased! {
                    recv(receive) -> write => match write {
                        Ok(TestWrite::Append { reply }) => {
                            fixture.append_fact();
                            publisher.publish(&mut fixture.store).expect("publish versions");
                            reply.send(()).expect("write receipt");
                        }
                        Ok(TestWrite::Stop) | Err(_) => return,
                    },
                    recv(publisher.requests) -> request => match request {
                        Ok(request) => {
                            publisher
                                .receive(&mut fixture.store, request)
                                .expect("service version command");
                        }
                        Err(_) => return,
                    },
                    recv(channel.receiver) -> query => match query {
                        Ok(QueryCommand::Read {request, settings, reply}) => { let _ = reply.send(request.execute(crate::QUERY_LIMITS.max_response_bytes, &mut fixture.store, &registry, settings.map(|inputs| inputs.into_context(Vec::new()))).map_err(crate::persistence::data_error::data_error)); }
                        Ok(QueryCommand::Selfreg {..}) => panic!("selfreg reads require the selfreg runtime"),
                        Ok(QueryCommand::Run(work)) => {
                            let mut runner = crate::persistence::query_runner::QueryRunner::default();
                            runner.start(&mut fixture.store, work, &registry, || Ok(quartz_schema::state::Weekday::Monday)).expect("start query");
                            while runner.is_running() { runner.step(&mut fixture.store).expect("step query"); }
                        }
                        Err(_) => return,
                    }
                }
            }
        });
        Self {
            port: channel.port,
            versions,
            writes,
            thread: Some(thread),
        }
    }
    pub fn append(&self) {
        let (reply, received) = bounded(1);
        self.writes
            .send(TestWrite::Append { reply })
            .expect("submit write");
        received.recv().expect("write committed");
    }
}
impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = self.writes.send(TestWrite::Stop);
        self.thread
            .take()
            .expect("database thread")
            .join()
            .expect("database thread completed");
    }
}
impl QueryChannel {
    pub fn saturate(&self, request: QueryRequest) {
        for _ in 0..QUERY_CHANNEL_CAPACITY {
            let (reply, _) = oneshot::channel();
            self.port
                .sender
                .try_send(QueryCommand::Run(
                    crate::persistence::query_dispatch::QueryWork::Query {
                        request: request.clone(),
                        reply,
                        progress: ProgressSink::disabled(),
                    },
                ))
                .expect("fill query queue");
        }
    }
}

impl QueryPort {
    pub fn queued_requests(&self) -> usize {
        self.sender.len()
    }
}
