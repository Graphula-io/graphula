macro_rules! outln {
    () => {
        $crate::write_stdout(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::write_stdout(format_args!($($arg)*), true)
    };
}

macro_rules! out {
    ($($arg:tt)*) => {
        $crate::write_stdout(format_args!($($arg)*), false)
    };
}

mod local_cell;
mod m2;
mod m3;
mod m4;
mod m5;
mod m9;
mod omissions;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};

use graphula_core::{
    analyze_cliffs, analyze_set_cliffs, diff_scenarios, discretize_1d, discretize_2d,
    discretize_set_axis, format_pct, format_set_exact, probe_oracle_1d, set_atlas_json,
    set_cliff_report_json, verify_against_oracle, Atlas, Atlas2D, Boundary, CellFormula,
    CellFormula2D, CliffReport, Interval, Point2D, PointEval, ProbeReport, ProbedModel,
    ScalarValue, ScenarioDiff, SetAtlas, SetCliffReport, StateInput, VerifyReport,
    DEFAULT_MAX_CELLS_2D, DEFAULT_MAX_SET_BITS, MAX_PROBE_DEPTH,
};
use graphula_ir::{FormulaGraph, JsonValue, Outcome, Rational, SCHEMA_V1, WITNESS_SCHEMA_V1};

const VERSION: &str = env!("CARGO_PKG_VERSION");

static STDOUT_BROKEN: AtomicBool = AtomicBool::new(false);

/// Writes formatted text to stdout without panicking on `BrokenPipe`
/// (e.g. `graphula ... | head`). Records broken-pipe state instead of
/// exiting immediately so commands returning non-zero domain status codes
/// (`1` on `verify` mismatch, `2` on infeasible `optimize`/`flip`/`tune`
/// or `omissions --fail-on-assumed`) still propagate their exit status. Keeps `SIGPIPE` ignored so child
/// stdin writes in `graphula_core::oracle` still observe `BrokenPipe`.
pub(crate) fn write_stdout(args: std::fmt::Arguments<'_>, newline: bool) {
    if STDOUT_BROKEN.load(Ordering::Relaxed) {
        return;
    }
    let mut out = io::stdout().lock();
    let res = out.write_fmt(args).and_then(|_| {
        if newline {
            out.write_all(b"\n")
        } else {
            Ok(())
        }
    });
    if let Err(err) = res {
        if err.kind() == io::ErrorKind::BrokenPipe {
            STDOUT_BROKEN.store(true, Ordering::Relaxed);
            return;
        }
        eprintln!("error: failed writing to stdout: {}", err);
        process::exit(1);
    }
}

fn flush_stdout() {
    if STDOUT_BROKEN.load(Ordering::Relaxed) {
        return;
    }
    if let Err(err) = io::stdout().flush() {
        if err.kind() == io::ErrorKind::BrokenPipe {
            STDOUT_BROKEN.store(true, Ordering::Relaxed);
            return;
        }
        eprintln!("error: failed writing to stdout: {}", err);
        process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => {
            flush_stdout();
            if code != 0 {
                process::exit(code);
            }
        }
        Err(err) => {
            eprintln!("error: {}", err);
            process::exit(1);
        }
    }
}

