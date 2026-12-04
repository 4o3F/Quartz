//! A single lazy worker for shell extraction and a bounded persistent icon cache.

use quartz_data::{DataDirectory, store::ReadOnlyStore};
use quartz_protocol::{ErrorKind, ProtocolError};
use quartz_schema::{app_icon::AppIconResponse, query::ApplicationId};
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};
use tokio::sync::oneshot;

const QUEUE_CAPACITY: usize = 64;
const CACHE_BYTES: u64 = 16 * 1024 * 1024;
const CACHE_FILES: usize = 2048;
const MAX_PNG_BYTES: u64 = 64 * 1024;
/// Extracts PNG bytes on the existing lazy icon worker.
pub type IconExtractor = Box<dyn Fn(Option<&Path>, Option<&str>) -> Option<Vec<u8>> + Send>;

type Job = (ApplicationId, oneshot::Sender<AppIconResponse>);
type LoadIcon = Box<dyn FnMut(ApplicationId) -> Option<Vec<u8>> + Send>;

struct Worker {
    sender: Option<crossbeam_channel::Sender<Job>>,
    load: Option<LoadIcon>,
    thread: Option<std::thread::JoinHandle<()>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}
/// Shared admission handle; construction performs no disk I/O and starts no thread.
#[derive(Clone)]
pub struct IconPort(Arc<Mutex<Worker>>);
impl std::fmt::Debug for IconPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconPort").finish_non_exhaustive()
    }
}
impl IconPort {
    pub fn new(directory: DataDirectory, extract: IconExtractor) -> Self {
        let mut store = None;
        let cache = IconCache::new(directory.as_path().join("cache/icons"));
        Self::with_loader(Box::new(move |id| {
            if store.is_none() {
                store = ReadOnlyStore::open_icons(&directory.database()).ok();
            }
            let source = store.as_mut()?.icon_source(id.0).ok()??;
            cache.load(
                source.exe_path.as_deref().map(Path::new),
                source.aumid.as_deref(),
                &extract,
            )
        }))
    }
    pub(crate) fn with_loader(load: LoadIcon) -> Self {
        Self(Arc::new(Mutex::new(Worker {
            sender: None,
            load: Some(load),
            thread: None,
            stop: Default::default(),
        })))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn unavailable() -> Self {
        Self::with_loader(Box::new(|_| None))
    }
    /// Closes admission across all clones and joins the lazy worker after its current extraction finishes.
    pub(crate) fn shutdown(&self) -> Result<(), JoinIconWorkerError> {
        let thread = {
            let mut worker = self.0.lock().expect("icon worker lock");
            worker
                .stop
                .store(true, std::sync::atomic::Ordering::Release);
            worker.sender.take();
            worker.load.take();
            worker.thread.take()
        };
        if let Some(thread) = thread {
            thread.join().map_err(|_| JoinIconWorkerError)?;
        }
        Ok(())
    }
    pub fn submit(
        &self,
        id: ApplicationId,
    ) -> Result<oneshot::Receiver<AppIconResponse>, ProtocolError> {
        let mut worker = self
            .0
            .lock()
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))?;
        if worker.stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(ProtocolError::new(ErrorKind::Internal));
        }
        if worker.sender.is_none() {
            let (sender, received) = crossbeam_channel::bounded::<Job>(QUEUE_CAPACITY);
            let Some(mut load) = worker.load.take() else {
                return Err(ProtocolError::new(ErrorKind::Internal));
            };
            let stop = worker.stop.clone();
            let thread = std::thread::Builder::new()
                .name("quartz-icons".into())
                .spawn(move || {
                    for (id, reply) in received {
                        if !reply.is_closed() {
                            let png = if stop.load(std::sync::atomic::Ordering::Acquire) {
                                None
                            } else {
                                load(id)
                            };
                            let _ = reply.send(AppIconResponse { png });
                        }
                    }
                })
                .map_err(|_| ProtocolError::new(ErrorKind::Internal))?;
            worker.thread = Some(thread);
            worker.sender = Some(sender);
        }
        let (reply, received) = oneshot::channel();
        worker
            .sender
            .as_ref()
            .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?
            .try_send((id, reply))
            .map_err(|error| {
                ProtocolError::new(match error {
                    crossbeam_channel::TrySendError::Full(_) => ErrorKind::Busy,
                    crossbeam_channel::TrySendError::Disconnected(_) => ErrorKind::Internal,
                })
            })?;
        Ok(received)
    }
}

#[derive(Debug, snafu::Snafu)]
#[snafu(display("icon worker panicked"))]
pub struct JoinIconWorkerError;

