//! Redirection and write-permission behavior.

use std::fs;
use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn registry(root: &std::path::Path, access: Access, extra: Vec<Mount>) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let mut mounts = vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access,
    }];
    mounts.extend(extra);
    let sandbox = Sandbox::new(mounts).expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn redirects_stdout_to_file_and_appends() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists()
        || !modules.join("cat/cat.component.wasm").exists()
    {
        eprintln!("skipping: build echo and cat first");
        return;
    }

    let dir = temp_dir("redirect-write");
    let registry = registry(&dir, Access::ReadWrite, Vec::new());

    let output = registry.run_line("echo hi > out.txt", &[]).expect("run");
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(dir.join("out.txt")).unwrap(), b"hi\n");

    registry.run_line("echo more >> out.txt", &[]).expect("run");
    assert_eq!(fs::read(dir.join("out.txt")).unwrap(), b"hi\nmore\n");

    let output = registry.run_line("cat out.txt", &[]).expect("cat");
    assert_eq!(output.stdout, b"hi\nmore\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn input_redirection_feeds_stdin() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists() {
        eprintln!("skipping: build cat first");
        return;
    }

    let dir = temp_dir("redirect-read");
    fs::write(dir.join("in.txt"), b"line1\nline2\n").expect("write");
    let registry = registry(&dir, Access::ReadOnly, Vec::new());

    let output = registry.run_line("cat < in.txt", &[]).expect("run");
    assert_eq!(output.stdout, b"line1\nline2\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stderr_redirect_and_merge() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("grep/grep.component.wasm").exists() {
        eprintln!("skipping: build grep first");
        return;
    }

    let dir = temp_dir("redirect-stderr");
    let registry = registry(&dir, Access::ReadWrite, Vec::new());

    let output = registry
        .run_line("grep x no-such 2> err.txt", &[])
        .expect("run");
    assert_eq!(output.exit_code, 2);
    let text = fs::read_to_string(dir.join("err.txt")).unwrap();
    assert!(text.contains("no such file or directory"), "{text}");

    let output = registry.run_line("grep x no-such 2>&1", &[]).expect("run");
    assert_eq!(output.exit_code, 2);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("no such file or directory"), "{text}");
    assert!(output.stderr.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_null_discards_and_reads_empty() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists()
        || !modules.join("cat/cat.component.wasm").exists()
    {
        eprintln!("skipping: build echo and cat first");
        return;
    }
    let dir = temp_dir("redirect-null");
    let registry = registry(&dir, Access::ReadOnly, Vec::new());

    let output = registry
        .run_line("echo hi > /dev/null", &[])
        .expect("write /dev/null");
    assert!(output.stdout.is_empty());
    assert_eq!(output.exit_code, 0);

    let output = registry
        .run_line("cat < /dev/null", &[])
        .expect("read /dev/null");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dup_order_matches_bash() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("grep/grep.component.wasm").exists()
        || !modules.join("echo/echo.component.wasm").exists()
    {
        eprintln!("skipping: build grep and echo first");
        return;
    }

    let dir = temp_dir("redirect-order");
    fs::write(dir.join("has.txt"), b"x line\n").expect("write");
    let registry = registry(&dir, Access::ReadWrite, Vec::new());

    let output = registry
        .run_line("grep x has.txt missing 2>&1 > out.txt", &[])
        .expect("run");
    assert_eq!(output.exit_code, 2);
    let file = fs::read_to_string(dir.join("out.txt")).unwrap();
    assert!(file.contains("x line"), "{file}");
    assert!(!file.contains("no such file"), "{file}");
    let stderr_seen_as_stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stderr_seen_as_stdout.contains("no such file"),
        "{stderr_seen_as_stdout}"
    );

    let output = registry
        .run_line("grep x has.txt missing > both.txt 2>&1", &[])
        .expect("run");
    assert_eq!(output.exit_code, 2);
    assert!(output.stdout.is_empty());
    let both = fs::read_to_string(dir.join("both.txt")).unwrap();
    assert!(both.contains("x line"), "{both}");
    assert!(both.contains("no such file"), "{both}");

    let output = registry.run_line("echo hi 1>&2", &[]).expect("run");
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"hi\n".to_vec());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_requires_a_writable_mount() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }

    let dir = temp_dir("redirect-ro");
    let out = temp_dir("redirect-rw-out");
    let registry = registry(
        &dir,
        Access::ReadOnly,
        vec![Mount {
            host: out.clone(),
            guest: "/out".to_string(),
            access: Access::ReadWrite,
        }],
    );

    let err = registry.run_line("echo hi > blocked.txt", &[]).unwrap_err();
    assert_eq!(err.exit_code(), 1);
    assert!(!dir.join("blocked.txt").exists());

    registry
        .run_line("echo hi > /out/ok.txt", &[])
        .expect("rw mount");
    assert_eq!(fs::read(out.join("ok.txt")).unwrap(), b"hi\n");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&out);
}
