use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where").arg("rc.exe").output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(first) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                let p = PathBuf::from(first);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if kits_bin.is_dir() {
        let mut versions: Vec<PathBuf> = std::fs::read_dir(kits_bin)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for ver in versions.into_iter().rev() {
            let candidate = ver.join("x64").join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile ui/app.slint");

    println!("cargo:rerun-if-changed=../../packaging/windows/audionia.ico");
    println!("cargo:rerun-if-changed=../../assets/audionia_logo.png");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let ico_path = manifest_dir.join("../../packaging/windows/audionia.ico");
        if ico_path.is_file() {
            if let Some(rc_exe) = find_rc_exe() {
                let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
                let rc_file = out_dir.join("audionia.rc");
                let res_file = out_dir.join("audionia.res");
                let abs_ico = ico_path.canonicalize().unwrap_or(ico_path);
                let ico_escaped = abs_ico
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .replace('\\', "\\\\");
                let rc_content = format!("1 ICON \"{ico_escaped}\"\n");
                std::fs::write(&rc_file, rc_content).expect("failed to write audionia.rc");
                let status = Command::new(rc_exe)
                    .args([
                        "/nologo",
                        "/fo",
                        res_file.to_str().unwrap(),
                        rc_file.to_str().unwrap(),
                    ])
                    .status()
                    .expect("failed to run rc.exe");
                assert!(status.success(), "rc.exe failed with status {status}");
                println!("cargo:rustc-link-arg={}", res_file.display());
            } else {
                println!("cargo:warning=rc.exe not found; audionia.ico not embedded into exe");
            }
        }
    }
}