fn usage() -> &'static str {
    "Usage:
  graphula version [--json]
  graphula validate <graph.json> [--json]
  graphula eval <graph.json> [--circumstance k=v|missing]... [--param k=v|missing]...
                [--strict-missing] [--fired-only] [--axis name [--min lo] [--max hi]] [--output id]... [--json]
  graphula local-cell <graph.json> [--axes p1,p2,...] [--axis name]...
                      [--circumstance k=v|missing]... [--circumstance-json k=json]...
                      [--param k=v|missing]... [--strict-missing] [--no-param-bounds]
                      [--step-wall N [--nudge q]] [--output id]... [--compact] [--json]
  graphula atlas <graph.json> --axis name [--min lo] [--max hi]
                 [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                 [--output id]... [--json]
  graphula atlas2d <graph.json> --axis-x name [--min-x lo] [--max-x hi]
                   --axis-y name [--min-y lo] [--max-y hi] [--max-cells N]
                   [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                   [--output id]... [--json]
  graphula cliffs <graph.json> --axis name [--min lo] [--max hi] [--at val]
                  [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                  [--output id]... [--json]
  graphula diff <graph.json> [--axis name [--min lo] [--max hi]]
                [--a-circumstance k=v|missing]... [--a-param k=v|missing]...
                [--b-circumstance k=v|missing]... [--b-param k=v|missing]...
                [--strict-missing] [--output id]... [--json]
  graphula verify <graph.json> --oracle <cmd> --rule <rule_id> --axis name [--min lo] [--max hi]
                  --output <node> [--unit usd] [--grid step] [--context k=v]...
                  [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing] [--json]
  graphula probe --oracle <cmd> --rule <rule_id> --axis name --min lo --max hi
                 [--max-depth 8] [--min-span 1] [--grid step] [--unit usd] [--context k=v]...
                 [--circumstance k=v]... [--param k=v|missing]... [--json]
  graphula optimize <graph.json> --axis name [--min lo] [--max hi]
                    (--maximize node | --minimize node) [--where expr]...
                    [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                    [--output id]... [--json]
  graphula optimize2d <graph.json> --axis-x name [--min-x lo] [--max-x hi]
                      --axis-y name [--min-y lo] [--max-y hi] [--max-cells N]
                      (--maximize node | --minimize node) [--where expr]...
                      [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                      [--output id]... [--json]
  graphula flip <graph.json> --axis name [--min lo] [--max hi] [--at val] --target expr...
                [--step val] [--circumstance k=v|missing]... [--circumstance-json k=json]...
                [--param k=v|missing]... [--strict-missing] [--output id]... [--json]
  graphula flip2d <graph.json> --axis-x name [--min-x lo] [--max-x hi] --at-x val
                  --axis-y name [--min-y lo] [--max-y hi] --at-y val
                  [--weight-x 1] [--weight-y 1] [--step val] [--max-cells N] --target expr...
                  [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                  [--output id]... [--json]
  graphula transition <graph_a.json> <graph_b.json> --axis name [--min lo] [--max hi]
                      [--circumstance k=v|missing]... [--param k=v|missing]...
                      [--a-circumstance k=v|missing]... [--a-param k=v|missing]...
                      [--b-circumstance k=v|missing]... [--b-param k=v|missing]...
                      [--strict-missing] [--output id]... [--json]
  graphula rank-axes <graph.json> [--circumstance k=v|missing]... [--param k=v|missing]...
                     [--strict-missing] [--output id]... [--json]
  graphula batch <graph.json> --input <file.jsonl|-> [--compare <graph_b.json>]
                 [--output id]... [--drifted-only] [--fired-only] [--strict-missing]
                 [--jobs N] [--json | --jsonl]
  graphula omissions <graph.json> --input <file.jsonl|-> [--output id]...
                     [--absent-only] [--strict-missing] [--fail-on-assumed] [--json]
  graphula explain <graph.json> [--circumstance k=v|missing]... [--param k=v|missing]...
                   [--strict-missing] [--output id]... [--target expr]... [--step val] [--json]
  graphula calibrate <graph.json> --input <file.jsonl|-> --output <node>
                     [--positive label] [--compare <graph_b.json>] [--strict-missing] [--json]
  graphula tune <graph.json> --input <file.jsonl|->
                (--param <axis> | --direction <p1=d1,p2=d2,...> [--origin <p1=v1,...>])
                [--min lo] [--max hi]
                --output <node> --positive <label>
                [--objective f1|cost|recall|precision|accuracy]
                [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q]
                [--min-margin q] [--held-out <file.jsonl|->] [--folds k]
                [--strict-missing] [--html file.html] [--json]
  graphula tune2d <graph.json> --input <file.jsonl|-> --param-x <ax> [--min-x lo] [--max-x hi]
                  --param-y <ay> [--min-y lo] [--max-y hi] [--max-cells N]
                  [--max-border-records K | --all-border-records]
                  --output <node> --positive <label>
                  [--objective f1|cost|recall|precision|accuracy]
                  [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q]
                  [--min-margin q] [--held-out <file.jsonl|->] [--folds k]
                  [--strict-missing] [--html file.html] [--html-3d file.html] [--json]
  graphula descent <graph.json> --input <file.jsonl|-> --params <p1,p2,...>
                   --output <node> --positive <label>
                   [--bounds <p=lo:hi,...>] [--directions coordinate|coordinate+diagonal | --direction <p1=d1,...>...]
                   [--start <p1=v1,...>] [--seed 0] [--restarts 3] [--max-iters 50]
                   [--objective f1|cost|recall|precision|accuracy]
                   [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q]
                   [--min-margin q] [--held-out <file.jsonl|->] [--strict-missing] [--json]
  graphula export-html <graph.json> (--axis name [--min lo] [--max hi] |
                       --axis-x name [--min-x lo] [--max-x hi] --axis-y name [--min-y lo] [--max-y hi])
                       [--maximize node | --minimize node] [--where expr]...
                       [--flip-at-x val --flip-at-y val --target expr... [--step val]]
                       [--circumstance k=v|missing]... [--param k=v|missing]... [--strict-missing]
                       [--3d [--z-output node]] [--output id]... [--out file.html]"
}

fn subcommand_usage(subcmd: &str) -> Option<String> {
    let prefix = format!("  graphula {} ", subcmd);
    let exact = format!("  graphula {}", subcmd);
    let mut lines: Vec<&str> = Vec::new();
    let mut capturing = false;
    for line in usage().lines() {
        if line.starts_with("  graphula ") {
            if capturing {
                break;
            }
            if line.starts_with(&prefix) || line == exact {
                capturing = true;
                lines.push(line);
            }
        } else if capturing {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(format!("Usage:\n{}", lines.join("\n")))
    }
}

fn requests_subcommand_help(args: &[String]) -> bool {
    let mut skip_next = false;
    for a in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if a == "--oracle" {
            skip_next = true;
            continue;
        }
        if a == "--" {
            break;
        }
        if a == "-h" || a == "--help" {
            return true;
        }
    }
    false
}

fn run(args: &[String]) -> Result<i32, String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        outln!("{}", usage());
        return Ok(0);
    }
    if let Some(help_text) = subcommand_usage(args[0].as_str()) {
        if requests_subcommand_help(&args[1..]) {
            outln!("{}", help_text);
            return Ok(0);
        }
    }
    match args[0].as_str() {
        "version" => cmd_version(&args[1..]).map(|()| 0),
        "validate" => cmd_validate(&args[1..]).map(|()| 0),
        "eval" => cmd_eval(&args[1..]).map(|()| 0),
        "local-cell" => local_cell::cmd_local_cell(&args[1..]).map(|()| 0),
        "atlas" => cmd_atlas(&args[1..]).map(|()| 0),
        "atlas2d" => cmd_atlas2d(&args[1..]).map(|()| 0),
        "cliffs" => cmd_cliffs(&args[1..]).map(|()| 0),
        "diff" => cmd_diff(&args[1..]).map(|()| 0),
        "verify" => cmd_verify(&args[1..]),
        "probe" => cmd_probe(&args[1..]).map(|()| 0),
        "optimize" => m2::cmd_optimize(&args[1..]),
        "optimize2d" => m2::cmd_optimize2d(&args[1..]),
        "flip" => m2::cmd_flip(&args[1..]),
        "flip2d" => m2::cmd_flip2d(&args[1..]),
        "transition" => m2::cmd_transition(&args[1..]).map(|()| 0),
        "rank-axes" => m3::cmd_rank_axes(&args[1..]).map(|()| 0),
        "batch" => m3::cmd_batch(&args[1..]).map(|()| 0),
        "omissions" => omissions::cmd_omissions(&args[1..]),
        "explain" => m4::cmd_explain(&args[1..]).map(|()| 0),
        "calibrate" => m4::cmd_calibrate(&args[1..]).map(|()| 0),
        "tune" => m4::cmd_tune(&args[1..]),
        "tune2d" => m5::cmd_tune2d(&args[1..]),
        "descent" => m9::cmd_descent(&args[1..]),
        "export-html" => m2::cmd_export_html(&args[1..]).map(|()| 0),
        other => Err(format!("unknown subcommand '{}'\n\n{}", other, usage())),
    }
}

pub(crate) fn load_graph(path: &str) -> Result<FormulaGraph, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("failed to read '{}': {}", path, e))?;
    FormulaGraph::from_json_str(&text).map_err(|e| e.to_string())
}

#[derive(Debug, Clone)]
pub(crate) enum CircArg {
    Raw(String, String),
    Json(String, String),
}

pub(crate) fn parse_kv(raw: &str, flag: &str) -> Result<(String, String), String> {
    raw.split_once('=')
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .ok_or_else(|| format!("{} expects key=value, got '{}'", flag, raw))
}

pub(crate) fn parse_kv_raw(raw: &str, flag: &str) -> Result<(String, String), String> {
    raw.split_once('=')
        .map(|(k, v)| (k.trim().to_string(), v.to_string()))
        .ok_or_else(|| format!("{} expects key=json, got '{}'", flag, raw))
}

pub(crate) fn parse_param_val(v: &str) -> Result<Option<Rational>, String> {
    if v.eq_ignore_ascii_case("missing")
        || v.eq_ignore_ascii_case("null")
        || v.eq_ignore_ascii_case("none")
    {
        Ok(None)
    } else {
        Rational::parse_exact(v)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

pub(crate) fn apply_circumstance_args(
    graph: &FormulaGraph,
    state: &mut StateInput,
    raw_circs: &[CircArg],
) -> Result<(), String> {
    for arg in raw_circs {
        match arg {
            CircArg::Json(k, raw_json) => {
                let parsed = graphula_ir::parse_json(raw_json).map_err(|e| {
                    format!("--circumstance-json '{}' invalid JSON value: {}", k, e)
                })?;
                match parsed {
                    JsonValue::Null => {
                        state.circumstances.remove(k);
                        state.set_circumstances.remove(k);
                        state.missing_circumstances.insert(k.clone());
                    }
                    JsonValue::Str(s) => {
                        state.missing_circumstances.remove(k);
                        state.set_circumstances.remove(k);
                        state.circumstances.insert(k.clone(), s);
                    }
                    JsonValue::Array(items) => {
                        let mut set = BTreeSet::new();
                        for item in items {
                            match item {
                                JsonValue::Str(s) => {
                                    set.insert(s);
                                }
                                _ => {
                                    return Err(format!(
                                        "--circumstance-json '{}' array must contain only strings",
                                        k
                                    ));
                                }
                            }
                        }
                        state.missing_circumstances.remove(k);
                        state.circumstances.remove(k);
                        state.set_circumstances.insert(k.clone(), set);
                    }
                    _ => {
                        return Err(format!(
                            "--circumstance-json '{}' expects a JSON string, array of strings, or null",
                            k
                        ));
                    }
                }
            }
            CircArg::Raw(k, v) => {
                if let Some(cdef) = graph.circumstance_def(k) {
                    if cdef.is_set() {
                        let is_declared_val = cdef.values.contains(v);
                        if !is_declared_val
                            && (v.eq_ignore_ascii_case("missing") || v.eq_ignore_ascii_case("null"))
                        {
                            state.circumstances.remove(k);
                            state.set_circumstances.remove(k);
                            state.missing_circumstances.insert(k.clone());
                        } else {
                            state.missing_circumstances.remove(k);
                            state.circumstances.remove(k);
                            let trimmed = v.trim();
                            let set = if !is_declared_val
                                && (trimmed.is_empty() || trimmed == "[]" || trimmed == "{}")
                            {
                                BTreeSet::new()
                            } else {
                                trimmed
                                    .split(',')
                                    .map(|part| part.trim().to_string())
                                    .collect()
                            };
                            state.set_circumstances.insert(k.clone(), set);
                        }
                        continue;
                    }
                    let is_declared_val = cdef.values.contains(v);
                    if !is_declared_val
                        && (v.eq_ignore_ascii_case("missing") || v.eq_ignore_ascii_case("null"))
                    {
                        state.circumstances.remove(k);
                        state.set_circumstances.remove(k);
                        state.missing_circumstances.insert(k.clone());
                    } else {
                        state.missing_circumstances.remove(k);
                        state.set_circumstances.remove(k);
                        state.circumstances.insert(k.clone(), v.clone());
                    }
                } else if v.eq_ignore_ascii_case("missing") || v.eq_ignore_ascii_case("null") {
                    state.circumstances.remove(k);
                    state.set_circumstances.remove(k);
                    state.missing_circumstances.insert(k.clone());
                } else {
                    state.missing_circumstances.remove(k);
                    state.circumstances.insert(k.clone(), v.clone());
                }
            }
        }
    }
    Ok(())
}

fn circumstances_to_json(
    present: &BTreeMap<String, String>,
    present_sets: &BTreeMap<String, BTreeSet<String>>,
    missing: &BTreeSet<String>,
) -> JsonValue {
    let mut map = BTreeMap::new();
    for (k, v) in present {
        map.insert(k.clone(), JsonValue::Str(v.clone()));
    }
    for (k, v) in present_sets {
        map.insert(k.clone(), set_to_json(v));
    }
    for k in missing {
        map.insert(k.clone(), JsonValue::Null);
    }
    JsonValue::Object(map)
}

fn format_circumstance_list(
    present: &BTreeMap<String, String>,
    present_sets: &BTreeMap<String, BTreeSet<String>>,
    missing: &BTreeSet<String>,
) -> Vec<String> {
    let mut entries: BTreeMap<&str, String> = BTreeMap::new();
    for (k, v) in present {
        entries.insert(k.as_str(), format!("{}={}", k, v));
    }
    for (k, v) in present_sets {
        let joined: Vec<&str> = v.iter().map(String::as_str).collect();
        entries.insert(k.as_str(), format!("{}=[{}]", k, joined.join(",")));
    }
    for k in missing {
        entries.insert(k.as_str(), format!("{}=missing", k));
    }
    entries.into_values().collect()
}

pub(crate) fn resolve_axis_bounds(
    graph: &FormulaGraph,
    axis: &str,
    min_opt: Option<Rational>,
    max_opt: Option<Rational>,
) -> Result<(Rational, Rational), String> {
    let pdef = graph
        .param_def(axis)
        .ok_or_else(|| format!("unknown sweep axis '{}'", axis))?;
    let lo = min_opt
        .or(pdef.min)
        .ok_or_else(|| format!("--min required for axis '{}' (no min in graph)", axis))?;
    let hi = max_opt
        .or(pdef.max)
        .ok_or_else(|| format!("--max required for axis '{}' (no max in graph)", axis))?;
    Ok((lo, hi))
}

pub(crate) fn next_arg<'a>(
    args: &'a [String],
    idx: &mut usize,
    flag: &str,
) -> Result<&'a str, String> {
    *idx += 1;
    args.get(*idx)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing value for {}", flag))
}

pub(crate) fn read_jsonl_input(input_path: &str) -> Result<String, String> {
    if input_path == "-" {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read stdin: {}", e))?;
        Ok(buf)
    } else {
        fs::read_to_string(input_path)
            .map_err(|e| format!("failed to read '{}': {}", input_path, e))
    }
}

pub(crate) fn opt_rat_json(r: Option<Rational>) -> JsonValue {
    match r {
        Some(v) => JsonValue::Str(v.to_exact_string()),
        None => JsonValue::Null,
    }
}

pub(crate) fn fmt_opt_pct(v: Option<Rational>) -> String {
    match v {
        Some(r) => format!("{} ({})", format_pct(r), r),
        None => "n/a".to_string(),
    }
}

/// Parses a `--max-depth` value, rejecting anything above `MAX_PROBE_DEPTH`.
fn parse_max_depth(v: &str) -> Result<usize, String> {
    let n = v
        .parse::<usize>()
        .map_err(|_| "--max-depth expects an integer".to_string())?;
    if n > MAX_PROBE_DEPTH {
        return Err(format!(
            "--max-depth {} exceeds the maximum of {}",
            n, MAX_PROBE_DEPTH
        ));
    }
    Ok(n)
}

fn cmd_version(args: &[String]) -> Result<(), String> {
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => return Err(format!("unexpected positional argument '{}'", a)),
        }
    }
    if json {
        let mut obj = BTreeMap::new();
        obj.insert("version".to_string(), JsonValue::Str(VERSION.to_string()));
        obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
        obj.insert(
            "witness_schema".to_string(),
            JsonValue::Str(WITNESS_SCHEMA_V1.to_string()),
        );
        outln!("{}", JsonValue::Object(obj).to_pretty_string());
    } else {
        outln!(
            "graphula {} (schema {}, witness {})",
            VERSION,
            SCHEMA_V1,
            WITNESS_SCHEMA_V1
        );
    }
    Ok(())
}

