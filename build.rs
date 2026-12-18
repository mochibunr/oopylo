use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        let p = PathBuf::from(rc);
        if p.exists() {
            return Some(p);
        }
    }
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for v in versions.iter().rev() {
        let p = v.join("x64").join("rc.exe");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET")
        .map(|t| !t.contains("windows"))
        .unwrap_or(true)
    {
        return;
    }
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("app.rc");
    let res_file = out_dir.join("app.res");
    std::fs::write(&rc_file, "1 24 \"app.manifest\"\n1 ICON \"app.ico\"\n").expect("write app.rc");
    let rc = find_rc().expect("rc.exe not found under Windows Kits (set RC env var)");
    let status = Command::new(&rc)
        .current_dir(&manifest_dir)
        .args([
            "/nologo",
            "/fo",
            res_file.to_str().unwrap(),
            rc_file.to_str().unwrap(),
        ])
        .status()
        .expect("run rc.exe");
    assert!(status.success(), "rc.exe failed");
    println!("cargo:rustc-link-arg={}", res_file.display());
}