struct IconCache {
    directory: PathBuf,
}
impl IconCache {
    fn new(directory: PathBuf) -> Self {
        Self { directory }
    }
    fn load(
        &self,
        exe: Option<&Path>,
        aumid: Option<&str>,
        extractor: impl FnOnce(Option<&Path>, Option<&str>) -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        // Missing executables get no persistent entry, so a restored file can be retried.
        let modified = exe.and_then(|path| fs::metadata(path).ok()?.modified().ok());
        if modified.is_none() && aumid.is_none() {
            return None;
        }
        let key = cache_key(exe, modified, aumid);
        let png = self.directory.join(format!("{key}.png"));
        let absent = self.directory.join(format!("{key}.none"));
        for path in [&png, &absent] {
            if let Ok(file) = fs::OpenOptions::new().read(true).write(true).open(path) {
                let _ = file.set_times(fs::FileTimes::new().set_modified(SystemTime::now()));
                let data = file
                    .metadata()
                    .ok()
                    .filter(|meta| meta.len() <= MAX_PNG_BYTES)
                    .and_then(|_| fs::read(path).ok());
                if path == &absent {
                    return None;
                }
                if let Some(data) = data.filter(|data| valid_png(data)) {
                    return Some(data);
                }
                let _ = fs::remove_file(path);
            }
        }
        let data = extractor(exe, aumid)
            .filter(|data| data.len() as u64 <= MAX_PNG_BYTES && valid_png(data));
        if fs::create_dir_all(&self.directory).is_ok() {
            let target = if data.is_some() { &png } else { &absent };
            if let Ok(mut staged) = tempfile::NamedTempFile::new_in(&self.directory)
                && staged
                    .write_all(data.as_deref().unwrap_or_default())
                    .is_ok()
            {
                let _ = staged.persist(target);
            }
            self.prune(CACHE_BYTES, CACHE_FILES);
        }
        data
    }
    fn prune(&self, byte_cap: u64, file_cap: usize) {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return;
        };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if !matches!(
                    path.extension().and_then(|value| value.to_str()),
                    Some("png" | "none")
                ) {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                Some((
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    meta.len(),
                    path,
                ))
            })
            .collect();
        files.sort_by_key(|entry| entry.0);
        let mut bytes: u64 = files.iter().map(|entry| entry.1).sum();
        let mut count = files.len();
        for (_, len, path) in files {
            if bytes <= byte_cap && count <= file_cap {
                break;
            }
            if fs::remove_file(path).is_ok() {
                bytes = bytes.saturating_sub(len);
                count -= 1;
            }
        }
    }
}
fn cache_key(exe: Option<&Path>, modified: Option<SystemTime>, aumid: Option<&str>) -> String {
    let mut hash = Sha256::new();
    hash.update(b"quartz-rgba-icon-32-v1\0");
    if let Some(path) = exe {
        hash.update(path.as_os_str().as_encoded_bytes());
    }
    hash.update([0]);
    if let Some(time) = modified {
        match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(elapsed) => {
                hash.update([1]);
                hash.update(elapsed.as_nanos().to_le_bytes());
            }
            Err(before_epoch) => {
                hash.update([2]);
                hash.update(before_epoch.duration().as_nanos().to_le_bytes());
            }
        }
    }
    hash.update([0]);
    hash.update(aumid.unwrap_or_default().as_bytes());
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn valid_png(data: &[u8]) -> bool {
    let Ok(mut reader) = png::Decoder::new(std::io::Cursor::new(data)).read_info() else {
        return false;
    };
    let info = reader.info();
    if info.width == 0
        || info.width > 32
        || info.height == 0
        || info.height > 32
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return false;
    }
    let Some(size) = reader
        .output_buffer_size()
        .filter(|size| *size <= 32 * 32 * 4)
    else {
        return false;
    };
    reader.next_frame(&mut vec![0; size]).is_ok()
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{io, time::Duration};
    pub(crate) fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(io::Error::other)?;
            writer.write_image_data(rgba).map_err(io::Error::other)?;
        }
        Ok(bytes)
    }

    #[test]
    fn icon_shutdown_joins_worker_and_closes_all_ports() {
        struct LoaderLifetime(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for LoaderLifetime {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::Release);
            }
        }
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lifetime = LoaderLifetime(dropped.clone());
        let port = IconPort::with_loader(Box::new(move |_| {
            let _keep = &lifetime;
            None
        }));
        let clone = port.clone();
        let response = port.submit(ApplicationId(1)).expect("start icon worker");
        port.shutdown().expect("join icon worker");
        assert!(
            dropped.load(std::sync::atomic::Ordering::Acquire),
            "loader is dropped before shutdown returns"
        );
        assert!(
            response
                .blocking_recv()
                .expect("pending request drained")
                .png
                .is_none()
        );
        assert!(
            clone.submit(ApplicationId(2)).is_err(),
            "a surviving port cannot restart the worker"
        );
        port.shutdown().expect("idempotent shutdown");
    }
    #[test]
    fn icon_shutdown_before_first_request_does_not_start_worker() {
        let port = IconPort::unavailable();
        port.shutdown().expect("close lazy worker");
        assert!(port.0.lock().expect("worker").thread.is_none());
        assert!(port.submit(ApplicationId(1)).is_err());
    }
    #[test]
    fn icon_cache_key_tracks_path_mtime_and_package() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(20);
        let key = cache_key(Some(Path::new("a.exe")), Some(time), None);
        assert_eq!(key, cache_key(Some(Path::new("a.exe")), Some(time), None));
        assert_ne!(key, cache_key(Some(Path::new("b.exe")), Some(time), None));
        assert_ne!(
            key,
            cache_key(
                Some(Path::new("a.exe")),
                Some(time + Duration::from_nanos(100)),
                None
            )
        );
        assert_ne!(
            key,
            cache_key(Some(Path::new("a.exe")), Some(time), Some("package!app"))
        );
    }
    #[test]
    fn icon_source_reads_an_isolated_database_without_capture_queries() {
        let fixture = quartz_data::store::test_support::query::QueryFixture::new(2);
        let directory = DataDirectory::new(fixture.directory.path());
        let mut reader = ReadOnlyStore::open_icons(&directory.database()).expect("icon reader");
        let source = reader
            .icon_source(1)
            .expect("read icon source")
            .expect("app");
        assert_eq!(source.exe_path.as_deref(), Some("c:/fixture/app-1.exe"));
        assert_eq!(source.aumid, None);
        assert!(reader.icon_source(999).expect("missing app").is_none());
        let before = SystemTime::UNIX_EPOCH - Duration::from_secs(20);
        assert_ne!(
            cache_key(None, Some(before), None),
            cache_key(None, Some(before - Duration::from_secs(1)), None)
        );
    }
    #[test]
    fn icon_png_round_trip_preserves_color_and_alpha() {
        let rgba = [255, 0, 11, 255, 8, 20, 30, 64];
        let bytes = encode_rgba(2, 1, &rgba).expect("encode");
        assert!(valid_png(&bytes));
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .expect("header");
        let mut decoded = vec![0; reader.output_buffer_size().expect("size")];
        reader.next_frame(&mut decoded).expect("decode");
        assert_eq!(decoded, rgba);
    }
    #[test]
    fn icon_cache_prunes_least_recently_used_and_repairs_corrupt_png() {
        let temp = tempfile::tempdir().expect("temp");
        let exe = temp.path().join("app.exe");
        fs::write(&exe, b"exe").expect("exe");
        let cache = IconCache::new(temp.path().join("icons"));
        let png = encode_rgba(1, 1, &[1, 2, 3, 255]).expect("png");
        cache.load(Some(&exe), Some("a"), |_, _| Some(png.clone()));
        cache.load(Some(&exe), Some("b"), |_, _| Some(png.clone()));
        let modified = fs::metadata(&exe)
            .expect("exe metadata")
            .modified()
            .expect("mtime");
        let first = cache.directory.join(format!(
            "{}.png",
            cache_key(Some(&exe), Some(modified), Some("a"))
        ));
        let second = cache.directory.join(format!(
            "{}.png",
            cache_key(Some(&exe), Some(modified), Some("b"))
        ));
        for file in [&first, &second] {
            fs::OpenOptions::new()
                .write(true)
                .open(file)
                .expect("cache file")
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
                )
                .expect("old timestamp");
        }
        assert_eq!(
            cache.load(Some(&exe), Some("a"), |_, _| panic!("cache hit")),
            Some(png.clone())
        );
        cache.prune(CACHE_BYTES, 1);
        assert!(first.exists(), "most recently read icon survives");
        assert!(!second.exists(), "older icon is evicted");
        fs::write(&first, b"broken PNG").expect("corrupt cache");
        assert_eq!(
            cache.load(Some(&exe), Some("a"), |_, _| Some(png.clone())),
            Some(png.clone())
        );
        assert_eq!(fs::read(&first).expect("repaired cache"), png);
    }
    #[test]
    fn icon_cache_hits_invalidates_and_prunes() {
        let temp = tempfile::tempdir().expect("temp");
        let exe = temp.path().join("app.exe");
        fs::write(&exe, b"exe").expect("exe");
        let cache = IconCache::new(temp.path().join("icons"));
        let png = encode_rgba(1, 1, &[1, 2, 3, 255]).expect("png");
        assert_eq!(
            cache.load(Some(&exe), None, |_, _| Some(png.clone())),
            Some(png.clone())
        );
        assert_eq!(
            cache.load(Some(&exe), None, |_, _| panic!("cache hit")),
            Some(png.clone())
        );
        let file = fs::OpenOptions::new().write(true).open(&exe).expect("file");
        file.set_times(
            fs::FileTimes::new().set_modified(SystemTime::now() + Duration::from_secs(2)),
        )
        .expect("mtime");
        assert_eq!(cache.load(Some(&exe), None, |_, _| None), None);
        assert_eq!(
            cache.load(Some(&exe), None, |_, _| panic!("negative cache hit")),
            None
        );
        cache.prune(0, 0);
        assert_eq!(fs::read_dir(&cache.directory).expect("cache").count(), 0);
    }
}
