//! case ... in ... esac.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Session, Vars};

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
fn case_matches_literal_and_glob_patterns() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-case-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session(
            "case a in a) echo one;; b) echo two;; esac",
            &[],
            &mut session,
        )
        .expect("literal");
    assert_eq!(output.stdout, b"one\n".to_vec());

    let output = registry
        .run_line_in_session(
            "case file.txt in *.txt) echo text;; *) echo other;; esac",
            &[],
            &mut session,
        )
        .expect("glob");
    assert_eq!(output.stdout, b"text\n".to_vec());

    let output = registry
        .run_line_in_session(
            "case nope in *.txt) echo text;; a) echo a;; esac; echo $?",
            &[],
            &mut session,
        )
        .expect("none");
    assert_eq!(output.stdout, b"0\n".to_vec());

    let output = registry
        .run_line_in_session(
            "case \"a b\" in \"a b\") echo quoted;; esac",
            &[],
            &mut session,
        )
        .expect("quoted");
    assert_eq!(output.stdout, b"quoted\n".to_vec());

    let _ = std::fs::remove_dir_all(&dir);
}
