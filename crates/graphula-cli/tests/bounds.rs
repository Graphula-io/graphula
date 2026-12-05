//! Parse-time bounds on `probe --max-depth`.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args(args)
        .output()
        .expect("spawn graphula")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn probe_max_depth_above_ceiling_is_rejected() {
    let o = run(&[
        "probe",
        "--oracle",
        "x",
        "--rule",
        "r",
        "--axis",
        "a",
        "--min",
        "0",
        "--max",
        "1",
        "--max-depth",
        "17",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("--max-depth 17 exceeds the maximum of 16"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn probe_max_depth_at_ceiling_passes_the_bound_check() {
    let o = run(&[
        "probe",
        "--oracle",
        "x",
        "--rule",
        "r",
        "--axis",
        "a",
        "--min",
        "0",
        "--max",
        "1",
        "--max-depth",
        "16",
    ]);
    assert!(
        !stderr(&o).contains("exceeds the maximum"),
        "{}",
        stderr(&o)
    );
}
