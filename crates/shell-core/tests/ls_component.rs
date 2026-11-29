//! End-to-end checks for the `ls` module and the read-only preopen.
//!
//! Requires `modules/ls/ls.component.wasm`; tests skip when it is absent.

use std::fs;
use std::path::{Path, PathBuf};

fn ls_component() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/ls/ls.component.wasm")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run_ls(root: &Path, args: &[&str]) -> shell_core::CommandOutput {
    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(root);
    let argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    shell_core::run(&engine, &ls_component(), &argv, &[], &sandbox).expect("exec")
}

fn fixture(tag: &str) -> PathBuf {
    let dir = temp_dir(tag);
    fs::write(dir.join("b.txt"), b"b").expect("write");
    fs::write(dir.join("a.txt"), b"a").expect("write");
    fs::write(dir.join(".hidden"), b"h").expect("write");
    fs::create_dir(dir.join("sub")).expect("mkdir");
    fs::write(dir.join("sub/z.txt"), b"z").expect("write");
    dir
}

#[test]
fn ls_lists_sorted_and_hides_dotfiles() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-sorted");
    let output = run_ls(&dir, &[]);
    assert_eq!(output.stdout, b"a.txt\nb.txt\nsub\n".to_vec());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_a_includes_dot_entries_like_bash() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-all");
    let output = run_ls(&dir, &["-a"]);
    assert_eq!(
        output.stdout,
        b".\n..\n.hidden\na.txt\nb.txt\nsub\n".to_vec()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_almost_all_keeps_dotfiles_without_dot_entries() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-almost");
    let output = run_ls(&dir, &["-A"]);
    assert_eq!(output.stdout, b".hidden\na.txt\nb.txt\nsub\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_subdirectory_and_multiple_operands() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-operands");
    let output = run_ls(&dir, &["sub"]);
    assert_eq!(output.stdout, b"z.txt\n".to_vec());

    // bash prints file operands first, then a blank line and a header per dir.
    let output = run_ls(&dir, &["sub", "a.txt"]);
    assert_eq!(output.stdout, b"a.txt\n\nsub:\nz.txt\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_a_file_prints_its_name() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-file");
    let output = run_ls(&dir, &["a.txt"]);
    assert_eq!(output.stdout, b"a.txt\n".to_vec());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_missing_path_is_exit_2() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-missing");
    let output = run_ls(&dir, &["no-such"]);
    assert_eq!(output.exit_code, 2);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such file or directory"), "{stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_cannot_escape_the_preopen() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let root = temp_dir("ls-escape");
    let inner = root.join("inner");
    fs::create_dir_all(&inner).expect("inner");
    let output = run_ls(&inner, &[".."]);
    assert_eq!(output.exit_code, 2);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("permission denied"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ls_invalid_option_is_exit_2() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = fixture("ls-badopt");
    let output = run_ls(&dir, &["-z"]);
    assert_eq!(output.exit_code, 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_empty_directory_has_no_output() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = temp_dir("ls-empty");
    let output = run_ls(&dir, &[]);
    assert!(output.stdout.is_empty());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ls_lists_unicode_and_space_names() {
    if !ls_component().exists() {
        eprintln!("skipping: build modules/ls first");
        return;
    }
    let dir = temp_dir("ls-unicode");
    fs::write(dir.join("带 空格.txt"), b"x").expect("write");
    fs::write(dir.join("README.md"), b"y").expect("write");
    let output = run_ls(&dir, &[]);
    assert_eq!(
        output.stdout,
        "README.md\n带 空格.txt\n".as_bytes().to_vec(),
        "exit={} stderr={}",
        output.exit_code,
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}