fn cmd_validate(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut json = false;
    for a in args {
        if a == "--json" {
            json = true;
        } else if a.starts_with('-') {
            return Err(format!("unknown flag '{}'", a));
        } else if path.is_none() {
            path = Some(a.clone());
        } else {
            return Err(format!("unexpected positional argument '{}'", a));
        }
    }
    let path = path.ok_or_else(|| "validate requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    if json {
        let mut obj = BTreeMap::new();
        obj.insert("valid".to_string(), JsonValue::Bool(true));
        obj.insert("id".to_string(), JsonValue::Str(graph.id));
        obj.insert("schema".to_string(), JsonValue::Str(graph.schema));
        obj.insert(
            "params".to_string(),
            JsonValue::Int(graph.params.len() as i128),
        );
        obj.insert(
            "circumstances".to_string(),
            JsonValue::Int(graph.circumstances.len() as i128),
        );
        obj.insert(
            "nodes".to_string(),
            JsonValue::Int(graph.nodes.len() as i128),
        );
        outln!("{}", JsonValue::Object(obj).to_pretty_string());
    } else {
        outln!(
            "valid: {} ({}, {} params, {} circumstances, {} nodes)",
            graph.id,
            graph.schema,
            graph.params.len(),
            graph.circumstances.len(),
            graph.nodes.len()
        );
    }
    Ok(())
}

fn cmd_eval(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut fired_only = false;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--fired-only" => fired_only = true,
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "eval requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let axis_window = match axis.as_deref() {
        Some(ax) => {
            let (lo, hi) = resolve_axis_bounds(&graph, ax, min_val, max_val)?;
            Some((ax, lo, hi))
        }
        None => None,
    };
    let res =
        graphula_core::eval_point_fired_only(&graph, &state, axis_window, &outputs, fired_only)
            .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", point_eval_to_json(&res).to_pretty_string());
    } else {
        print_point_eval(&res);
    }
    Ok(())
}

fn cmd_atlas(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "atlas requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "atlas requires --axis <param|set_circumstance>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    if graph.circumstance_def(&axis).is_some_and(|c| c.is_set()) {
        if min_val.is_some() || max_val.is_some() {
            return Err(format!(
                "--min/--max do not apply to discrete set-circumstance axis '{}'",
                axis
            ));
        }
        let atlas = discretize_set_axis(&graph, &axis, &state, &outputs, DEFAULT_MAX_SET_BITS)
            .map_err(|e| e.to_string())?;
        if json {
            outln!("{}", set_atlas_json(&atlas).to_pretty_string());
        } else {
            print_set_atlas(&atlas);
        }
        return Ok(());
    }
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let atlas =
        discretize_1d(&graph, &axis, lo, hi, &state, &outputs).map_err(|e| e.to_string())?;
    if json {
        outln!("{}", atlas_to_json(&atlas).to_pretty_string());
    } else {
        print_atlas(&atlas);
    }
    Ok(())
}

/// Parses a `--max-cells` value, rejecting anything above `ceiling`: `MAX_CELLS_CEILING` for the
/// 2D commands that hold every cell, `MAX_TUNE_CELLS_CEILING` for `tune2d`.
pub(crate) fn parse_max_cells(v: &str, ceiling: usize) -> Result<usize, String> {
    let n = v
        .parse::<usize>()
        .map_err(|_| "--max-cells expects a non-negative integer".to_string())?;
    if n > ceiling {
        return Err(format!(
            "--max-cells {} exceeds the maximum of {}",
            n, ceiling
        ));
    }
    Ok(n)
}

fn cmd_atlas2d(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut axis_x: Option<String> = None;
    let mut min_x: Option<Rational> = None;
    let mut max_x: Option<Rational> = None;
    let mut axis_y: Option<String> = None;
    let mut min_y: Option<Rational> = None;
    let mut max_y: Option<Rational> = None;
    let mut max_cells = DEFAULT_MAX_CELLS_2D;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--axis-x" => axis_x = Some(next_arg(args, &mut i, "--axis-x")?.to_string()),
            "--min-x" => {
                min_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-x" => {
                max_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--axis-y" => axis_y = Some(next_arg(args, &mut i, "--axis-y")?.to_string()),
            "--min-y" => {
                min_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-y" => {
                max_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-cells" => {
                max_cells = parse_max_cells(
                    next_arg(args, &mut i, "--max-cells")?,
                    graphula_core::MAX_CELLS_CEILING,
                )?;
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "atlas2d requires <graph.json>".to_string())?;
    let ax = axis_x.ok_or_else(|| "atlas2d requires --axis-x <param>".to_string())?;
    let ay = axis_y.ok_or_else(|| "atlas2d requires --axis-y <param>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let (x_lo, x_hi) = resolve_axis_bounds(&graph, &ax, min_x, max_x)?;
    let (y_lo, y_hi) = resolve_axis_bounds(&graph, &ay, min_y, max_y)?;
    let atlas = discretize_2d(
        &graph, &ax, x_lo, x_hi, &ay, y_lo, y_hi, &state, &outputs, max_cells,
    )
    .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", atlas2d_to_json(&atlas).to_pretty_string());
    } else {
        print_atlas2d(&atlas);
    }
    Ok(())
}

fn parse_set_at_arg(raw: &str, declared_values: &[String]) -> Result<BTreeSet<String>, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        if let Ok(JsonValue::Array(items)) = graphula_ir::parse_json(trimmed) {
            let mut set = BTreeSet::new();
            for item in items {
                match item {
                    JsonValue::Str(s) => {
                        set.insert(s);
                    }
                    _ => {
                        return Err(
                            "--at JSON array for set axis must contain only strings".to_string()
                        )
                    }
                }
            }
            return Ok(set);
        }
    }
    if !declared_values.iter().any(|v| v == trimmed)
        && (trimmed.is_empty() || trimmed == "[]" || trimmed == "{}")
    {
        return Ok(BTreeSet::new());
    }
    Ok(trimmed
        .split(',')
        .map(|part| part.trim().to_string())
        .collect())
}

