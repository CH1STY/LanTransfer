use anyhow::{Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    net::{IpAddr, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, UNIX_EPOCH},
};
use tiny_http::{Header, Response, Server, SslConfig, StatusCode};

pub type Stop = Arc<AtomicBool>;
#[derive(Debug)]
struct NetworkInterrupted(String);
impl std::fmt::Display for NetworkInterrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Connection interrupted — saved progress is safe: {}",
            self.0
        )
    }
}
impl std::error::Error for NetworkInterrupted {}
pub fn retryable(error: &anyhow::Error) -> bool {
    error.is::<NetworkInterrupted>()
        || error
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|e| e.is_connect() || e.is_timeout() || e.is_body() || e.is_request())
        || error.to_string().contains("Connection interrupted")
        || error.to_string().contains("HTTP 503")
}
pub fn stopped(stop: &Stop) -> bool {
    stop.load(Ordering::Relaxed)
}
pub fn flag() -> Stop {
    Arc::new(AtomicBool::new(false))
}
pub fn hex(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data.as_ref()))
}
pub fn state_dir() -> PathBuf {
    std::env::var_os("LAN_TRANSFER_STATE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("LANTransferRust")
        })
}
pub fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or_else(|| anyhow!("Missing parent"))?)?;
    // A synced temporary file is committed with an atomic replace on Windows.
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    drop(file);
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x1 | 0x8) } == 0 {
            let error = std::io::Error::last_os_error();
            let _ = fs::remove_file(temp);
            return Err(error.into());
        }
    }
    #[cfg(not(windows))]
    fs::rename(temp, path)?;
    Ok(())
}
pub fn load_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signature {
    size: u64,
    modified: u128,
}
fn signature(path: &Path) -> Result<Signature> {
    let m = fs::metadata(path)?;
    ensure!(m.is_file(), "Not a regular file");
    Ok(Signature {
        size: m.len(),
        modified: m.modified()?.duration_since(UNIX_EPOCH)?.as_nanos(),
    })
}
pub fn checksum(path: &Path, stop: &Stop) -> Result<String> {
    let mut source = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        ensure!(!stopped(stop), "Paused");
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub path: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone)]
pub struct Source {
    pub item: Item,
    path: PathBuf,
    signature: Signature,
}
#[derive(Clone, Serialize, Deserialize)]
struct Cached {
    signature: Signature,
    sha256: String,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Cache {
    entries: BTreeMap<PathBuf, Cached>,
}
pub fn safe_path(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && !name.contains(['\\', ':']) && !name.starts_with('/'),
        "Unsafe path: {name}"
    );
    for part in name.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        ensure!(
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "<>\"|?*".contains(c))
                && !["CON", "PRN", "AUX", "NUL", ".LAN-TRANSFER-CACHE"].contains(&stem.as_str())
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && matches!(stem.as_bytes()[3], b'1'..=b'9')),
            "Unsafe path: {name}"
        );
        ensure!(
            !part.eq_ignore_ascii_case(".lan-transfer-cache"),
            "Reserved cache path"
        );
    }
    Ok(())
}
pub fn catalog(
    selections: &[PathBuf],
    cache: &mut Cache,
    recheck: bool,
    stop: &Stop,
    mut status: impl FnMut(String),
) -> Result<Vec<Source>> {
    let mut sources = Vec::new();
    let mut names = HashSet::new();
    let mut seen = HashSet::new();
    for selected in selections {
        ensure!(
            !fs::symlink_metadata(selected)?.file_type().is_symlink(),
            "Cannot share symbolic links"
        );
        let root = selected.canonicalize()?;
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .sort_by_file_name()
        {
            ensure!(!stopped(stop), "Paused");
            let entry = entry?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path().canonicalize()?;
            ensure!(path.starts_with(&root), "Source escaped selected folder");
            if !seen.insert(path.clone()) {
                continue;
            }
            let root_name = root
                .file_name()
                .ok_or_else(|| anyhow!("Select a named folder"))?
                .to_string_lossy();
            let relative = if root.is_file() {
                root_name.into_owned()
            } else {
                format!(
                    "{root_name}/{}",
                    entry
                        .path()
                        .strip_prefix(&root)?
                        .to_string_lossy()
                        .replace('\\', "/")
                )
            };
            safe_path(&relative)?;
            ensure!(
                names.insert(relative.to_lowercase()),
                "Duplicate shared path: {relative}"
            );
            let before = signature(&path)?;
            let cached = cache
                .entries
                .get(&path)
                .filter(|c| !recheck && c.signature == before);
            let sha256 = if let Some(c) = cached {
                status(format!("Using saved checksum: {relative}"));
                c.sha256.clone()
            } else {
                status(format!("Checksumming: {relative}"));
                let hash = checksum(&path, stop)?;
                ensure!(
                    signature(&path)? == before,
                    "File changed during checksum: {relative}"
                );
                cache.entries.insert(
                    path.clone(),
                    Cached {
                        signature: before.clone(),
                        sha256: hash.clone(),
                    },
                );
                hash
            };
            let id = hex(format!("{relative}:{sha256}"));
            sources.push(Source {
                item: Item {
                    id,
                    path: relative,
                    size: before.size,
                    sha256,
                },
                path,
                signature: before,
            });
        }
    }
    ensure!(
        !sources.is_empty(),
        "Select files or a folder containing files"
    );
    Ok(sources)
}
pub fn local_ip() -> String {
    (|| -> Result<String> {
        let s = UdpSocket::bind("0.0.0.0:0")?;
        s.connect("192.0.2.1:80")?;
        Ok(s.local_addr()?.ip().to_string())
    })()
    .unwrap_or_else(|_| "127.0.0.1".into())
}
pub fn public_ip() -> Result<String> {
    let client = Client::builder().timeout(Duration::from_secs(8)).build()?;
    for endpoint in ["https://api.ipify.org", "https://checkip.amazonaws.com"] {
        if let Ok(response) = client
            .get(endpoint)
            .send()
            .and_then(|r| r.error_for_status())
        {
            let mut body = String::new();
            response.take(128).read_to_string(&mut body)?;
            if let Ok(ip) = body.trim().parse::<IpAddr>() {
                return Ok(ip.to_string());
            }
        }
    }
    bail!("Public IP check failed. Check internet access and retry.")
}
#[derive(Default, Serialize, Deserialize)]
struct Identity {
    token: String,
    certificate: String,
    private_key: String,
    hosts: Vec<String>,
}
#[derive(Default, Clone)]
pub struct Upload {
    pub path: String,
    pub done: u64,
    pub total: u64,
    pub status: String,
}
pub struct Share {
    pub code: String,
    pub local_code: String,
    pub stop: Stop,
    pub pause: Stop,
    pub upload: Arc<Mutex<Upload>>,
    pub port: u16,
}
impl Drop for Share {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
struct Sending {
    file: File,
    stop: Stop,
    pause: Stop,
    upload: Arc<Mutex<Upload>>,
    done: u64,
}
impl Read for Sending {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if stopped(&self.stop) || stopped(&self.pause) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "Sharing paused",
            ));
        }
        let n = self.file.read(buf)?;
        self.done += n as u64;
        if let Ok(mut p) = self.upload.lock() {
            p.done = self.done;
            p.status = if p.done == p.total {
                "Sent to connection"
            } else {
                "Uploading"
            }
            .into();
        }
        Ok(n)
    }
}
fn header(name: &str, value: impl ToString) -> Header {
    Header::from_bytes(name, value.to_string()).expect("Static valid header")
}
fn host_port(ip: &str, port: u16) -> String {
    if ip.contains(':') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}
