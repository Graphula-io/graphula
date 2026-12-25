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
fn cli_set_circumstances_end_to_end_atlas_batch_transition_rank_flip_omissions() {
    let tmp = std::env::temp_dir().join(format!("graphula-set-circ-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let v1_path = tmp.join("policy-v1.json");
    let v2_path = tmp.join("policy-v2.json");
    let records_path = tmp.join("records.jsonl");

    fs::write(
        &v1_path,
        r#"{
  "schema": "graphula/v1",
  "id": "controls-v1",
  "title": "Controls v1",
  "circumstances": [
    {"name": "override", "values": ["none", "exempt"], "default": "none"},
    {"name": "surface", "kind": "set", "values": ["web", "database", "payment", "personal", "batch"], "default": ["web"]}
  ],
  "nodes": [
    {
      "id": "controls",
      "expr": {
        "op": "when",
        "label": "exempt_gate",
        "cond": {"op": "circumstance_eq", "name": "override", "value": "exempt"},
        "then": {"op": "tags", "values": ["exempt_audit"]},
        "else": {
          "op": "set_union",
          "args": [
            {"op": "tag_if", "label": "sens", "cond": {"op": "set_intersects", "name": "surface", "values": ["payment", "personal"]}, "tag": "encrypt"},
            {"op": "tag_if", "label": "tier", "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]}, "tag": "segment"},
            {"op": "tag_if", "label": "web_only", "cond": {"op": "set_subset", "name": "surface", "values": ["web", "batch"]}, "tag": "low_risk"}
          ]
        }
      }
    }
  ]
}"#,
    )
    .unwrap();

    fs::write(
        &v2_path,
        r#"{
  "schema": "graphula/v1",
  "id": "controls-v2",
  "title": "Controls v2",
  "circumstances": [
    {"name": "override", "values": ["none", "exempt"], "default": "none"},
    {"name": "surface", "kind": "set", "values": ["web", "database", "payment", "personal", "batch"], "default": ["web"]}
  ],
  "nodes": [
    {
      "id": "controls",
      "expr": {
        "op": "when",
        "label": "exempt_gate",
        "cond": {"op": "circumstance_eq", "name": "override", "value": "exempt"},
        "then": {"op": "tags", "values": ["exempt_audit"]},
        "else": {
          "op": "set_union",
          "args": [
            {"op": "tag_if", "label": "sens", "cond": {"op": "set_intersects", "name": "surface", "values": ["payment", "personal"]}, "tag": "encrypt"},
            {"op": "tag_if", "label": "tier", "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]}, "tag": "segment"},
            {"op": "tag_if", "label": "waf", "cond": {"op": "set_contains", "name": "surface", "value": "web"}, "tag": "waf"},
            {"op": "tag_if", "label": "web_only", "cond": {"op": "set_subset", "name": "surface", "values": ["web", "batch"]}, "tag": "low_risk"}
          ]
        }
      }
    }
  ]
}"#,
    )
    .unwrap();

    fs::write(
        &records_path,
        "{\"id\":\"svc-1\",\"circumstances\":{\"surface\":[\"web\",\"payment\"]}}\n{\"id\":\"svc-2\",\"circumstances\":{\"surface\":[\"database\"]}}\n{\"id\":\"svc-default\",\"circumstances\":{}}\n",
    )
    .unwrap();

    // 1. eval with comma-separated set circumstance
    let eval_out = Command::new(bin())
        .args([
            "eval",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=web,database,payment",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        eval_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&eval_out.stderr)
    );
    let eval_j = parse_json(&String::from_utf8(eval_out.stdout).unwrap()).unwrap();
    let tags = json_field(
        json_field(json_field(&eval_j, "outputs"), "controls"),
        "tags",
    );
    assert_eq!(
        tags,
        &JsonValue::Array(vec![
            JsonValue::Str("encrypt".into()),
            JsonValue::Str("segment".into()),
        ])
    );

    // 2. atlas on set axis prunes unread "batch"
    let atlas_out = Command::new(bin())
        .args([
            "atlas",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        atlas_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&atlas_out.stderr)
    );
    let atlas_j = parse_json(&String::from_utf8(atlas_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&atlas_j, "axis_kind"),
        &JsonValue::Str("set".into())
    );
    assert_eq!(
        json_field(&atlas_j, "pruned_members"),
        &JsonValue::Array(vec![JsonValue::Str("batch".into())])
    );

    // 3. transition v1 -> v2 on set axis
    let tr_out = Command::new(bin())
        .args([
            "transition",
            v1_path.to_str().unwrap(),
            v2_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        tr_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&tr_out.stderr)
    );
    let tr_j = parse_json(&String::from_utf8(tr_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&tr_j, "changed_fraction"),
        &JsonValue::Str("0.5".into())
    );

    // 4. batch --compare over list-valued JSONL records
    let batch_out = Command::new(bin())
        .args([
            "batch",
            v1_path.to_str().unwrap(),
            "--input",
            records_path.to_str().unwrap(),
            "--compare",
            v2_path.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        batch_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&batch_out.stderr)
    );
    let batch_j = parse_json(&String::from_utf8(batch_out.stdout).unwrap()).unwrap();
    assert_eq!(json_field(&batch_j, "drifted_records"), &JsonValue::Int(2));

    // 5. rank-axes reports set_axes
    let rank_out = Command::new(bin())
        .args([
            "rank-axes",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=web",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        rank_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&rank_out.stderr)
    );
    let rank_j = parse_json(&String::from_utf8(rank_out.stdout).unwrap()).unwrap();
    let JsonValue::Array(set_axes) = json_field(&rank_j, "set_axes") else {
        panic!("expected set_axes array");
    };
    assert_eq!(set_axes.len(), 1);
    assert_eq!(
        json_field(&set_axes[0], "min_flip_distance"),
        &JsonValue::Int(1)
    );

    // 6. flip on set axis finds exact minimal edit (+database) and exits 2 when infeasible
    let flip_out = Command::new(bin())
        .args([
            "flip",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "-c",
            "surface=web",
            "--target",
            "controls~segment",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(flip_out.status.code(), Some(0));
    let flip_j = parse_json(&String::from_utf8(flip_out.stdout).unwrap()).unwrap();
    let best = json_field(&flip_j, "best");
    assert_eq!(json_field(best, "distance"), &JsonValue::Int(1));
    assert_eq!(
        json_field(best, "add"),
        &JsonValue::Array(vec![JsonValue::Str("database".into())])
    );

    let infeas_flip = Command::new(bin())
        .args([
            "flip",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "-c",
            "override=exempt",
            "--target",
            "controls~segment",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(infeas_flip.status.code(), Some(2));

    // 7. omissions audits omitted set circumstance default and gates via --fail-on-assumed
    let om_out = Command::new(bin())
        .args([
            "omissions",
            v1_path.to_str().unwrap(),
            "--input",
            records_path.to_str().unwrap(),
            "--fail-on-assumed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(om_out.status.code(), Some(2));

    // 8. Negative check: --min rejected on set axis; --at/--step rejected on set-axis flip
    let bad_min = Command::new(bin())
        .args([
            "atlas",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--min",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_min.status.code(), Some(1));

    let bad_flip_at = Command::new(bin())
        .args([
            "flip",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--at",
            "0",
            "--target",
            "controls~segment",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_flip_at.status.code(), Some(1));

    let bad_flip_step = Command::new(bin())
        .args([
            "flip",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--step",
            "1",
            "--target",
            "controls~segment",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_flip_step.status.code(), Some(1));

    // 9. CLI empty-set ([]), missing, and unambiguous --circumstance-json encoding
    let empty_eval = Command::new(bin())
        .args([
            "eval",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=[]",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(empty_eval.status.code(), Some(0));
    let empty_j = parse_json(&String::from_utf8(empty_eval.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(&empty_j, "circumstances"), "surface"),
        &JsonValue::Array(vec![])
    );

    let miss_eval = Command::new(bin())
        .args([
            "eval",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=missing",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(miss_eval.status.code(), Some(0));
    let miss_j = parse_json(&String::from_utf8(miss_eval.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(json_field(&miss_j, "circumstances"), "surface"),
        &JsonValue::Null
    );

    // --circumstance-json preserves literal sentinels/whitespace and fails closed on undeclared values
    for bad_json in [
        r#"surface=["[]"]"#,
        r#"surface=["missing"]"#,
        r#"surface=[" web "]"#,
    ] {
        let out = Command::new(bin())
            .args([
                "eval",
                v1_path.to_str().unwrap(),
                "--circumstance-json",
                bad_json,
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected failure for {}",
            bad_json
        );
    }

    let ok_json = Command::new(bin())
        .args([
            "eval",
            v1_path.to_str().unwrap(),
            "--circumstance-json",
            r#"surface=["web","database"]"#,
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(ok_json.status.code(), Some(0));
    let ok_j = parse_json(&String::from_utf8(ok_json.stdout).unwrap()).unwrap();
    let tags_val = json_field(json_field(json_field(&ok_j, "outputs"), "controls"), "tags");
    assert_eq!(
        tags_val,
        &JsonValue::Array(vec![JsonValue::Str("segment".into())])
    );
    assert_eq!(
        json_field(json_field(&ok_j, "circumstances"), "surface"),
        &JsonValue::Array(vec![
            JsonValue::Str("database".into()),
            JsonValue::Str("web".into()),
        ])
    );

    // 10. cliffs on a set-valued circumstance axis (with and without --at, plus --min rejection)
    let cliffs_out = Command::new(bin())
        .args([
            "cliffs",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--at",
            "web",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        cliffs_out.status.success(),
        "cliffs set stderr={}",
        String::from_utf8_lossy(&cliffs_out.stderr)
    );
    let cliffs_j = parse_json(&String::from_utf8(cliffs_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&cliffs_j, "axis_kind"),
        &JsonValue::Str("set".into())
    );
    let prox = json_field(&cliffs_j, "proximity");
    assert_eq!(json_field(prox, "min_flip_distance"), &JsonValue::Int(1));
    assert_eq!(
        json_field(prox, "at"),
        &JsonValue::Array(vec![JsonValue::Str("web".into())])
    );
    let bad_cliffs_min = Command::new(bin())
        .args([
            "cliffs",
            v1_path.to_str().unwrap(),
            "--axis",
            "surface",
            "--min",
            "0",
        ])
        .output()
        .unwrap();
    assert!(!bad_cliffs_min.status.success());

    // 11. local-cell on a pure set-valued graph (0 numeric params) and explicit --axis surface
    let lc_out = Command::new(bin())
        .args([
            "local-cell",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=web",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        lc_out.status.success(),
        "local-cell pure set stderr={}",
        String::from_utf8_lossy(&lc_out.stderr)
    );
    let lc_j = parse_json(&String::from_utf8(lc_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&lc_j, "active_set_axes"),
        &JsonValue::Array(vec![JsonValue::Str("surface".into())])
    );
    let JsonValue::Array(lc_set_axes) = json_field(&lc_j, "set_axes") else {
        panic!("expected set_axes array in local-cell JSON");
    };
    assert_eq!(lc_set_axes.len(), 1);
    assert_eq!(
        json_field(&lc_set_axes[0], "min_flip_distance"),
        &JsonValue::Int(1)
    );

    // 12. explain MUST NOT report STABLE when a 1-member set edit flips the outcome!
    let exp_out = Command::new(bin())
        .args([
            "explain",
            v1_path.to_str().unwrap(),
            "-c",
            "surface=web",
            "--target",
            "controls~encrypt",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        exp_out.status.success(),
        "explain set stderr={}",
        String::from_utf8_lossy(&exp_out.stderr)
    );
    let exp_j = parse_json(&String::from_utf8(exp_out.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&exp_j, "stability"),
        &JsonValue::Str("borderline".into()),
        "explain must report borderline when a 1-member set edit flips the outcome"
    );
    let JsonValue::Str(tip) = json_field(&exp_j, "closest_tipping_point") else {
        panic!("expected string closest_tipping_point");
    };
    assert!(
        tip.contains("surface"),
        "expected set-axis tipping point, got: {}",
        tip
    );
    let srec = json_field(&exp_j, "set_recommendation");
    assert_eq!(json_field(srec, "axis"), &JsonValue::Str("surface".into()));
    assert_eq!(json_field(srec, "distance"), &JsonValue::Int(1));

    // Under override=exempt, surface is pruned to zero influence -> locked_by_override!
    let exp_locked = Command::new(bin())
        .args([
            "explain",
            v1_path.to_str().unwrap(),
            "-c",
            "override=exempt",
            "-c",
            "surface=web",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(exp_locked.status.success());
    let exp_locked_j = parse_json(&String::from_utf8(exp_locked.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&exp_locked_j, "stability"),
        &JsonValue::Str("locked_by_override".into())
    );

    // 13. Hybrid graph (stable numeric axis + borderline 1-edit set axis) in explain & local-cell
    let hybrid_path = tmp.join("hybrid.json");
    fs::write(
        &hybrid_path,
        r#"{
  "schema": "graphula/v1",
  "id": "hybrid-set-num",
  "title": "Hybrid Numeric + Set",
  "params": [{"name": "score", "min": "0", "max": "100", "default": "10"}],
  "circumstances": [
    {"name": "flags", "kind": "set", "values": ["vip", "sanctioned", "unused"], "default": ["vip"]}
  ],
  "nodes": [
    {
      "id": "verdict",
      "expr": {
        "op": "first_match",
        "label": "policy",
        "cases": [
          {"name": "sanction", "cond": {"op": "set_intersects", "name": "flags", "values": ["sanctioned"]}, "then": {"op": "sym", "value": "block"}},
          {"name": "high_score", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "score"}, "rhs": {"op": "const", "value": "90"}}, "then": {"op": "sym", "value": "review"}}
        ],
        "default": {"op": "sym", "value": "allow"}
      }
    }
  ]
}"#,
    )
    .unwrap();
    // score=10 is 80% of range away from 90 (numeric alone would say STABLE),
    // but adding "sanctioned" flips allow -> block in 1 edit => MUST be borderline!
    let hyb_exp = Command::new(bin())
        .args([
            "explain",
            hybrid_path.to_str().unwrap(),
            "-p",
            "score=10",
            "-c",
            "flags=vip",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(hyb_exp.status.success());
    let hyb_exp_j = parse_json(&String::from_utf8(hyb_exp.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&hyb_exp_j, "stability"),
        &JsonValue::Str("borderline".into())
    );
    let JsonValue::Str(hyb_tip) = json_field(&hyb_exp_j, "closest_tipping_point") else {
        panic!("expected string closest_tipping_point");
    };
    assert!(
        hyb_tip.contains("sanctioned"),
        "expected sanctioned set flip in tipping point, got: {}",
        hyb_tip
    );

    let hyb_lc = Command::new(bin())
        .args([
            "local-cell",
            hybrid_path.to_str().unwrap(),
            "--axes",
            "score,flags",
            "-p",
            "score=10",
            "-c",
            "flags=vip",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        hyb_lc.status.success(),
        "hybrid local-cell stderr={}",
        String::from_utf8_lossy(&hyb_lc.stderr)
    );
    let hyb_lc_j = parse_json(&String::from_utf8(hyb_lc.stdout).unwrap()).unwrap();
    assert_eq!(
        json_field(&hyb_lc_j, "active_axes"),
        &JsonValue::Array(vec![JsonValue::Str("score".into())])
    );
    assert_eq!(
        json_field(&hyb_lc_j, "active_set_axes"),
        &JsonValue::Array(vec![JsonValue::Str("flags".into())])
    );

    let _ = fs::remove_dir_all(&tmp);
}
