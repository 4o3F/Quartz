use std::path::PathBuf;

use quartz_schema::browser::BrowserKind;
use snafu::Snafu;

/// Typed failures when inspecting or updating Native Messaging host registrations.
#[derive(Debug, Snafu)]
pub enum ManageBrowserHostsError {
    #[snafu(display("browser host status snapshot is unavailable"))]
    StatusUnavailable,
    #[snafu(display("could not resolve current executable path for browser host registration"))]
    ResolveCoreExecutable { source: std::io::Error },
    #[snafu(display("current executable path has no parent directory"))]
    ResolveCoreExecutableDir,
    #[snafu(display("browser host executable path is not valid UTF-8"))]
    EncodeHostPath,
    #[snafu(display("browser host manifest path is not valid UTF-8"))]
    EncodeManifestPath,
    #[snafu(display("could not serialize native messaging host manifest"))]
    SerializeManifest { source: serde_json::Error },
    #[snafu(display("could not create native host manifest directory {}", path.display()))]
    CreateManifestDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("could not write native host manifest {}", path.display()))]
    WriteManifestFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("could not read native host manifest {}", path.display()))]
    ReadManifestFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[snafu(display("could not read native host registry key for {browser:?}"))]
    ReadHostRegistry {
        browser: BrowserKind,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("could not write native host registry key for {browser:?}"))]
    WriteHostRegistry {
        browser: BrowserKind,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[snafu(display("native host registry value length for {browser:?} exceeds platform bounds"))]
    ConvertHostRegistryLength {
        browser: BrowserKind,
        source: std::num::TryFromIntError,
    },
    #[snafu(display("native host registry value for {browser:?} is not valid UTF-16"))]
    DecodeHostRegistryValue {
        browser: BrowserKind,
        source: std::string::FromUtf16Error,
    },
}
