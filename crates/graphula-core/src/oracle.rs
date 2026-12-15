use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use graphula_ir::{parse_json, FormulaGraph, JsonValue, Outcome, Rational, WITNESS_SCHEMA_V1};

use crate::engine::{discretize_1d, eval_point, StateInput};
use crate::pwa::{Affine, CoreError, Interval, ScalarValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessRequest {
    pub id: String,
    pub rule: String,
    pub context: BTreeMap<String, String>,
    pub circumstances: BTreeMap<String, String>,
    pub params: BTreeMap<String, Option<Rational>>,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessResponse {
    pub id: String,
    pub rule: String,
    pub unit: String,
    pub outcome: Outcome<ScalarValue>,
    pub source_revision: Option<String>,
    pub engine_revision: Option<String>,
    pub citations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessMismatch {
    pub witness_id: String,
    pub label: String,
    pub axis_value: Option<Rational>,
    pub expected: Outcome<ScalarValue>,
    pub actual: Outcome<ScalarValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub graph_id: String,
    pub rule: String,
    pub output: String,
    pub total_witnesses: usize,
    pub passed: usize,
    pub mismatches: Vec<WitnessMismatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbedModel {
    Affine(Affine),
    Sym(String),
    Set(BTreeSet<String>),
    Unresolved(String),
    OutsideScope(String),
    UnresolvedSplit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbedRegime {
    pub index: usize,
    pub interval: Interval,
    pub model: ProbedModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    pub rule: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub total_oracle_queries: usize,
    pub regimes: Vec<ProbedRegime>,
    pub discovered_boundaries: Vec<Rational>,
}

fn request_to_json(req: &WitnessRequest) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert(
        "schema".to_string(),
        JsonValue::Str(WITNESS_SCHEMA_V1.to_string()),
    );
    obj.insert("id".to_string(), JsonValue::Str(req.id.clone()));
    obj.insert("rule".to_string(), JsonValue::Str(req.rule.clone()));
    obj.insert(
        "context".to_string(),
        JsonValue::Object(
            req.context
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.clone())))
                .collect(),
        ),
    );
    obj.insert(
        "circumstances".to_string(),
        JsonValue::Object(
            req.circumstances
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.clone())))
                .collect(),
        ),
    );
    obj.insert(
        "params".to_string(),
        JsonValue::Object(
            req.params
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
    obj.insert("unit".to_string(), JsonValue::Str(req.unit.clone()));
    JsonValue::Object(obj)
}

fn parse_outcome_json(val: &JsonValue) -> Result<Outcome<ScalarValue>, CoreError> {
    let obj = match val {
        JsonValue::Object(m) => m,
        _ => {
            return Err(CoreError::Oracle(
                "outcome must be a JSON object".to_string(),
            ))
        }
    };
    let status = match obj.get("status") {
        Some(JsonValue::Str(s)) => s.as_str(),
        _ => {
            return Err(CoreError::Oracle(
                "outcome missing string 'status'".to_string(),
            ))
        }
    };
    match status {
        "determined" => {
            if let Some(v) = obj.get("value") {
                let r = match v {
                    JsonValue::Str(s) => Rational::parse_exact(s)?,
                    JsonValue::Int(n) => Rational::from_int(*n),
                    JsonValue::Float(raw) => {
                        return Err(CoreError::Oracle(format!(
                            "oracle emitted forbidden JSON float '{}'",
                            raw
                        )))
                    }
                    _ => {
                        return Err(CoreError::Oracle(
                            "oracle outcome 'value' must be exact rational string or int"
                                .to_string(),
                        ))
                    }
                };
                Ok(Outcome::Determined(ScalarValue::Num(r)))
            } else if let Some(JsonValue::Str(s)) = obj.get("sym") {
                Ok(Outcome::Determined(ScalarValue::Sym(s.clone())))
            } else if let Some(JsonValue::Array(arr)) = obj.get("tags") {
                let mut set = BTreeSet::new();
                for item in arr {
                    match item {
                        JsonValue::Str(s) => {
                            set.insert(s.clone());
                        }
                        _ => {
                            return Err(CoreError::Oracle(
                                "oracle outcome 'tags' must contain strings".to_string(),
                            ))
                        }
                    }
                }
                Ok(Outcome::Determined(ScalarValue::Set(set)))
            } else {
                Err(CoreError::Oracle(
                    "determined outcome must include 'value', 'sym', or 'tags'".to_string(),
                ))
            }
        }
        "unresolved" => match obj.get("missing") {
            Some(JsonValue::Str(m)) => Ok(Outcome::Unresolved(m.clone())),
            _ => Err(CoreError::Oracle(
                "unresolved outcome missing string 'missing'".to_string(),
            )),
        },
        "outsideScope" => match obj.get("boundary") {
            Some(JsonValue::Str(b)) => Ok(Outcome::OutsideScope(b.clone())),
            _ => Err(CoreError::Oracle(
                "outsideScope outcome missing string 'boundary'".to_string(),
            )),
        },
        other => Err(CoreError::Oracle(format!(
            "unknown oracle outcome status '{}'",
            other
        ))),
    }
}

fn parse_response_line(line: &str) -> Result<WitnessResponse, CoreError> {
    let root = parse_json(line).map_err(|e| CoreError::Oracle(e.to_string()))?;
    let obj = match &root {
        JsonValue::Object(m) => m,
        _ => {
            return Err(CoreError::Oracle(
                "oracle response line must be a JSON object".to_string(),
            ))
        }
    };
    match obj.get("schema") {
        Some(JsonValue::Str(s)) if s == WITNESS_SCHEMA_V1 => {}
        other => {
            return Err(CoreError::Oracle(format!(
                "oracle response schema mismatch: expected '{}', got {:?}",
                WITNESS_SCHEMA_V1, other
            )))
        }
    }
    let id = match obj.get("id") {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => {
            return Err(CoreError::Oracle(
                "oracle response missing string 'id'".to_string(),
            ))
        }
    };
    let rule = match obj.get("rule") {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => {
            return Err(CoreError::Oracle(
                "oracle response missing string 'rule'".to_string(),
            ))
        }
    };
    let unit = match obj.get("unit") {
        Some(JsonValue::Str(s)) if !s.trim().is_empty() => s.clone(),
        _ => {
            return Err(CoreError::Oracle(
                "oracle response missing non-empty string 'unit' (implicit unit conversion is forbidden)"
                    .to_string(),
            ))
        }
    };
    let outcome = parse_outcome_json(
        obj.get("outcome")
            .ok_or_else(|| CoreError::Oracle("oracle response missing 'outcome'".to_string()))?,
    )?;
    let source_revision = match obj.get("source_revision") {
        Some(JsonValue::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let engine_revision = match obj.get("engine_revision") {
        Some(JsonValue::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let mut citations = Vec::new();
    if let Some(JsonValue::Array(arr)) = obj.get("citations") {
        for item in arr {
            if let JsonValue::Str(s) = item {
                citations.push(s.clone());
            }
        }
    }
    Ok(WitnessResponse {
        id,
        rule,
        unit,
        outcome,
        source_revision,
        engine_revision,
        citations,
    })
}

/// Wall-clock budget for one oracle batch invocation (spawn to exit).
///
/// An oracle that has not exited and closed its pipes within this time is killed and the call
/// fails with a timeout error. 60 s is far above the cost of any legitimate batch (the
/// reference oracle answers thousands of witnesses per second) while keeping a hung oracle
/// from hanging graphula forever.
pub const ORACLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum bytes accepted from the oracle's stdout in one batch (64 MiB).
///
/// A response line is a compact JSON object well under 1 KiB, and batches are bounded by the
/// probe/verify point budgets (tens of thousands of requests), so legitimate output is a few
/// MiB at most. 64 MiB leaves more than an order of magnitude of headroom while keeping memory
/// bounded against a flooding oracle.
pub const ORACLE_MAX_STDOUT_BYTES: usize = 64 * 1024 * 1024;

/// Maximum bytes retained from the oracle's stderr in one batch (1 MiB); stderr is only used
/// for diagnostics, so this is deliberately small.
pub const ORACLE_MAX_STDERR_BYTES: usize = 1024 * 1024;

/// Hard ceiling for `probe --max-depth`. Work grows roughly as 2^depth, so larger values are
/// rejected rather than silently running for ages. The CLI default is 8 and documented
/// examples use 12.
pub const MAX_PROBE_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy)]
struct OracleLimits {
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
}

const DEFAULT_LIMITS: OracleLimits = OracleLimits {
    timeout: ORACLE_TIMEOUT,
    max_stdout: ORACLE_MAX_STDOUT_BYTES,
    max_stderr: ORACLE_MAX_STDERR_BYTES,
};

/// Reads `r` to EOF keeping at most `cap` bytes. If more than `cap` bytes arrive it sets
/// `over`; it then stops reading (`drain_excess == false`, the caller kills the child) or keeps
/// draining and discarding the excess (`drain_excess == true`, so the child never blocks on a
/// full pipe and the truncated text is still returned).
fn read_capped<R: Read>(
    mut r: R,
    cap: usize,
    over: &AtomicBool,
    drain_excess: bool,
) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) => return Ok(buf),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.len() + n > cap {
            over.store(true, Ordering::SeqCst);
            if !drain_excess {
                return Ok(buf);
            }
            let keep = cap - buf.len();
            buf.extend_from_slice(&chunk[..keep]);
            continue;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Runs an external oracle command in batch JSONL mode over stdin/stdout.
///
/// Requests are written on a dedicated thread while stdout and stderr are drained
/// concurrently, so a large batch can never deadlock on a full pipe. The call is bounded by
/// [`ORACLE_TIMEOUT`] and [`ORACLE_MAX_STDOUT_BYTES`]; on either the child is killed.
pub fn invoke_oracle_batch(
    oracle_cmd: &str,
    requests: &[WitnessRequest],
) -> Result<Vec<WitnessResponse>, CoreError> {
    invoke_oracle_batch_with(oracle_cmd, requests, DEFAULT_LIMITS)
}

fn invoke_oracle_batch_with(
    oracle_cmd: &str,
    requests: &[WitnessRequest],
    limits: OracleLimits,
) -> Result<Vec<WitnessResponse>, CoreError> {
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(oracle_cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            CoreError::Oracle(format!("failed to spawn oracle '{}': {}", oracle_cmd, e))
        })?;

    let (stdin, stdout, stderr) =
        match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
            (Some(i), Some(o), Some(e)) => (i, o, e),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CoreError::Oracle("failed to open oracle pipes".to_string()));
            }
        };

    let payload: String = requests
        .iter()
        .map(|r| format!("{}\n", request_to_json(r).to_compact_string()))
        .collect();
    let over = Arc::new(AtomicBool::new(false));

    // Writer: owns stdin, closes it on drop. A broken pipe just means the oracle stopped
    // reading early; its exit status / output then explains why.
    let (wtx, wrx) = mpsc::channel::<Option<String>>();
    thread::spawn(move || {
        let mut stdin = stdin;
        let res = stdin
            .write_all(payload.as_bytes())
            .and_then(|_| stdin.flush());
        drop(stdin);
        let _ = wtx.send(match res {
            Err(e) if e.kind() != ErrorKind::BrokenPipe => Some(e.to_string()),
            _ => None,
        });
    });
    let (otx, orx) = mpsc::channel();
    let o_over = Arc::clone(&over);
    let max_stdout = limits.max_stdout;
    thread::spawn(move || {
        let _ = otx.send(read_capped(stdout, max_stdout, &o_over, false));
    });
    let (etx, erx) = mpsc::channel();
    let e_over = Arc::new(AtomicBool::new(false));
    let max_stderr = limits.max_stderr;
    thread::spawn(move || {
        let _ = etx.send(read_capped(stderr, max_stderr, &e_over, true));
    });

    let deadline = Instant::now() + limits.timeout;
    let fail_kill = |child: &mut std::process::Child, msg: String| {
        let _ = child.kill();
        let _ = child.wait();
        CoreError::Oracle(msg)
    };
    let status = loop {
        if over.load(Ordering::SeqCst) {
            return Err(fail_kill(
                &mut child,
                format!(
                    "oracle stdout exceeded the {} byte limit; oracle killed",
                    limits.max_stdout
                ),
            ));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {}
            Err(e) => {
                return Err(fail_kill(
                    &mut child,
                    format!("failed waiting on oracle process: {}", e),
                ))
            }
        }
        if Instant::now() >= deadline {
            return Err(fail_kill(
                &mut child,
                format!(
                    "oracle timed out after {} ms; oracle killed",
                    limits.timeout.as_millis()
                ),
            ));
        }
        thread::sleep(Duration::from_millis(2));
    };

    // The child has exited; collect the drained pipes. A grandchild holding a pipe open must
    // not extend the wall-clock budget, so wait only for what remains of it.
    let remaining = deadline.saturating_duration_since(Instant::now());
    let timeout_err = || {
        CoreError::Oracle(format!(
            "oracle timed out after {} ms; oracle killed",
            limits.timeout.as_millis()
        ))
    };
    let out_bytes = match orx.recv_timeout(remaining) {
        Ok(Ok(b)) => b,
        Ok(Err(e)) => {
            return Err(CoreError::Oracle(format!(
                "failed reading oracle stdout: {}",
                e
            )))
        }
        Err(_) => return Err(timeout_err()),
    };
    if over.load(Ordering::SeqCst) {
        return Err(CoreError::Oracle(format!(
            "oracle stdout exceeded the {} byte limit",
            limits.max_stdout
        )));
    }
    let err_bytes = erx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    let write_err = wrx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
        .flatten();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&err_bytes);
        return Err(CoreError::Oracle(format!(
            "oracle exited with status {}: {}",
            status,
            stderr.trim()
        )));
    }
    if let Some(e) = write_err {
        return Err(CoreError::Oracle(format!(
            "failed to write to oracle stdin: {}",
            e
        )));
    }
    let stdout = String::from_utf8(out_bytes)
        .map_err(|e| CoreError::Oracle(format!("oracle emitted invalid UTF-8: {}", e)))?;
    let lines: Vec<&str> = stdout
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() != requests.len() {
        return Err(CoreError::Oracle(format!(
            "oracle returned {} response lines for {} requests",
            lines.len(),
            requests.len()
        )));
    }
    let mut responses = Vec::with_capacity(lines.len());
    for (req, line) in requests.iter().zip(lines.iter()) {
        let resp = parse_response_line(line)?;
        if resp.id != req.id {
            return Err(CoreError::Oracle(format!(
                "oracle response id '{}' does not match request id '{}'",
                resp.id, req.id
            )));
        }
        if resp.unit != req.unit {
            return Err(CoreError::Oracle(format!(
                "oracle response unit '{}' does not match requested unit '{}' for witness '{}' (no implicit unit conversion)",
                resp.unit, req.unit, req.id
            )));
        }
        responses.push(resp);
    }
    Ok(responses)
}

