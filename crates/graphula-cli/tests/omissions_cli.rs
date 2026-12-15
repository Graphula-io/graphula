use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use graphula_ir::{parse_json, JsonValue};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_graphula")
}

fn json_field<'a>(v: &'a JsonValue, key: &str) -> &'a JsonValue {
    match v {
        JsonValue::Object(m) => m
            .get(key)
            .unwrap_or_else(|| panic!("missing key '{}' in {:?}", key, v)),
        other => panic!("expected object for key '{}', got {:?}", key, other),
    }
}

fn write_sample_graph(dir: &std::path::Path) -> std::path::PathBuf {
    let graph_path = dir.join("omissions-policy.json");
    fs::write(
        &graph_path,
        r#"{
  "schema": "graphula/v1",
  "id": "omissions-policy",
  "title": "Omission Audit Policy",
  "circumstances": [
    {"name": "override", "values": ["none", "allowlist"], "default": "none"},
    {"name": "unused", "values": ["a", "b"], "default": "a"}
  ],
  "params": [
    {"name": "risk", "min": "0", "max": "100", "default": "40"},
    {"name": "dead", "min": "0", "max": "100", "default": "5"}
  ],
  "nodes": [
    {
      "id": "verdict",
      "expr": {
        "op": "first_match",
        "label": "verdict",
        "cases": [
          {"name": "allow", "cond": {"op": "circumstance_eq", "name": "override", "value": "allowlist"}, "then": {"op": "sym", "value": "benign"}},
          {"name": "alert", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "risk"}, "rhs": {"op": "const", "value": "70"}}, "then": {"op": "sym", "value": "block"}}
        ],
        "default": {"op": "sym", "value": "benign"}
      }
    }
  ]
}"#,
    )
    .unwrap();
    graph_path
}

