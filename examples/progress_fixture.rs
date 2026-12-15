//! Local-only, generated data for checking the real receiver UI. No user files are served.
use anyhow::Result;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use lan_transfer::core::{Item, hex, save_json};
use std::{io::Read, path::PathBuf, thread, time::Duration};
use tiny_http::{Header, Response, Server, SslConfig, StatusCode};

struct GeneratedData {
    remaining: u64,
    fast: PathBuf,
}
impl Read for GeneratedData {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        if !self.fast.exists() {
            thread::sleep(Duration::from_millis(120));
        }
        let n = out.len().min(32 * 1024).min(self.remaining as usize);
        out[..n].fill(0);
        self.remaining -= n as u64;
        Ok(n)
    }
}
fn main() -> Result<()> {
    let directory = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .unwrap_or_else(|| "diagnostics/progress-fixture".into()),
    );
    let certificate = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    let pem = certificate.cert.pem();
    let server = Server::https(
        "127.0.0.1:0",
        SslConfig {
            certificate: pem.as_bytes().to_vec(),
            private_key: certificate.signing_key.serialize_pem().into_bytes(),
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let item = Item {
        id: hex("progress-fixture"),
        path: "progress-check.bin".into(),
        size: 8 * 1024 * 1024,
        sha256: hex(vec![0; 8 * 1024 * 1024]),
    };
    let address = server.server_addr();
    let code = format!(
        "https://{address}#{token}.{}",
        URL_SAFE_NO_PAD.encode(pem.as_bytes())
    );
    save_json(
        &directory.join("connection.json"),
        &serde_json::json!({"code":code,"size":item.size,"sha256":item.sha256}),
    )?;
    println!("Generated-data fixture listening only on {address}");
    for request in server.incoming_requests() {
        let authorized = request.headers().iter().any(|h| {
            h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {token}")
        });
        if !authorized {
            let _ = request.respond(Response::empty(401));
            continue;
        }
        if request.url() == "/api/files" {
            let _ = request.respond(Response::from_string(serde_json::to_string(&vec![&item])?));
            continue;
        }
        if request.url() != format!("/api/files/{}", item.id) {
            let _ = request.respond(Response::empty(404));
            continue;
        }
        let offset = request
            .headers()
            .iter()
            .find(|h| h.field.equiv("Range"))
            .and_then(|h| h.value.as_str().strip_prefix("bytes="))
            .and_then(|s| s.strip_suffix('-'))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if offset >= item.size {
            let _ = request.respond(Response::empty(416));
            continue;
        }
        let headers = vec![
            Header::from_bytes(
                "Content-Range",
                format!("bytes {offset}-{}/{}", item.size - 1, item.size),
            )
            .unwrap(),
        ];
        let response = Response::new(
            StatusCode(206),
            headers,
            GeneratedData {
                remaining: item.size - offset,
                fast: directory.join("fast"),
            },
            Some((item.size - offset) as usize),
            None,
        );
        let _ = request.respond(response);
    }
    Ok(())
}
