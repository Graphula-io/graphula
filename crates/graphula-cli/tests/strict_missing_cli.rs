use std::fs;
use std::process::Command;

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

#[test]
fn cli_eval_atlas_batch_explain_report_defaulted_and_support_strict_missing() {
    let tmp = std::env::temp_dir().join(format!("graphula-strict-missing-{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let graph_path = tmp.join("absent-vs-default.json");
    fs::write(
        &graph_path,
        r#"{
  "schema": "graphula/v1",
  "id": "absent-vs-default",
  "title": "Absent fact with a declared default",
  "params": [
    { "name": "x", "min": "0", "max": "10", "default": "0" },
    { "name": "a", "min": "0", "max": "10", "default": "2" }
  ],
  "circumstances": [
    { "name": "mode", "values": ["none", "active"], "default": "none" }
  ],
  "nodes": [
    {
      "id": "y",
      "expr": {
        "op": "when",
        "cond": { "op": "circumstance_eq", "name": "mode", "value": "active" },
        "then": { "op": "const", "value": "99" },
        "else": {
          "op": "add",
          "lhs": { "op": "param", "name": "x" },
          "rhs": { "op": "const", "value": "1" }
        }
      }
    }
  ]
}"#,
    )
    .unwrap();

    // 1. Default eval with omitted inputs reports defaulted=["a", "mode", "x"] and determined y=1.
    let out = Command::new(bin())
        .args(["eval", graph_path.to_str().unwrap(), "-o", "y", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j = parse_json(std::str::from_utf8(&out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(json_field(&j, "outputs"), "y"), "value"),
        &JsonValue::Str("1".to_string())
    );
    assert_eq!(
        json_field(&j, "defaulted"),
        &JsonValue::Array(vec![
            JsonValue::Str("a".to_string()),
            JsonValue::Str("mode".to_string()),
            JsonValue::Str("x".to_string()),
        ])
    );

    // 2. Explicit literal --circumstance mode=none is treated as declared value "none", not missing.
    let out_none = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "mode=none",
            "-p",
            "x=0",
            "-p",
            "a=2",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_none.status.success());
    let j_none = parse_json(std::str::from_utf8(&out_none.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&j_none, "defaulted"), &JsonValue::Array(vec![]));
    assert_eq!(
        json_field(json_field(&j_none, "circumstances"), "mode"),
        &JsonValue::Str("none".to_string())
    );
    assert_eq!(
        json_field(json_field(json_field(&j_none, "outputs"), "y"), "value"),
        &JsonValue::Str("1".to_string())
    );

    // 3. Explicit --circumstance mode=missing yields unresolved(mode) and null in circumstances JSON.
    let out_miss = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "mode=missing",
            "-p",
            "x=0",
            "-p",
            "a=2",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_miss.status.success());
    let j_miss = parse_json(std::str::from_utf8(&out_miss.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&j_miss, "defaulted"), &JsonValue::Array(vec![]));
    assert_eq!(
        json_field(json_field(&j_miss, "circumstances"), "mode"),
        &JsonValue::Null
    );
    assert_eq!(
        json_field(json_field(json_field(&j_miss, "outputs"), "y"), "missing"),
        &JsonValue::Str("mode".to_string())
    );

    // 4. --strict-missing resolves omitted inputs to unresolved and keeps defaulted empty.
    let out_strict = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "mode=none",
            "--strict-missing",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_strict.status.success());
    let j_strict = parse_json(std::str::from_utf8(&out_strict.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&j_strict, "defaulted"),
        &JsonValue::Array(vec![])
    );
    assert_eq!(
        json_field(json_field(json_field(&j_strict, "outputs"), "y"), "missing"),
        &JsonValue::Str("x".to_string())
    );

    // 5. Text output on explain surfaces defaulted inputs clearly.
    let out_exp = Command::new(bin())
        .args(["explain", graph_path.to_str().unwrap(), "-o", "y"])
        .output()
        .unwrap();
    assert!(out_exp.status.success());
    let exp_txt = String::from_utf8(out_exp.stdout).unwrap();
    assert!(
        exp_txt.contains("Defaulted inputs") && exp_txt.contains("mode") && exp_txt.contains("x"),
        "expected Defaulted inputs note, got:\n{}",
        exp_txt
    );

    // 6. Batch JSON reports defaulted per item + defaulted_records and honors --strict-missing.
    let batch_path = tmp.join("batch.jsonl");
    fs::write(
        &batch_path,
        concat!(
            r#"{"id":"b1","circumstances":{},"params":{}}"#,
            "\n",
            r#"{"id":"b2","circumstances":{"mode":"none"},"params":{"x":"4","a":"2"}}"#,
            "\n"
        ),
    )
    .unwrap();
    let out_b = Command::new(bin())
        .args([
            "batch",
            graph_path.to_str().unwrap(),
            "--input",
            batch_path.to_str().unwrap(),
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_b.status.success());
    let jb = parse_json(std::str::from_utf8(&out_b.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&jb, "defaulted_records"), &JsonValue::Int(1));

    let out_bs = Command::new(bin())
        .args([
            "batch",
            graph_path.to_str().unwrap(),
            "--input",
            batch_path.to_str().unwrap(),
            "--strict-missing",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_bs.status.success());
    let jbs = parse_json(std::str::from_utf8(&out_bs.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&jbs, "defaulted_records"), &JsonValue::Int(0));

    // 7. Atlas --strict-missing sweeps x cleanly while keeping omitted non-swept inputs unresolved.
    let out_atlas = Command::new(bin())
        .args([
            "atlas",
            graph_path.to_str().unwrap(),
            "--axis",
            "x",
            "--strict-missing",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out_atlas.status.success());
    let ja = parse_json(std::str::from_utf8(&out_atlas.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&ja, "defaulted"), &JsonValue::Array(vec![]));
    assert_eq!(
        json_field(json_field(&ja, "circumstances"), "mode"),
        &JsonValue::Null
    );

    // 8. Duplicate --circumstance flags obey last-flag-wins across concrete and missing values.
    let dup_to_miss = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "mode=active",
            "-c",
            "mode=missing",
            "-p",
            "x=0",
            "-p",
            "a=2",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(dup_to_miss.status.success());
    let j_dm = parse_json(std::str::from_utf8(&dup_to_miss.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(json_field(&j_dm, "outputs"), "y"), "missing"),
        &JsonValue::Str("mode".to_string())
    );

    let dup_to_active = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "mode=missing",
            "-c",
            "mode=active",
            "-p",
            "x=0",
            "-p",
            "a=2",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(dup_to_active.status.success());
    let j_da = parse_json(std::str::from_utf8(&dup_to_active.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(json_field(&j_da, "outputs"), "y"), "value"),
        &JsonValue::Str("99".to_string())
    );

    // 9. Unknown circumstance marked missing fails closed.
    let bad_circ = Command::new(bin())
        .args([
            "eval",
            graph_path.to_str().unwrap(),
            "-c",
            "nope=missing",
            "-o",
            "y",
        ])
        .output()
        .unwrap();
    assert!(!bad_circ.status.success());

    // 10. A circumstance declaring literal "missing"/"null" in its domain preserves those values.
    let literal_graph = tmp.join("literal-missing-domain.json");
    fs::write(
        &literal_graph,
        r#"{
  "schema": "graphula/v1",
  "id": "literal-missing",
  "title": "Literal missing value in circumstance domain",
  "params": [],
  "circumstances": [
    { "name": "status", "values": ["ok", "missing", "null"], "default": "ok" }
  ],
  "nodes": [
    {
      "id": "out",
      "expr": {
        "op": "when",
        "cond": { "op": "circumstance_eq", "name": "status", "value": "missing" },
        "then": { "op": "sym", "value": "was_literal_missing" },
        "else": { "op": "sym", "value": "other" }
      }
    }
  ]
}"#,
    )
    .unwrap();
    let lit_eval = Command::new(bin())
        .args([
            "eval",
            literal_graph.to_str().unwrap(),
            "-c",
            "status=missing",
            "-o",
            "out",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(lit_eval.status.success());
    let j_lit = parse_json(std::str::from_utf8(&lit_eval.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(json_field(&j_lit, "outputs"), "out"), "sym"),
        &JsonValue::Str("was_literal_missing".to_string())
    );
    let lit_strict = Command::new(bin())
        .args([
            "eval",
            literal_graph.to_str().unwrap(),
            "--strict-missing",
            "-o",
            "out",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(lit_strict.status.success());
    let j_lit_s = parse_json(std::str::from_utf8(&lit_strict.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(
            json_field(json_field(&j_lit_s, "outputs"), "out"),
            "missing"
        ),
        &JsonValue::Str("status".to_string())
    );

    // 11. transition lets --a-circumstance override shared -c with missing cleanly.
    let tr_out = Command::new(bin())
        .args([
            "transition",
            graph_path.to_str().unwrap(),
            graph_path.to_str().unwrap(),
            "--axis",
            "x",
            "-c",
            "mode=active",
            "--a-circumstance",
            "mode=missing",
            "-o",
            "y",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        tr_out.status.success(),
        "{}",
        String::from_utf8_lossy(&tr_out.stderr)
    );
    let j_tr = parse_json(std::str::from_utf8(&tr_out.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&j_tr, "changed_segments"), &JsonValue::Int(1));
    let seg0 = match json_field(&j_tr, "segments") {
        JsonValue::Array(arr) => &arr[0],
        other => panic!("expected segments array, got {:?}", other),
    };
    let y_tr = json_field(json_field(seg0, "outputs"), "y");
    assert_eq!(
        json_field(json_field(y_tr, "from"), "missing"),
        &JsonValue::Str("mode".to_string())
    );
    assert_eq!(
        json_field(json_field(y_tr, "to"), "expr"),
        &JsonValue::Str("99".to_string())
    );

    // 12. verify --strict-missing fails closed when a circumstance is omitted.
    let ver_fail = Command::new(bin())
        .args([
            "verify",
            graph_path.to_str().unwrap(),
            "--oracle",
            "true",
            "--rule",
            "test.rule",
            "--axis",
            "x",
            "--strict-missing",
            "-o",
            "y",
        ])
        .output()
        .unwrap();
    assert!(!ver_fail.status.success());
    assert!(String::from_utf8_lossy(&ver_fail.stderr).contains("missing circumstances"));

    let _ = fs::remove_dir_all(&tmp);
}
