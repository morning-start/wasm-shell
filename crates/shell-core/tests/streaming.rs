//! CLI streaming path: native output redirects are written directly.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Session, Vars};

#[cfg(windows)]
#[test]
fn streamed_native_redirect_writes_file() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadWrite,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox)
        .expect("registry")
        .allow_native(true);
    let mut session = Session::new(&Vars::default());

    let code = registry
        .run_line_streaming("cmd /C echo streamed > out.txt", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(dir.join("out.txt")).expect("out.txt");
    assert!(text.contains("streamed"), "{text}");

    let code = registry
        .run_line_streaming("cmd /C echo hi 2> err.txt", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);
    assert!(dir.join("err.txt").exists());

    let code = registry
        .run_line_streaming("cmd /C echo both > both.txt 2>&1", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(dir.join("both.txt")).expect("both.txt");
    assert!(text.contains("both"), "{text}");

    let code = registry
        .run_line_streaming("cmd /C echo rev 2>&1 > rev.txt", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(dir.join("rev.txt")).expect("rev.txt");
    assert!(text.contains("rev"), "{text}");

    let code = registry
        .run_line_streaming("cmd /C echo all &> all.txt", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(dir.join("all.txt")).expect("all.txt");
    assert!(text.contains("all"), "{text}");

    std::fs::write(dir.join("input.txt"), "hi\nbye\n").expect("input");
    let code = registry
        .run_line_streaming(
            "cmd /C findstr hi < input.txt > filtered.txt",
            &[],
            &mut session,
        )
        .expect("run");
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(dir.join("filtered.txt")).expect("filtered");
    assert!(text.contains("hi"), "{text}");
    assert!(!text.contains("bye"), "{text}");

    let code = registry
        .run_line_streaming("cmd /C findstr hi < input.txt", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);

    let code = registry
        .run_line_streaming("echo hello | cmd /C findstr hello", &[], &mut session)
        .expect("run");
    assert_eq!(code, 0);

    let _ = std::fs::remove_dir_all(&dir);
}
