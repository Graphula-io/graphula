use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::json::{parse_json, JsonError, JsonValue};
use crate::rational::{Rational, RationalError};

pub const SCHEMA_V1: &str = "graphula/v1";
pub const WITNESS_SCHEMA_V1: &str = "graphula.witness/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrError {
    Json(JsonError),
    Rational(RationalError),
    Schema(String),
    Validation(String),
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrError::Json(e) => write!(f, "{}", e),
            IrError::Rational(e) => write!(f, "{}", e),
            IrError::Schema(s) => write!(f, "schema error: {}", s),
            IrError::Validation(s) => write!(f, "validation error: {}", s),
        }
    }
}

impl std::error::Error for IrError {}

impl From<JsonError> for IrError {
    fn from(e: JsonError) -> Self {
        IrError::Json(e)
    }
}

impl From<RationalError> for IrError {
    fn from(e: RationalError) -> Self {
        IrError::Rational(e)
    }
}

/// Static value type of a FormulaGraph expression or node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Num,
    Sym,
    Set,
    /// Polymorphic epistemic/scope leaf (`unresolved`, `outside_scope`).
    Any,
}

impl ValueType {
    pub fn as_str(self) -> &'static str {
        match self {
            ValueType::Num => "num",
            ValueType::Sym => "sym",
            ValueType::Set => "set",
            ValueType::Any => "any",
        }
    }

    pub fn unify(self, other: ValueType) -> Option<ValueType> {
        match (self, other) {
            (ValueType::Any, x) | (x, ValueType::Any) => Some(x),
            (a, b) if a == b => Some(a),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamDef {
    pub name: String,
    pub unit: Option<String>,
    pub min: Option<Rational>,
    pub max: Option<Rational>,
    pub default: Option<Rational>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircumstanceKind {
    Scalar,
    Set,
}

impl CircumstanceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CircumstanceKind::Scalar => "scalar",
            CircumstanceKind::Set => "set",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircumstanceDef {
    pub name: String,
    pub kind: CircumstanceKind,
    pub values: Vec<String>,
    pub default: Option<String>,
    pub default_set: Option<BTreeSet<String>>,
}

impl CircumstanceDef {
    pub fn is_set(&self) -> bool {
        self.kind == CircumstanceKind::Set
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BracketTier {
    pub up_to: Option<Rational>,
    pub rate: Rational,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchCase {
    pub name: String,
    pub cond: Condition,
    pub then_expr: Expr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Cmp {
        op: CmpOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    SymEq {
        expr: Box<Expr>,
        value: String,
    },
    SymIn {
        expr: Box<Expr>,
        values: Vec<String>,
    },
    HasTag {
        expr: Box<Expr>,
        tag: String,
    },
    CircumstanceEq {
        name: String,
        value: String,
    },
    CircumstanceIn {
        name: String,
        values: Vec<String>,
    },
    SetIntersects {
        name: String,
        values: Vec<String>,
    },
    SetContains {
        name: String,
        values: Vec<String>,
    },
    SetSubset {
        name: String,
        values: Vec<String>,
    },
    ParamMissing(String),
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Const(Rational),
    Param(String),
    Sym(String),
    Tags(BTreeSet<String>),
    Ref(String),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Scale {
        factor: Rational,
        expr: Box<Expr>,
    },
    Mul(Box<Expr>, Box<Expr>),
    Min(Vec<Expr>),
    Max(Vec<Expr>),
    Clamp {
        expr: Box<Expr>,
        min: Rational,
        max: Rational,
    },
    TagIf {
        label: Option<String>,
        cond: Condition,
        tag: String,
    },
    SetUnion(Vec<Expr>),
    SetDiff(Box<Expr>, Box<Expr>),
    When {
        label: Option<String>,
        cond: Condition,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    FirstMatch {
        label: Option<String>,
        cases: Vec<MatchCase>,
        default_expr: Box<Expr>,
    },
    Brackets {
        label: Option<String>,
        input: Box<Expr>,
        tiers: Vec<BracketTier>,
    },
    LinearPhaseout {
        label: Option<String>,
        base: Box<Expr>,
        metric: Box<Expr>,
        start: Rational,
        end: Rational,
    },
    Unresolved(String),
    OutsideScope(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeDef {
    pub id: String,
    pub description: Option<String>,
    pub citations: Vec<String>,
    pub expr: Expr,
    pub value_type: ValueType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaGraph {
    pub schema: String,
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub domain: Option<String>,
    pub params: Vec<ParamDef>,
    pub circumstances: Vec<CircumstanceDef>,
    pub nodes: Vec<NodeDef>,
}

fn expect_object<'a>(
    val: &'a JsonValue,
    ctx: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, IrError> {
    match val {
        JsonValue::Object(m) => Ok(m),
        _ => Err(IrError::Schema(format!("expected JSON object at {}", ctx))),
    }
}

fn expect_array<'a>(val: &'a JsonValue, ctx: &str) -> Result<&'a Vec<JsonValue>, IrError> {
    match val {
        JsonValue::Array(a) => Ok(a),
        _ => Err(IrError::Schema(format!("expected JSON array at {}", ctx))),
    }
}

fn expect_string<'a>(val: &'a JsonValue, ctx: &str) -> Result<&'a str, IrError> {
    match val {
        JsonValue::Str(s) => Ok(s.as_str()),
        _ => Err(IrError::Schema(format!("expected JSON string at {}", ctx))),
    }
}

fn expect_rational(val: &JsonValue, ctx: &str) -> Result<Rational, IrError> {
    match val {
        JsonValue::Str(s) => Ok(Rational::parse_exact(s)?),
        JsonValue::Int(n) => Ok(Rational::from_int(*n)),
        JsonValue::Float(raw) => Err(IrError::Schema(format!(
            "floating-point JSON literal '{}' is forbidden at {}; encode exact decimals as strings",
            raw, ctx
        ))),
        _ => Err(IrError::Schema(format!(
            "expected exact rational string or integer at {}",
            ctx
        ))),
    }
}

fn get_req<'a>(
    obj: &'a BTreeMap<String, JsonValue>,
    field: &str,
    ctx: &str,
) -> Result<&'a JsonValue, IrError> {
    obj.get(field)
        .ok_or_else(|| IrError::Schema(format!("missing required field '{}' in {}", field, ctx)))
}

fn get_opt_string(
    obj: &BTreeMap<String, JsonValue>,
    field: &str,
    ctx: &str,
) -> Result<Option<String>, IrError> {
    match obj.get(field) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(v) => Ok(Some(
            expect_string(v, &format!("{}.{}", ctx, field))?.to_string(),
        )),
    }
}

fn get_opt_rational(
    obj: &BTreeMap<String, JsonValue>,
    field: &str,
    ctx: &str,
) -> Result<Option<Rational>, IrError> {
    match obj.get(field) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(v) => Ok(Some(expect_rational(v, &format!("{}.{}", ctx, field))?)),
    }
}

fn parse_condition(val: &JsonValue, ctx: &str) -> Result<Condition, IrError> {
    let obj = expect_object(val, ctx)?;
    let op = expect_string(get_req(obj, "op", ctx)?, &format!("{}.op", ctx))?;
    match op {
        "cmp" => {
            let cmp_str = expect_string(get_req(obj, "cmp", ctx)?, &format!("{}.cmp", ctx))?;
            let cmp = match cmp_str {
                "<" => CmpOp::Lt,
                "<=" => CmpOp::Le,
                "==" => CmpOp::Eq,
                ">=" => CmpOp::Ge,
                ">" => CmpOp::Gt,
                other => {
                    return Err(IrError::Schema(format!(
                        "unknown comparison operator '{}' in {}",
                        other, ctx
                    )))
                }
            };
            let lhs = Box::new(parse_expr(
                get_req(obj, "lhs", ctx)?,
                &format!("{}.lhs", ctx),
            )?);
            let rhs = Box::new(parse_expr(
                get_req(obj, "rhs", ctx)?,
                &format!("{}.rhs", ctx),
            )?);
            Ok(Condition::Cmp { op: cmp, lhs, rhs })
        }
        "sym_eq" => Ok(Condition::SymEq {
            expr: Box::new(parse_expr(
                get_req(obj, "expr", ctx)?,
                &format!("{}.expr", ctx),
            )?),
            value: expect_string(get_req(obj, "value", ctx)?, &format!("{}.value", ctx))?
                .to_string(),
        }),
        "sym_in" => {
            let expr = Box::new(parse_expr(
                get_req(obj, "expr", ctx)?,
                &format!("{}.expr", ctx),
            )?);
            let arr = expect_array(get_req(obj, "values", ctx)?, &format!("{}.values", ctx))?;
            let mut values = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                values.push(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
            }
            Ok(Condition::SymIn { expr, values })
        }
        "has_tag" => Ok(Condition::HasTag {
            expr: Box::new(parse_expr(
                get_req(obj, "expr", ctx)?,
                &format!("{}.expr", ctx),
            )?),
            tag: expect_string(get_req(obj, "tag", ctx)?, &format!("{}.tag", ctx))?.to_string(),
        }),
        "circumstance_eq" => Ok(Condition::CircumstanceEq {
            name: expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string(),
            value: expect_string(get_req(obj, "value", ctx)?, &format!("{}.value", ctx))?
                .to_string(),
        }),
        "circumstance_in" => {
            let name =
                expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string();
            let arr = expect_array(get_req(obj, "values", ctx)?, &format!("{}.values", ctx))?;
            let mut values = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                values.push(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
            }
            Ok(Condition::CircumstanceIn { name, values })
        }
        "set_intersects" => {
            let name =
                expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string();
            let arr = expect_array(get_req(obj, "values", ctx)?, &format!("{}.values", ctx))?;
            let mut values = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                values.push(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
            }
            Ok(Condition::SetIntersects { name, values })
        }
        "set_contains" => {
            let name =
                expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string();
            let has_val = obj.contains_key("value");
            let has_vals = obj.contains_key("values");
            if has_val && has_vals {
                return Err(IrError::Schema(format!(
                    "'set_contains' accepts either 'value' or 'values', not both in {}",
                    ctx
                )));
            }
            let values = if let Some(v) = obj.get("value") {
                vec![expect_string(v, &format!("{}.value", ctx))?.to_string()]
            } else if let Some(vs) = obj.get("values") {
                let arr = expect_array(vs, &format!("{}.values", ctx))?;
                let mut out = Vec::with_capacity(arr.len());
                for (i, item) in arr.iter().enumerate() {
                    out.push(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
                }
                out
            } else {
                return Err(IrError::Schema(format!(
                    "missing required field 'value' or 'values' in {}",
                    ctx
                )));
            };
            Ok(Condition::SetContains { name, values })
        }
        "set_subset" => {
            let name =
                expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string();
            let arr = expect_array(get_req(obj, "values", ctx)?, &format!("{}.values", ctx))?;
            let mut values = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                values.push(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
            }
            Ok(Condition::SetSubset { name, values })
        }
        "param_missing" => Ok(Condition::ParamMissing(
            expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string(),
        )),
        "and" => {
            let arr = expect_array(get_req(obj, "args", ctx)?, &format!("{}.args", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Schema(format!(
                    "'and' requires >= 1 arg in {}",
                    ctx
                )));
            }
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                out.push(parse_condition(item, &format!("{}.args[{}]", ctx, i))?);
            }
            Ok(Condition::And(out))
        }
        "or" => {
            let arr = expect_array(get_req(obj, "args", ctx)?, &format!("{}.args", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Schema(format!(
                    "'or' requires >= 1 arg in {}",
                    ctx
                )));
            }
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                out.push(parse_condition(item, &format!("{}.args[{}]", ctx, i))?);
            }
            Ok(Condition::Or(out))
        }
        "not" => Ok(Condition::Not(Box::new(parse_condition(
            get_req(obj, "cond", ctx)?,
            &format!("{}.cond", ctx),
        )?))),
        other => Err(IrError::Schema(format!(
            "unknown condition op '{}' in {}",
            other, ctx
        ))),
    }
}

fn parse_expr(val: &JsonValue, ctx: &str) -> Result<Expr, IrError> {
    let obj = expect_object(val, ctx)?;
    let op = expect_string(get_req(obj, "op", ctx)?, &format!("{}.op", ctx))?;
    match op {
        "const" => Ok(Expr::Const(expect_rational(
            get_req(obj, "value", ctx)?,
            &format!("{}.value", ctx),
        )?)),
        "param" => Ok(Expr::Param(
            expect_string(get_req(obj, "name", ctx)?, &format!("{}.name", ctx))?.to_string(),
        )),
        "sym" => Ok(Expr::Sym(
            expect_string(get_req(obj, "value", ctx)?, &format!("{}.value", ctx))?.to_string(),
        )),
        "tags" => {
            let arr = expect_array(get_req(obj, "values", ctx)?, &format!("{}.values", ctx))?;
            let mut set = BTreeSet::new();
            for (i, item) in arr.iter().enumerate() {
                set.insert(expect_string(item, &format!("{}.values[{}]", ctx, i))?.to_string());
            }
            Ok(Expr::Tags(set))
        }
        "ref" => Ok(Expr::Ref(
            expect_string(get_req(obj, "node", ctx)?, &format!("{}.node", ctx))?.to_string(),
        )),
        "add" => Ok(Expr::Add(
            Box::new(parse_expr(
                get_req(obj, "lhs", ctx)?,
                &format!("{}.lhs", ctx),
            )?),
            Box::new(parse_expr(
                get_req(obj, "rhs", ctx)?,
                &format!("{}.rhs", ctx),
            )?),
        )),
        "sub" => Ok(Expr::Sub(
            Box::new(parse_expr(
                get_req(obj, "lhs", ctx)?,
                &format!("{}.lhs", ctx),
            )?),
            Box::new(parse_expr(
                get_req(obj, "rhs", ctx)?,
                &format!("{}.rhs", ctx),
            )?),
        )),
        "scale" => Ok(Expr::Scale {
            factor: expect_rational(get_req(obj, "factor", ctx)?, &format!("{}.factor", ctx))?,
            expr: Box::new(parse_expr(
                get_req(obj, "expr", ctx)?,
                &format!("{}.expr", ctx),
            )?),
        }),
        "mul" => Ok(Expr::Mul(
            Box::new(parse_expr(
                get_req(obj, "lhs", ctx)?,
                &format!("{}.lhs", ctx),
            )?),
            Box::new(parse_expr(
                get_req(obj, "rhs", ctx)?,
                &format!("{}.rhs", ctx),
            )?),
        )),
        "min" | "max" => {
            let arr = expect_array(get_req(obj, "args", ctx)?, &format!("{}.args", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Schema(format!(
                    "'{}' requires >= 1 argument in {}",
                    op, ctx
                )));
            }
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                out.push(parse_expr(item, &format!("{}.args[{}]", ctx, i))?);
            }
            if op == "min" {
                Ok(Expr::Min(out))
            } else {
                Ok(Expr::Max(out))
            }
        }
        "clamp" => {
            let min = expect_rational(get_req(obj, "min", ctx)?, &format!("{}.min", ctx))?;
            let max = expect_rational(get_req(obj, "max", ctx)?, &format!("{}.max", ctx))?;
            if min > max {
                return Err(IrError::Validation(format!(
                    "clamp min ({}) exceeds max ({}) in {}",
                    min, max, ctx
                )));
            }
            Ok(Expr::Clamp {
                expr: Box::new(parse_expr(
                    get_req(obj, "expr", ctx)?,
                    &format!("{}.expr", ctx),
                )?),
                min,
                max,
            })
        }
        "tag_if" => Ok(Expr::TagIf {
            label: get_opt_string(obj, "label", ctx)?,
            cond: parse_condition(get_req(obj, "cond", ctx)?, &format!("{}.cond", ctx))?,
            tag: expect_string(get_req(obj, "tag", ctx)?, &format!("{}.tag", ctx))?.to_string(),
        }),
        "set_union" => {
            let arr = expect_array(get_req(obj, "args", ctx)?, &format!("{}.args", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Schema(format!(
                    "'set_union' requires >= 1 argument in {}",
                    ctx
                )));
            }
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                out.push(parse_expr(item, &format!("{}.args[{}]", ctx, i))?);
            }
            Ok(Expr::SetUnion(out))
        }
        "set_diff" => Ok(Expr::SetDiff(
            Box::new(parse_expr(
                get_req(obj, "lhs", ctx)?,
                &format!("{}.lhs", ctx),
            )?),
            Box::new(parse_expr(
                get_req(obj, "rhs", ctx)?,
                &format!("{}.rhs", ctx),
            )?),
        )),
        "when" => Ok(Expr::When {
            label: get_opt_string(obj, "label", ctx)?,
            cond: parse_condition(get_req(obj, "cond", ctx)?, &format!("{}.cond", ctx))?,
            then_expr: Box::new(parse_expr(
                get_req(obj, "then", ctx)?,
                &format!("{}.then", ctx),
            )?),
            else_expr: Box::new(parse_expr(
                get_req(obj, "else", ctx)?,
                &format!("{}.else", ctx),
            )?),
        }),
        "first_match" => {
            let label = get_opt_string(obj, "label", ctx)?;
            let arr = expect_array(get_req(obj, "cases", ctx)?, &format!("{}.cases", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Validation(format!(
                    "first_match requires >= 1 case in {}",
                    ctx
                )));
            }
            let mut cases = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let cctx = format!("{}.cases[{}]", ctx, i);
                let cobj = expect_object(item, &cctx)?;
                let name = expect_string(get_req(cobj, "name", &cctx)?, &format!("{}.name", cctx))?
                    .to_string();
                let cond =
                    parse_condition(get_req(cobj, "cond", &cctx)?, &format!("{}.cond", cctx))?;
                let then_expr =
                    parse_expr(get_req(cobj, "then", &cctx)?, &format!("{}.then", cctx))?;
                cases.push(MatchCase {
                    name,
                    cond,
                    then_expr,
                });
            }
            let default_expr = Box::new(parse_expr(
                get_req(obj, "default", ctx)?,
                &format!("{}.default", ctx),
            )?);
            Ok(Expr::FirstMatch {
                label,
                cases,
                default_expr,
            })
        }
        "brackets" => {
            let label = get_opt_string(obj, "label", ctx)?;
            let input = Box::new(parse_expr(
                get_req(obj, "input", ctx)?,
                &format!("{}.input", ctx),
            )?);
            let arr = expect_array(get_req(obj, "tiers", ctx)?, &format!("{}.tiers", ctx))?;
            if arr.is_empty() {
                return Err(IrError::Validation(format!(
                    "brackets requires at least one tier in {}",
                    ctx
                )));
            }
            let mut tiers = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let tctx = format!("{}.tiers[{}]", ctx, i);
                let tobj = expect_object(item, &tctx)?;
                let up_to = get_opt_rational(tobj, "up_to", &tctx)?;
                let rate =
                    expect_rational(get_req(tobj, "rate", &tctx)?, &format!("{}.rate", tctx))?;
                let tlabel = get_opt_string(tobj, "label", &tctx)?;
                tiers.push(BracketTier {
                    up_to,
                    rate,
                    label: tlabel,
                });
            }
            Ok(Expr::Brackets {
                label,
                input,
                tiers,
            })
        }
        "linear_phaseout" => {
            let start = expect_rational(get_req(obj, "start", ctx)?, &format!("{}.start", ctx))?;
            let end = expect_rational(get_req(obj, "end", ctx)?, &format!("{}.end", ctx))?;
            if start >= end {
                return Err(IrError::Validation(format!(
                    "linear_phaseout requires start ({}) < end ({}) in {}",
                    start, end, ctx
                )));
            }
            Ok(Expr::LinearPhaseout {
                label: get_opt_string(obj, "label", ctx)?,
                base: Box::new(parse_expr(
                    get_req(obj, "base", ctx)?,
                    &format!("{}.base", ctx),
                )?),
                metric: Box::new(parse_expr(
                    get_req(obj, "metric", ctx)?,
                    &format!("{}.metric", ctx),
                )?),
                start,
                end,
            })
        }
        "unresolved" => Ok(Expr::Unresolved(
            expect_string(get_req(obj, "missing", ctx)?, &format!("{}.missing", ctx))?.to_string(),
        )),
        "outside_scope" => Ok(Expr::OutsideScope(
            expect_string(get_req(obj, "boundary", ctx)?, &format!("{}.boundary", ctx))?
                .to_string(),
        )),
        other => Err(IrError::Schema(format!(
            "unknown expression op '{}' in {}",
            other, ctx
        ))),
    }
}

