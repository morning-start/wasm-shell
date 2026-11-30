//! Here-documents.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn heredoc_feeds_stdin_and_expands() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists() {
        eprintln!("skipping: build cat first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-here-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let script = "cat <<EOF\nhello\nEOF\n";
    let output = registry.run_line(script, &[]).expect("plain");
    assert_eq!(output.stdout, b"hello\n".to_vec());

    let script = "X=world\ncat <<EOF\nhi $X\nEOF\n";
    let output = registry.run_line(script, &[]).expect("expand");
    assert_eq!(output.stdout, b"hi world\n".to_vec());

    let script = "cat <<'EOF'\nhi $X\nEOF\n";
    let output = registry.run_line(script, &[]).expect("quoted");
    assert_eq!(output.stdout, b"hi $X\n".to_vec());

    let script = "cat <<-EOF\n\tindented\n\tEOF\n";
    let output = registry.run_line(script, &[]).expect("tabs");
    assert_eq!(output.stdout, b"indented\n".to_vec());

    let script = "cat <<EOF\nhello\nEOF";
    let output = registry.run_line(script, &[]).expect("no final newline");
    assert_eq!(output.stdout, b"hello\n".to_vec());

    let _ = std::fs::remove_dir_all(&dir);
}