fn cmd_cliffs(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut at_raw: Option<String> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--at" => at_raw = Some(next_arg(args, &mut i, "--at")?.to_string()),
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "cliffs requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "cliffs requires --axis <param|set_circumstance>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    if let Some(cdef) = graph.circumstance_def(&axis).filter(|c| c.is_set()) {
        if min_val.is_some() || max_val.is_some() {
            return Err(format!(
                "--min/--max do not apply to discrete set-circumstance axis '{}'",
                axis
            ));
        }
        let at_set = match at_raw.as_deref() {
            Some(raw) => Some(parse_set_at_arg(raw, &cdef.values)?),
            None => state.set_circumstances.get(&axis).cloned(),
        };
        let report = analyze_set_cliffs(
            &graph,
            &axis,
            &state,
            at_set.as_ref(),
            &outputs,
            DEFAULT_MAX_SET_BITS,
        )
        .map_err(|e| e.to_string())?;
        if json {
            outln!("{}", set_cliff_report_json(&report).to_pretty_string());
        } else {
            print_set_cliff_report(&report);
        }
        return Ok(());
    }
    let at_val = match at_raw.as_deref() {
        Some(raw) => Some(Rational::parse_exact(raw).map_err(|e| e.to_string())?),
        None => None,
    };
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let report = analyze_cliffs(&graph, &axis, lo, hi, &state, at_val, &outputs)
        .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", cliff_report_to_json(&report).to_pretty_string());
    } else {
        print_cliff_report(&report);
    }
    Ok(())
}

fn cmd_diff(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state_a = StateInput::default();
    let mut state_b = StateInput::default();
    let mut raw_circs_a: Vec<CircArg> = Vec::new();
    let mut raw_circs_b: Vec<CircArg> = Vec::new();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--a-circumstance" => {
                let (k, v) = parse_kv(
                    next_arg(args, &mut i, "--a-circumstance")?,
                    "--a-circumstance",
                )?;
                raw_circs_a.push(CircArg::Raw(k, v));
            }
            "--a-circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--a-circumstance-json")?,
                    "--a-circumstance-json",
                )?;
                raw_circs_a.push(CircArg::Json(k, v));
            }
            "--a-param" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--a-param")?, "--a-param")?;
                state_a.params.insert(k, parse_param_val(&v)?);
            }
            "--b-circumstance" => {
                let (k, v) = parse_kv(
                    next_arg(args, &mut i, "--b-circumstance")?,
                    "--b-circumstance",
                )?;
                raw_circs_b.push(CircArg::Raw(k, v));
            }
            "--b-circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--b-circumstance-json")?,
                    "--b-circumstance-json",
                )?;
                raw_circs_b.push(CircArg::Json(k, v));
            }
            "--b-param" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--b-param")?, "--b-param")?;
                state_b.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => {
                state_a.strict_missing = true;
                state_b.strict_missing = true;
            }
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "diff requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state_a, &raw_circs_a)?;
    apply_circumstance_args(&graph, &mut state_b, &raw_circs_b)?;
    let axis_window = match axis.as_deref() {
        Some(ax) => {
            let (lo, hi) = resolve_axis_bounds(&graph, ax, min_val, max_val)?;
            Some((ax, lo, hi))
        }
        None => None,
    };
    let diff = diff_scenarios(&graph, &state_a, &state_b, axis_window, &outputs)
        .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", scenario_diff_to_json(&diff).to_pretty_string());
    } else {
        print_scenario_diff(&diff);
    }
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut oracle_cmd: Option<String> = None;
    let mut rule: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut output: Option<String> = None;
    let mut unit = "usd".to_string();
    let mut grid: Option<Rational> = None;
    let mut context = BTreeMap::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--oracle" => oracle_cmd = Some(next_arg(args, &mut i, "--oracle")?.to_string()),
            "--rule" => rule = Some(next_arg(args, &mut i, "--rule")?.to_string()),
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--output" | "-o" => output = Some(next_arg(args, &mut i, "--output")?.to_string()),
            "--unit" => unit = next_arg(args, &mut i, "--unit")?.to_string(),
            "--grid" => {
                grid = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--grid")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--context" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--context")?, "--context")?;
                context.insert(k, v);
            }
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "verify requires <graph.json>".to_string())?;
    let oracle_cmd = oracle_cmd.ok_or_else(|| "verify requires --oracle <cmd>".to_string())?;
    let rule = rule.ok_or_else(|| "verify requires --rule <rule_id>".to_string())?;
    let axis = axis.ok_or_else(|| "verify requires --axis <param>".to_string())?;
    let output = output.ok_or_else(|| "verify requires --output <node>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let report = verify_against_oracle(
        &graph,
        &oracle_cmd,
        &rule,
        &axis,
        lo,
        hi,
        &state,
        &output,
        &unit,
        &context,
        grid,
    )
    .map_err(|e| e.to_string())?;

    if json {
        outln!("{}", verify_report_to_json(&report).to_pretty_string());
    } else {
        print_verify_report(&report);
    }
    Ok(if report.mismatches.is_empty() { 0 } else { 1 })
}

fn cmd_probe(args: &[String]) -> Result<(), String> {
    let mut oracle_cmd: Option<String> = None;
    let mut rule: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut max_depth: usize = 8;
    let mut min_span: Rational = Rational::ONE;
    let mut grid: Option<Rational> = None;
    let mut unit = "usd".to_string();
    let mut context = BTreeMap::new();
    let mut circumstances = BTreeMap::new();
    let mut fixed_params = BTreeMap::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--oracle" => oracle_cmd = Some(next_arg(args, &mut i, "--oracle")?.to_string()),
            "--rule" => rule = Some(next_arg(args, &mut i, "--rule")?.to_string()),
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-depth" => {
                max_depth = parse_max_depth(next_arg(args, &mut i, "--max-depth")?)?;
            }
            "--min-span" => {
                min_span = Rational::parse_exact(next_arg(args, &mut i, "--min-span")?)
                    .map_err(|e| e.to_string())?;
            }
            "--grid" => {
                grid = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--grid")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--unit" => unit = next_arg(args, &mut i, "--unit")?.to_string(),
            "--context" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--context")?, "--context")?;
                context.insert(k, v);
            }
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                circumstances.insert(k, v);
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                fixed_params.insert(k, parse_param_val(&v)?);
            }
            "--json" => json = true,
            a => return Err(format!("unexpected argument '{}'", a)),
        }
        i += 1;
    }

    let oracle_cmd = oracle_cmd.ok_or_else(|| "probe requires --oracle <cmd>".to_string())?;
    let rule = rule.ok_or_else(|| "probe requires --rule <rule_id>".to_string())?;
    let axis = axis.ok_or_else(|| "probe requires --axis <param>".to_string())?;
    let lo = min_val.ok_or_else(|| "probe requires --min <lo>".to_string())?;
    let hi = max_val.ok_or_else(|| "probe requires --max <hi>".to_string())?;

    let report = probe_oracle_1d(
        &oracle_cmd,
        &rule,
        &axis,
        lo,
        hi,
        &circumstances,
        &fixed_params,
        &unit,
        &context,
        max_depth,
        min_span,
        grid,
    )
    .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", probe_report_to_json(&report).to_pretty_string());
    } else {
        print_probe_report(&report);
    }
    Ok(())
}

// --- JSON serialization helpers ---

pub(crate) fn set_to_json(set: &BTreeSet<String>) -> JsonValue {
    JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

pub(crate) fn point2d_to_json(p: Point2D) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("x".to_string(), JsonValue::Str(p.x.to_exact_string()));
    obj.insert("y".to_string(), JsonValue::Str(p.y.to_exact_string()));
    JsonValue::Object(obj)
}

pub(crate) fn interval_to_json(i: Interval) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("lo".to_string(), JsonValue::Str(i.lo.to_exact_string()));
    obj.insert("lo_inclusive".to_string(), JsonValue::Bool(i.lo_inc));
    obj.insert("hi".to_string(), JsonValue::Str(i.hi.to_exact_string()));
    obj.insert("hi_inclusive".to_string(), JsonValue::Bool(i.hi_inc));
    obj.insert("notation".to_string(), JsonValue::Str(i.to_notation()));
    JsonValue::Object(obj)
}

