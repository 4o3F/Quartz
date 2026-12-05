use std::{fs, path::PathBuf};

use quartz_schema::{
    browser::BrowserKind,
    browser_hosts::{
        BrowserHostConnection, BrowserHostEntry, BrowserHostRegistration,
        BrowserHostsStatusResponse,
    },
    status::BrowserStream,
};
use quartz_types::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};

use super::manifest::{CHROMIUM_MANIFEST_FILE, FIREFOX_MANIFEST_FILE};
use super::status::ALL_BROWSERS;

use super::{test_support::*, *};
use quartz_schema::status::BrowserStreamId;

fn refreshed_status(
    port: &dyn BrowserHostsPort,
    streams: &[BrowserStream],
) -> Result<BrowserHostsStatusResponse, ManageBrowserHostsError> {
    let mut response = port.status(streams.to_vec());
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(response.as_mut().poll(&mut context).is_pending());
    port.refresh_status();
    match response.as_mut().poll(&mut context) {
        std::task::Poll::Ready(response) => response,
        std::task::Poll::Pending => panic!("published refresh completes status response"),
    }
}

fn entry(response: &BrowserHostsStatusResponse, browser: BrowserKind) -> BrowserHostEntry {
    response
        .hosts
        .iter()
        .copied()
        .find(|host| host.browser == browser)
        .expect("browser entry present")
}

#[tokio::test]
async fn browser_hosts_background_refreshes_snapshot_on_request_and_stops() {
    let fixture = FakeBrowserHosts::new();
    let manager = std::sync::Arc::new(NativeHostManager::new(
        fixture.registry.clone(),
        fixture.fs.clone(),
        fixture.manifests_dir.clone(),
        {
            let exe = fixture.host_exe();
            move || Ok(exe.clone())
        },
    ));
    let mut initial = manager.status(Vec::new());
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(initial.as_mut().poll(&mut context).is_pending());
    let (stop, stopped) = crossbeam_channel::bounded(0);
    let background = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.run_background(stopped))
    };
    let initial = tokio::time::timeout(std::time::Duration::from_secs(1), initial)
        .await
        .expect("startup deadline")
        .expect("startup response");
    assert!(
        initial
            .hosts
            .iter()
            .all(|host| host.registration == BrowserHostRegistration::Registered)
    );
    fixture
        .fs
        .remove_file(&fixture.manifests_dir.join(CHROMIUM_MANIFEST_FILE));
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        manager.status(Vec::new()),
    )
    .await
    .expect("refresh deadline")
    .expect("fresh response");
    assert_eq!(
        entry(&response, BrowserKind::Chrome).registration,
        BrowserHostRegistration::NeedsRepair
    );
    drop(stop);
    background.join().expect("background worker stopped");
}
#[test]
fn browser_hosts_status_polling_does_not_wait_for_registration_lock_or_io() {
    let fixture = FakeBrowserHosts::new();
    let manager = NativeHostManager::new(
        fixture.registry.clone(),
        fixture.fs.clone(),
        fixture.manifests_dir.clone(),
        {
            let exe = fixture.host_exe();
            move || Ok(exe.clone())
        },
    );
    manager.register_all();
    std::thread::scope(|scope| {
        let guard = manager
            .serialize_ops
            .lock()
            .expect("hold background registration lock");
        let (sent, received) = std::sync::mpsc::sync_channel(1);
        let manager = &manager;
        scope.spawn(move || {
            let mut response = manager.status(Vec::new());
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            sent.send(response.as_mut().poll(&mut context).is_pending())
                .expect("pending result");
        });
        let response = received.recv_timeout(std::time::Duration::from_secs(1));
        drop(guard);
        assert!(response.expect("status polling must not wait for background registration"));
    });
}
#[test]
fn auto_registration_writes_manifests_and_keys_for_all_three_browsers() {
    let fixture = FakeBrowserHosts::new();
    fixture.port.register_all();

    let chromium_manifest = fixture.manifests_dir.join(CHROMIUM_MANIFEST_FILE);
    let firefox_manifest = fixture.manifests_dir.join(FIREFOX_MANIFEST_FILE);
    assert_eq!(
        fixture.registry.entry(BrowserKind::Chrome),
        RegistryHostEntry::Value(chromium_manifest.to_str().expect("utf-8").to_owned())
    );
    assert_eq!(
        fixture.registry.entry(BrowserKind::Edge),
        RegistryHostEntry::Value(chromium_manifest.to_str().expect("utf-8").to_owned())
    );
    assert_eq!(
        fixture.registry.entry(BrowserKind::Firefox),
        RegistryHostEntry::Value(firefox_manifest.to_str().expect("utf-8").to_owned())
    );

    let chrome_raw = fixture
        .fs
        .read_file(&chromium_manifest)
        .expect("chrome manifest written");
    let chrome_json: serde_json::Value =
        serde_json::from_str(&chrome_raw).expect("valid chrome manifest json");
    assert_eq!(
        chrome_json,
        serde_json::json!({
            "name": "dev.4o3f.quartz",
            "description": "Quartz browser activity host",
            "path": r"C:\Program Files\Quartz\quartz-host.exe",
            "type": "stdio",
            "allowed_origins": [
                format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")
            ]
        })
    );

    let firefox_raw = fixture
        .fs
        .read_file(&firefox_manifest)
        .expect("firefox manifest written");
    let firefox_json: serde_json::Value =
        serde_json::from_str(&firefox_raw).expect("valid firefox manifest json");
    assert_eq!(
        firefox_json,
        serde_json::json!({
            "name": "dev.4o3f.quartz",
            "description": "Quartz browser activity host",
            "path": r"C:\Program Files\Quartz\quartz-host.exe",
            "type": "stdio",
            "allowed_extensions": [FIREFOX_EXTENSION_ID]
        })
    );

    let status = refreshed_status(fixture.port.as_ref(), &[]).expect("status after registration");
    assert_eq!(
        status
            .hosts
            .iter()
            .map(|host| (host.browser, host.registration))
            .collect::<Vec<_>>(),
        vec![
            (BrowserKind::Chrome, BrowserHostRegistration::Registered),
            (BrowserKind::Edge, BrowserHostRegistration::Registered),
            (BrowserKind::Firefox, BrowserHostRegistration::Registered),
        ]
    );
}