impl FormulaGraph {
    pub fn from_json_str(input: &str) -> Result<Self, IrError> {
        let root = parse_json(input)?;
        let obj = expect_object(&root, "root")?;
        let schema = expect_string(get_req(obj, "schema", "root")?, "root.schema")?.to_string();
        if schema != SCHEMA_V1 {
            return Err(IrError::Schema(format!(
                "unsupported schema '{}'; expected '{}'",
                schema, SCHEMA_V1
            )));
        }
        let id = expect_string(get_req(obj, "id", "root")?, "root.id")?.to_string();
        let title = expect_string(get_req(obj, "title", "root")?, "root.title")?.to_string();
        let description = get_opt_string(obj, "description", "root")?;
        let domain = get_opt_string(obj, "domain", "root")?;

        let mut params = Vec::new();
        if let Some(p_val) = obj.get("params") {
            let arr = expect_array(p_val, "root.params")?;
            for (i, item) in arr.iter().enumerate() {
                let pctx = format!("params[{}]", i);
                let pobj = expect_object(item, &pctx)?;
                params.push(ParamDef {
                    name: expect_string(get_req(pobj, "name", &pctx)?, &format!("{}.name", pctx))?
                        .to_string(),
                    unit: get_opt_string(pobj, "unit", &pctx)?,
                    min: get_opt_rational(pobj, "min", &pctx)?,
                    max: get_opt_rational(pobj, "max", &pctx)?,
                    default: get_opt_rational(pobj, "default", &pctx)?,
                });
            }
        }

        let mut circumstances = Vec::new();
        if let Some(c_val) = obj.get("circumstances") {
            let arr = expect_array(c_val, "root.circumstances")?;
            for (i, item) in arr.iter().enumerate() {
                let cctx = format!("circumstances[{}]", i);
                let cobj = expect_object(item, &cctx)?;
                let name = expect_string(get_req(cobj, "name", &cctx)?, &format!("{}.name", cctx))?
                    .to_string();
                let kind = match get_opt_string(cobj, "kind", &cctx)?.as_deref() {
                    None | Some("scalar") => CircumstanceKind::Scalar,
                    Some("set") => CircumstanceKind::Set,
                    Some(other) => {
                        return Err(IrError::Schema(format!(
                            "unknown circumstance kind '{}' in {} (expected 'scalar' or 'set')",
                            other, cctx
                        )))
                    }
                };
                let vals_arr =
                    expect_array(get_req(cobj, "values", &cctx)?, &format!("{}.values", cctx))?;
                let mut values = Vec::with_capacity(vals_arr.len());
                for (j, v) in vals_arr.iter().enumerate() {
                    values.push(expect_string(v, &format!("{}.values[{}]", cctx, j))?.to_string());
                }
                let (default, default_set) = match kind {
                    CircumstanceKind::Scalar => (get_opt_string(cobj, "default", &cctx)?, None),
                    CircumstanceKind::Set => match cobj.get("default") {
                        None | Some(JsonValue::Null) => (None, None),
                        Some(v) => {
                            let arr = expect_array(v, &format!("{}.default", cctx))?;
                            let mut set = BTreeSet::new();
                            for (j, item) in arr.iter().enumerate() {
                                let s = expect_string(item, &format!("{}.default[{}]", cctx, j))?
                                    .to_string();
                                if !set.insert(s.clone()) {
                                    return Err(IrError::Validation(format!(
                                        "duplicate value '{}' in default of set circumstance '{}'",
                                        s, name
                                    )));
                                }
                            }
                            (None, Some(set))
                        }
                    },
                };
                circumstances.push(CircumstanceDef {
                    name,
                    kind,
                    values,
                    default,
                    default_set,
                });
            }
        }

        let nodes_arr = expect_array(get_req(obj, "nodes", "root")?, "root.nodes")?;
        let mut nodes = Vec::with_capacity(nodes_arr.len());
        for (i, item) in nodes_arr.iter().enumerate() {
            let nctx = format!("nodes[{}]", i);
            let nobj = expect_object(item, &nctx)?;
            let nid =
                expect_string(get_req(nobj, "id", &nctx)?, &format!("{}.id", nctx))?.to_string();
            let ndesc = get_opt_string(nobj, "description", &nctx)?;
            let mut citations = Vec::new();
            if let Some(cits) = nobj.get("citations") {
                for (j, cv) in expect_array(cits, &format!("{}.citations", nctx))?
                    .iter()
                    .enumerate()
                {
                    citations.push(
                        expect_string(cv, &format!("{}.citations[{}]", nctx, j))?.to_string(),
                    );
                }
            }
            let expr = parse_expr(get_req(nobj, "expr", &nctx)?, &format!("{}.expr", nctx))?;
            nodes.push(NodeDef {
                id: nid,
                description: ndesc,
                citations,
                expr,
                value_type: ValueType::Any,
            });
        }

        let mut graph = FormulaGraph {
            schema,
            id,
            title,
            description,
            domain,
            params,
            circumstances,
            nodes,
        };
        graph.validate()?;
        Ok(graph)
    }

