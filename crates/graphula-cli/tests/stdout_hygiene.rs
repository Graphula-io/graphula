//! Broken-pipe stdout handling for the `graphula` CLI.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .to_str()
        .expect("fixture path UTF-8")
        .to_string()
}

fn assert_broken_pipe_exits_cleanly(args: &[&str]) {
    let (reader, writer) = std::io::pipe().expect("create pipe");
    drop(reader);

    let mut child = Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args(args)
        .stdout(Stdio::from(writer))
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn graphula");

    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr piped")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    let status = child.wait().expect("wait graphula");

    assert_eq!(
        status.code(),
        Some(0),
        "expected clean exit 0 on broken pipe for {:?}, got {:?} with stderr: {}",
        args,
        status,
        stderr
    );
    assert!(
        stderr.is_empty(),
        "expected empty stderr on broken pipe for {:?}, got: {}",
        args,
        stderr
    );
}

#[test]
fn atlas_json_to_closed_stdout_pipe_exits_cleanly_without_panicking() {
    let tax = fixture("us-tax-2024.json");
    assert_broken_pipe_exits_cleanly(&[
        "atlas",
        &tax,
        "--axis",
        "salary",
        "--min",
        "0",
        "--max",
        "400000",
        "--circumstance",
        "filing_status=single",
        "--param",
        "pretax_401k=0",
        "--json",
    ]);
}

#[test]
fn version_to_closed_stdout_pipe_exits_cleanly_without_panicking() {
    assert_broken_pipe_exits_cleanly(&["version", "--json"]);
}

#[test]
fn export_html_to_closed_stdout_pipe_exits_cleanly_without_panicking() {
    let tax = fixture("us-tax-2024.json");
    assert_broken_pipe_exits_cleanly(&[
        "export-html",
        &tax,
        "--axis",
        "salary",
        "--min",
        "0",
        "--max",
        "400000",
        "--circumstance",
        "filing_status=single",
        "--param",
        "pretax_401k=0",
    ]);
}
