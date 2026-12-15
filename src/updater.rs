//! Stable GitHub releases only. Downloads are verified before a separate Windows helper replaces us.
use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/CH1STY/LanTransfer/releases/latest";
const PREFIX: &str = "https://github.com/CH1STY/LanTransfer/releases/download/";
const MAX_SIZE: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
fn version(value: &str) -> Option<[u64; 3]> {
    let parts: Vec<_> = value
        .strip_prefix('v')
        .unwrap_or(value)
        .split('.')
        .collect();
    if parts.len() != 3 {
        return None;
    }
    let mut result = [0; 3];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        result[i] = part.parse().ok()?;
    }
    Some(result)
}
fn newer(release: &Release, current: &str) -> bool {
    !release.draft
        && !release.prerelease
        && version(&release.tag_name)
            .zip(version(current))
            .is_some_and(|(a, b)| a > b)
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("LANTransfer/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()?)
}
pub fn check() -> Result<Option<Release>> {
    let response = client()?
        .get(API)
        .timeout(Duration::from_secs(25))
        .header("Accept", "application/vnd.github+json")
        .send()?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let release: Release = response.error_for_status()?.json()?;
    if newer(&release, VERSION) {
        release.asset()?;
        Ok(Some(release))
    } else {
        Ok(None)
    }
}
impl Release {
    fn asset(&self) -> Result<&Asset> {
        ensure!(
            !self.draft && !self.prerelease && version(&self.tag_name).is_some(),
            "Not a stable release"
        );
        let asset = self
            .assets
            .iter()
            .find(|a| a.name == "LANTransfer.exe")
            .context("This release has no Windows LANTransfer.exe asset")?;
        ensure!(
            asset.browser_download_url.starts_with(PREFIX),
            "Unexpected release download URL"
        );
        ensure!(
            asset.size > 0 && asset.size <= MAX_SIZE,
            "Invalid release size"
        );
        asset.hash()?;
        Ok(asset)
    }
}
impl Asset {
    fn hash(&self) -> Result<&str> {
        let hash = self
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("GitHub has not supplied a SHA-256 digest for this release yet")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid SHA-256 digest"
        );
        Ok(hash)
    }
}
pub struct Download {
    pub directory: PathBuf,
    pub executable: PathBuf,
    pub hash: String,
}
pub fn download(release: &Release) -> Result<Download> {
    let asset = release.asset()?;
    let directory =
        std::env::temp_dir().join(format!("LANTransfer-update-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&directory)?;
    let result = (|| {
        let executable = directory.join("LANTransfer.exe");
        let mut response = client()?
            .get(&asset.browser_download_url)
            .send()?
            .error_for_status()?;
        let mut file = fs::File::create(&executable)?;
        let mut hash = Sha256::new();
        let mut count = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let n = response.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure!(
                count <= asset.size && count <= MAX_SIZE,
                "Download exceeds release size"
            );
            hash.update(&buffer[..n]);
            file.write_all(&buffer[..n])?;
        }
        file.sync_all()?;
        ensure!(count == asset.size, "Incomplete update download");
        let actual = format!("{:x}", hash.finalize());
        ensure!(
            actual.eq_ignore_ascii_case(asset.hash()?),
            "SHA-256 verification failed; update was not installed"
        );
        ensure!(
            fs::read(&executable)?.starts_with(b"MZ"),
            "Update is not a Windows executable"
        );
        Ok(Download {
            directory: directory.clone(),
            executable,
            hash: actual,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&directory);
    }
    result
}
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

/// Launch before closing the app; the helper waits for this process and restores the backup on failure.
pub fn install(download: &Download) -> Result<()> {
    #[cfg(not(windows))]
    bail!("Automatic installation is only supported on Windows");
    #[cfg(windows)]
    install_at(download, &std::env::current_exe()?, std::process::id())
}
#[cfg(windows)]
fn install_at(download: &Download, target: &Path, parent_pid: u32) -> Result<()> {
    {
        use std::os::windows::process::CommandExt;
        let backup =
            target.with_file_name(format!("LANTransfer-{}.backup.exe", uuid::Uuid::new_v4()));
        let ready = download.directory.join("ready");
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$source = {source}
$target = {target}
$backup = {backup}
$directory = {directory}
$replaced = $false
try {{
    $parent = Get-Process -Id {pid} -ErrorAction SilentlyContinue
    Set-Content -LiteralPath {ready} -Value 'ready'
    if ($parent) {{ if (!$parent.WaitForExit(120000)) {{ throw 'The application did not close. Please retry the update.' }} }}
    if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne '{hash}') {{ throw 'Update SHA-256 verification failed.' }}
    Move-Item -LiteralPath $target -Destination $backup
    try {{ Copy-Item -LiteralPath $source -Destination $target }} catch {{
        Move-Item -LiteralPath $backup -Destination $target -Force
        throw
    }}
    $replaced = $true
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $target
    $start.WorkingDirectory = Split-Path -LiteralPath $target
    $start.UseShellExecute = $true
    [System.Diagnostics.Process]::Start($start) | Out-Null
    Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $directory -Recurse -Force -ErrorAction SilentlyContinue
}} catch {{
    $message = $_.Exception.Message
    if ($replaced -and (Test-Path -LiteralPath $backup)) {{
        Copy-Item -LiteralPath $backup -Destination $target -Force -ErrorAction SilentlyContinue
    }}
    Set-Content -LiteralPath (Join-Path $directory 'update-error.txt') -Value $message
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show("Update failed. Your original app is preserved. Open it again to retry.`n$message", 'LAN Transfer update') | Out-Null
}}
"#,
            source = quote(&download.executable),
            target = quote(&target),
            backup = quote(&backup),
            directory = quote(&download.directory),
            pid = parent_pid,
            ready = quote(&ready),
            hash = download.hash
        );
        // UTF-16LE preserves Unicode installation paths in Windows PowerShell 5.1.
        let script_path = download.directory.join("install.ps1");
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(script.encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(&script_path, bytes)?;
        let powershell =
            PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot is unavailable")?)
                .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let mut helper = std::process::Command::new(powershell)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path)
            .creation_flags(0x08000000)
            .spawn()
            .context("Could not start the update helper")?;
        for _ in 0..100 {
            if ready.exists() {
                return Ok(());
            }
            if helper.try_wait()?.is_some() {
                bail!("Update helper exited before it was ready");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = helper.kill();
        bail!("Update helper did not become ready; the app will stay open")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            body: None,
            draft: false,
            prerelease: false,
            assets: vec![],
        }
    }
    #[test]
    fn stable_versions_only() {
        assert!(newer(&release("v2.10.0"), "2.9.0"));
        for tag in ["v2.0.0", "v1.9.9", "v3.0.0-beta.1", "nightly", "v3.0"] {
            assert!(!newer(&release(tag), "2.0.0"));
        }
        let mut r = release("v3.0.0");
        r.prerelease = true;
        assert!(!newer(&r, "2.0.0"));
        r.prerelease = false;
        r.draft = true;
        assert!(!newer(&r, "2.0.0"));
    }
    #[test]
    fn rejects_missing_digest_and_untrusted_asset() {
        let mut r = release("v3.0.0");
        r.assets.push(Asset {
            name: "LANTransfer.exe".into(),
            browser_download_url: format!("{PREFIX}v3.0.0/LANTransfer.exe"),
            size: 10,
            digest: None,
        });
        assert!(r.asset().is_err());
        r.assets[0].digest = Some(format!("sha256:{}", "a".repeat(64)));
        assert!(r.asset().is_ok());
        r.assets[0].browser_download_url = "https://example.com/app.exe".into();
        assert!(r.asset().is_err());
    }
    #[test]
    fn powershell_paths_escape_apostrophes() {
        assert_eq!(
            quote(Path::new("C:/Jane's App/a.exe")),
            "'C:/Jane''s App/a.exe'"
        );
    }
    #[cfg(windows)]
    #[test]
    fn windows_helper_waits_replaces_and_restarts_with_unicode_paths() {
        use std::os::windows::process::CommandExt;
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Jane's 更新");
        fs::create_dir(&directory).unwrap();
        let stage = directory.join("stage");
        fs::create_dir(&stage).unwrap();
        let executable = stage.join("new.exe");
        let command = format!(
            r#"Add-Type -TypeDefinition 'using System; using System.IO; class Probe {{ static void Main() {{ File.WriteAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "restarted"), "ok"); }} }}' -OutputAssembly {} -OutputType WindowsApplication"#,
            quote(&executable)
        );
        assert!(
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", &command])
                .creation_flags(0x08000000)
                .status()
                .unwrap()
                .success()
        );
        let target = directory.join("app.exe");
        fs::write(&target, b"original").unwrap();
        let hash = format!("{:x}", Sha256::digest(fs::read(&executable).unwrap()));
        let download = Download {
            directory: stage,
            executable,
            hash,
        };
        let mut parent = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 4"])
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        install_at(&download, &target, parent.id()).unwrap();
        assert_eq!(
            fs::read(&target).unwrap(),
            b"original",
            "must wait for parent to exit"
        );
        parent.wait().unwrap();
        for _ in 0..200 {
            if directory.join("restarted").exists() {
                return;
            }
            let error = download.directory.join("update-error.txt");
            assert!(
                !error.exists(),
                "{}",
                fs::read_to_string(error).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("Updated executable did not restart");
    }
}