pub(crate) fn outcome_scalar_to_json(o: &Outcome<ScalarValue>) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(ScalarValue::Num(r)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("num".to_string()));
            obj.insert("value".to_string(), JsonValue::Str(r.to_exact_string()));
        }
        Outcome::Determined(ScalarValue::Sym(s)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            obj.insert("sym".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(ScalarValue::Set(set)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("set".to_string()));
            obj.insert("tags".to_string(), set_to_json(set));
        }
        Outcome::Unresolved(m) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            obj.insert("missing".to_string(), JsonValue::Str(m.clone()));
        }
        Outcome::OutsideScope(b) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            obj.insert("boundary".to_string(), JsonValue::Str(b.clone()));
        }
    }
    JsonValue::Object(obj)
}

pub(crate) fn outcome_formula_to_json(o: &Outcome<CellFormula>, axis: &str) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(CellFormula::Num(aff)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("num".to_string()));
            obj.insert(
                "slope".to_string(),
                JsonValue::Str(aff.slope.to_exact_string()),
            );
            obj.insert(
                "intercept".to_string(),
                JsonValue::Str(aff.intercept.to_exact_string()),
            );
            obj.insert(
                "expr".to_string(),
                JsonValue::Str(aff.to_formula_string(axis)),
            );
        }
        Outcome::Determined(CellFormula::Sym(s)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            obj.insert("sym".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(CellFormula::Set(set)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("set".to_string()));
            obj.insert("tags".to_string(), set_to_json(set));
        }
        Outcome::Unresolved(m) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            obj.insert("missing".to_string(), JsonValue::Str(m.clone()));
        }
        Outcome::OutsideScope(b) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            obj.insert("boundary".to_string(), JsonValue::Str(b.clone()));
        }
    }
    JsonValue::Object(obj)
}

fn outcome_formula2d_to_json(o: &Outcome<CellFormula2D>, ax: &str, ay: &str) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(CellFormula2D::Num(aff)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("num".to_string()));
            obj.insert(
                "slope_x".to_string(),
                JsonValue::Str(aff.ax.to_exact_string()),
            );
            obj.insert(
                "slope_y".to_string(),
                JsonValue::Str(aff.ay.to_exact_string()),
            );
            obj.insert(
                "intercept".to_string(),
                JsonValue::Str(aff.c.to_exact_string()),
            );
            obj.insert(
                "expr".to_string(),
                JsonValue::Str(aff.to_formula_string(ax, ay)),
            );
        }
        Outcome::Determined(CellFormula2D::Sym(s)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            obj.insert("sym".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(CellFormula2D::Set(set)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("set".to_string()));
            obj.insert("tags".to_string(), set_to_json(set));
        }
        Outcome::Unresolved(m) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            obj.insert("missing".to_string(), JsonValue::Str(m.clone()));
        }
        Outcome::OutsideScope(b) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            obj.insert("boundary".to_string(), JsonValue::Str(b.clone()));
        }
    }
    JsonValue::Object(obj)
}

pub(crate) fn label_flips_to_json(flips: &BTreeMap<String, (String, String)>) -> JsonValue {
    JsonValue::Object(
        flips
            .iter()
            .map(|(k, (from, to))| {
                let mut m = BTreeMap::new();
                m.insert("from".to_string(), JsonValue::Str(from.clone()));
                m.insert("to".to_string(), JsonValue::Str(to.clone()));
                (k.clone(), JsonValue::Object(m))
            })
            .collect(),
    )
}

pub(crate) fn tag_flips_to_json(
    flips: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
) -> JsonValue {
    JsonValue::Object(
        flips
            .iter()
            .map(|(k, (added, removed))| {
                let mut m = BTreeMap::new();
                m.insert("added".to_string(), set_to_json(added));
                m.insert("removed".to_string(), set_to_json(removed));
                (k.clone(), JsonValue::Object(m))
            })
            .collect(),
    )
}

