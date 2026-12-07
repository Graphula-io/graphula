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

#[test]
fn version_rejects_unknown_flags_and_positional_arguments() {
    let flag = Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args(["version", "--bogus"])
        .output()
        .expect("spawn graphula");
    assert_eq!(flag.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&flag.stderr).contains("unknown flag '--bogus'"),
        "{}",
        String::from_utf8_lossy(&flag.stderr)
    );

    let pos = Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args(["version", "extra"])
        .output()
        .expect("spawn graphula");
    assert_eq!(pos.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&pos.stderr).contains("unexpected positional argument 'extra'"),
        "{}",
        String::from_utf8_lossy(&pos.stderr)
    );
}

#[test]
fn infeasible_optimize_to_closed_stdout_pipe_preserves_exit_code_2() {
    let (reader, writer) = std::io::pipe().expect("create pipe");
    drop(reader);

    let tax = fixture("us-tax-2024.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args([
            "optimize",
            &tax,
            "--axis",
            "pretax_401k",
            "--min",
            "0",
            "--max",
            "23000",
            "--minimize",
            "total_tax",
            "--where",
            "net_cash>=100000",
            "--circumstance",
            "filing_status=single",
            "--circumstance",
            "qualifying_children=0",
            "--param",
            "salary=42000",
            "--json",
        ])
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
        Some(2),
        "expected exit 2 preserved on broken pipe, got {:?} with stderr: {}",
        status,
        stderr
    );
    assert!(
        stderr.is_empty(),
        "expected empty stderr on broken pipe, got: {}",
        stderr
    );
}