#[test]
fn second_registration_run_with_identical_content_performs_no_writes() {
    let fixture = FakeBrowserHosts::new();
    fixture.port.register_all();
    // Chrome and Edge share one manifest file, so initial registration writes 2 files + 3 keys.
    assert_eq!(fixture.fs.write_count(), 2);
    assert_eq!(fixture.registry.write_count(), 3);

    fixture.port.register_all();
    assert_eq!(fixture.fs.write_count(), 2);
    assert_eq!(fixture.registry.write_count(), 3);
}

#[test]
fn moved_host_path_rewrites_manifests_and_restores_registered_status() {
    let fixture = FakeBrowserHosts::new();
    fixture.port.register_all();
    let initial_fs_writes = fixture.fs.write_count();
    let initial_registry_writes = fixture.registry.write_count();

    // Executable moved -> manifest path mismatches current host path -> needs_repair.
    let moved_host = PathBuf::from(r"D:\Tools\Quartz\quartz-host.exe");
    fixture.fs.insert_file(&moved_host, "moved-host");
    fixture.set_host_exe(&moved_host);
    let moved = refreshed_status(fixture.port.as_ref(), &[]).expect("moved status");
    for browser in ALL_BROWSERS {
        assert_eq!(
            entry(&moved, browser).registration,
            BrowserHostRegistration::NeedsRepair
        );
    }

    // Next startup rewrites the two manifests in place without rewriting unchanged HKCU keys.
    fixture.port.register_all();
    assert_eq!(fixture.fs.write_count(), initial_fs_writes + 2);
    assert_eq!(fixture.registry.write_count(), initial_registry_writes);
    let repaired = refreshed_status(fixture.port.as_ref(), &[]).expect("repaired status");
    for browser in ALL_BROWSERS {
        assert_eq!(
            entry(&repaired, browser).registration,
            BrowserHostRegistration::Registered
        );
    }

    // A stale registry key path is also rewritten on startup.
    fixture.registry.set_entry(
        BrowserKind::Edge,
        RegistryHostEntry::Value(r"C:\Old\dev.4o3f.quartz.chrome.json".to_owned()),
    );
    fixture.port.register_all();
    assert_eq!(fixture.fs.write_count(), initial_fs_writes + 2);
    assert_eq!(fixture.registry.write_count(), initial_registry_writes + 1);
    let edge_repaired = refreshed_status(fixture.port.as_ref(), &[]).expect("edge repaired status");
    assert_eq!(
        entry(&edge_repaired, BrowserKind::Edge).registration,
        BrowserHostRegistration::Registered
    );
}

