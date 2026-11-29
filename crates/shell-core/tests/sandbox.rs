//! Sandbox root validation: fail before any module runs.

use std::fs;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn sandbox_root_is_canonicalized() {
    let dir = temp_dir("sandbox-ok");
    let sandbox = shell_core::Sandbox::validated(&dir).expect("valid root");
    assert!(sandbox.root.is_absolute());
    assert_eq!(sandbox.root, dir.canonicalize().unwrap());
    assert!(sandbox.read_only);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sandbox_root_must_be_a_directory() {
    let dir = temp_dir("sandbox-file");
    let file = dir.join("not-a-dir");
    fs::write(&file, b"x").expect("write");

    assert!(shell_core::Sandbox::validated(&file).is_err());
    assert!(shell_core::Sandbox::validated(dir.join("missing")).is_err());
    let _ = fs::remove_dir_all(&dir);
}
