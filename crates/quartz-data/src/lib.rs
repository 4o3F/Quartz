//! SQLite storage, snapshot queries, rules, and persistent data paths.

mod data_directory;
pub mod query;
pub mod rules;
pub mod store;

#[cfg(test)]
mod tests;

pub use data_directory::{CreateDataDirectoryError, DataDirectory, ResolveDataDirectoryError};
