use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use graphula_ir::{parse_json, JsonValue};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_graphula")
}

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn parse_jsonl_stream(stdout: &str) -> (Vec<JsonValue>, JsonValue) {
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(
        !lines.is_empty(),
        "expected at least summary line in --jsonl output"
    );
    let mut parsed: Vec<JsonValue> = lines
        .iter()
        .map(|l| parse_json(l).expect("each --jsonl line must be valid JSON"))
        .collect();
    let summary = parsed.pop().unwrap();
    (parsed, summary)
}

fn assert_stream_equals_document(args: &[&str]) {
    let doc_out = Command::new(bin())
        .arg("batch")
        .args(args)
        .arg("--json")
        .output()
        .expect("run batch --json");
    assert!(
        doc_out.status.success(),
        "batch --json failed: {}",
        String::from_utf8_lossy(&doc_out.stderr)
    );
    let doc_val = parse_json(&String::from_utf8(doc_out.stdout).unwrap()).unwrap();
    let JsonValue::Object(mut doc_map) = doc_val else {
        panic!("expected JSON object from batch --json");
    };
    let JsonValue::Array(doc_items) = doc_map.remove("items").expect("items field") else {
        panic!("expected items array");
    };
    let doc_summary = JsonValue::Object(doc_map);

    for jobs in ["1", "2", "4"] {
        let stream_out = Command::new(bin())
            .arg("batch")
            .args(args)
            .args(["--jsonl", "--jobs", jobs])
            .output()
            .expect("run batch --jsonl");
        assert!(
            stream_out.status.success(),
            "batch --jsonl --jobs {} failed: {}",
            jobs,
            String::from_utf8_lossy(&stream_out.stderr)
        );
        let (stream_items, stream_summary) =
            parse_jsonl_stream(&String::from_utf8(stream_out.stdout).unwrap());
        assert_eq!(
            stream_items, doc_items,
            "stream items != doc items for args {:?}, jobs={}",
            args, jobs
        );
        assert_eq!(
            stream_summary, doc_summary,
            "stream summary != doc summary for args {:?}, jobs={}",
            args, jobs
        );
    }
}

#[test]
fn batch_jsonl_matches_document_mode_across_single_compare_drifted_and_strict() {
    let g1 = fixture("web-categorization.json");
    let g2 = fixture("web-categorization-v2.json");
    let sample = fixture("web-categorization-sample.jsonl");

    assert_stream_equals_document(&[
        &g1,
        "--input",
        &sample,
        "--output",
        "risk_score",
        "--output",
        "content_category",
        "--output",
        "action",
    ]);
    assert_stream_equals_document(&[
        &g1,
        "--compare",
        &g2,
        "--input",
        &sample,
        "--output",
        "risk_score",
        "--output",
        "content_category",
        "--output",
        "action",
    ]);
    assert_stream_equals_document(&[
        &g1,
        "--compare",
        &g2,
        "--drifted-only",
        "--input",
        &sample,
        "--output",
        "risk_score",
        "--output",
        "content_category",
        "--output",
        "action",
    ]);
    assert_stream_equals_document(&[
        &g1,
        "--strict-missing",
        "--input",
        &sample,
        "--output",
        "risk_score",
        "--output",
        "action",
    ]);
}