fn is_on_grid(x: Rational, origin: Rational, step: Rational) -> Result<bool, CoreError> {
    let offset = x.checked_sub(origin)?.checked_div(step)?;
    Ok(offset.den() == 1)
}

fn snap_interior_grid(
    lo_intv: Rational,
    hi_intv: Rational,
    origin: Rational,
    step: Rational,
) -> Result<Option<Rational>, CoreError> {
    let mid = lo_intv
        .checked_add(hi_intv)?
        .checked_div(Rational::from_int(2))?;
    if is_on_grid(mid, origin, step)? {
        return Ok(Some(mid));
    }
    let q = mid.checked_sub(origin)?.checked_div(step)?;
    let floor_k = q.num().div_euclid(q.den());
    for k in [floor_k, floor_k + 1] {
        let cand = origin.checked_add(Rational::from_int(k).checked_mul(step)?)?;
        if cand > lo_intv && cand < hi_intv {
            return Ok(Some(cand));
        }
    }
    Ok(None)
}

/// Differentially verifies Graphula's exact 1D discretization against an external oracle process.
#[allow(clippy::too_many_arguments)]
pub fn verify_against_oracle(
    graph: &FormulaGraph,
    oracle_cmd: &str,
    rule: &str,
    axis: &str,
    lo: Rational,
    hi: Rational,
    state: &StateInput,
    output_node: &str,
    unit: &str,
    context: &BTreeMap<String, String>,
    grid: Option<Rational>,
) -> Result<VerifyReport, CoreError> {
    if let Some(step) = grid {
        if !step.is_positive() {
            return Err(CoreError::InvalidRange(format!(
                "verify --grid must be strictly positive, got {}",
                step
            )));
        }
    }
    let atlas = discretize_1d(graph, axis, lo, hi, state, &[output_node.to_string()])?;
    if !atlas.missing_circumstances.is_empty() {
        let names: Vec<&str> = atlas
            .missing_circumstances
            .iter()
            .map(|s| s.as_str())
            .collect();
        return Err(CoreError::InvalidInput(format!(
            "graphula.witness/v1 does not encode missing circumstances ({}); provide explicit circumstance values for verify",
            names.join(", ")
        )));
    }
    if !atlas.set_circumstances.is_empty() {
        let names: Vec<&str> = atlas.set_circumstances.keys().map(|s| s.as_str()).collect();
        return Err(CoreError::InvalidInput(format!(
            "graphula.witness/v1 does not encode set-valued circumstances ({})",
            names.join(", ")
        )));
    }

    // Collect deterministic witness points: every regime's lo, midpoint, and hi (deduplicated).
    let mut probe_pts: BTreeSet<Rational> = BTreeSet::new();
    for r in &atlas.regimes {
        match grid {
            None => {
                probe_pts.insert(r.interval.lo);
                probe_pts.insert(r.interval.midpoint()?);
                probe_pts.insert(r.interval.hi);
            }
            Some(step) => {
                if is_on_grid(r.interval.lo, lo, step)? {
                    probe_pts.insert(r.interval.lo);
                }
                if let Some(mid) = snap_interior_grid(r.interval.lo, r.interval.hi, lo, step)? {
                    probe_pts.insert(mid);
                }
                if is_on_grid(r.interval.hi, lo, step)? {
                    probe_pts.insert(r.interval.hi);
                }
            }
        }
    }

    let mut requests = Vec::with_capacity(probe_pts.len());
    let mut expected_list: Vec<(String, Option<Rational>, Outcome<ScalarValue>)> =
        Vec::with_capacity(probe_pts.len());

    for (idx, pt) in probe_pts.into_iter().enumerate() {
        let mut st = state.clone();
        st.params.insert(axis.to_string(), Some(pt));
        let eval = eval_point(graph, &st, None, &[output_node.to_string()])?;
        let wid = format!("w{}", idx);
        requests.push(WitnessRequest {
            id: wid.clone(),
            rule: rule.to_string(),
            context: context.clone(),
            circumstances: eval.circumstances.clone(),
            params: eval.params.clone(),
            unit: unit.to_string(),
        });
        expected_list.push((
            format!("{}={}", axis, pt),
            Some(pt),
            eval.outputs[output_node].clone(),
        ));
    }

    let responses = invoke_oracle_batch(oracle_cmd, &requests)?;
    let mut mismatches = Vec::new();
    let mut passed = 0usize;
    for ((label, axis_val, expected), resp) in expected_list.into_iter().zip(responses) {
        if expected == resp.outcome {
            passed += 1;
        } else {
            mismatches.push(WitnessMismatch {
                witness_id: resp.id,
                label,
                axis_value: axis_val,
                expected,
                actual: resp.outcome,
            });
        }
    }

    Ok(VerifyReport {
        graph_id: graph.id.clone(),
        rule: rule.to_string(),
        output: output_node.to_string(),
        total_witnesses: requests.len(),
        passed,
        mismatches,
    })
}

