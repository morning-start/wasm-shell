//! printf builtin.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry() -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let dir = std::env::temp_dir().join(format!("wasm-shell-printf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir,
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn formats_common_conversions() {
    let registry = registry();
    let cases = [
        ("printf 'hello %s\\n' world", "hello world\n"),
        ("printf '%s=%d\\n' x 42", "x=42\n"),
        ("printf 'a\\tb\\n'", "a\tb\n"),
        ("printf '%x\\n' 255", "ff\n"),
        ("printf '%s ' a b", "a b "),
        ("printf '%5s|%-5s|%.2s\\n' ab cd efgh", "   ab|cd   |ef\n"),
        ("printf '%.2f|%8.1f\\n' 3.14159 2.5", "3.14|     2.5\n"),
        (
            "printf -v X '%s-%d\\n' a 2; printf '[%s]' \"$X\"",
            "[a-2\n]",
        ),
        ("printf '%q|%q\\n' hello 'a b'", "hello|'a b'\n"),
    ];
    for (line, expected) in cases {
        let output = registry.run_line(line, &[]).expect("run");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{line}");
    }
}
