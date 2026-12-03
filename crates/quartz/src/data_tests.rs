//! Data-layer tests that also exercise the process runtime and persistence.

mod acceptance;
mod capture;
pub(crate) mod capture_fixture;
mod data;
mod query;
mod rules;
mod startup;

mod ipc_selfreg;
mod runtime;
mod selfreg;
mod title_retention;