pub fn start_share(
    sources: Vec<Source>,
    port: u16,
    public: Option<String>,
    identity_path: &Path,
) -> Result<Share> {
    let local = local_ip();
    let address = public.unwrap_or_else(|| local.clone());
    let mut hosts = vec![
        local.clone(),
        address.clone(),
        "127.0.0.1".into(),
        "localhost".into(),
    ];
    hosts.sort();
    hosts.dedup();
    let mut identity: Identity = load_json(identity_path);
    if identity.token.is_empty() {
        identity.token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
    }
    if identity.hosts != hosts || identity.certificate.is_empty() {
        let cert = rcgen::generate_simple_self_signed(hosts.clone())?;
        identity.certificate = cert.cert.pem();
        identity.private_key = cert.signing_key.serialize_pem();
        identity.hosts = hosts;
    }
    save_json(identity_path, &identity)?;
    let server = Server::https(
        format!("0.0.0.0:{port}"),
        SslConfig {
            certificate: identity.certificate.as_bytes().to_vec(),
            private_key: identity.private_key.as_bytes().to_vec(),
        },
    )
    .map_err(|e| anyhow!("{e}"))?;
    let port = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| anyhow!("Missing listening address"))?
        .port();
    let make_code = |ip: &str| {
        format!(
            "https://{}#{}.{}",
            host_port(ip, port),
            identity.token,
            B64.encode(identity.certificate.as_bytes())
        )
    };
    let code = make_code(&address);
    let local_code = make_code(&local);
    let stop = flag();
    let pause = flag();
    let upload = Arc::new(Mutex::new(Upload::default()));
    let (worker_stop, worker_pause, worker_upload) = (stop.clone(), pause.clone(), upload.clone());
    let token = identity.token;
    // One stream at a time gives the sender a clear, accurate progress display.
    thread::spawn(move || {
        while !stopped(&worker_stop) {
            let request = match server.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(r)) => r,
                _ => continue,
            };
            let auth = request
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.as_str())
                .unwrap_or("");
            if auth != format!("Bearer {token}") {
                let _ = request.respond(Response::empty(401));
                continue;
            }
            if request.method() != &tiny_http::Method::Get {
                let _ = request.respond(Response::empty(405));
                continue;
            }
            if request.url() == "/api/files" {
                let items: Vec<_> = sources.iter().map(|s| &s.item).collect();
                let _ = request.respond(
                    Response::from_string(serde_json::to_string(&items).unwrap())
                        .with_header(header("Content-Type", "application/json")),
                );
                continue;
            }
            if stopped(&worker_pause) {
                let _ = request.respond(Response::empty(503));
                continue;
            }
            let Some(source) = request
                .url()
                .strip_prefix("/api/files/")
                .and_then(|id| sources.iter().find(|s| s.item.id == id))
            else {
                let _ = request.respond(Response::empty(404));
                continue;
            };
            if signature(&source.path).ok().as_ref() != Some(&source.signature) {
                let _ = request.respond(Response::empty(409));
                continue;
            }
            let range = request
                .headers()
                .iter()
                .find(|h| h.field.equiv("Range"))
                .map(|h| h.value.as_str());
            let offset = match range {
                None => Some(0),
                Some(r) => r
                    .strip_prefix("bytes=")
                    .and_then(|r| r.strip_suffix('-'))
                    .and_then(|r| r.parse::<u64>().ok())
                    .filter(|n| *n < source.item.size),
            };
            let Some(offset) = offset else {
                let _ = request.respond(Response::empty(416));
                continue;
            };
            let Ok(mut file) = File::open(&source.path) else {
                let _ = request.respond(Response::empty(410));
                continue;
            };
            if file.seek(SeekFrom::Start(offset)).is_err() {
                let _ = request.respond(Response::empty(500));
                continue;
            }
            *worker_upload.lock().unwrap() = Upload {
                path: source.item.path.clone(),
                done: offset,
                total: source.item.size,
                status: "Uploading".into(),
            };
            let reader = Sending {
                file,
                stop: worker_stop.clone(),
                pause: worker_pause.clone(),
                upload: worker_upload.clone(),
                done: offset,
            }
            .take(source.item.size - offset);
            let mut headers = vec![
                header("Accept-Ranges", "bytes"),
                header("Content-Type", "application/octet-stream"),
            ];
            if range.is_some() {
                headers.push(header(
                    "Content-Range",
                    format!(
                        "bytes {offset}-{}/{}",
                        source.item.size - 1,
                        source.item.size
                    ),
                ));
            }
            let response = Response::new(
                StatusCode(if range.is_some() { 206 } else { 200 }),
                headers,
                reader,
                usize::try_from(source.item.size - offset).ok(),
                None,
            );
            if request.respond(response).is_err() {
                worker_upload.lock().unwrap().status = "Interrupted — receiver can resume".into();
            }
        }
        drop(server);
        // tiny_http wakes its accept thread by connecting to its bound address.
        // Windows cannot connect to 0.0.0.0, so wake it through loopback explicitly.
        if let Ok(socket) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    });
    Ok(Share {
        code,
        local_code,
        stop,
        pause,
        upload,
        port,
    })
}