#[test]
fn cli_omissions_json_text_and_fail_on_assumed_exit_codes() {
    let tmp = std::env::temp_dir().join(format!("graphula-omissions-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let graph_path = write_sample_graph(&tmp);
    let sensitive_jsonl = tmp.join("sensitive.jsonl");
    fs::write(
        &sensitive_jsonl,
        "{\"id\":\"r-default\",\"params\":{}}\n{\"id\":\"r-safe\",\"circumstances\":{\"override\":\"allowlist\"},\"params\":{}}\n",
    )
    .unwrap();

    // 1. Default exit 0 even when changes exist (unless --fail-on-assumed is set)
    let out = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            sensitive_jsonl.to_str().unwrap(),
            "--output",
            "verdict",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed = parse_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&parsed, "total_records"), &JsonValue::Int(2));
    assert_eq!(
        json_field(&parsed, "records_with_changes"),
        &JsonValue::Int(1)
    );
    assert_eq!(
        json_field(&parsed, "records_with_unproven"),
        &JsonValue::Int(0)
    );

    // 2. --fail-on-assumed returns exit 2 when changes exist
    let fail_out = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            sensitive_jsonl.to_str().unwrap(),
            "--fail-on-assumed",
        ])
        .output()
        .unwrap();
    assert_eq!(fail_out.status.code(), Some(2));
    let human = String::from_utf8(fail_out.stdout).unwrap();
    assert!(human.contains("Omission Audit: omissions-policy"));
    assert!(human.contains("CHANGE risk"));
    assert!(human.contains("SAFE (single-input invariant):"));

    // 3. Safe-only corpus passes --fail-on-assumed with exit 0
    let safe_jsonl = tmp.join("safe.jsonl");
    fs::write(
        &safe_jsonl,
        "{\"id\":\"r-pruned\",\"circumstances\":{\"override\":\"allowlist\"},\"params\":{}}\n",
    )
    .unwrap();
    let ok_out = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            safe_jsonl.to_str().unwrap(),
            "--fail-on-assumed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(ok_out.status.code(), Some(0));

    // 4. --absent-only skips explicit equals-default inputs and passes via stdin `-`
    let mut child = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            "-",
            "--absent-only",
            "--fail-on-assumed",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            b"{\"id\":\"r-explicit\",\"circumstances\":{\"override\":\"none\",\"unused\":\"b\"},\"params\":{\"risk\":\"85\",\"dead\":\"10\"}}\n",
        )
        .unwrap();
    let stdin_out = child.wait_with_output().unwrap();
    assert_eq!(
        stdin_out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&stdin_out.stderr)
    );
    let parsed_stdin = parse_json(&String::from_utf8(stdin_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&parsed_stdin, "absent_only"),
        &JsonValue::Bool(true)
    );
    assert_eq!(
        json_field(&parsed_stdin, "records_with_changes"),
        &JsonValue::Int(0)
    );

    // 5. Unbounded param fails closed under --fail-on-assumed with exit 2
    let unbounded_path = tmp.join("unbounded.json");
    fs::write(
        &unbounded_path,
        r#"{
  "schema": "graphula/v1",
  "id": "unbounded",
  "title": "Unbounded",
  "params": [{"name": "u", "default": "0"}],
  "nodes": [{"id": "out", "expr": {"op": "const", "value": "1"}}]
}"#,
    )
    .unwrap();
    let unb_jsonl = tmp.join("unb.jsonl");
    fs::write(&unb_jsonl, "{\"id\":\"r1\",\"params\":{}}\n").unwrap();
    let unb_out = Command::new(bin())
        .args([
            "omissions",
            unbounded_path.to_str().unwrap(),
            "--input",
            unb_jsonl.to_str().unwrap(),
            "--fail-on-assumed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(unb_out.status.code(), Some(2));
    let unb_json = parse_json(&String::from_utf8(unb_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&unb_json, "records_with_unproven"),
        &JsonValue::Int(1)
    );

    // 6. --strict-missing preserves strict_missing=true even on an empty corpus
    let mut empty_child = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            "-",
            "--strict-missing",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(empty_child.stdin.take());
    let empty_out = empty_child.wait_with_output().unwrap();
    assert_eq!(empty_out.status.code(), Some(0));
    let empty_json = parse_json(&String::from_utf8(empty_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&empty_json, "strict_missing"),
        &JsonValue::Bool(true)
    );

    // 7. --strict-missing on a record treats omitted inputs as unresolved
    let strict_out = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            sensitive_jsonl.to_str().unwrap(),
            "--strict-missing",
            "--fail-on-assumed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(strict_out.status.code(), Some(2));
    let strict_json = parse_json(&String::from_utf8(strict_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&strict_json, "strict_missing"),
        &JsonValue::Bool(true)
    );

    // 8. BrokenPipe on stdout preserves exit code 2 for --fail-on-assumed without panicking
    #[cfg(unix)]
    {
        let mut child = Command::new(bin())
            .args([
                "omissions",
                graph_path.to_str().unwrap(),
                "--input",
                sensitive_jsonl.to_str().unwrap(),
                "--fail-on-assumed",
                "--json",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let bp_out = child.wait_with_output().unwrap();
        assert_eq!(bp_out.status.code(), Some(2));
        assert!(
            bp_out.stderr.is_empty(),
            "unexpected stderr on BrokenPipe: {}",
            String::from_utf8_lossy(&bp_out.stderr)
        );
    }

    // 9. Negative checks: invalid flag, missing --input, and float literal fail closed with exit 1
    let bad_flag = Command::new(bin())
        .args([
            "omissions",
            graph_path.to_str().unwrap(),
            "--input",
            sensitive_jsonl.to_str().unwrap(),
            "--bogus",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_flag.status.code(), Some(1));

    let missing_input = Command::new(bin())
        .args(["omissions", graph_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(missing_input.status.code(), Some(1));

    let mut float_child = Command::new(bin())
        .args(["omissions", graph_path.to_str().unwrap(), "--input", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    float_child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"{\"id\":\"r-float\",\"params\":{\"risk\":40.5}}\n")
        .unwrap();
    let float_out = float_child.wait_with_output().unwrap();
    assert_eq!(float_out.status.code(), Some(1));

    let _ = fs::remove_dir_all(&tmp);
}