#[test]
fn missing_host_executable_skips_registration_without_writes_and_reports_host_missing() {
    let fixture = FakeBrowserHosts::new();
    let host_exe = fixture.host_exe();
    fixture.fs.remove_file(&host_exe);

    fixture.port.register_all();
    assert_eq!(fixture.fs.write_count(), 0);
    assert_eq!(fixture.registry.write_count(), 0);
    for browser in ALL_BROWSERS {
        assert_eq!(fixture.registry.entry(browser), RegistryHostEntry::Absent);
    }
    assert!(
        !fixture
            .fs
            .exists(&fixture.manifests_dir.join(CHROMIUM_MANIFEST_FILE))
    );
    assert!(
        !fixture
            .fs
            .exists(&fixture.manifests_dir.join(FIREFOX_MANIFEST_FILE))
    );

    let status = refreshed_status(fixture.port.as_ref(), &[]).expect("status with missing host");
    for browser in ALL_BROWSERS {
        assert_eq!(
            entry(&status, browser).registration,
            BrowserHostRegistration::HostMissing
        );
    }
}

#[test]
fn one_browsers_registry_failure_does_not_stop_other_browsers() {
    let fixture = FakeBrowserHosts::new();
    fixture
        .registry
        .set_browser_fault(BrowserKind::Edge, FakeBrowserHostRegistryFault::FailWrite);

    fixture.port.register_all();

    let status =
        refreshed_status(fixture.port.as_ref(), &[]).expect("status after partial failure");
    assert_eq!(
        entry(&status, BrowserKind::Chrome).registration,
        BrowserHostRegistration::Registered
    );
    assert_eq!(
        entry(&status, BrowserKind::Edge).registration,
        BrowserHostRegistration::NeedsRepair
    );
    assert_eq!(
        entry(&status, BrowserKind::Firefox).registration,
        BrowserHostRegistration::Registered
    );

    // Read failure on one browser reports needs_repair for that browser without breaking others.
    fixture
        .registry
        .set_browser_fault(BrowserKind::Edge, FakeBrowserHostRegistryFault::FailRead);
    let read_fault_status =
        refreshed_status(fixture.port.as_ref(), &[]).expect("status with one browser read failure");
    assert_eq!(
        entry(&read_fault_status, BrowserKind::Chrome).registration,
        BrowserHostRegistration::Registered
    );
    assert_eq!(
        entry(&read_fault_status, BrowserKind::Edge).registration,
        BrowserHostRegistration::NeedsRepair
    );
    assert_eq!(
        entry(&read_fault_status, BrowserKind::Firefox).registration,
        BrowserHostRegistration::Registered
    );
}

