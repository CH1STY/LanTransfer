use lan_transfer::core::*;
use std::{fs, path::PathBuf, sync::atomic::Ordering};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    source: PathBuf,
    destination: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let source = root.join("Shared");
        let destination = root.join("Received");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(
            source.join("nested/data.bin"),
            (0..4 * 1024 * 1024)
                .map(|n| (n % 251) as u8)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        fs::write(source.join("empty.txt"), b"").unwrap();
        fs::write(source.join("你好.txt"), "hello").unwrap();
        Self {
            _temp: temp,
            root,
            source,
            destination,
        }
    }
    fn catalog(&self) -> Vec<Source> {
        catalog(
            &[self.source.clone()],
            &mut Cache::default(),
            false,
            &flag(),
            |_| {},
        )
        .unwrap()
    }
    fn share(&self) -> Share {
        start_share(
            self.catalog(),
            0,
            Some("127.0.0.1".into()),
            &self.root.join("identity.json"),
        )
        .unwrap()
    }
    fn partial(&self, item: &Item) -> PathBuf {
        self.destination.join(".lan-transfer-cache").join(format!(
            "{}-{}.part",
            hex(&item.path),
            item.sha256
        ))
    }
}

#[test]
fn encrypted_transfer_empty_unicode_and_existing_files() {
    let f = Fixture::new();
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    for item in peer.files().unwrap() {
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .unwrap();
        let target = f.destination.join(&item.path);
        assert_eq!(checksum(&target, &flag()).unwrap(), item.sha256);
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .unwrap();
    }
    fs::write(f.destination.join("Shared/nested/data.bin"), b"local data").unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    assert!(
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .is_err()
    );
    assert_eq!(
        fs::read(f.destination.join(&item.path)).unwrap(),
        b"local data"
    );
}

#[test]
fn pause_close_both_apps_restart_and_resume_same_folder() {
    let f = Fixture::new();
    let share = f.share();
    let code = share.code.clone();
    let peer = Peer::new(&code).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    let stop = flag();
    assert!(
        peer.download(&item, &f.destination, &stop, |done, _| {
            if done >= 256 * 1024 {
                stop.store(true, Ordering::Relaxed);
            }
        })
        .is_err()
    );
    let saved = fs::metadata(f.partial(&item)).unwrap().len();
    assert!(saved > 0 && saved < item.size);
    let port = share.port;
    drop(peer);
    drop(share);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let restarted = start_share(
        f.catalog(),
        port,
        Some("127.0.0.1".into()),
        &f.root.join("identity.json"),
    )
    .unwrap();
    assert_eq!(
        restarted.code, code,
        "Original link survives sender restart"
    );
    let peer = Peer::new(&code).unwrap();
    let new_item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.path == item.path)
        .unwrap();
    assert_eq!(item.id, new_item.id);
    let mut first = None;
    peer.download(&new_item, &f.destination, &flag(), |done, _| {
        first.get_or_insert(done);
    })
    .unwrap();
    assert_eq!(
        first,
        Some(saved),
        "Resume must start at saved bytes, not zero"
    );
    assert!(!f.partial(&item).exists());
    assert_eq!(
        fs::read(f.destination.join(&item.path)).unwrap(),
        fs::read(f.source.join("nested/data.bin")).unwrap()
    );
}

#[test]
fn corrupt_partial_detected_and_different_content_does_not_reuse_old_partial() {
    let f = Fixture::new();
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    fs::create_dir_all(f.destination.join(".lan-transfer-cache")).unwrap();
    fs::write(f.partial(&item), b"bad prefix").unwrap();
    assert!(
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .unwrap_err()
            .to_string()
            .contains("Checksum mismatch")
    );
    assert!(!f.partial(&item).exists());
    assert!(!f.destination.join(&item.path).exists());
    peer.download(&item, &f.destination, &flag(), |_, _| {})
        .unwrap();
}

#[test]
fn cached_checksums_survive_restart_and_explicit_recheck_works() {
    let f = Fixture::new();
    let cache_path = f.root.join("cache.json");
    let mut cache = Cache::default();
    let selections = [f.source.clone()];
    catalog(&selections, &mut cache, false, &flag(), |_| {}).unwrap();
    save_json(&cache_path, &cache).unwrap();
    let mut cache: Cache = load_json(&cache_path);
    let mut messages = Vec::new();
    catalog(&selections, &mut cache, false, &flag(), |s| {
        messages.push(s)
    })
    .unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|s| s.starts_with("Using saved"))
            .count(),
        3
    );
    messages.clear();
    catalog(&selections, &mut cache, true, &flag(), |s| messages.push(s)).unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|s| s.starts_with("Checksumming"))
            .count(),
        3
    );
    fs::write(f.source.join("empty.txt"), b"changed").unwrap();
    fs::write(f.source.join("new.txt"), b"new").unwrap();
    messages.clear();
    catalog(&selections, &mut cache, false, &flag(), |s| {
        messages.push(s)
    })
    .unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|s| s.starts_with("Checksumming"))
            .count(),
        2
    );
    assert_eq!(
        messages
            .iter()
            .filter(|s| s.starts_with("Using saved"))
            .count(),
        2
    );
}

