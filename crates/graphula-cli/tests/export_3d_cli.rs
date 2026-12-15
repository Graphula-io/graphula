use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_graphula")
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

#[test]
fn cli_export_html_3d_and_tune2d_html_3d_emit_zero_cdn_webgl2() {
    let tmp = std::env::temp_dir().join(format!("graphula-3d-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let derived = fixture("derived-categorization.json");
    let atlas_3d_file = tmp.join("atlas-3d.html");

    // 1. export-html --3d with --z-output, --maximize, and --flip-at-x/y
    let out = Command::new(bin())
        .args([
            "export-html",
            derived.to_str().unwrap(),
            "--axis-x",
            "anomaly_score",
            "--axis-y",
            "trust_score",
            "--3d",
            "--z-output",
            "composite_risk",
            "--maximize",
            "composite_risk",
            "--flip-at-x",
            "90",
            "--flip-at-y",
            "10",
            "--target",
            "verdict==allow",
            "--output",
            "verdict",
            "--out",
            atlas_3d_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let atlas_html = fs::read_to_string(&atlas_3d_file).unwrap();
    assert!(!atlas_html.contains("http://"));
    assert!(!atlas_html.contains("https://"));
    assert!(atlas_html.contains("<canvas id=\"gl-canvas\""));
    assert!(atlas_html.contains("#version 300 es"));
    assert!(atlas_html.contains("\"mode\":\"atlas2d_3d\""));
    assert!(atlas_html.contains("\"kind\":\"optimum\""));
    assert!(atlas_html.contains("\"kind\":\"flip_target\""));

    // 2. tune2d --html-3d
    let brand = fixture("brand-impersonation.json");
    let brand_jsonl = fixture("brand-impersonation-labeled.jsonl");
    let tune_3d_file = tmp.join("tune2d-3d.html");
    let t_out = Command::new(bin())
        .args([
            "tune2d",
            brand.to_str().unwrap(),
            "--input",
            brand_jsonl.to_str().unwrap(),
            "--param-x",
            "impersonation_threshold",
            "--param-y",
            "visual_weight",
            "--output",
            "verdict",
            "--positive",
            "impersonation",
            "--html-3d",
            tune_3d_file.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        t_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&t_out.stderr)
    );
    let tune_html = fs::read_to_string(&tune_3d_file).unwrap();
    assert!(!tune_html.contains("http://"));
    assert!(!tune_html.contains("https://"));
    assert!(tune_html.contains("\"mode\":\"tune2d_3d\""));
    assert!(tune_html.contains("\"margin_box\":{"));

    // 3. Negative checks: --3d on 1D axis, --z-output without --3d, non-numeric --z-output, unknown --z-output
    for (bad_args, expected_stderr) in [
        (
            vec![
                "export-html",
                derived.to_str().unwrap(),
                "--axis",
                "anomaly_score",
                "--3d",
            ],
            "--3d requires 2D mode",
        ),
        (
            vec![
                "export-html",
                derived.to_str().unwrap(),
                "--axis-x",
                "anomaly_score",
                "--axis-y",
                "trust_score",
                "--z-output",
                "composite_risk",
            ],
            "--z-output requires --3d",
        ),
        (
            vec![
                "export-html",
                derived.to_str().unwrap(),
                "--axis-x",
                "anomaly_score",
                "--axis-y",
                "trust_score",
                "--3d",
                "--z-output",
                "verdict",
            ],
            "has non-numeric type",
        ),
        (
            vec![
                "export-html",
                derived.to_str().unwrap(),
                "--axis-x",
                "anomaly_score",
                "--axis-y",
                "trust_score",
                "--3d",
                "--z-output",
                "no_such_node",
            ],
            "unknown --z-output node 'no_such_node'",
        ),
    ] {
        let bad = Command::new(bin()).args(&bad_args).output().unwrap();
        assert_eq!(
            bad.status.code(),
            Some(1),
            "expected failure for {:?}",
            bad_args
        );
        let stderr = String::from_utf8_lossy(&bad.stderr);
        assert!(
            stderr.contains(expected_stderr),
            "expected stderr containing '{}' for {:?}, got: {}",
            expected_stderr,
            bad_args,
            stderr
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}
