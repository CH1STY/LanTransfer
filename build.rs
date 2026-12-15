use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/LANTransfer.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let resource = out.join(if gnu { "icon.o" } else { "icon.res" });
    let status = if gnu {
        let portable = PathBuf::from(".toolchain/w64devkit/bin/windres.exe");
        let tool = env::var_os("WINDRES")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if portable.exists() {
                    portable
                } else {
                    PathBuf::from("windres")
                }
            });
        let tool = tool.canonicalize().unwrap_or(tool);
        Command::new(tool)
            .args(["-i", "assets/app.rc", "-O", "coff", "-o"])
            .arg(&resource)
            .status()
    } else {
        Command::new("rc")
            .arg("/nologo")
            .arg(format!("/fo{}", resource.display()))
            .arg("assets/app.rc")
            .status()
    }
    .expect("Windows resource compiler is required (windres for GNU, rc.exe for MSVC)");
    assert!(
        status.success(),
        "Could not compile Windows icon/version resources"
    );
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}
