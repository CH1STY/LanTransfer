"""Publish the verified Windows build as a stable GitHub release.

Uses Git Credential Manager in memory; never writes or prints credentials.
Run only after committing/pushing the source and its matching vX.Y.Z tag.
"""
import hashlib
import json
import pathlib
import subprocess
import sys
import urllib.error
import urllib.request
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = "CH1STY/LanTransfer"
API = f"https://api.github.com/repos/{REPO}"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
TAG = f"v{VERSION}"


def git(*args):
    return subprocess.check_output(
        ["git", "-c", f"safe.directory={ROOT.as_posix()}", *args], cwd=ROOT, text=True
    ).strip()


def main():
    commit = git("rev-parse", "HEAD")
    assert git("rev-list", "-n", "1", TAG) == commit, "Release tag must match HEAD"
    assert not git("status", "--porcelain"), "Commit all changes before releasing"
    assert git("ls-remote", "origin", f"refs/tags/{TAG}").split()[0] == commit
    exe = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "dist/rust/LANTransfer.exe"
    icon = ROOT / "assets/LANTransfer.ico"
    files = [exe, icon]
    hashes = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    checksum_file = exe.parent / "SHA256SUMS.txt"
    checksum_file.write_text("".join(f"{hashes[p.name]}  {p.name}\n" for p in files), encoding="ascii")
    files.append(checksum_file)
    credential = subprocess.run(
        ["git", "credential", "fill"], input="protocol=https\nhost=github.com\n\n",
        text=True, capture_output=True, check=True,
    )
    fields = dict(line.split("=", 1) for line in credential.stdout.splitlines() if "=" in line)
    token = fields.get("password")
    assert token, "No GitHub credentials available"

    def request(url, method="GET", data=None, content_type="application/json"):
        req = urllib.request.Request(url, method=method, data=data, headers={
            "Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28", "User-Agent": "LANTransfer-release",
            "Content-Type": content_type,
        })
        with urllib.request.urlopen(req, timeout=180) as response:
            return json.load(response)

    releases = request(f"{API}/releases")
    assert not any(r["tag_name"] == TAG for r in releases), "Release already exists; refusing to overwrite"
    notes = f"""LAN Transfer {VERSION} — sidebar update controls.

- Encrypted direct file sharing with pause/resume and SHA-256 file verification.
- **Check for updates** now lives in the left sidebar below the connection/privacy information.
- Removed the bottom update bar. Update status and **Update and restart** stay together in the sidebar.
- Compact windows retain an update icon with a tooltip; startup checks still run automatically.
- **Update and restart** downloads, verifies, replaces and restarts the app.
- New multi-size Windows icon embedded in the executable and app window.

### Windows download
Download **LANTransfer.exe** and run it from a writable folder. No Python or Rust installation is required. Windows x64. Save/close active transfers before updating.

### Verify the download
Download **SHA256SUMS.txt** from this release. In PowerShell, run:

```powershell
Get-FileHash .\\LANTransfer.exe -Algorithm SHA256
```

The expected SHA-256 for **LANTransfer.exe** is:

```text
{hashes[exe.name]}
```

Compare the full value with SHA256SUMS.txt. The app updater independently verifies GitHub's SHA-256 asset digest before installation. These hashes verify download integrity; the executable is not Authenticode-signed.
"""
    release = request(f"{API}/releases", "POST", json.dumps({
        "tag_name": TAG, "target_commitish": commit, "name": f"LAN Transfer {VERSION}",
        "body": notes, "draft": True, "prerelease": False,
    }).encode())
    print(f"Created draft release {TAG}")
    for path in files:
        upload = release["upload_url"].split("{")[0] + "?name=" + path.name
        asset = request(upload, "POST", path.read_bytes(), "application/octet-stream")
        expected = hashlib.sha256(path.read_bytes()).hexdigest()
        assert asset.get("digest") == f"sha256:{expected}", f"GitHub digest mismatch: {path.name}"
        print(f"Uploaded and verified {path.name}: {expected}")
    release = request(f"{API}/releases/{release['id']}", "PATCH", json.dumps({
        "draft": False, "prerelease": False, "make_latest": "true",
    }).encode())
    print(f"Published {release['html_url']}")


if __name__ == "__main__":
    main()