#[test]
fn batch_jsonl_jobs_1_2_4_are_byte_for_byte_identical_on_1500_record_corpus() {
    let g1 = fixture("web-categorization.json");
    let g2 = fixture("web-categorization-v2.json");

    let mut corpus = String::new();
    for i in 0..1500usize {
        let line = match i % 5 {
            0 => format!(
                "{{\"id\":\"r-{:04}\",\"params\":{{\"lexical_entropy\":\"{}\",\"domain_age_days\":\"{}\",\"brand_similarity\":\"{}\",\"script_obfuscation\":\"35\",\"reputation_score\":\"20\"}}}}\n",
                i,
                (i * 7) % 100,
                (i * 13) % 400,
                (i * 11) % 100
            ),
            1 => format!(
                "{{\"id\":\"r-{:04}\",\"circumstances\":{{\"policy_override\":\"blocklist\"}},\"params\":{{\"lexical_entropy\":\"15\"}}}}\n",
                i
            ),
            2 => format!(
                "{{\"id\":\"r-{:04}\",\"params\":{{\"lexical_entropy\":null,\"domain_age_days\":\"50\",\"brand_similarity\":\"40\"}}}}\n",
                i
            ),
            3 => format!(
                "{{\"id\":\"r-{:04}\",\"circumstances\":{{\"policy_override\":null}},\"params\":{{\"lexical_entropy\":\"75\",\"brand_similarity\":\"80\"}}}}\n",
                i
            ),
            _ => format!(
                "{{\"id\":\"r-{:04}\",\"params\":{{\"lexical_entropy\":\"30\",\"domain_age_days\":\"500\",\"brand_similarity\":\"10\",\"script_obfuscation\":\"5\",\"reputation_score\":\"85\"}}}}\n",
                i
            ),
        };
        corpus.push_str(&line);
    }

    let tmp = std::env::temp_dir().join(format!("graphula-m12-batch-{}.jsonl", std::process::id()));
    std::fs::write(&tmp, &corpus).unwrap();
    let tmp_s = tmp.to_string_lossy().into_owned();

    let run_jobs = |j: &str| {
        let out = Command::new(bin())
            .args([
                "batch",
                &g1,
                "--compare",
                &g2,
                "--input",
                &tmp_s,
                "--output",
                "risk_score",
                "--output",
                "content_category",
                "--output",
                "action",
                "--jsonl",
                "--jobs",
                j,
            ])
            .output()
            .expect("run batch --jsonl");
        assert!(
            out.status.success(),
            "jobs={} stderr: {}",
            j,
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };

    let bytes_1 = run_jobs("1");
    let bytes_2 = run_jobs("2");
    let bytes_4 = run_jobs("4");
    assert_eq!(bytes_1, bytes_2, "--jobs 1 and --jobs 2 stdout differ");
    assert_eq!(bytes_1, bytes_4, "--jobs 1 and --jobs 4 stdout differ");

    // Also verify stdin streaming (`--input -`) produces byte-identical output!
    let mut child = Command::new(bin())
        .args([
            "batch",
            &g1,
            "--compare",
            &g2,
            "--input",
            "-",
            "--output",
            "risk_score",
            "--output",
            "content_category",
            "--output",
            "action",
            "--jsonl",
            "--jobs",
            "4",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn batch stdin");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(corpus.as_bytes())
        .unwrap();
    let stdin_out = child.wait_with_output().unwrap();
    assert!(stdin_out.status.success());
    assert_eq!(stdin_out.stdout, bytes_1);

    // And verify document mode (`--json --jobs 4`) matches `--json --jobs 1` byte-for-byte.
    let doc1 = Command::new(bin())
        .args([
            "batch",
            &g1,
            "--compare",
            &g2,
            "--input",
            &tmp_s,
            "--output",
            "risk_score",
            "--output",
            "content_category",
            "--output",
            "action",
            "--json",
            "--jobs",
            "1",
        ])
        .output()
        .unwrap();
    let doc4 = Command::new(bin())
        .args([
            "batch",
            &g1,
            "--compare",
            &g2,
            "--input",
            &tmp_s,
            "--output",
            "risk_score",
            "--output",
            "content_category",
            "--output",
            "action",
            "--json",
            "--jobs",
            "4",
        ])
        .output()
        .unwrap();
    assert!(doc1.status.success() && doc4.status.success());
    assert_eq!(doc1.stdout, doc4.stdout);

    // Verify parsed stream equals document mode on all 1,500 records.
    let (stream_items, stream_summary) = parse_jsonl_stream(&String::from_utf8(bytes_1).unwrap());
    let JsonValue::Object(mut doc_map) =
        parse_json(&String::from_utf8(doc1.stdout).unwrap()).unwrap()
    else {
        panic!("expected object");
    };
    let JsonValue::Array(doc_items) = doc_map.remove("items").unwrap() else {
        panic!("expected items");
    };
    assert_eq!(stream_items.len(), 1500);
    assert_eq!(stream_items, doc_items);
    assert_eq!(stream_summary, JsonValue::Object(doc_map));

    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn batch_rejects_invalid_jobs_and_conflicting_json_jsonl_flags() {
    let g1 = fixture("web-categorization.json");
    let sample = fixture("web-categorization-sample.jsonl");
    for bad_args in [
        vec!["batch", &g1, "--input", &sample, "--jobs", "0", "--jsonl"],
        vec!["batch", &g1, "--input", &sample, "--jobs", "999", "--jsonl"],
        vec!["batch", &g1, "--input", &sample, "--jobs", "abc", "--jsonl"],
        vec!["batch", &g1, "--input", &sample, "--json", "--jsonl"],
    ] {
        let out = Command::new(bin()).args(&bad_args).output().unwrap();
        assert!(!out.status.success(), "expected failure for {:?}", bad_args);
    }
}

#[test]
fn batch_jsonl_midstream_error_and_broken_pipe_under_jobs_4() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let g1 = fixture("web-categorization.json");
    let pid = std::process::id();

    // 1. Malformed line at record 600 of 1,500 fails cleanly under --jobs 4 without deadlock
    let bad_path = std::env::temp_dir().join(format!("graphula_bad_mid_{}.jsonl", pid));
    let mut bad_buf = String::new();
    for i in 0..1500 {
        if i == 600 {
            bad_buf.push_str("{\"id\":\"r-bad\",\"params\":{\"lexical_entropy\":12.5}}\n");
        } else {
            bad_buf.push_str(&format!(
                "{{\"id\":\"r-{}\",\"params\":{{\"lexical_entropy\":\"{}\",\"brand_similarity\":\"30\",\"script_obfuscation\":\"20\"}}}}\n",
                i,
                i % 100
            ));
        }
    }
    std::fs::write(&bad_path, &bad_buf).unwrap();
    let bad_s = bad_path.to_str().unwrap().to_string();
    for jobs in ["1", "4"] {
        let out = Command::new(bin())
            .args(["batch", &g1, "--input", &bad_s, "--jsonl", "--jobs", jobs])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "jobs={} must fail on mid-stream float",
            jobs
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("601"),
            "jobs={} expected line 601 error, got: {}",
            jobs,
            stderr
        );
    }
    let _ = std::fs::remove_file(&bad_path);

    // 2. Empty (0-record) stream succeeds cleanly under --jobs 1 and --jobs 4
    let empty_path = std::env::temp_dir().join(format!("graphula_empty_{}.jsonl", pid));
    std::fs::write(&empty_path, "\n  \n").unwrap();
    let empty_s = empty_path.to_str().unwrap().to_string();
    for jobs in ["1", "4"] {
        let out = Command::new(bin())
            .args(["batch", &g1, "--input", &empty_s, "--jsonl", "--jobs", jobs])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "empty stream failed for jobs={}",
            jobs
        );
        let (items, sum) = parse_jsonl_stream(&String::from_utf8(out.stdout).unwrap());
        assert!(items.is_empty());
        let JsonValue::Object(m) = sum else {
            panic!("expected summary object");
        };
        assert_eq!(m.get("total_records"), Some(&JsonValue::Int(0)));
    }
    let _ = std::fs::remove_file(&empty_path);

    // 3. BrokenPipe on stdout cancels --jobs 4 cleanly with exit 0
    let big_path = std::env::temp_dir().join(format!("graphula_pipe_{}.jsonl", pid));
    let mut big_buf = String::with_capacity(200_000);
    for i in 0..2000 {
        big_buf.push_str(&format!(
            "{{\"id\":\"p-{}\",\"params\":{{\"lexical_entropy\":\"{}\",\"brand_similarity\":\"40\",\"script_obfuscation\":\"25\"}}}}\n",
            i,
            i % 100
        ));
    }
    std::fs::write(&big_path, &big_buf).unwrap();
    let mut child = Command::new(bin())
        .args([
            "batch",
            &g1,
            "--input",
            big_path.to_str().unwrap(),
            "--jsonl",
            "--jobs",
            "4",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0);
        // Drop stdout pipe immediately after reading 1 line
    }
    let status = child.wait().unwrap();
    assert!(
        status.success(),
        "BrokenPipe on batch --jsonl --jobs 4 should exit 0 cleanly, got {:?}",
        status
    );
    let _ = std::fs::remove_file(&big_path);
}

#[test]
fn eval_and_batch_fired_only_flag_parity_and_axis_rejection() {
    let dc = fixture("derived-categorization.json");
    // 1. eval --fired-only matches outputs and drops *:off branches.
    let full = Command::new(bin())
        .args([
            "eval",
            &dc,
            "--param",
            "anomaly_score=20",
            "--param",
            "trust_score=80",
            "--output",
            "derived_tags",
            "--output",
            "verdict",
            "--json",
        ])
        .output()
        .unwrap();
    let sparse = Command::new(bin())
        .args([
            "eval",
            &dc,
            "--param",
            "anomaly_score=20",
            "--param",
            "trust_score=80",
            "--output",
            "derived_tags",
            "--output",
            "verdict",
            "--fired-only",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(full.status.success() && sparse.status.success());
    let JsonValue::Object(fm) = parse_json(&String::from_utf8(full.stdout).unwrap()).unwrap()
    else {
        panic!("expected object");
    };
    let JsonValue::Object(sm) = parse_json(&String::from_utf8(sparse.stdout).unwrap()).unwrap()
    else {
        panic!("expected object");
    };
    assert_eq!(fm.get("outputs"), sm.get("outputs"));
    let JsonValue::Array(fb) = fm.get("active_branches").unwrap() else {
        panic!("expected array");
    };
    let JsonValue::Array(sb) = sm.get("active_branches").unwrap() else {
        panic!("expected array");
    };
    let expected_sb: Vec<JsonValue> = fb
        .iter()
        .filter(|v| !matches!(v, JsonValue::Str(s) if s.ends_with(":off")))
        .cloned()
        .collect();
    assert_eq!(sb, &expected_sb);
    assert!(sb.len() < fb.len());

    // 2. eval --fired-only combined with --axis fails closed.
    let bad_axis = Command::new(bin())
        .args([
            "eval",
            &dc,
            "--axis",
            "anomaly_score",
            "--param",
            "anomaly_score=20",
            "--param",
            "trust_score=80",
            "--fired-only",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!bad_axis.status.success());
    assert!(String::from_utf8_lossy(&bad_axis.stderr).contains("--fired-only"));

    // 3. batch --jsonl --jobs 4 --fired-only is byte-identical to --jobs 1 --fired-only and
    //    omits every :off tag branch across 200 records.
    let tmp = std::env::temp_dir().join(format!(
        "graphula_fired_only_batch_{}.jsonl",
        std::process::id()
    ));
    let mut corpus = String::new();
    for i in 0..200 {
        corpus.push_str(&format!(
            "{{\"id\":\"dc-{}\",\"params\":{{\"anomaly_score\":\"{}\",\"trust_score\":\"{}\"}}}}\n",
            i,
            (i * 7) % 100,
            (i * 11) % 100
        ));
    }
    std::fs::write(&tmp, &corpus).unwrap();
    let b1 = Command::new(bin())
        .args([
            "batch",
            &dc,
            "--input",
            tmp.to_str().unwrap(),
            "--output",
            "derived_tags",
            "--output",
            "verdict",
            "--fired-only",
            "--jsonl",
            "--jobs",
            "1",
        ])
        .output()
        .unwrap();
    let b4 = Command::new(bin())
        .args([
            "batch",
            &dc,
            "--input",
            tmp.to_str().unwrap(),
            "--output",
            "derived_tags",
            "--output",
            "verdict",
            "--fired-only",
            "--jsonl",
            "--jobs",
            "4",
        ])
        .output()
        .unwrap();
    assert!(b1.status.success() && b4.status.success());
    assert_eq!(b1.stdout, b4.stdout);
    let out_str = String::from_utf8(b1.stdout).unwrap();
    assert!(
        !out_str.contains(":off\""),
        "fired-only stream should not contain :off tag branches"
    );
    let _ = std::fs::remove_file(&tmp);
}
