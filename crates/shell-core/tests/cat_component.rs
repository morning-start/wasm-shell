//! End-to-end checks of the host <-> MoonBit contract and the WASI preopen.
//!
//! Requires `modules/cat/cat.component.wasm`; build it with
//! `scripts/build-module.ps1 cat` (or `.sh`). Tests skip when the component
//! is absent so `cargo test` works on a fresh checkout.

use std::fs;
use std::path::PathBuf;

fn cat_component() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/cat/cat.component.wasm")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn cat_reads_a_file_through_the_preopen() {
    let component = cat_component();
    if !component.exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let dir = temp_dir("cat-read");
    fs::write(dir.join("hello.txt"), b"hello from wasm\n").expect("write");

    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(&dir);
    let output = shell_core::run(
        &engine,
        &component,
        &["hello.txt".to_string()],
        &[],
        &sandbox,
    )
    .expect("exec");

    assert_eq!(output.exit_code, 0);
    assert_eq!(output.stdout, b"hello from wasm\n".to_vec());
    assert!(output.stderr.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cat_reads_binary_files_byte_for_byte() {
    let component = cat_component();
    if !component.exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let dir = temp_dir("cat-binary");
    let payload = [0u8, 255, 1, 0, 10];
    fs::write(dir.join("blob.bin"), payload).expect("write");

    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(&dir);
    let output = shell_core::run(
        &engine,
        &component,
        &["blob.bin".to_string()],
        &[],
        &sandbox,
    )
    .expect("exec");

    assert_eq!(output.stdout, payload.to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cat_missing_file_is_exit_1_with_message() {
    let component = cat_component();
    if !component.exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let dir = temp_dir("cat-missing");
    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(&dir);
    let output = shell_core::run(
        &engine,
        &component,
        &["no-such.txt".to_string()],
        &[],
        &sandbox,
    )
    .expect("exec");

    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such file or directory"), "{stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cat_cannot_escape_the_preopen() {
    let component = cat_component();
    if !component.exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let root = temp_dir("cat-escape");
    let inner = root.join("inner");
    fs::create_dir_all(&inner).expect("inner");
    fs::write(root.join("outside.txt"), b"secret").expect("write");

    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(&inner);
    let output = shell_core::run(
        &engine,
        &component,
        &["../outside.txt".to_string()],
        &[],
        &sandbox,
    )
    .expect("exec");

    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("permission denied"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cat_passes_binary_stdin_through() {
    let component = cat_component();
    if !component.exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let dir = temp_dir("cat-stdin");
    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(&dir);
    let stdin = [0u8, 255, 1, 0];
    let output = shell_core::run(&engine, &component, &[], &stdin, &sandbox).expect("exec");

    assert_eq!(output.stdout, stdin.to_vec());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}
