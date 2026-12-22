//! Embeds assets/brian.ico (first icon resource) and version info using the Windows SDK's rc.exe.
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    let root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut vers: Vec<PathBuf> = std::fs::read_dir(root).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    vers.sort();
    vers.reverse();
    for v in vers {
        let rc = v.join("x64").join("rc.exe");
        if rc.is_file() {
            return Some(rc);
        }
    }
    let rc = root.join("x64").join("rc.exe");
    rc.is_file().then_some(rc)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/brian.rc");
    println!("cargo:rerun-if-changed=assets/brian.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").map_or(true, |o| o != "windows") {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) not found: the exe will have no embedded icon");
        return;
    };
    if !Path::new("assets/brian.ico").is_file() {
        println!("cargo:warning=assets/brian.ico missing: run brian.exe --make-icon assets first");
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("brian.res");
    let sdk_inc = rc.parent().and_then(|p| p.parent()).and_then(|p| p.file_name()).map(|v| PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\Include").join(v));
    let mut cmd = Command::new(&rc);
    cmd.arg("/nologo").arg("/fo").arg(&out);
    if let Some(inc) = sdk_inc {
        for sub in ["um", "shared"] {
            cmd.arg("/I").arg(inc.join(sub));
        }
    }
    cmd.arg("assets/brian.rc");
    let st = cmd.status().expect("run rc.exe");
    assert!(st.success(), "rc.exe failed");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