fn boundary_to_json(b: &Boundary) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("at".to_string(), JsonValue::Str(b.at.to_exact_string()));
    obj.insert(
        "left_regime".to_string(),
        JsonValue::Int(b.left_regime as i128),
    );
    obj.insert(
        "right_regime".to_string(),
        JsonValue::Int(b.right_regime as i128),
    );
    obj.insert(
        "kind".to_string(),
        JsonValue::Str(b.kind.as_str().to_string()),
    );
    obj.insert(
        "value_jumps".to_string(),
        JsonValue::Object(
            b.value_jumps
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "slope_jumps".to_string(),
        JsonValue::Object(
            b.slope_jumps
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "label_flips".to_string(),
        label_flips_to_json(&b.label_flips),
    );
    obj.insert("tag_flips".to_string(), tag_flips_to_json(&b.tag_flips));
    obj.insert(
        "activated_branches".to_string(),
        set_to_json(&b.activated_branches),
    );
    obj.insert(
        "deactivated_branches".to_string(),
        set_to_json(&b.deactivated_branches),
    );
    JsonValue::Object(obj)
}

fn atlas_to_json(a: &Atlas) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(a.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
    root.insert(
        "range".to_string(),
        interval_to_json(Interval {
            lo: a.lo,
            lo_inc: true,
            hi: a.hi,
            hi_inc: true,
        }),
    );
    root.insert(
        "circumstances".to_string(),
        circumstances_to_json(
            &a.circumstances,
            &a.set_circumstances,
            &a.missing_circumstances,
        ),
    );
    root.insert("defaulted".to_string(), set_to_json(&a.defaulted));
    root.insert(
        "fixed_params".to_string(),
        JsonValue::Object(
            a.fixed_params
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    let regimes = a
        .regimes
        .iter()
        .map(|r| {
            let mut robj = BTreeMap::new();
            robj.insert("index".to_string(), JsonValue::Int(r.index as i128));
            robj.insert("interval".to_string(), interval_to_json(r.interval));
            let mut outs = BTreeMap::new();
            for (oid, ro) in &r.outputs {
                let mut oobj = BTreeMap::new();
                oobj.insert(
                    "formula".to_string(),
                    outcome_formula_to_json(&ro.formula, &a.axis),
                );
                oobj.insert("at_lo".to_string(), outcome_scalar_to_json(&ro.at_lo));
                oobj.insert("at_hi".to_string(), outcome_scalar_to_json(&ro.at_hi));
                oobj.insert(
                    "marginal_slope".to_string(),
                    match ro.marginal_slope {
                        Some(s) => JsonValue::Str(s.to_exact_string()),
                        None => JsonValue::Null,
                    },
                );
                outs.insert(oid.clone(), JsonValue::Object(oobj));
            }
            robj.insert("outputs".to_string(), JsonValue::Object(outs));
            robj.insert(
                "active_branches".to_string(),
                set_to_json(&r.active_branches),
            );
            robj.insert("citations".to_string(), set_to_json(&r.citations));
            JsonValue::Object(robj)
        })
        .collect();
    root.insert("regimes".to_string(), JsonValue::Array(regimes));
    root.insert(
        "boundaries".to_string(),
        JsonValue::Array(a.boundaries.iter().map(boundary_to_json).collect()),
    );
    JsonValue::Object(root)
}

fn atlas2d_to_json(a: &Atlas2D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(a.graph_id.clone()));
    root.insert("axis_x".to_string(), JsonValue::Str(a.axis_x.clone()));
    root.insert("axis_y".to_string(), JsonValue::Str(a.axis_y.clone()));
    root.insert(
        "total_area".to_string(),
        JsonValue::Str(a.total_area.to_exact_string()),
    );
    root.insert(
        "circumstances".to_string(),
        circumstances_to_json(
            &a.circumstances,
            &a.set_circumstances,
            &a.missing_circumstances,
        ),
    );
    root.insert("defaulted".to_string(), set_to_json(&a.defaulted));
    let regimes = a
        .regimes
        .iter()
        .map(|r| {
            let mut robj = BTreeMap::new();
            robj.insert("index".to_string(), JsonValue::Int(r.index as i128));
            robj.insert(
                "vertices".to_string(),
                JsonValue::Array(
                    r.polygon
                        .vertices
                        .iter()
                        .copied()
                        .map(point2d_to_json)
                        .collect(),
                ),
            );
            robj.insert("area".to_string(), JsonValue::Str(r.area.to_exact_string()));
            robj.insert(
                "area_fraction".to_string(),
                JsonValue::Str(r.area_fraction.to_exact_string()),
            );
            robj.insert("witness".to_string(), point2d_to_json(r.witness));
            let mut outs = BTreeMap::new();
            for (oid, ro) in &r.outputs {
                let mut oobj = BTreeMap::new();
                oobj.insert(
                    "formula".to_string(),
                    outcome_formula2d_to_json(&ro.formula, &a.axis_x, &a.axis_y),
                );
                oobj.insert(
                    "at_witness".to_string(),
                    outcome_scalar_to_json(&ro.at_witness),
                );
                outs.insert(oid.clone(), JsonValue::Object(oobj));
            }
            robj.insert("outputs".to_string(), JsonValue::Object(outs));
            robj.insert(
                "active_branches".to_string(),
                set_to_json(&r.active_branches),
            );
            robj.insert("citations".to_string(), set_to_json(&r.citations));
            JsonValue::Object(robj)
        })
        .collect();
    root.insert("regimes".to_string(), JsonValue::Array(regimes));
    let adjacencies = a
        .adjacencies
        .iter()
        .map(|adj| {
            let mut m = BTreeMap::new();
            m.insert(
                "left_regime".to_string(),
                JsonValue::Int(adj.left_regime as i128),
            );
            m.insert(
                "right_regime".to_string(),
                JsonValue::Int(adj.right_regime as i128),
            );
            m.insert(
                "edge".to_string(),
                JsonValue::Array(vec![
                    point2d_to_json(adj.edge.0),
                    point2d_to_json(adj.edge.1),
                ]),
            );
            m.insert(
                "kind".to_string(),
                JsonValue::Str(adj.kind.as_str().to_string()),
            );
            m.insert(
                "label_flips".to_string(),
                label_flips_to_json(&adj.label_flips),
            );
            m.insert("tag_flips".to_string(), tag_flips_to_json(&adj.tag_flips));
            m.insert(
                "value_jumps".to_string(),
                JsonValue::Object(
                    adj.value_jumps
                        .iter()
                        .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                        .collect(),
                ),
            );
            m.insert(
                "activated_branches".to_string(),
                set_to_json(&adj.activated_branches),
            );
            m.insert(
                "deactivated_branches".to_string(),
                set_to_json(&adj.deactivated_branches),
            );
            JsonValue::Object(m)
        })
        .collect();
    root.insert("adjacencies".to_string(), JsonValue::Array(adjacencies));
    JsonValue::Object(root)
}

fn point_eval_to_json(p: &PointEval) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert("graph_id".to_string(), JsonValue::Str(p.graph_id.clone()));
    obj.insert(
        "circumstances".to_string(),
        circumstances_to_json(
            &p.circumstances,
            &p.set_circumstances,
            &p.missing_circumstances,
        ),
    );
    obj.insert("defaulted".to_string(), set_to_json(&p.defaulted));
    obj.insert(
        "params".to_string(),
        JsonValue::Object(
            p.params
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    obj.insert(
        "outputs".to_string(),
        JsonValue::Object(
            p.outputs
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    obj.insert(
        "marginal_slopes".to_string(),
        JsonValue::Object(
            p.marginal_slopes
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "regime_interval".to_string(),
        match p.regime_interval {
            Some(i) => interval_to_json(i),
            None => JsonValue::Null,
        },
    );
    obj.insert(
        "active_branches".to_string(),
        set_to_json(&p.active_branches),
    );
    obj.insert("citations".to_string(), set_to_json(&p.citations));
    JsonValue::Object(obj)
}

fn cliff_report_to_json(r: &CliffReport) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert(
        "graph_id".to_string(),
        JsonValue::Str(r.atlas.graph_id.clone()),
    );
    obj.insert("axis".to_string(), JsonValue::Str(r.atlas.axis.clone()));
    obj.insert(
        "regime_count".to_string(),
        JsonValue::Int(r.atlas.regimes.len() as i128),
    );
    obj.insert(
        "boundaries".to_string(),
        JsonValue::Array(r.atlas.boundaries.iter().map(boundary_to_json).collect()),
    );
    obj.insert(
        "proximity".to_string(),
        match &r.proximity {
            None => JsonValue::Null,
            Some(p) => {
                let mut pobj = BTreeMap::new();
                pobj.insert("at".to_string(), JsonValue::Str(p.at.to_exact_string()));
                pobj.insert(
                    "active_regime".to_string(),
                    JsonValue::Int(p.active_regime as i128),
                );
                pobj.insert(
                    "regime_interval".to_string(),
                    interval_to_json(p.regime_interval),
                );
                pobj.insert(
                    "nearest_lower".to_string(),
                    match &p.nearest_lower {
                        None => JsonValue::Null,
                        Some((d, b)) => {
                            let mut m = BTreeMap::new();
                            m.insert("distance".to_string(), JsonValue::Str(d.to_exact_string()));
                            m.insert("boundary".to_string(), boundary_to_json(b));
                            JsonValue::Object(m)
                        }
                    },
                );
                pobj.insert(
                    "nearest_upper".to_string(),
                    match &p.nearest_upper {
                        None => JsonValue::Null,
                        Some((d, b)) => {
                            let mut m = BTreeMap::new();
                            m.insert("distance".to_string(), JsonValue::Str(d.to_exact_string()));
                            m.insert("boundary".to_string(), boundary_to_json(b));
                            JsonValue::Object(m)
                        }
                    },
                );
                JsonValue::Object(pobj)
            }
        },
    );
    JsonValue::Object(obj)
}

fn scenario_diff_to_json(d: &ScenarioDiff) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert("graph_id".to_string(), JsonValue::Str(d.graph_id.clone()));
    obj.insert("a".to_string(), point_eval_to_json(&d.a));
    obj.insert("b".to_string(), point_eval_to_json(&d.b));
    obj.insert(
        "output_deltas".to_string(),
        JsonValue::Object(
            d.output_deltas
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    obj.insert(
        "label_changes".to_string(),
        label_flips_to_json(&d.label_changes),
    );
    obj.insert("tag_changes".to_string(), tag_flips_to_json(&d.tag_changes));
    obj.insert(
        "slope_deltas".to_string(),
        JsonValue::Object(
            d.slope_deltas
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "activated_branches".to_string(),
        set_to_json(&d.activated_branches),
    );
    obj.insert(
        "deactivated_branches".to_string(),
        set_to_json(&d.deactivated_branches),
    );
    obj.insert(
        "added_citations".to_string(),
        set_to_json(&d.added_citations),
    );
    obj.insert(
        "removed_citations".to_string(),
        set_to_json(&d.removed_citations),
    );
    JsonValue::Object(obj)
}

fn verify_report_to_json(r: &VerifyReport) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert(
        "schema".to_string(),
        JsonValue::Str(WITNESS_SCHEMA_V1.to_string()),
    );
    obj.insert("graph_id".to_string(), JsonValue::Str(r.graph_id.clone()));
    obj.insert("rule".to_string(), JsonValue::Str(r.rule.clone()));
    obj.insert("output".to_string(), JsonValue::Str(r.output.clone()));
    obj.insert(
        "total_witnesses".to_string(),
        JsonValue::Int(r.total_witnesses as i128),
    );
    obj.insert("passed".to_string(), JsonValue::Int(r.passed as i128));
    obj.insert("ok".to_string(), JsonValue::Bool(r.mismatches.is_empty()));
    let mismatches = r
        .mismatches
        .iter()
        .map(|m| {
            let mut mm = BTreeMap::new();
            mm.insert(
                "witness_id".to_string(),
                JsonValue::Str(m.witness_id.clone()),
            );
            mm.insert("label".to_string(), JsonValue::Str(m.label.clone()));
            mm.insert("expected".to_string(), outcome_scalar_to_json(&m.expected));
            mm.insert("actual".to_string(), outcome_scalar_to_json(&m.actual));
            JsonValue::Object(mm)
        })
        .collect();
    obj.insert("mismatches".to_string(), JsonValue::Array(mismatches));
    JsonValue::Object(obj)
}

fn probe_report_to_json(r: &ProbeReport) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert(
        "schema".to_string(),
        JsonValue::Str(WITNESS_SCHEMA_V1.to_string()),
    );
    obj.insert("rule".to_string(), JsonValue::Str(r.rule.clone()));
    obj.insert("axis".to_string(), JsonValue::Str(r.axis.clone()));
    obj.insert(
        "total_oracle_queries".to_string(),
        JsonValue::Int(r.total_oracle_queries as i128),
    );
    obj.insert(
        "discovered_boundaries".to_string(),
        JsonValue::Array(
            r.discovered_boundaries
                .iter()
                .map(|b| JsonValue::Str(b.to_exact_string()))
                .collect(),
        ),
    );
    let regimes = r
        .regimes
        .iter()
        .map(|reg| {
            let mut m = BTreeMap::new();
            m.insert("index".to_string(), JsonValue::Int(reg.index as i128));
            m.insert("interval".to_string(), interval_to_json(reg.interval));
            match &reg.model {
                ProbedModel::Affine(aff) => {
                    m.insert("kind".to_string(), JsonValue::Str("affine".to_string()));
                    m.insert(
                        "expr".to_string(),
                        JsonValue::Str(aff.to_formula_string(&r.axis)),
                    );
                    m.insert(
                        "slope".to_string(),
                        JsonValue::Str(aff.slope.to_exact_string()),
                    );
                    m.insert(
                        "intercept".to_string(),
                        JsonValue::Str(aff.intercept.to_exact_string()),
                    );
                }
                ProbedModel::Sym(s) => {
                    m.insert("kind".to_string(), JsonValue::Str("sym".to_string()));
                    m.insert("sym".to_string(), JsonValue::Str(s.clone()));
                }
                ProbedModel::Set(set) => {
                    m.insert("kind".to_string(), JsonValue::Str("set".to_string()));
                    m.insert("tags".to_string(), set_to_json(set));
                }
                ProbedModel::Unresolved(miss) => {
                    m.insert("kind".to_string(), JsonValue::Str("unresolved".to_string()));
                    m.insert("missing".to_string(), JsonValue::Str(miss.clone()));
                }
                ProbedModel::OutsideScope(b) => {
                    m.insert(
                        "kind".to_string(),
                        JsonValue::Str("outsideScope".to_string()),
                    );
                    m.insert("boundary".to_string(), JsonValue::Str(b.clone()));
                }
                ProbedModel::UnresolvedSplit => {
                    m.insert(
                        "kind".to_string(),
                        JsonValue::Str("transition_bracket".to_string()),
                    );
                }
            }
            JsonValue::Object(m)
        })
        .collect();
    obj.insert("regimes".to_string(), JsonValue::Array(regimes));
    JsonValue::Object(obj)
}

// --- Human-readable printers ---

fn print_point_eval(p: &PointEval) {
    outln!("Graph: {}", p.graph_id);
    let cs = format_circumstance_list(
        &p.circumstances,
        &p.set_circumstances,
        &p.missing_circumstances,
    );
    if !cs.is_empty() {
        outln!("Circumstances: {}", cs.join(", "));
    }
    if !p.defaulted.is_empty() {
        let defs: Vec<&str> = p.defaulted.iter().map(|s| s.as_str()).collect();
        outln!("Defaulted: {}", defs.join(", "));
    }
    if let Some(intv) = p.regime_interval {
        outln!("Active regime: {}", intv);
    }
    outln!("Outputs:");
    for (oid, val) in &p.outputs {
        let slope_note = p
            .marginal_slopes
            .get(oid)
            .map(|s| format!("  (marginal slope: {})", s))
            .unwrap_or_default();
        outln!("  {:24} = {}{}", oid, val, slope_note);
    }
    if !p.active_branches.is_empty() {
        let b: Vec<&str> = p.active_branches.iter().map(|s| s.as_str()).collect();
        outln!("Active branches: {}", b.join(", "));
    }
    if !p.citations.is_empty() {
        let c: Vec<&str> = p.citations.iter().map(|s| s.as_str()).collect();
        outln!("Citations: {}", c.join("; "));
    }
}

fn print_atlas(a: &Atlas) {
    outln!(
        "Graphula Regime Atlas — {} (axis: {} in [{}, {}])",
        a.graph_id,
        a.axis,
        a.lo,
        a.hi
    );
    let cs = format_circumstance_list(
        &a.circumstances,
        &a.set_circumstances,
        &a.missing_circumstances,
    );
    if !cs.is_empty() {
        outln!("Stratum: {}", cs.join(", "));
    }
    if !a.defaulted.is_empty() {
        let defs: Vec<&str> = a.defaulted.iter().map(|s| s.as_str()).collect();
        outln!("Defaulted: {}", defs.join(", "));
    }
    outln!(
        "Regimes: {} | Boundaries: {}\n",
        a.regimes.len(),
        a.boundaries.len()
    );
    for r in &a.regimes {
        outln!("Regime #{}: {}", r.index, r.interval);
        for (oid, ro) in &r.outputs {
            match &ro.formula {
                Outcome::Determined(CellFormula::Num(aff)) => {
                    outln!(
                        "  {:22} = {:32}  slope={:<10} [lo: {}, hi: {}]",
                        oid,
                        aff.to_formula_string(&a.axis),
                        aff.slope,
                        ro.at_lo,
                        ro.at_hi
                    );
                }
                Outcome::Determined(other) => {
                    outln!("  {:22} = {}", oid, other.to_formula_string(&a.axis));
                }
                other => {
                    outln!("  {:22} = {}", oid, other);
                }
            }
        }
        if !r.active_branches.is_empty() {
            let b: Vec<&str> = r.active_branches.iter().map(|s| s.as_str()).collect();
            outln!("  active: {}", b.join(", "));
        }
    }
    if !a.boundaries.is_empty() {
        outln!("\nBoundaries:");
        for b in &a.boundaries {
            print_boundary_line(b);
        }
    }
}

fn print_set_atlas(a: &SetAtlas) {
    outln!(
        "Graphula Set-Axis Regime Atlas — {} (set axis: {}, universe: {})",
        a.graph_id,
        a.axis,
        a.universe.len()
    );
    outln!(
        "Active members ({}): {}",
        a.active_members.len(),
        if a.active_members.is_empty() {
            "(none)".to_string()
        } else {
            a.active_members.join(", ")
        }
    );
    if !a.pruned_members.is_empty() {
        outln!(
            "Pruned members (zero influence, {}): {}",
            a.pruned_members.len(),
            a.pruned_members.join(", ")
        );
    }
    let cs = format_circumstance_list(
        &a.circumstances,
        &a.set_circumstances,
        &a.missing_circumstances,
    );
    if !cs.is_empty() {
        outln!("Stratum: {}", cs.join(", "));
    }
    outln!(
        "Regimes: {} | Subsets: {} | Single-member transitions: {}\n",
        a.regimes.len(),
        a.total_subsets,
        a.transitions.len()
    );
    for r in &a.regimes {
        let wit: Vec<&str> = r.witness.iter().map(String::as_str).collect();
        let req: Vec<&str> = r.must_include.iter().map(String::as_str).collect();
        let exc: Vec<&str> = r.must_exclude.iter().map(String::as_str).collect();
        outln!(
            "Regime #{}: {} subsets ({}) | witness=[{}] | must_include=[{}] | must_exclude=[{}]",
            r.index,
            r.subset_count,
            format_pct(r.coverage_fraction),
            wit.join(", "),
            req.join(", "),
            exc.join(", ")
        );
        for (oid, val) in &r.outputs {
            outln!("  {:22} = {}", oid, val);
        }
    }
}

fn print_atlas2d(a: &Atlas2D) {
    outln!(
        "Graphula 2D Regime Atlas — {} ({} in [{}, {}] x {} in [{}, {}])",
        a.graph_id,
        a.axis_x,
        a.x_lo,
        a.x_hi,
        a.axis_y,
        a.y_lo,
        a.y_hi
    );
    let cs = format_circumstance_list(
        &a.circumstances,
        &a.set_circumstances,
        &a.missing_circumstances,
    );
    if !cs.is_empty() {
        outln!("Stratum: {}", cs.join(", "));
    }
    if !a.defaulted.is_empty() {
        let defs: Vec<&str> = a.defaulted.iter().map(|s| s.as_str()).collect();
        outln!("Defaulted: {}", defs.join(", "));
    }
    outln!(
        "Regimes: {} | Adjacencies: {} | Total Area: {}\n",
        a.regimes.len(),
        a.adjacencies.len(),
        a.total_area
    );
    for r in &a.regimes {
        outln!(
            "Regime #{} ({} vertices, area={} [{}], witness={})",
            r.index,
            r.polygon.vertices.len(),
            r.area,
            format_pct(r.area_fraction),
            r.witness
        );
        for (oid, ro) in &r.outputs {
            match &ro.formula {
                Outcome::Determined(f) => {
                    outln!(
                        "  {:22} = {}  (at witness: {})",
                        oid,
                        f.to_formula_string(&a.axis_x, &a.axis_y),
                        ro.at_witness
                    );
                }
                other => outln!("  {:22} = {}", oid, other.status_tag()),
            }
        }
    }
    if !a.adjacencies.is_empty() {
        outln!("\nAdjacencies ({}):", a.adjacencies.len());
        for adj in &a.adjacencies {
            outln!(
                "  R{} <-> R{}  [{:<13}] edge {} -- {}",
                adj.left_regime,
                adj.right_regime,
                adj.kind.as_str(),
                adj.edge.0,
                adj.edge.1
            );
        }
    }
}

fn print_boundary_line(b: &Boundary) {
    let mut notes = Vec::new();
    for (k, v) in &b.value_jumps {
        notes.push(format!("Δ{}={}", k, v));
    }
    for (k, (from, to)) in &b.label_flips {
        notes.push(format!("{}: {} -> {}", k, from, to));
    }
    for (k, (added, removed)) in &b.tag_flips {
        let mut parts = Vec::new();
        for t in added {
            parts.push(format!("+{}", t));
        }
        for t in removed {
            parts.push(format!("-{}", t));
        }
        notes.push(format!("{}[{}]", k, parts.join(" ")));
    }
    for (k, s) in &b.slope_jumps {
        notes.push(format!("Δslope({})={}", k, s));
    }
    let mut diff = Vec::new();
    for s in &b.activated_branches {
        diff.push(format!("+{}", s));
    }
    for s in &b.deactivated_branches {
        diff.push(format!("-{}", s));
    }
    outln!(
        "  @ {:>10}  [{:<13}] R{} -> R{}  {}  {}",
        b.at,
        b.kind.as_str(),
        b.left_regime,
        b.right_regime,
        notes.join(", "),
        if diff.is_empty() {
            String::new()
        } else {
            format!("({})", diff.join(" "))
        }
    );
}

fn print_set_cliff_report(r: &SetCliffReport) {
    outln!(
        "Graphula Set-Axis Cliff & Boundary Radar — {} (axis: {}, {} active / {} pruned)",
        r.atlas.graph_id,
        r.atlas.axis,
        r.atlas.active_members.len(),
        r.atlas.pruned_members.len()
    );
    if let Some(p) = &r.proximity {
        outln!(
            "Current set: {} = {} (Regime #{})",
            r.atlas.axis,
            format_set_exact(&p.at_set),
            p.active_regime
        );
        if let Some(nf) = &p.nearest_flip {
            let mut edits = Vec::new();
            for a in &nf.add {
                edits.push(format!("+{}", a));
            }
            for rem in &nf.remove {
                edits.push(format!("-{}", rem));
            }
            outln!(
                "  Nearest flip: distance {} ({}) -> {}",
                nf.distance,
                edits.join(", "),
                format_set_exact(&nf.target_set)
            );
        } else {
            outln!("  Nearest flip: none");
        }
        if !p.single_member_flips.is_empty() {
            outln!("  Single-member cliffs ({}):", p.single_member_flips.len());
            for mf in &p.single_member_flips {
                let sign = if mf.action == "add" { "+" } else { "-" };
                outln!("    {}{}", sign, mf.member);
            }
        }
        outln!();
    }
    if r.atlas.transitions.is_empty() {
        outln!("No single-member regime transitions.");
    } else {
        outln!(
            "All single-member boundaries ({}):",
            r.atlas.transitions.len()
        );
        for t in &r.atlas.transitions {
            let sign = if t.action == "add" { "+" } else { "-" };
            outln!(
                "  Regime #{} -> #{}: {}{} ({} -> {})",
                t.from_regime,
                t.to_regime,
                sign,
                t.member,
                format_set_exact(&t.witness_from),
                format_set_exact(&t.witness_to)
            );
        }
    }
}

fn print_cliff_report(r: &CliffReport) {
    outln!(
        "Graphula Cliff & Boundary Radar — {} (axis: {} in [{}, {}])",
        r.atlas.graph_id,
        r.atlas.axis,
        r.atlas.lo,
        r.atlas.hi
    );
    if let Some(p) = &r.proximity {
        outln!(
            "Current position: {} = {} (Regime #{}, interval {})",
            r.atlas.axis,
            p.at,
            p.active_regime,
            p.regime_interval
        );
        match &p.nearest_lower {
            Some((dist, b)) => outln!(
                "  Nearest lower boundary: -{} at {} [{}]",
                dist,
                b.at,
                b.kind.as_str()
            ),
            None => outln!("  Nearest lower boundary: none (at lower edge)"),
        }
        match &p.nearest_upper {
            Some((dist, b)) => outln!(
                "  Nearest upper boundary: +{} at {} [{}]",
                dist,
                b.at,
                b.kind.as_str()
            ),
            None => outln!("  Nearest upper boundary: none (at upper edge)"),
        }
        outln!();
    }
    if r.atlas.boundaries.is_empty() {
        outln!("No regime boundaries in range.");
    } else {
        outln!("All boundaries ({}):", r.atlas.boundaries.len());
        for b in &r.atlas.boundaries {
            print_boundary_line(b);
        }
    }
}

fn print_scenario_diff(d: &ScenarioDiff) {
    outln!("Graphula Scenario Diff — {}", d.graph_id);
    outln!("Outputs (Scenario A -> Scenario B):");
    for (oid, va) in &d.a.outputs {
        let vb = &d.b.outputs[oid];
        if let Some(Some(r)) = d.output_deltas.get(oid) {
            let delta = if r.is_positive() {
                format!("+{}", r)
            } else {
                r.to_exact_string()
            };
            let slope_str = d
                .slope_deltas
                .get(oid)
                .map(|sd| {
                    let s = if sd.is_positive() {
                        format!("+{}", sd)
                    } else {
                        sd.to_exact_string()
                    };
                    format!("  (Δmarginal slope: {})", s)
                })
                .unwrap_or_default();
            outln!("  {:22}: {} -> {}  [Δ {}]{}", oid, va, vb, delta, slope_str);
        } else if let Some((from, to)) = d.label_changes.get(oid) {
            outln!("  {:22}: \"{}\" -> \"{}\"  [LABEL FLIP]", oid, from, to);
        } else if let Some((added, removed)) = d.tag_changes.get(oid) {
            let mut parts = Vec::new();
            for t in added {
                parts.push(format!("+{}", t));
            }
            for t in removed {
                parts.push(format!("-{}", t));
            }
            outln!("  {:22}: {} -> {}  [{}]", oid, va, vb, parts.join(" "));
        } else {
            outln!("  {:22}: {} -> {}  [unchanged]", oid, va, vb);
        }
    }
    if !d.activated_branches.is_empty() {
        let list: Vec<&str> = d.activated_branches.iter().map(|s| s.as_str()).collect();
        outln!("Activated branches:   +{}", list.join(", +"));
    }
    if !d.deactivated_branches.is_empty() {
        let list: Vec<&str> = d.deactivated_branches.iter().map(|s| s.as_str()).collect();
        outln!("Deactivated branches: -{}", list.join(", -"));
    }
}

fn print_verify_report(r: &VerifyReport) {
    outln!(
        "Graphula Oracle Verification — {} vs rule '{}' (output: {})",
        r.graph_id,
        r.rule,
        r.output
    );
    outln!(
        "Witnesses: {}/{} passed ({})",
        r.passed,
        r.total_witnesses,
        if r.mismatches.is_empty() {
            "PASS"
        } else {
            "FAIL"
        }
    );
    for m in &r.mismatches {
        outln!(
            "  MISMATCH [{}] {}: expected {}, oracle returned {}",
            m.witness_id,
            m.label,
            m.expected,
            m.actual
        );
    }
}

fn print_probe_report(r: &ProbeReport) {
    outln!(
        "Graphula Adaptive Oracle Probe — rule '{}' (axis: {} in [{}, {}])",
        r.rule,
        r.axis,
        r.lo,
        r.hi
    );
    outln!(
        "Oracle queries: {} | Discovered regimes: {} | Boundaries: {}\n",
        r.total_oracle_queries,
        r.regimes.len(),
        r.discovered_boundaries.len()
    );
    for reg in &r.regimes {
        let desc = match &reg.model {
            ProbedModel::Affine(aff) => {
                format!("{}  (slope={})", aff.to_formula_string(&r.axis), aff.slope)
            }
            ProbedModel::Sym(s) => format!("\"{}\"", s),
            ProbedModel::Set(set) => {
                let items: Vec<&str> = set.iter().map(|x| x.as_str()).collect();
                format!("{{{}}}", items.join(", "))
            }
            ProbedModel::Unresolved(m) => format!("unresolved({})", m),
            ProbedModel::OutsideScope(b) => format!("outsideScope({})", b),
            ProbedModel::UnresolvedSplit => "transition_bracket".to_string(),
        };
        outln!("  Regime #{}: {}  =>  {}", reg.index, reg.interval, desc);
    }
}

#[cfg(test)]
mod cli_help_tests {
    use super::*;

    #[test]
    fn subcommand_usage_covers_key_commands_and_skips_oracle_arg() {
        for sub in ["batch", "tune", "local-cell", "eval", "version"] {
            let txt = subcommand_usage(sub).unwrap_or_else(|| panic!("missing usage for {sub}"));
            assert!(
                txt.contains(&format!("graphula {sub}")),
                "unexpected usage for {sub}: {txt}"
            );
        }
        assert!(subcommand_usage("nonexistent-subcmd").is_none());
        assert!(requests_subcommand_help(&["--help".to_string()]));
        assert!(requests_subcommand_help(&["-h".to_string()]));
        assert!(!requests_subcommand_help(&[
            "--oracle".to_string(),
            "--help".to_string()
        ]));
        assert!(!requests_subcommand_help(&[
            "--".to_string(),
            "--help".to_string()
        ]));
    }
}