fn fit_collinear_model(
    pts: &[(Rational, &Outcome<ScalarValue>)],
) -> Result<Option<ProbedModel>, CoreError> {
    if pts.len() < 2 {
        return Ok(None);
    }
    let (Some(&(x0, first_out)), Some(&last)) = (pts.first(), pts.last()) else {
        return Ok(None);
    };
    match first_out {
        Outcome::Determined(ScalarValue::Num(y0)) => {
            let (x1, y1) = match last {
                (x, Outcome::Determined(ScalarValue::Num(y))) => (x, *y),
                _ => return Ok(None),
            };
            if x1 == x0 {
                return Ok(None);
            }
            let slope = y1.checked_sub(*y0)?.checked_div(x1.checked_sub(x0)?)?;
            let intercept = y0.checked_sub(slope.checked_mul(x0)?)?;
            let aff = Affine { slope, intercept };
            for (x, out) in pts {
                match out {
                    Outcome::Determined(ScalarValue::Num(y)) => {
                        if aff.eval(*x)? != *y {
                            return Ok(None);
                        }
                    }
                    _ => return Ok(None),
                }
            }
            Ok(Some(ProbedModel::Affine(aff)))
        }
        Outcome::Determined(ScalarValue::Sym(s)) => {
            if pts
                .iter()
                .all(|(_, o)| matches!(o, Outcome::Determined(ScalarValue::Sym(x)) if x == s))
            {
                Ok(Some(ProbedModel::Sym(s.clone())))
            } else {
                Ok(None)
            }
        }
        Outcome::Determined(ScalarValue::Set(set)) => {
            if pts
                .iter()
                .all(|(_, o)| matches!(o, Outcome::Determined(ScalarValue::Set(x)) if x == set))
            {
                Ok(Some(ProbedModel::Set(set.clone())))
            } else {
                Ok(None)
            }
        }
        Outcome::Unresolved(m) => {
            if pts
                .iter()
                .all(|(_, o)| matches!(o, Outcome::Unresolved(x) if x == m))
            {
                Ok(Some(ProbedModel::Unresolved(m.clone())))
            } else {
                Ok(None)
            }
        }
        Outcome::OutsideScope(b) => {
            if pts
                .iter()
                .all(|(_, o)| matches!(o, Outcome::OutsideScope(x) if x == b))
            {
                Ok(Some(ProbedModel::OutsideScope(b.clone())))
            } else {
                Ok(None)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_probe_batch(
    oracle_cmd: &str,
    rule: &str,
    axis: &str,
    circumstances: &BTreeMap<String, String>,
    fixed_params: &BTreeMap<String, Option<Rational>>,
    unit: &str,
    context: &BTreeMap<String, String>,
    pts: &[Rational],
    cache: &mut BTreeMap<Rational, Outcome<ScalarValue>>,
    total_queries: &mut usize,
) -> Result<(), CoreError> {
    let mut missing = Vec::new();
    for p in pts {
        if !cache.contains_key(p) && !missing.contains(p) {
            missing.push(*p);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let mut reqs = Vec::with_capacity(missing.len());
    for (idx, x) in missing.iter().enumerate() {
        let mut params = fixed_params.clone();
        params.insert(axis.to_string(), Some(*x));
        reqs.push(WitnessRequest {
            id: format!("p{}_{}", *total_queries, idx),
            rule: rule.to_string(),
            context: context.clone(),
            circumstances: circumstances.clone(),
            params,
            unit: unit.to_string(),
        });
    }
    *total_queries += reqs.len();
    let resps = invoke_oracle_batch(oracle_cmd, &reqs)?;
    for (x, r) in missing.into_iter().zip(resps) {
        cache.insert(x, r.outcome);
    }
    Ok(())
}

/// Adaptive 1D black-box oracle discretization via batched exact-rational bisection.
///
/// When `grid` is `Some(step)`, every queried axis point and refined intersection root is
/// restricted to exact integer multiples of `step` from `lo` (preventing fractional queries
/// against integer-domain oracles such as USD-cent `Nat` rules).
#[allow(clippy::too_many_arguments)]
pub fn probe_oracle_1d(
    oracle_cmd: &str,
    rule: &str,
    axis: &str,
    lo: Rational,
    hi: Rational,
    circumstances: &BTreeMap<String, String>,
    fixed_params: &BTreeMap<String, Option<Rational>>,
    unit: &str,
    context: &BTreeMap<String, String>,
    max_depth: usize,
    min_span: Rational,
    grid: Option<Rational>,
) -> Result<ProbeReport, CoreError> {
    if max_depth > MAX_PROBE_DEPTH {
        return Err(CoreError::InvalidRange(format!(
            "probe --max-depth {} exceeds the hard ceiling of {}",
            max_depth, MAX_PROBE_DEPTH
        )));
    }
    if lo >= hi {
        return Err(CoreError::InvalidRange(format!(
            "probe requires min ({}) < max ({})",
            lo, hi
        )));
    }
    if let Some(step) = grid {
        if !step.is_positive() {
            return Err(CoreError::InvalidRange(format!(
                "probe --grid must be strictly positive, got {}",
                step
            )));
        }
        let span_steps = hi.checked_sub(lo)?.checked_div(step)?;
        if span_steps.den() != 1 || span_steps.num() < 1 {
            return Err(CoreError::InvalidRange(format!(
                "probe range width ({}) must be a positive integer multiple of --grid ({})",
                hi.checked_sub(lo)?,
                step
            )));
        }
    }
    let mut cache: BTreeMap<Rational, Outcome<ScalarValue>> = BTreeMap::new();
    let mut total_queries = 0usize;

    let two = Rational::from_int(2);
    let mut frontier: Vec<(Rational, Rational, usize)> = vec![(lo, hi, 0)];
    let mut resolved: Vec<(Interval, ProbedModel)> = Vec::new();

    enum SpanPlan {
        Continuous {
            a: Rational,
            q1: Rational,
            m: Rational,
            q3: Rational,
            b: Rational,
            depth: usize,
        },
        GridShort {
            a: Rational,
            b: Rational,
            pts: Vec<Rational>,
            split_at: Option<Rational>,
            depth: usize,
        },
    }

    while !frontier.is_empty() {
        let mut batch_pts = Vec::new();
        let mut spans = Vec::with_capacity(frontier.len());
        for (a, b, depth) in &frontier {
            if let Some(step) = grid {
                let k_rat = b.checked_sub(*a)?.checked_div(step)?;
                let k = k_rat.num();
                if k >= 4 {
                    let m = a.checked_add(Rational::from_int(k / 2).checked_mul(step)?)?;
                    let q1 = a.checked_add(Rational::from_int(k / 4).checked_mul(step)?)?;
                    let three_k = k.checked_mul(3).ok_or_else(|| {
                        CoreError::InvalidRange(format!(
                            "probe --grid span of {} steps overflows exact arithmetic",
                            k
                        ))
                    })?;
                    let q3 = a.checked_add(Rational::from_int(three_k / 4).checked_mul(step)?)?;
                    batch_pts.extend([*a, q1, m, q3, *b]);
                    spans.push(SpanPlan::Continuous {
                        a: *a,
                        q1,
                        m,
                        q3,
                        b: *b,
                        depth: *depth,
                    });
                } else if k == 3 {
                    let p1 = a.checked_add(step)?;
                    let p2 = p1.checked_add(step)?;
                    batch_pts.extend([*a, p1, p2, *b]);
                    spans.push(SpanPlan::GridShort {
                        a: *a,
                        b: *b,
                        pts: vec![*a, p1, p2, *b],
                        split_at: Some(p1),
                        depth: *depth,
                    });
                } else if k == 2 {
                    let m = a.checked_add(step)?;
                    batch_pts.extend([*a, m, *b]);
                    spans.push(SpanPlan::GridShort {
                        a: *a,
                        b: *b,
                        pts: vec![*a, m, *b],
                        split_at: None,
                        depth: *depth,
                    });
                } else {
                    batch_pts.extend([*a, *b]);
                    spans.push(SpanPlan::GridShort {
                        a: *a,
                        b: *b,
                        pts: vec![*a, *b],
                        split_at: None,
                        depth: *depth,
                    });
                }
            } else {
                let m = a.checked_add(*b)?.checked_div(two)?;
                let q1 = a.checked_add(m)?.checked_div(two)?;
                let q3 = m.checked_add(*b)?.checked_div(two)?;
                batch_pts.extend([*a, q1, m, q3, *b]);
                spans.push(SpanPlan::Continuous {
                    a: *a,
                    q1,
                    m,
                    q3,
                    b: *b,
                    depth: *depth,
                });
            }
        }
        eval_probe_batch(
            oracle_cmd,
            rule,
            axis,
            circumstances,
            fixed_params,
            unit,
            context,
            &batch_pts,
            &mut cache,
            &mut total_queries,
        )?;

        let mut next_frontier = Vec::new();
        for plan in spans {
            match plan {
                SpanPlan::Continuous {
                    a,
                    q1,
                    m,
                    q3,
                    b,
                    depth,
                } => {
                    let samples = [
                        (a, &cache[&a]),
                        (q1, &cache[&q1]),
                        (m, &cache[&m]),
                        (q3, &cache[&q3]),
                        (b, &cache[&b]),
                    ];
                    if let Some(model) = fit_collinear_model(&samples)? {
                        resolved.push((Interval::closed(a, b)?, model));
                    } else if depth < max_depth && b.checked_sub(a)? > min_span {
                        next_frontier.push((a, m, depth + 1));
                        next_frontier.push((m, b, depth + 1));
                    } else {
                        let left_samples = [(a, &cache[&a]), (q1, &cache[&q1]), (m, &cache[&m])];
                        let right_samples = [(m, &cache[&m]), (q3, &cache[&q3]), (b, &cache[&b])];
                        if let Some(lm) = fit_collinear_model(&left_samples)? {
                            resolved.push((Interval::closed(a, m)?, lm));
                        } else {
                            resolved.push((Interval::closed(a, m)?, ProbedModel::UnresolvedSplit));
                        }
                        if let Some(rm) = fit_collinear_model(&right_samples)? {
                            resolved.push((Interval::closed(m, b)?, rm));
                        } else {
                            resolved.push((Interval::closed(m, b)?, ProbedModel::UnresolvedSplit));
                        }
                    }
                }
                SpanPlan::GridShort {
                    a,
                    b,
                    pts,
                    split_at,
                    depth,
                } => {
                    let samples: Vec<(Rational, &Outcome<ScalarValue>)> =
                        pts.iter().map(|p| (*p, &cache[p])).collect();
                    if samples.len() >= 3 {
                        if let Some(model) = fit_collinear_model(&samples)? {
                            resolved.push((Interval::closed(a, b)?, model));
                            continue;
                        }
                    }
                    if let Some(sp) = split_at {
                        if depth < max_depth && b.checked_sub(a)? > min_span {
                            next_frontier.push((a, sp, depth + 1));
                            next_frontier.push((sp, b, depth + 1));
                            continue;
                        }
                    }
                    resolved.push((Interval::closed(a, b)?, ProbedModel::UnresolvedSplit));
                }
            }
        }
        frontier = next_frontier;
    }

    resolved.sort_by_key(|(intv, _)| (intv.lo, intv.hi));

    let mut coalesced: Vec<(Interval, ProbedModel)> = Vec::new();
    for (intv, model) in resolved {
        if let Some((prev_intv, prev_model)) = coalesced.last_mut() {
            if *prev_model == model && prev_intv.hi == intv.lo {
                prev_intv.hi = intv.hi;
                continue;
            }
        }
        coalesced.push((intv, model));
    }

    let mut refined: Vec<(Interval, ProbedModel)> = Vec::new();
    let mut idx = 0usize;
    while idx < coalesced.len() {
        if idx + 2 < coalesced.len() && coalesced[idx + 1].1 == ProbedModel::UnresolvedSplit {
            if let (ProbedModel::Affine(fa), ProbedModel::Affine(fb)) =
                (&coalesced[idx].1, &coalesced[idx + 2].1)
            {
                let diff = fa.checked_sub(*fb)?;
                if !diff.slope.is_zero() {
                    let root = diff.intercept.checked_neg()?.checked_div(diff.slope)?;
                    let bracket = coalesced[idx + 1].0;
                    let grid_ok = match grid {
                        Some(step) => is_on_grid(root, lo, step)?,
                        None => true,
                    };
                    if grid_ok && root >= bracket.lo && root <= bracket.hi {
                        eval_probe_batch(
                            oracle_cmd,
                            rule,
                            axis,
                            circumstances,
                            fixed_params,
                            unit,
                            context,
                            &[root],
                            &mut cache,
                            &mut total_queries,
                        )?;
                        if let Outcome::Determined(ScalarValue::Num(y_root)) = &cache[&root] {
                            if fa.eval(root)? == *y_root && fb.eval(root)? == *y_root {
                                let left_intv = Interval::closed(coalesced[idx].0.lo, root)?;
                                refined.push((left_intv, coalesced[idx].1.clone()));
                                coalesced[idx + 2].0.lo = root;
                                idx += 2;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        refined.push(coalesced[idx].clone());
        idx += 1;
    }

    // Final coalesce pass.
    let mut final_list: Vec<(Interval, ProbedModel)> = Vec::new();
    for (intv, model) in refined {
        if let Some((prev_intv, prev_model)) = final_list.last_mut() {
            if *prev_model == model && prev_intv.hi == intv.lo {
                prev_intv.hi = intv.hi;
                continue;
            }
        }
        final_list.push((intv, model));
    }

    let regimes: Vec<ProbedRegime> = final_list
        .into_iter()
        .enumerate()
        .map(|(i, (interval, model))| ProbedRegime {
            index: i,
            interval,
            model,
        })
        .collect();
    let discovered_boundaries: Vec<Rational> =
        regimes.windows(2).map(|w| w[0].interval.hi).collect();

    Ok(ProbeReport {
        rule: rule.to_string(),
        axis: axis.to_string(),
        lo,
        hi,
        total_oracle_queries: total_queries,
        regimes,
        discovered_boundaries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(i: usize) -> WitnessRequest {
        WitnessRequest {
            id: format!("w{}", i),
            rule: "r".to_string(),
            context: BTreeMap::new(),
            circumstances: BTreeMap::new(),
            params: BTreeMap::new(),
            unit: "usd".to_string(),
        }
    }

    fn reqs(n: usize) -> Vec<WitnessRequest> {
        (0..n).map(req).collect()
    }

    const FAST: OracleLimits = OracleLimits {
        timeout: Duration::from_secs(10),
        max_stdout: ORACLE_MAX_STDOUT_BYTES,
        max_stderr: ORACLE_MAX_STDERR_BYTES,
    };

    /// Runs `f` on a thread and fails (instead of hanging the suite) if it takes > 20 s.
    fn guarded<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(20))
            .expect("oracle call hung (deadlock regression)")
    }

    #[test]
    fn large_batch_does_not_deadlock() {
        // The oracle floods ~2 MiB of stdout before reading any stdin, while the request
        // payload (~300 KiB) exceeds the pipe buffer: a write-all-then-read client deadlocks.
        let cmd = "head -c 2097152 /dev/zero | tr '\\0' 'x'; echo; cat >/dev/null";
        let r = guarded(move || invoke_oracle_batch(cmd, &reqs(2000)));
        // The junk output is not valid responses, but the call must return, not hang.
        assert!(r.is_err());
    }

    #[test]
    fn hung_oracle_times_out_and_is_killed() {
        let limits = OracleLimits {
            timeout: Duration::from_millis(300),
            ..FAST
        };
        let t = Instant::now();
        let r = guarded(move || invoke_oracle_batch_with("sleep 30", &reqs(1), limits));
        let msg = format!("{}", r.unwrap_err());
        assert!(msg.contains("timed out"), "{}", msg);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn flooding_oracle_hits_stdout_cap() {
        let limits = OracleLimits {
            max_stdout: 4096,
            ..FAST
        };
        let r = guarded(move || invoke_oracle_batch_with("yes", &reqs(1), limits));
        let msg = format!("{}", r.unwrap_err());
        assert!(msg.contains("exceeded"), "{}", msg);
    }

    #[test]
    fn noisy_stderr_is_truncated_not_blocking() {
        // ~4 MiB of stderr from the oracle process itself against a 1 KiB retention cap. The
        // excess must be drained and dropped: closing the pipe early would kill a chatty but
        // otherwise healthy oracle with SIGPIPE instead of letting it finish (exit 3 here).
        let limits = OracleLimits {
            max_stderr: 1024,
            ..FAST
        };
        let cmd =
            "i=0; while [ $i -lt 4096 ]; do printf '%01023d\\n' 0 >&2; i=$((i+1)); done; exit 3";
        let r = guarded(move || invoke_oracle_batch_with(cmd, &reqs(1), limits));
        let msg = format!("{}", r.unwrap_err());
        assert!(msg.contains("exit status: 3"), "{}", msg);
        assert!(
            msg.len() < 4096,
            "stderr not truncated: {} bytes",
            msg.len()
        );
    }

    #[test]
    fn oracle_failure_reports_stderr() {
        let r = guarded(|| invoke_oracle_batch_with("echo boom >&2; exit 3", &reqs(1), FAST));
        let msg = format!("{}", r.unwrap_err());
        assert!(msg.contains("boom"), "{}", msg);
    }

    fn probe(
        max_depth: usize,
        hi: Rational,
        grid: Option<Rational>,
    ) -> Result<ProbeReport, CoreError> {
        probe_oracle_1d(
            "false",
            "r",
            "x",
            Rational::from_int(0),
            hi,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "usd",
            &BTreeMap::new(),
            max_depth,
            Rational::ONE,
            grid,
        )
    }

    #[test]
    fn probe_depth_above_ceiling_is_rejected() {
        let e = probe(MAX_PROBE_DEPTH + 1, Rational::from_int(100), None).unwrap_err();
        assert!(matches!(e, CoreError::InvalidRange(_)));
        // At the ceiling the request is accepted and only fails later (oracle `false`).
        let e = probe(MAX_PROBE_DEPTH, Rational::from_int(100), None).unwrap_err();
        assert!(matches!(e, CoreError::Oracle(_)));
    }

    #[test]
    fn probe_grid_span_overflow_is_an_error_not_a_panic() {
        let hi = Rational::from_int(i128::MAX / 2);
        let e = probe(8, hi, Some(Rational::ONE)).unwrap_err();
        assert!(format!("{}", e).contains("overflow"), "{}", e);
    }
}
