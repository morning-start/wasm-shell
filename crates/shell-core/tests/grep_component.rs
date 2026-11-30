//! End-to-end checks for `grep` over the read-only preopen.

use std::fs;
use std::path::{Path, PathBuf};

fn grep_component() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/grep/grep.component.wasm")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run_grep(root: &Path, args: &[&str], stdin: &[u8]) -> shell_core::CommandOutput {
    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(root);
    let argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    shell_core::run(&engine, &grep_component(), &argv, stdin, &sandbox).expect("exec")
}

fn fixture(tag: &str) -> PathBuf {
    let dir = temp_dir(tag);
    fs::write(dir.join("a.txt"), b"alpha\nbeta\nALPHA\n").expect("write");
    fs::write(dir.join("b.txt"), b"gamma\nalpha\n").expect("write");
    dir
}

#[test]
fn grep_matches_a_single_file() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-basic");
    let output = run_grep(&dir, &["alpha", "a.txt"], &[]);
    assert_eq!(output.stdout, b"alpha\n".to_vec());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_n_prefixes_line_numbers() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-n");
    let output = run_grep(&dir, &["-n", "alpha", "a.txt"], &[]);
    assert_eq!(output.stdout, b"1:alpha\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_multiple_files_prefix_names() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-multi");
    let output = run_grep(&dir, &["alpha", "a.txt", "b.txt"], &[]);
    assert_eq!(output.stdout, b"a.txt:alpha\nb.txt:alpha\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_case_insensitive_from_stdin() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-stdin");
    let output = run_grep(&dir, &["-i", "HELLO"], b"hello\nworld\n");
    assert_eq!(output.stdout, b"hello\n".to_vec());
    assert_eq!(output.exit_code, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_v_inverts_and_c_counts() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-vc");
    let output = run_grep(&dir, &["-v", "alpha", "a.txt"], &[]);
    assert_eq!(output.stdout, b"beta\nALPHA\n".to_vec());

    let output = run_grep(&dir, &["-c", "alpha", "a.txt"], &[]);
    assert_eq!(output.stdout, b"1\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_l_lists_files() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-l");
    let output = run_grep(&dir, &["-l", "alpha", "a.txt", "b.txt"], &[]);
    assert_eq!(output.stdout, b"a.txt\nb.txt\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_fixed_and_case_insensitive() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-fixed");
    let output = run_grep(&dir, &["-F", "ALPHA", "a.txt"], &[]);
    assert_eq!(output.stdout, b"ALPHA\n".to_vec());

    let output = run_grep(&dir, &["-iF", "alpha", "a.txt"], &[]);
    assert_eq!(output.stdout, b"alpha\nALPHA\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_no_match_is_exit_1() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-nomatch");
    let output = run_grep(&dir, &["zzzz", "a.txt"], &[]);
    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_missing_file_is_exit_2() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-missing");
    let output = run_grep(&dir, &["alpha", "no-such.txt"], &[]);
    assert_eq!(output.exit_code, 2);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such file or directory"), "{stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_invalid_regex_and_missing_pattern_are_exit_2() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let dir = fixture("grep-invalid");
    assert_eq!(run_grep(&dir, &["(", "a.txt"], &[]).exit_code, 2);
    assert_eq!(run_grep(&dir, &[], &[]).exit_code, 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn grep_cannot_escape_the_preopen() {
    if !grep_component().exists() {
        eprintln!("skipping: build modules/grep first");
        return;
    }
    let root = temp_dir("grep-escape");
    let inner = root.join("inner");
    fs::create_dir_all(&inner).expect("inner");
    fs::write(root.join("outside.txt"), b"secret\n").expect("write");

    let output = run_grep(&inner, &["secret", "../outside.txt"], &[]);
    assert_eq!(output.exit_code, 2);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("permission denied"), "{stderr}");
    let _ = fs::remove_dir_all(&root);
}