#[test]
fn invalid_paths_and_codes_are_rejected() {
    for path in [
        "../escape",
        "a/../b",
        "/absolute",
        "C:/Windows/file",
        "a\\b",
        "a//b",
        "NUL.txt",
        "a/COM1",
        "a/file.",
        "a/file ",
        ".lan-transfer-cache/private",
        "a/<b>",
        "a/\0b",
    ] {
        assert!(safe_path(path).is_err(), "{path}");
    }
    for code in [
        "",
        "hello",
        "http://host:80#token",
        "https://user:pass@host:80#token",
        "https://host:80/path#token",
        "https://host:80#token",
    ] {
        assert!(Peer::new(code).is_err());
    }
}

#[test]
fn sender_pause_authentication_and_changed_source() {
    let f = Fixture::new();
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    let mut bad_code = share.code.clone();
    let at = bad_code.find('#').unwrap() + 1;
    bad_code.replace_range(at..at + 64, &"0".repeat(64));
    assert!(Peer::new(&bad_code).unwrap().files().is_err());
    share.pause.store(true, Ordering::Relaxed);
    assert!(
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .unwrap_err()
            .to_string()
            .contains("503")
    );
    share.pause.store(false, Ordering::Relaxed);
    fs::write(f.source.join("nested/data.bin"), b"changed").unwrap();
    assert!(
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .unwrap_err()
            .to_string()
            .contains("409")
    );
}

#[test]
fn outside_destination_links_cannot_be_followed() {
    let f = Fixture::new();
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    let outside = f.root.join("outside");
    fs::create_dir(&outside).unwrap();
    let link = f.destination.join("Shared");
    #[cfg(windows)]
    {
        let result = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "New-Item -ItemType Junction -Path $env:TEST_LINK -Target $env:TEST_TARGET | Out-Null"]).env("TEST_LINK", &link).env("TEST_TARGET", &outside).output().unwrap();
        assert!(result.status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    assert!(
        peer.download(&item, &f.destination, &flag(), |_, _| {})
            .is_err()
    );
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn atomic_state_updates_replace_previous_state() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.json");
    for n in 0..10 {
        save_json(&path, &vec![n]).unwrap();
        assert_eq!(load_json::<Vec<i32>>(&path), vec![n]);
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn pause_is_prompt_even_when_peer_socket_stalls() {
    let f = Fixture::new();
    let share = f.share();
    let item = Peer::new(&share.code)
        .unwrap()
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.size > 1024)
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let code = share
        .code
        .replacen(&format!(":{}#", share.port), &format!(":{port}#"), 1);
    std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        drop(socket);
    });
    let peer = Peer::new(&code).unwrap();
    let stop = flag();
    let cancel = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        cancel.store(true, Ordering::Relaxed);
    });
    let start = std::time::Instant::now();
    assert!(
        peer.download(&item, &f.destination, &stop, |_, _| {})
            .unwrap_err()
            .to_string()
            .contains("Paused")
    );
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "Pause must not wait for the 30-second socket timeout"
    );
    assert_eq!(fs::metadata(f.partial(&item)).unwrap().len(), 0);
}

#[test]
fn interrupted_upload_keeps_download_bytes_for_a_new_peer() {
    let f = Fixture::new();
    fs::write(f.source.join("large.bin"), vec![37; 32 * 1024 * 1024]).unwrap();
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.path.ends_with("large.bin"))
        .unwrap();
    let result = peer.download(&item, &f.destination, &flag(), |done, _| {
        if done >= 256 * 1024 {
            share.stop.store(true, Ordering::Relaxed);
        }
    });
    assert!(result.is_err());
    assert!(
        retryable(&result.unwrap_err()),
        "Upload interruption must trigger automatic reconnect"
    );
    let saved = fs::metadata(f.partial(&item)).unwrap().len();
    assert!(saved > 0 && saved < item.size);
    drop(peer);
    drop(share);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let share = f.share();
    let peer = Peer::new(&share.code).unwrap();
    let item = peer
        .files()
        .unwrap()
        .into_iter()
        .find(|i| i.path.ends_with("large.bin"))
        .unwrap();
    let mut first = None;
    peer.download(&item, &f.destination, &flag(), |done, _| {
        first.get_or_insert(done);
    })
    .unwrap();
    assert_eq!(first, Some(saved));
    assert_eq!(
        checksum(&f.destination.join(&item.path), &flag()).unwrap(),
        item.sha256
    );
}
