use std::path::PathBuf;
use std::process::Command;

use graphula_ir::{parse_json, JsonValue, SCHEMA_V1};

fn graphula_bin() -> &'static str {
    env!("CARGO_BIN_EXE_graphula")
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join(name)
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
fn local_cell_cli_json_and_step_wall_on_4d_fixture() {
    let fx = fixture("multi-signal-scoring.json");
    let out = Command::new(graphula_bin())
        .args([
            "local-cell",
            fx.to_str().unwrap(),
            "--axes",
            "weight_a,weight_b,weight_c,alert_threshold",
            "--param",
            "signal_a=80",
            "--param",
            "signal_b=40",
            "--param",
            "signal_c=20",
            "--param",
            "signal_d=10",
            "--param",
            "weight_a=30",
            "--param",
            "weight_b=25",
            "--param",
            "weight_c=15",
            "--param",
            "alert_threshold=50",
            "--output",
            "weighted_score",
            "--output",
            "verdict",
            "--json",
        ])
        .output()
        .expect("run local-cell");

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed = parse_json(&String::from_utf8(out.stdout).unwrap()).expect("valid JSON");
    assert_eq!(
        json_field(&parsed, "schema"),
        &JsonValue::Str(SCHEMA_V1.to_string())
    );
    assert_eq!(
        json_field(&parsed, "kind"),
        &JsonValue::Str("local_cell".to_string())
    );
    assert_eq!(json_field(&parsed, "dimension"), &JsonValue::Int(4));

    let sc = json_field(&parsed, "solid_core");
    assert_eq!(
        json_field(sc, "linf_radius"),
        &JsonValue::Str("4".to_string())
    );
    assert_eq!(json_field(sc, "closed"), &JsonValue::Bool(true));
    let tight_wall = match json_field(sc, "tightest_walls") {
        JsonValue::Array(arr) => match arr.first() {
            Some(JsonValue::Int(n)) => *n,
            other => panic!("expected integer wall id, got {:?}", other),
        },
        other => panic!("expected array tightest_walls, got {:?}", other),
    };

    // Step across tightest wall via --step-wall and verify flip review -> clear.
    let step_out = Command::new(graphula_bin())
        .args([
            "local-cell",
            fx.to_str().unwrap(),
            "--axes",
            "weight_a,weight_b,weight_c,alert_threshold",
            "--param",
            "signal_a=80",
            "--param",
            "signal_b=40",
            "--param",
            "signal_c=20",
            "--param",
            "signal_d=10",
            "--param",
            "weight_a=30",
            "--param",
            "weight_b=25",
            "--param",
            "weight_c=15",
            "--param",
            "alert_threshold=50",
            "--output",
            "weighted_score",
            "--output",
            "verdict",
            "--step-wall",
            &tight_wall.to_string(),
            "--nudge",
            "1/1000",
            "--json",
        ])
        .output()
        .expect("run local-cell --step-wall");

    assert!(
        step_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&step_out.stderr)
    );
    let step = parse_json(&String::from_utf8(step_out.stdout).unwrap()).expect("valid step JSON");
    assert_eq!(
        json_field(&step, "kind"),
        &JsonValue::Str("local_cell_step".to_string())
    );
    assert_eq!(json_field(&step, "same_cell"), &JsonValue::Bool(false));
    let verdict_change = json_field(json_field(&step, "output_changes"), "verdict");
    assert_eq!(
        json_field(json_field(verdict_change, "from"), "value"),
        &JsonValue::Str("review".to_string())
    );
    assert_eq!(
        json_field(json_field(verdict_change, "to"), "value"),
        &JsonValue::Str("clear".to_string())
    );
}

#[test]
fn local_cell_cli_rejects_non_affine_axes_and_invalid_flags() {
    let fx = fixture("multi-signal-scoring.json");

    // Non-affine axes: weight_a * signal_a both active -> fail closed.
    let non_affine = Command::new(graphula_bin())
        .args([
            "local-cell",
            fx.to_str().unwrap(),
            "--axes",
            "weight_a,signal_a",
        ])
        .output()
        .expect("run non-affine local-cell");
    assert!(!non_affine.status.success());
    let stderr = String::from_utf8_lossy(&non_affine.stderr);
    assert!(
        stderr.contains("non-affine"),
        "expected non-affine error, got: {}",
        stderr
    );

    // --nudge without --step-wall -> fail closed.
    let bad_nudge = Command::new(graphula_bin())
        .args(["local-cell", fx.to_str().unwrap(), "--nudge", "0.01"])
        .output()
        .expect("run bad nudge");
    assert!(!bad_nudge.status.success());
    let stderr2 = String::from_utf8_lossy(&bad_nudge.stderr);
    assert!(
        stderr2.contains("--step-wall"),
        "expected --step-wall error, got: {}",
        stderr2
    );

    // --compact emits exact cell_id and walls in compact single-line JSON without dense touch_point.
    let compact_out = Command::new(graphula_bin())
        .args([
            "local-cell",
            fx.to_str().unwrap(),
            "--axes",
            "weight_a,weight_b,weight_c,alert_threshold",
            "--param",
            "signal_a=80",
            "--param",
            "signal_b=40",
            "--param",
            "signal_c=20",
            "--param",
            "signal_d=10",
            "--param",
            "weight_a=30",
            "--param",
            "weight_b=25",
            "--param",
            "weight_c=15",
            "--param",
            "alert_threshold=50",
            "--output",
            "verdict",
            "--compact",
            "--json",
        ])
        .output()
        .expect("run compact local-cell");
    assert!(compact_out.status.success());
    let compact_raw = String::from_utf8(compact_out.stdout).unwrap();
    assert_eq!(compact_raw.trim().lines().count(), 1);
    let compact_parsed = parse_json(&compact_raw).expect("valid compact JSON");
    assert_eq!(
        json_field(json_field(&compact_parsed, "solid_core"), "linf_radius"),
        &JsonValue::Str("4".to_string())
    );
    assert!(matches!(compact_parsed, JsonValue::Object(ref m) if !m.contains_key("axis_reaches")));
}