    pub fn validate(&mut self) -> Result<(), IrError> {
        if self.id.trim().is_empty() {
            return Err(IrError::Validation(
                "graph id must not be empty".to_string(),
            ));
        }
        let mut param_names = BTreeSet::new();
        for p in &self.params {
            if !param_names.insert(p.name.clone()) {
                return Err(IrError::Validation(format!(
                    "duplicate parameter '{}'",
                    p.name
                )));
            }
            if let (Some(min), Some(max)) = (p.min, p.max) {
                if min > max {
                    return Err(IrError::Validation(format!(
                        "parameter '{}' has min ({}) > max ({})",
                        p.name, min, max
                    )));
                }
            }
        }

        let mut circ_map: BTreeMap<String, (CircumstanceKind, BTreeSet<String>)> = BTreeMap::new();
        for c in &self.circumstances {
            if c.values.is_empty() {
                return Err(IrError::Validation(format!(
                    "circumstance '{}' must list at least one value",
                    c.name
                )));
            }
            let mut vals = BTreeSet::new();
            for v in &c.values {
                if !vals.insert(v.clone()) {
                    return Err(IrError::Validation(format!(
                        "duplicate value '{}' in circumstance '{}'",
                        v, c.name
                    )));
                }
            }
            match c.kind {
                CircumstanceKind::Scalar => {
                    if c.default_set.is_some() {
                        return Err(IrError::Validation(format!(
                            "scalar circumstance '{}' cannot have a set default",
                            c.name
                        )));
                    }
                    if let Some(def) = &c.default {
                        if !vals.contains(def) {
                            return Err(IrError::Validation(format!(
                                "default '{}' is not a declared value for circumstance '{}'",
                                def, c.name
                            )));
                        }
                    }
                }
                CircumstanceKind::Set => {
                    if c.default.is_some() {
                        return Err(IrError::Validation(format!(
                            "set circumstance '{}' cannot have a scalar default",
                            c.name
                        )));
                    }
                    if let Some(def_set) = &c.default_set {
                        for def in def_set {
                            if !vals.contains(def) {
                                return Err(IrError::Validation(format!(
                                    "default value '{}' is not in declared universe for set circumstance '{}'",
                                    def, c.name
                                )));
                            }
                        }
                    }
                }
            }
            if circ_map.insert(c.name.clone(), (c.kind, vals)).is_some() {
                return Err(IrError::Validation(format!(
                    "duplicate circumstance '{}'",
                    c.name
                )));
            }
        }

        if self.nodes.is_empty() {
            return Err(IrError::Validation(
                "graph must contain at least one node".to_string(),
            ));
        }

        // Enforce strict topological ordering (no forward refs or cycles) and static type safety.
        let mut defined_nodes: BTreeMap<String, ValueType> = BTreeMap::new();
        for node in &mut self.nodes {
            if defined_nodes.contains_key(&node.id) {
                return Err(IrError::Validation(format!(
                    "duplicate node id '{}'",
                    node.id
                )));
            }
            let inferred = validate_expr(
                &node.expr,
                &node.id,
                &param_names,
                &circ_map,
                &defined_nodes,
            )?;
            node.value_type = inferred;
            defined_nodes.insert(node.id.clone(), inferred);
        }
        Ok(())
    }

