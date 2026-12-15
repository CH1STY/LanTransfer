# LAN Transfer 2 — Rust

A native Rust Windows app with encrypted direct file sharing, persistent downloads, pause/resume, transfer progress, and saved SHA-256 checksums. The desktop UI and transfer service are Rust; Python is no longer required. Previous Python sources and executables are retained for reference.

## Run

Download the Windows x64 executable from [GitHub Releases](https://github.com/CH1STY/LanTransfer/releases/latest). Each release includes `SHA256SUMS.txt`; run `Get-FileHash .\LANTransfer.exe -Algorithm SHA256` in PowerShell and compare the full hash before running it. The executable has an embedded multi-size Windows icon and version information.

## App updates

The app checks GitHub for a newer **stable release** every time it opens. Beta/prerelease and draft releases are excluded. Click **Check for updates** under **APP UPDATES** in the left sidebar to check manually. Update status appears below the button; when an update is available, the button changes to **Update and restart**. Compact windows show an update icon with a tooltip. A newer version opens a dialog with release notes and **Update and restart**; choose **Later** to keep working.

Pause active downloads and stop sharing before updating. The updater saves your session, downloads `LANTransfer.exe` over HTTPS, verifies its exact size and GitHub's SHA-256 asset digest, then starts a hidden Windows helper. The helper waits for the app to close, verifies the hash again, keeps a backup while replacing the executable, and restarts the app. An installation failure preserves/restores the original executable and displays an error. Saved links, preferences, and paused downloads remain in their existing locations. Run the app from a writable folder; protected locations may require moving it before updating. No administrator elevation is requested.

If GitHub is unavailable, rate limited, or the release has no verified Windows asset, the app stays usable and displays the check error. Only version tags in `vMAJOR.MINOR.PATCH` format are accepted. Releases must include an asset named `LANTransfer.exe` with a SHA-256 digest; `SHA256SUMS.txt` is also published for manual verification. Hashes provide integrity verification; the Windows executable is not Authenticode-signed.

## Launch and transfer

Double-click **Start-LAN-Transfer.bat** or **dist/rust/LANTransfer.exe**. Give the same Rust executable to the other person. The built executable needs no Python or Rust installation. Old Python connection codes are incompatible with this version.

1. Sender: add files/folders on **Share**. The app checks the public IP using HTTPS IP check services (ipify, with AWS checkip as fallback).
2. Click **Start sharing**. When asked whether data changed, choose **No changes — reuse checksums**, or **Data changed — recheck all**.
3. Click **Copy private link** and send it privately. For another PC on your LAN, select **Use local address** before copying.
4. Receiver: open **Receive**, paste the full code, and click **Connect / Refresh files**.
5. Select files, choose a destination, and click **Download selected** or **Resume download**. Overall and current-file bars show bytes and percentages, with speed and estimated time remaining. The sender sees bytes sent on its current connection.

## Pause, close, and come back later

The **Theme** menu in the top bar offers **System default**, **Light**, and **Dark**. System default is used on first launch and follows changes to the operating system's app theme. An explicit choice is saved for the next launch. Both themes style the file cards, fields, dialogs, and transfer meters.

The layout supports windows down to **640 × 480**. In narrow windows, the sharing link appears below the selected files, and active or paused downloads appear above the file list. In wide windows, the sharing link or download controls appear in the right column. Pause and Resume appear above the meters. Narrow or short windows show a compact status line in place of the progress ring. Saved paused byte counts are restored when the app reopens.

Click **Pause download** at any point. Socket reading runs separately from disk writes, so a stalled connection does not keep the pause button waiting for the socket timeout. Saved data stays in **DESTINATION/.lan-transfer-cache**. Do not delete that folder while you want to keep unfinished downloads.

Later, click **Resume download**, or reconnect using the same available link and choose the **same destination folder**. Matching files resume from bytes already on disk. This works after closing either app, disconnecting the network, or selecting files again. Partials are identified by relative file path and SHA-256, rather than temporary session IDs. A changed file gets a separate partial.

When the sender goes offline or pauses sharing, an active download retries every three seconds after its request fails. Progress bars keep the saved byte count while waiting. You can pause this waiting state too. After closing the receiver, reopen and click Resume: the app restores your link, selection, and destination. Transfers do not start automatically on launch.

**Pause sharing** interrupts the current stream and temporarily refuses file requests. **Stop sharing** closes the listener. Start sharing the same sources on the same port later to let receivers continue. The access token and TLS certificate persist across restarts, so the code stays usable while its IP, port, and certificate remain the same. Source selections are restored; click Start sharing again after reopening. Only files in the current selection are exposed.

Completed files are SHA-256 verified before appearing at final paths. An identical existing file is verified and skipped; a different existing file is never overwritten. Checksum failure discards the damaged partial so the next Resume can retry from zero. Empty files and nested folders work; empty directories are not transferred.

## Saved checksums

Reusing checksums still scans file names and metadata to find added, removed, or changed files, but **does not reread unchanged file contents**. Files whose size or modification time changed are always checksummed. Choose **Data changed — recheck all** for a full verification, including changes that preserve original size and modification time. Keep sources unchanged while sharing; restart sharing after updates.

## Public IP connections

The public IP appears on Share and supplies the default connection address when lookup succeeds. If lookup fails, local sharing remains available. **Check public IP** retries lookup before starting a share.

For internet access, forward the chosen **TCP port (8765 by default)** on your router to the sender PC, and allow the executable in Windows Firewall on the intended network. IP lookup cannot configure the router or bypass CGNAT. For CGNAT, request a reachable address or use a VPN with peer connections. The app makes no automatic router/firewall changes. Public IPv4 listening is supported; IPv6-only internet routing is not configured.

A changed IP can require a new code. Existing partial data remains reusable with the new code if file path, checksum, and destination match. There is no relay or permanent hosted URL. Many routers cannot reach their own public IP from inside the LAN; use the local code there.

## Encryption and local state

Transfers use HTTPS. The code includes the access token and sender's public certificate; the receiver trusts that certificate and validates the hostname before sending its token. There is no certificate-warning bypass. Treat the whole code as private: anyone with it can receive the current shared selection.

Selections, checksum cache, receiver settings, and sender identity are saved in **%LOCALAPPDATA%/LANTransferRust**. The identity contains a private key; do not share that folder. Set `LAN_TRANSFER_STATE` to use an alternate state directory. Keep the state to retain old links. Downloads and partials live in your chosen destination. Avoid concurrent changes to a transfer destination, and do not run two receiver instances into the same destination simultaneously.

The service has no remote upload, deletion, execution, or filesystem browsing endpoint. Sending means serving selected files to a receiver. Sender progress measures bytes passed to the connection; the receiver verifies completion.

## Build and validate

With Rust and Visual Studio C++ Build Tools:

```powershell
cargo test --locked --all-targets
powershell -NoProfile -File .\Build-Rust.ps1
```

`Build-Rust.ps1 -Test` runs Rust tests; `-Check` checks all targets. The script also supports the workspace's portable w64devkit compiler with Rust `1.98.1-x86_64-pc-windows-gnu`. Portable tools are build dependencies; recipients do not need them. No machine-wide compiler PATH changes are made.

Tests cover encrypted end-to-end transfers, pause and same-folder resume after restarting both peers, stable links, cached checksum reuse and forced rechecks, corrupt partials, authentication, sender pause, changed sources, unsafe paths, destination junctions, and atomic state updates.

UI tests also cover system theme changes, saved appearance choices, progress bounds, and empty-file completion. For a real receiver UI check, `examples/progress_fixture.rs` serves generated test bytes over HTTPS **only on 127.0.0.1**; it never serves user files. Its connection code is written under `diagnostics/progress-fixture`. The fixture is a developer tool and is not bundled in the app.

Source: `src/core.rs` (protocol/cache/resume), `src/main.rs` (native UI), and `tests/rust_transfer.rs`. Old Python files/tests describe the previous app and are not part of the Rust build.
