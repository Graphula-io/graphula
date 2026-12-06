use std::path::PathBuf;
use std::process::Command;

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_graphula")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn export_html_3d_succeeds_on_2d_and_fails_on_1d() {
    let root = repo_root();
    let tax = root.join("fixtures/us-tax-2024.json");
    let out_dir = std::env::temp_dir().join(format!("graphula-cli-3d-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&out_dir);
    let html_path = out_dir.join("tax3d.html");

    let ok = Command::new(bin_path())
        .args([
            "export-html",
            tax.to_str().unwrap(),
            "--axis-x",
            "salary",
            "--min-x",
            "0",
            "--max-x",
            "200000",
            "--axis-y",
            "pretax_401k",
            "--min-y",
            "0",
            "--max-y",
            "23000",
            "-c",
            "filing_status=single",
            "--output",
            "total_tax",
            "--output",
            "net_cash",
            "--maximize",
            "net_cash",
            "--3d",
            "--z-output",
            "total_tax",
            "--out",
            html_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "export-html --3d failed: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("<!DOCTYPE html>") && html.contains("#version 300 es"));
    assert!(!html.contains("http://") && !html.contains("https://"));

    let bad_1d = Command::new(bin_path())
        .args([
            "export-html",
            tax.to_str().unwrap(),
            "--axis",
            "salary",
            "--min",
            "0",
            "--max",
            "200000",
            "-c",
            "filing_status=single",
            "--output",
            "total_tax",
            "--3d",
        ])
        .output()
        .unwrap();
    assert!(
        !bad_1d.status.success(),
        "expected --3d on 1D sweep to fail closed"
    );
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn tune2d_html_3d_writes_zero_cdn_webgl2_plateau() {
    let root = repo_root();
    let brand = root.join("fixtures/brand-impersonation.json");
    let labeled = root.join("fixtures/brand-impersonation-labeled.jsonl");
    let out_dir = std::env::temp_dir().join(format!("graphula-cli-tune3d-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&out_dir);
    let html_path = out_dir.join("plateau3d.html");

    let ok = Command::new(bin_path())
        .args([
            "tune2d",
            brand.to_str().unwrap(),
            "--input",
            labeled.to_str().unwrap(),
            "--param-x",
            "impersonation_threshold",
            "--param-y",
            "visual_weight",
            "--output",
            "verdict",
            "--positive",
            "impersonation",
            "--html-3d",
            html_path.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "tune2d --html-3d failed: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("<!DOCTYPE html>") && html.contains("#version 300 es"));
    assert!(html.contains("\"mode\":\"tune2d\""));
    assert!(!html.contains("http://") && !html.contains("https://"));
    let _ = std::fs::remove_dir_all(&out_dir);
}