    pub fn param_def(&self, name: &str) -> Option<&ParamDef> {
        self.params.iter().find(|p| p.name == name)
    }

    pub fn circumstance_def(&self, name: &str) -> Option<&CircumstanceDef> {
        self.circumstances.iter().find(|c| c.name == name)
    }

    pub fn node_def(&self, id: &str) -> Option<&NodeDef> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

fn require_type(
    got: ValueType,
    expected: ValueType,
    node_id: &str,
    ctx: &str,
) -> Result<(), IrError> {
    if got.unify(expected).is_some() {
        Ok(())
    } else {
        Err(IrError::Validation(format!(
            "type mismatch in node '{}' ({}): expected {}, got {}",
            node_id,
            ctx,
            expected.as_str(),
            got.as_str()
        )))
    }
}

fn validate_condition(
    cond: &Condition,
    node_id: &str,
    params: &BTreeSet<String>,
    circs: &BTreeMap<String, (CircumstanceKind, BTreeSet<String>)>,
    defined_nodes: &BTreeMap<String, ValueType>,
) -> Result<(), IrError> {
    match cond {
        Condition::Cmp { lhs, rhs, .. } => {
            let lt = validate_expr(lhs, node_id, params, circs, defined_nodes)?;
            let rt = validate_expr(rhs, node_id, params, circs, defined_nodes)?;
            require_type(lt, ValueType::Num, node_id, "cmp.lhs")?;
            require_type(rt, ValueType::Num, node_id, "cmp.rhs")
        }
        Condition::SymEq { expr, .. } | Condition::SymIn { expr, .. } => {
            let et = validate_expr(expr, node_id, params, circs, defined_nodes)?;
            require_type(et, ValueType::Sym, node_id, "sym predicate")
        }
        Condition::HasTag { expr, .. } => {
            let et = validate_expr(expr, node_id, params, circs, defined_nodes)?;
            require_type(et, ValueType::Set, node_id, "has_tag")
        }
        Condition::CircumstanceEq { name, value } => {
            let (kind, vals) = circs.get(name).ok_or_else(|| {
                IrError::Validation(format!(
                    "node '{}' references unknown circumstance '{}'",
                    node_id, name
                ))
            })?;
            if *kind != CircumstanceKind::Scalar {
                return Err(IrError::Validation(format!(
                    "node '{}' uses scalar predicate circumstance_eq on set circumstance '{}'",
                    node_id, name
                )));
            }
            if !vals.contains(value) {
                return Err(IrError::Validation(format!(
                    "node '{}' checks undeclared value '{}' for circumstance '{}'",
                    node_id, value, name
                )));
            }
            Ok(())
        }
        Condition::CircumstanceIn { name, values } => {
            let (kind, vals) = circs.get(name).ok_or_else(|| {
                IrError::Validation(format!(
                    "node '{}' references unknown circumstance '{}'",
                    node_id, name
                ))
            })?;
            if *kind != CircumstanceKind::Scalar {
                return Err(IrError::Validation(format!(
                    "node '{}' uses scalar predicate circumstance_in on set circumstance '{}'",
                    node_id, name
                )));
            }
            for value in values {
                if !vals.contains(value) {
                    return Err(IrError::Validation(format!(
                        "node '{}' checks undeclared value '{}' for circumstance '{}'",
                        node_id, value, name
                    )));
                }
            }
            Ok(())
        }
        Condition::SetIntersects { name, values }
        | Condition::SetContains { name, values }
        | Condition::SetSubset { name, values } => {
            let (kind, vals) = circs.get(name).ok_or_else(|| {
                IrError::Validation(format!(
                    "node '{}' references unknown circumstance '{}'",
                    node_id, name
                ))
            })?;
            if *kind != CircumstanceKind::Set {
                return Err(IrError::Validation(format!(
                    "node '{}' uses set predicate on scalar circumstance '{}'",
                    node_id, name
                )));
            }
            for value in values {
                if !vals.contains(value) {
                    return Err(IrError::Validation(format!(
                        "node '{}' checks undeclared value '{}' for set circumstance '{}'",
                        node_id, value, name
                    )));
                }
            }
            Ok(())
        }
        Condition::ParamMissing(name) => {
            if !params.contains(name) {
                return Err(IrError::Validation(format!(
                    "node '{}' checks param_missing on unknown param '{}'",
                    node_id, name
                )));
            }
            Ok(())
        }
        Condition::And(args) | Condition::Or(args) => {
            for c in args {
                validate_condition(c, node_id, params, circs, defined_nodes)?;
            }
            Ok(())
        }
        Condition::Not(inner) => validate_condition(inner, node_id, params, circs, defined_nodes),
    }
}

fn validate_expr(
    expr: &Expr,
    node_id: &str,
    params: &BTreeSet<String>,
    circs: &BTreeMap<String, (CircumstanceKind, BTreeSet<String>)>,
    defined_nodes: &BTreeMap<String, ValueType>,
) -> Result<ValueType, IrError> {
    match expr {
        Expr::Const(_) => Ok(ValueType::Num),
        Expr::Sym(_) => Ok(ValueType::Sym),
        Expr::Tags(_) => Ok(ValueType::Set),
        Expr::Unresolved(_) | Expr::OutsideScope(_) => Ok(ValueType::Any),
        Expr::Param(name) => {
            if !params.contains(name) {
                return Err(IrError::Validation(format!(
                    "node '{}' references unknown param '{}'",
                    node_id, name
                )));
            }
            Ok(ValueType::Num)
        }
        Expr::Ref(target) => defined_nodes.get(target).copied().ok_or_else(|| {
            IrError::Validation(format!(
                "node '{}' references '{}' which is undefined or not topologically earlier (cycles forbidden)",
                node_id, target
            ))
        }),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) => {
            let ta = validate_expr(a, node_id, params, circs, defined_nodes)?;
            let tb = validate_expr(b, node_id, params, circs, defined_nodes)?;
            require_type(ta, ValueType::Num, node_id, "numeric binary op lhs")?;
            require_type(tb, ValueType::Num, node_id, "numeric binary op rhs")?;
            Ok(ValueType::Num)
        }
        Expr::Scale { expr, .. } | Expr::Clamp { expr, .. } => {
            let t = validate_expr(expr, node_id, params, circs, defined_nodes)?;
            require_type(t, ValueType::Num, node_id, "scale/clamp")?;
            Ok(ValueType::Num)
        }
        Expr::Min(args) | Expr::Max(args) => {
            for a in args {
                let t = validate_expr(a, node_id, params, circs, defined_nodes)?;
                require_type(t, ValueType::Num, node_id, "min/max arg")?;
            }
            Ok(ValueType::Num)
        }
        Expr::TagIf { cond, .. } => {
            validate_condition(cond, node_id, params, circs, defined_nodes)?;
            Ok(ValueType::Set)
        }
        Expr::SetUnion(args) => {
            for a in args {
                let t = validate_expr(a, node_id, params, circs, defined_nodes)?;
                require_type(t, ValueType::Set, node_id, "set_union arg")?;
            }
            Ok(ValueType::Set)
        }
        Expr::SetDiff(a, b) => {
            let ta = validate_expr(a, node_id, params, circs, defined_nodes)?;
            let tb = validate_expr(b, node_id, params, circs, defined_nodes)?;
            require_type(ta, ValueType::Set, node_id, "set_diff lhs")?;
            require_type(tb, ValueType::Set, node_id, "set_diff rhs")?;
            Ok(ValueType::Set)
        }
        Expr::When {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            validate_condition(cond, node_id, params, circs, defined_nodes)?;
            let tt = validate_expr(then_expr, node_id, params, circs, defined_nodes)?;
            let et = validate_expr(else_expr, node_id, params, circs, defined_nodes)?;
            tt.unify(et).ok_or_else(|| {
                IrError::Validation(format!(
                    "type mismatch in node '{}' when branches: then is {}, else is {}",
                    node_id,
                    tt.as_str(),
                    et.as_str()
                ))
            })
        }
        Expr::FirstMatch {
            cases,
            default_expr,
            ..
        } => {
            let mut unified = validate_expr(default_expr, node_id, params, circs, defined_nodes)?;
            for c in cases {
                validate_condition(&c.cond, node_id, params, circs, defined_nodes)?;
                let ct = validate_expr(&c.then_expr, node_id, params, circs, defined_nodes)?;
                unified = unified.unify(ct).ok_or_else(|| {
                    IrError::Validation(format!(
                        "type mismatch in node '{}' first_match case '{}': got {}, expected {}",
                        node_id,
                        c.name,
                        ct.as_str(),
                        unified.as_str()
                    ))
                })?;
            }
            Ok(unified)
        }
        Expr::Brackets { input, tiers, .. } => {
            let it = validate_expr(input, node_id, params, circs, defined_nodes)?;
            require_type(it, ValueType::Num, node_id, "brackets input")?;
            let mut prev = Rational::ZERO;
            for (idx, t) in tiers.iter().enumerate() {
                match t.up_to {
                    Some(cap) => {
                        if cap <= prev {
                            return Err(IrError::Validation(format!(
                                "node '{}' brackets tier {} has up_to ({}) <= previous ({})",
                                node_id, idx, cap, prev
                            )));
                        }
                        prev = cap;
                    }
                    None => {
                        if idx + 1 != tiers.len() {
                            return Err(IrError::Validation(format!(
                                "node '{}' brackets has unbounded tier (up_to: null) before final tier",
                                node_id
                            )));
                        }
                    }
                }
            }
            Ok(ValueType::Num)
        }
        Expr::LinearPhaseout { base, metric, .. } => {
            let bt = validate_expr(base, node_id, params, circs, defined_nodes)?;
            let mt = validate_expr(metric, node_id, params, circs, defined_nodes)?;
            require_type(bt, ValueType::Num, node_id, "linear_phaseout base")?;
            require_type(mt, ValueType::Num, node_id, "linear_phaseout metric")?;
            Ok(ValueType::Num)
        }
    }
}
