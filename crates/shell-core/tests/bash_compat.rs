//! Bash compatibility: arithmetic expansion and [[ ]] lowering.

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
fn arithmetic_expansion() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-arith-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let output = registry.run_line("echo $((1 + 2 * 3))", &[]).expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "7\n");

    let output = registry
        .run_line("X=5; echo $((X * 2 + 1))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "11\n");

    let output = registry
        .run_line("echo $(((1 + 2) * 3))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "9\n");

    let output = registry
        .run_line("echo $((6 & 3)) $((5 | 2)) $((5 ^ 1)) $((1 << 4))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "2 7 4 16\n");

    let output = registry.run_line("echo $((2 ** 10))", &[]).expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1024\n");

    let output = registry
        .run_line("echo $((2 ** 3 ** 2))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "512\n");

    let output = registry
        .run_line("echo $((2 < 3)) $((3 >= 3)) $((2 == 2)) $((3 != 3))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1 1 1 0\n");

    let output = registry
        .run_line("echo $((1 && 0)) $((1 || 0))", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "0 1\n");

    let output = registry.run_line("echo $((!0)) $((!5))", &[]).expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1 0\n");

    let output = registry
        .run_line("echo $((0 && 1/0)) $((1 || 1/0))", &[])
        .expect("short circuit");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "0 1\n");

    let output = registry
        .run_line(
            "((1 + 1)) && echo true-ok; ((0)) || echo false-ok; echo $((2 + 2))",
            &[],
        )
        .expect("run");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "true-ok\nfalse-ok\n4\n"
    );

    let output = registry.run_line("set -o", &[]).expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pipefail off"), "{stdout}");
    assert!(stdout.contains("errexit off"), "{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn double_bracket_conditions() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-cond-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("exists.txt"), "x").expect("write");
    let registry = registry(&dir);

    let output = registry
        .run_line(
            "X=1; [[ -v X ]] && echo set-ok; [[ -v NOPE ]] || echo unset-ok",
            &[],
        )
        .expect("run");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "set-ok\nunset-ok\n"
    );

    let output = registry
        .run_line("[[ foo == foo ]] && echo str-ok", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "str-ok\n");

    let output = registry
        .run_line("[[ -f exists.txt ]] && echo file-ok", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "file-ok\n");

    let output = registry
        .run_line("if [[ 2 -gt 1 ]]; then echo if-ok; fi", &[])
        .expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "if-ok\n");

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn random_and_seconds_are_dynamic() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-dyn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = shell_core::Session::new(&shell_core::Vars::default());

    let output = registry
        .run_line_in_session("echo $RANDOM $RANDOM", &[], &mut session)
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let values: Vec<&str> = stdout.split_whitespace().collect();
    assert_eq!(values.len(), 2, "{stdout}");
    for value in &values {
        let number: u32 = value.parse().expect("numeric RANDOM");
        assert!(number < 32768, "{value}");
    }

    let output = registry
        .run_line_in_session("echo $SECONDS", &[], &mut session)
        .expect("run");
    let seconds: u32 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("numeric SECONDS");
    assert!(seconds < 5, "{seconds}");

    let _ = std::fs::remove_dir_all(&dir);
}