#[test]
fn status_matrix_reports_needs_repair_registered_and_connected_states() {
    let fixture = FakeBrowserHosts::new();

    // Initially unregistered -> needs_repair in fixed Chrome, Edge, Firefox order.
    let initial = refreshed_status(fixture.port.as_ref(), &[]).expect("initial status");
    assert_eq!(
        initial
            .hosts
            .iter()
            .map(|host| (host.browser, host.registration))
            .collect::<Vec<_>>(),
        vec![
            (BrowserKind::Chrome, BrowserHostRegistration::NeedsRepair),
            (BrowserKind::Edge, BrowserHostRegistration::NeedsRepair),
            (BrowserKind::Firefox, BrowserHostRegistration::NeedsRepair),
        ]
    );

    fixture.port.register_all();

    // Deleting manifest while key stays -> needs_repair for Chrome and Edge; Firefox stays registered.
    let chrome_manifest = fixture.manifests_dir.join(CHROMIUM_MANIFEST_FILE);
    fixture.fs.remove_file(&chrome_manifest);
    let missing_manifest =
        refreshed_status(fixture.port.as_ref(), &[]).expect("missing manifest status");
    assert_eq!(
        entry(&missing_manifest, BrowserKind::Chrome).registration,
        BrowserHostRegistration::NeedsRepair
    );
    assert_eq!(
        entry(&missing_manifest, BrowserKind::Edge).registration,
        BrowserHostRegistration::NeedsRepair
    );
    assert_eq!(
        entry(&missing_manifest, BrowserKind::Firefox).registration,
        BrowserHostRegistration::Registered
    );

    // Unreadable manifest -> needs_repair.
    fixture.port.register_all();
    fixture.fs.mark_unreadable(&chrome_manifest);
    let unreadable =
        refreshed_status(fixture.port.as_ref(), &[]).expect("unreadable manifest status");
    assert_eq!(
        entry(&unreadable, BrowserKind::Chrome).registration,
        BrowserHostRegistration::NeedsRepair
    );

    // Non-string default registry value -> needs_repair.
    fixture
        .registry
        .set_entry(BrowserKind::Firefox, RegistryHostEntry::WithoutStringValue);
    let streams = vec![BrowserStream {
        browser_stream: BrowserStreamId("a286737e-3855-43cb-98ee-c366344372d0".into()),
        browser: BrowserKind::Chrome,
    }];
    let mismatched =
        refreshed_status(fixture.port.as_ref(), &streams).expect("status with streams");
    assert_eq!(
        entry(&mismatched, BrowserKind::Firefox).registration,
        BrowserHostRegistration::NeedsRepair
    );
    assert_eq!(
        entry(&mismatched, BrowserKind::Chrome).connected,
        BrowserHostConnection::Connected
    );
    assert_eq!(
        entry(&mismatched, BrowserKind::Edge).connected,
        BrowserHostConnection::Disconnected
    );
    assert_eq!(
        entry(&mismatched, BrowserKind::Firefox).connected,
        BrowserHostConnection::Disconnected
    );
}

#[test]
fn std_filesystem_auto_registration_operates_idempotently_inside_temp_dir() {
    let temp = tempfile::tempdir().expect("isolated temp dir");
    let manifests_dir = temp.path().join("native-hosts");
    let host_exe = temp.path().join("test-native-host");
    fs::write(&host_exe, b"stub").expect("create stub host exe");
    let registry = FakeBrowserHostRegistry::default();
    let host_for_closure = host_exe.clone();
    let manager = NativeHostManager::new(
        registry.clone(),
        StdBrowserHostFs,
        manifests_dir.clone(),
        move || Ok(host_for_closure.clone()),
    );

    manager.register_all();
    let status = refreshed_status(&manager, &[]).expect("status after temp dir register");
    for browser in ALL_BROWSERS {
        assert_eq!(
            entry(&status, browser).registration,
            BrowserHostRegistration::Registered
        );
    }
    assert!(manifests_dir.join(CHROMIUM_MANIFEST_FILE).is_file());
    assert!(manifests_dir.join(FIREFOX_MANIFEST_FILE).is_file());
    assert_eq!(registry.write_count(), 3);

    manager.register_all();
    assert_eq!(registry.write_count(), 3);
}
