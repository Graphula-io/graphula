use crate::{parse_batch_jsonl, parse_labeled_jsonl};

fn batch_err(jsonl: &str) -> String {
    parse_batch_jsonl(jsonl).unwrap_err().to_string()
}

fn labeled_err(jsonl: &str) -> String {
    parse_labeled_jsonl(jsonl).unwrap_err().to_string()
}

#[test]
fn non_object_params_are_rejected_with_id_and_line() {
    let src = "{\"id\":\"a\",\"params\":{\"x\":1}}\n\n{\"id\":\"b\",\"params\":[\"x\"]}";
    let e = batch_err(src);
    assert!(
        e.contains("line 3") && e.contains("id 'b'") && e.contains("'params'"),
        "{e}"
    );
    let e = labeled_err("{\"id\":\"b\",\"params\":\"x\",\"expected\":{}}");
    assert!(
        e.contains("line 1") && e.contains("id 'b'") && e.contains("'params'"),
        "{e}"
    );
}

#[test]
fn non_object_circumstances_are_rejected() {
    let e = batch_err("{\"id\":\"c\",\"circumstances\":[\"k\"]}");
    assert!(
        e.contains("line 1") && e.contains("id 'c'") && e.contains("'circumstances'"),
        "{e}"
    );
    let e = labeled_err("{\"circumstances\":null}");
    assert!(e.contains("line 1") && e.contains("'circumstances'"), "{e}");
}

#[test]
fn unknown_top_level_key_is_rejected() {
    let e = batch_err("{\"id\":\"t\",\"param\":{\"x\":\"1\"}}");
    assert!(
        e.contains("line 1") && e.contains("id 't'") && e.contains("unknown key 'param'"),
        "{e}"
    );
    let e = labeled_err("{\"id\":\"t\",\"lable\":{}}");
    assert!(e.contains("unknown key 'lable'"), "{e}");
}

#[test]
fn documented_keys_still_parse_in_both_readers() {
    let line = "{\"id\":\"ok\",\"circumstances\":{\"k\":\"v\"},\"params\":{\"x\":\"1\"},\"expected\":{\"o\":\"y\"}}";
    assert_eq!(parse_batch_jsonl(line).unwrap().len(), 1);
    assert_eq!(parse_labeled_jsonl(line).unwrap().len(), 1);
}

#[test]
fn duplicate_ids_are_rejected_with_both_lines() {
    let src = "{\"id\":\"d\",\"params\":{}}\n{\"id\":\"e\"}\n\n{\"id\":\"d\"}";
    for e in [batch_err(src), labeled_err(src)] {
        assert!(e.contains("duplicate") && e.contains("'d'"), "{e}");
        assert!(e.contains("lines 1 and 4"), "{e}");
    }
}

#[test]
fn explicit_id_colliding_with_generated_row_id_is_rejected() {
    let e = batch_err("{}\n{\"id\":\"row-1\"}");
    assert!(e.contains("'row-1'") && e.contains("lines 1 and 2"), "{e}");
}

#[test]
fn labeled_duplicate_ids_with_expected_are_rejected() {
    // calibrate --graph-b keys fixed/regressed lists by id, so duplicates must never reach it.
    let e = labeled_err(
        "{\"id\":\"x\",\"expected\":{\"o\":\"a\"}}\n{\"id\":\"x\",\"expected\":{\"o\":\"b\"}}",
    );
    assert!(e.contains("lines 1 and 2"), "{e}");
}

#[test]
fn format_pct_still_formats_normal_values() {
    use crate::format_pct;
    use graphula_ir::Rational;
    assert_eq!(format_pct(Rational::new(1, 3).unwrap()), "33.33%");
    assert_eq!(format_pct(Rational::ZERO), "0.00%");
}

#[test]
fn format_pct_unrepresentable_is_not_zero() {
    use crate::format_pct;
    use graphula_ir::Rational;
    let s = format_pct(Rational::from_int(i128::MAX / 2));
    assert_eq!(s, "n/a");
    assert_ne!(s, "0.00%");
}

#[test]
fn null_circumstance_value_marks_missing_in_both_readers() {
    let line = "{\"id\":\"m\",\"circumstances\":{\"k\":null},\"params\":{\"x\":\"1\"},\"expected\":{\"o\":\"y\"}}";
    let b = parse_batch_jsonl(line).unwrap();
    assert_eq!(b.len(), 1);
    assert!(b[0].state.missing_circumstances.contains("k"));
    assert!(!b[0].state.circumstances.contains_key("k"));

    let l = parse_labeled_jsonl(line).unwrap();
    assert_eq!(l.len(), 1);
    assert!(l[0].state.missing_circumstances.contains("k"));
    assert!(!l[0].state.circumstances.contains_key("k"));
}
