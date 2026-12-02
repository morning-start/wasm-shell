//! MCP server: JSON-RPC over stdio, plan text output.

use std::path::PathBuf;

use shell_core::mcp::Server;
use shell_core::{Access, Mount, Sandbox, ToolPolicy};

fn server(root: &std::path::Path) -> Server {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists() {
        panic!("build modules/cat first");
    }
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    let policy = ToolPolicy::deny_all().allow("cat", sandbox);
    Server::new(engine, &modules, policy).expect("server")
}

#[test]
fn initialize_reports_capabilities() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-init-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let server = server(&dir);
    let reply = server
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
        .expect("reply");
    assert!(reply.contains("\"protocolVersion\""), "{reply}");
    assert!(reply.contains("\"tools\":{}"), "{reply}");
    assert!(reply.contains("wasm-shell"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notifications_get_no_reply() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-note-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let server = server(&dir);
    assert!(server
        .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tools_list_includes_cat() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-list-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let server = server(&dir);
    let reply = server
        .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
        .expect("reply");
    assert!(reply.contains("\"name\":\"cat\""), "{reply}");
    assert!(reply.contains("inputSchema"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tools_call_runs_the_module() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-call-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("a.txt"), "mcp-ok").expect("write");
    let server = server(&dir);
    let reply = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"cat","arguments":{"args":["a.txt"]}}}"#,
        )
        .expect("reply");
    assert!(reply.contains("\"isError\":false"), "{reply}");
    assert!(reply.contains("mcp-ok"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unapproved_tool_is_an_error_result() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-deny-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let server = server(&dir);
    let reply = server
        .handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"echo","arguments":{}}}"#,
        )
        .expect("reply");
    assert!(reply.contains("\"isError\":true"), "{reply}");
    assert!(reply.contains("not approved"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_method_and_bad_json_are_reported() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mcp-err-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let server = server(&dir);
    let reply = server
        .handle_line(r#"{"jsonrpc":"2.0","id":5,"method":"nope"}"#)
        .expect("reply");
    assert!(reply.contains("-32601"), "{reply}");

    let reply = server.handle_line("not json").expect("reply");
    assert!(reply.contains("-32700"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}