pub struct Peer {
    client: Client,
    base: String,
    token: String,
}
impl Peer {
    pub fn new(code: &str) -> Result<Self> {
        let url = reqwest::Url::parse(code.trim())?;
        ensure!(
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.port().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none(),
            "Paste the full Rust app connection code"
        );
        let (token, cert) = url
            .fragment()
            .and_then(|s| s.split_once('.'))
            .ok_or_else(|| anyhow!("Missing token/certificate"))?;
        ensure!(
            token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid token"
        );
        let cert = reqwest::Certificate::from_pem(&B64.decode(cert)?)?;
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .tls_built_in_root_certs(false)
            .add_root_certificate(cert)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .build()?;
        let mut base = url.clone();
        base.set_fragment(None);
        base.set_path("");
        Ok(Self {
            client,
            base: base.to_string().trim_end_matches('/').into(),
            token: token.into(),
        })
    }
    fn get(&self, route: &str) -> reqwest::blocking::RequestBuilder {
        self.client
            .get(format!("{}{route}", self.base))
            .bearer_auth(&self.token)
    }
    pub fn files(&self) -> Result<Vec<Item>> {
        let mut bytes = Vec::new();
        self.get("/api/files")
            .send()?
            .error_for_status()?
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 16 * 1024 * 1024, "File list too large");
        let items: Vec<Item> = serde_json::from_slice(&bytes)?;
        ensure!(
            items
                .iter()
                .try_fold(0_u64, |total, item| total.checked_add(item.size))
                .is_some(),
            "Total transfer size is too large"
        );
        let mut names = HashSet::new();
        for item in &items {
            validate_item(item)?;
            ensure!(
                names.insert(item.path.to_lowercase()),
                "Duplicate file paths"
            );
        }
        Ok(items)
    }
    pub fn download(
        &self,
        item: &Item,
        destination: &Path,
        stop: &Stop,
        mut progress: impl FnMut(u64, &str),
    ) -> Result<()> {
        validate_item(item)?;
        let root = destination.canonicalize()?;
        ensure!(root.is_dir(), "Choose an existing download folder");
        let target = checked_target(&root, &item.path)?;
        if target.exists() {
            ensure!(
                signature(&target)?.size == item.size && checksum(&target, stop)? == item.sha256,
                "A different file already exists: {}",
                target.display()
            );
            progress(item.size, "Verified");
            return Ok(());
        }
        let cache = checked_target(&root, ".lan-transfer-cache")?;
        fs::create_dir_all(&cache)?;
        let part = cache.join(format!("{}-{}.part", hex(&item.path), item.sha256));
        check_inside(&root, &part)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part)?;
        let mut offset = file.metadata()?.len();
        if offset > item.size {
            file.set_len(0)?;
            offset = 0;
        }
        file.seek(SeekFrom::Start(offset))?;
        progress(offset, "Resuming saved progress");
        if offset < item.size {
            let request = self
                .get(&format!("/api/files/{}", item.id))
                .header("Range", format!("bytes={offset}-"));
            let expected = format!("bytes {offset}-{}/{}", item.size - 1, item.size);
            let remaining = item.size - offset;
            let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Vec<u8>>>(2);
            let network_stop = stop.clone();
            // Only this thread reads the socket. It never opens the partial file.
            // Dropping the receiver pauses disk writes immediately, even if the socket stalls.
            thread::spawn(move || {
                let result = (|| -> Result<()> {
                    let mut response = request.send()?;
                    let status = response.status().as_u16();
                    ensure!(
                        status == 206,
                        "Sender unavailable (HTTP {status}). Saved progress is safe; retry when sharing is available."
                    );
                    ensure!(
                        response
                            .headers()
                            .get("Content-Range")
                            .and_then(|v| v.to_str().ok())
                            == Some(&expected),
                        "Sender returned an incorrect resume range"
                    );
                    let mut remaining = remaining;
                    while remaining > 0 && !stopped(&network_stop) {
                        let mut buf = vec![0; (256 * 1024).min(remaining as usize)];
                        let n = response
                            .read(&mut buf)
                            .map_err(|e| NetworkInterrupted(e.to_string()))?;
                        ensure!(n > 0, "Connection interrupted — saved progress is safe");
                        buf.truncate(n);
                        remaining -= n as u64;
                        if tx.send(Ok(buf)).is_err() {
                            return Ok(());
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    let _ = tx.send(Err(e));
                }
            });
            while offset < item.size {
                if stopped(stop) {
                    file.sync_all()?;
                    bail!("Paused — saved progress is safe");
                }
                let data = match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(Ok(data)) => data,
                    Ok(Err(e)) => {
                        file.sync_all()?;
                        return Err(e);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => {
                        file.sync_all()?;
                        bail!("Connection interrupted — saved progress is safe");
                    }
                };
                file.write_all(&data)?;
                offset += data.len() as u64;
                progress(offset, "Downloading");
            }
        }
        file.sync_all()?;
        drop(file);
        progress(offset, "Verifying checksum");
        if checksum(&part, stop)? != item.sha256 {
            fs::remove_file(&part)?;
            bail!("Checksum mismatch; damaged partial discarded. Resume to retry.");
        }
        fs::create_dir_all(target.parent().unwrap())?;
        check_inside(&root, &target)?;
        commit_download(&part, &target)?;
        progress(item.size, "Verified");
        Ok(())
    }
}
fn commit_download(part: &Path, target: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let from: Vec<u16> = part.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        // No REPLACE_EXISTING: another file can never be overwritten during commit.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0x8) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    {
        fs::hard_link(part, target)?;
        fs::remove_file(part)?;
    }
    Ok(())
}
fn validate_item(item: &Item) -> Result<()> {
    safe_path(&item.path)?;
    ensure!(
        [&item.id, &item.sha256]
            .iter()
            .all(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())),
        "Invalid file identity"
    );
    Ok(())
}
fn check_inside(root: &Path, target: &Path) -> Result<()> {
    let mut ancestor = target;
    loop {
        if fs::symlink_metadata(ancestor).is_ok() {
            ensure!(
                ancestor.canonicalize()?.starts_with(root),
                "Destination escapes download folder"
            );
            break;
        }
        ancestor = ancestor
            .parent()
            .ok_or_else(|| anyhow!("Invalid destination"))?;
    }
    Ok(())
}
fn checked_target(root: &Path, relative: &str) -> Result<PathBuf> {
    let target = root.join(relative);
    check_inside(root, &target)?;
    Ok(target)
}

pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    let mut unit = "B";
    for u in ["KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = u;
    }
    format!("{value:.1} {unit}")
}
