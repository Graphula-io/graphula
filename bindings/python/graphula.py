"""Zero-dependency Python 3 SDK for Graphula: exact GraphBuilder DSL + ctypes FFI bindings."""
from __future__ import annotations

import ctypes
from decimal import Decimal
from fractions import Fraction
import json
import os
from pathlib import Path
import sys
from typing import AbstractSet, Any, Dict, Iterable, List, Optional, Sequence, Tuple, Union

ExactScalar = Union[int, str, Decimal, Fraction]
GraphInput = Union["GraphBuilder", Dict[str, Any], str]


def exact(value: ExactScalar) -> str:
    """Convert an exact Python scalar (int, str, Decimal, Fraction) to a Graphula rational string.

    Raw Python `float` and `bool` are rejected fail-closed so IEEE-754 drift never enters a graph.
    """
    if isinstance(value, bool):
        raise TypeError("bool is not a valid exact numeric scalar")
    if isinstance(value, float):
        raise TypeError(
            f"floating-point value {value!r} is forbidden; pass str, int, Decimal, or Fraction"
        )
    if isinstance(value, int):
        return str(value)
    if isinstance(value, Fraction):
        return str(value.numerator) if value.denominator == 1 else f"{value.numerator}/{value.denominator}"
    if isinstance(value, Decimal):
        if not value.is_finite():
            raise ValueError(f"non-finite Decimal {value!r} is forbidden")
        return format(value, "f")
    if isinstance(value, str):
        s = value.strip()
        if not s:
            raise ValueError("exact scalar string cannot be empty")
        return s
    raise TypeError(f"unsupported exact scalar type {type(value).__name__}")


def _apply_strict_missing(req: Dict[str, Any], strict_missing: bool) -> None:
    if not isinstance(strict_missing, bool):
        raise TypeError(f"strict_missing must be a bool, got {type(strict_missing).__name__}")
    if strict_missing:
        req["strict_missing"] = True


CircumstanceValue = Union[str, Sequence[str], AbstractSet[str], None]


def _norm_circumstances(
    circumstances: Optional[Dict[str, CircumstanceValue]],
) -> Dict[str, Union[str, List[str], None]]:
    if not circumstances:
        return {}
    out: Dict[str, Union[str, List[str], None]] = {}
    for k, v in circumstances.items():
        if v is None:
            out[str(k)] = None
        elif isinstance(v, str):
            out[str(k)] = v
        elif isinstance(v, (list, tuple, set, frozenset)):
            items: List[str] = []
            for item in v:
                if not isinstance(item, str):
                    raise TypeError(
                        f"set circumstance {k!r} elements must be str, got {type(item).__name__}"
                    )
                items.append(item)
            if isinstance(v, (set, frozenset)):
                items.sort()
            out[str(k)] = items
        else:
            raise TypeError(
                f"circumstance {k!r} must be str, sequence/set of str, or None, got {type(v).__name__}"
            )
    return out


def _norm_params(params: Optional[Dict[str, Optional[ExactScalar]]]) -> Dict[str, Optional[str]]:
    if not params:
        return {}
    out: Dict[str, Optional[str]] = {}
    for k, v in params.items():
        out[k] = None if v is None else exact(v)
    return out


def _norm_records(records: Sequence[Dict[str, Any]]) -> List[Dict[str, Any]]:
    out: List[Dict[str, Any]] = []
    for row in records:
        item: Dict[str, Any] = {}
        if "id" in row:
            item["id"] = str(row["id"])
        if "circumstances" in row and row["circumstances"] is not None:
            item["circumstances"] = _norm_circumstances(row["circumstances"])
        if "params" in row and row["params"] is not None:
            item["params"] = _norm_params(row["params"])
        if "expected" in row and row["expected"] is not None:
            item["expected"] = row["expected"]
        out.append(item)
    return out


def _to_graph_payload(graph: GraphInput) -> Union[Dict[str, Any], str]:
    if isinstance(graph, GraphBuilder):
        return graph.to_dict()
    return graph


def _require_int(name: str, val: Any) -> int:
    if isinstance(val, bool) or not isinstance(val, int):
        raise TypeError(f"{name} must be an int, got {type(val).__name__}")
    return val


# --- Ergonomic Zero-Dependency GraphBuilder DSL ---


class Cond:
    """Immutable `graphula/v1` condition AST node with `&`, `|`, and `~` combinators."""

    def __init__(self, payload: Dict[str, Any]) -> None:
        self._payload = payload

    def to_dict(self) -> Dict[str, Any]:
        return self._payload

    def __and__(self, other: "Cond") -> "Cond":
        if not isinstance(other, Cond):
            return NotImplemented
        return Cond({"op": "and", "args": [self._payload, other._payload]})

    def __or__(self, other: "Cond") -> "Cond":
        if not isinstance(other, Cond):
            return NotImplemented
        return Cond({"op": "or", "args": [self._payload, other._payload]})

    def __invert__(self) -> "Cond":
        return Cond({"op": "not", "cond": self._payload})


def _as_expr(val: Union["Expr", ExactScalar]) -> "Expr":
    if isinstance(val, Expr):
        return val
    return const(val)


class Expr:
    """Immutable `graphula/v1` expression AST node with exact arithmetic and comparison operators."""

    def __init__(self, payload: Dict[str, Any]) -> None:
        self._payload = payload

    def to_dict(self) -> Dict[str, Any]:
        return self._payload

    def __add__(self, other: Union["Expr", ExactScalar]) -> "Expr":
        return Expr({"op": "add", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def __radd__(self, other: ExactScalar) -> "Expr":
        return Expr({"op": "add", "lhs": _as_expr(other)._payload, "rhs": self._payload})

    def __sub__(self, other: Union["Expr", ExactScalar]) -> "Expr":
        return Expr({"op": "sub", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def __rsub__(self, other: ExactScalar) -> "Expr":
        return Expr({"op": "sub", "lhs": _as_expr(other)._payload, "rhs": self._payload})

    def __mul__(self, other: Union["Expr", ExactScalar]) -> "Expr":
        if isinstance(other, Expr):
            return Expr({"op": "mul", "lhs": self._payload, "rhs": other._payload})
        return Expr({"op": "scale", "factor": exact(other), "expr": self._payload})

    def __rmul__(self, other: ExactScalar) -> "Expr":
        return Expr({"op": "scale", "factor": exact(other), "expr": self._payload})

    def __lt__(self, other: Union["Expr", ExactScalar]) -> Cond:
        return Cond({"op": "cmp", "cmp": "<", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def __le__(self, other: Union["Expr", ExactScalar]) -> Cond:
        return Cond({"op": "cmp", "cmp": "<=", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def __gt__(self, other: Union["Expr", ExactScalar]) -> Cond:
        return Cond({"op": "cmp", "cmp": ">", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def __ge__(self, other: Union["Expr", ExactScalar]) -> Cond:
        return Cond({"op": "cmp", "cmp": ">=", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def eq(self, other: Union["Expr", ExactScalar]) -> Cond:
        """Exact numeric equality comparison (`lhs == rhs`)."""
        return Cond({"op": "cmp", "cmp": "==", "lhs": self._payload, "rhs": _as_expr(other)._payload})

    def sym_eq(self, value: str) -> Cond:
        return Cond({"op": "sym_eq", "expr": self._payload, "value": value})

    def sym_in(self, values: Sequence[str]) -> Cond:
        return Cond({"op": "sym_in", "expr": self._payload, "values": list(values)})

    def has_tag(self, tag: str) -> Cond:
        return Cond({"op": "has_tag", "expr": self._payload, "tag": tag})

    def scale(self, factor: ExactScalar) -> "Expr":
        return Expr({"op": "scale", "factor": exact(factor), "expr": self._payload})

    def clamp(self, min_val: ExactScalar, max_val: ExactScalar) -> "Expr":
        return Expr({"op": "clamp", "expr": self._payload, "min": exact(min_val), "max": exact(max_val)})


def const(value: ExactScalar) -> Expr:
    return Expr({"op": "const", "value": exact(value)})


def param(name: str) -> Expr:
    return Expr({"op": "param", "name": name})


def ref(node: str) -> Expr:
    return Expr({"op": "ref", "node": node})


def sym(value: str) -> Expr:
    return Expr({"op": "sym", "value": value})


def tags(*values: str) -> Expr:
    return Expr({"op": "tags", "values": list(values)})


def min_of(*args: Union[Expr, ExactScalar]) -> Expr:
    return Expr({"op": "min", "args": [_as_expr(a)._payload for a in args]})


def max_of(*args: Union[Expr, ExactScalar]) -> Expr:
    return Expr({"op": "max", "args": [_as_expr(a)._payload for a in args]})


def when(
    cond: Cond,
    then_expr: Union[Expr, ExactScalar],
    else_expr: Union[Expr, ExactScalar],
    label: Optional[str] = None,
) -> Expr:
    d: Dict[str, Any] = {
        "op": "when",
        "cond": cond.to_dict(),
        "then": _as_expr(then_expr)._payload,
        "else": _as_expr(else_expr)._payload,
    }
    if label is not None:
        d["label"] = label
    return Expr(d)


def first_match(
    cases: Sequence[Tuple[str, Cond, Union[Expr, ExactScalar]]],
    default: Union[Expr, ExactScalar],
    label: Optional[str] = None,
) -> Expr:
    d: Dict[str, Any] = {
        "op": "first_match",
        "cases": [
            {"name": name, "cond": cond.to_dict(), "then": _as_expr(expr)._payload}
            for name, cond, expr in cases
        ],
        "default": _as_expr(default)._payload,
    }
    if label is not None:
        d["label"] = label
    return Expr(d)


def tag_if(cond: Cond, tag: str, label: Optional[str] = None) -> Expr:
    d: Dict[str, Any] = {"op": "tag_if", "cond": cond.to_dict(), "tag": tag}
    if label is not None:
        d["label"] = label
    return Expr(d)


def set_union(*args: Expr) -> Expr:
    return Expr({"op": "set_union", "args": [a._payload for a in args]})


def set_diff(lhs: Expr, rhs: Expr) -> Expr:
    return Expr({"op": "set_diff", "lhs": lhs._payload, "rhs": rhs._payload})


def brackets(
    input_expr: Union[Expr, ExactScalar],
    tiers: Sequence[Tuple[Optional[ExactScalar], ExactScalar, Optional[str]]],
    label: Optional[str] = None,
) -> Expr:
    tier_dicts = []
    for up_to, rate, tlabel in tiers:
        td: Dict[str, Any] = {"rate": exact(rate)}
        if up_to is not None:
            td["up_to"] = exact(up_to)
        if tlabel is not None:
            td["label"] = tlabel
        tier_dicts.append(td)
    d: Dict[str, Any] = {"op": "brackets", "input": _as_expr(input_expr)._payload, "tiers": tier_dicts}
    if label is not None:
        d["label"] = label
    return Expr(d)


def linear_phaseout(
    base: Union[Expr, ExactScalar],
    metric: Union[Expr, ExactScalar],
    start: ExactScalar,
    end: ExactScalar,
    label: Optional[str] = None,
) -> Expr:
    d: Dict[str, Any] = {
        "op": "linear_phaseout",
        "base": _as_expr(base)._payload,
        "metric": _as_expr(metric)._payload,
        "start": exact(start),
        "end": exact(end),
    }
    if label is not None:
        d["label"] = label
    return Expr(d)


def circumstance_eq(name: str, value: str) -> Cond:
    return Cond({"op": "circumstance_eq", "name": name, "value": value})


def circumstance_in(name: str, values: Sequence[str]) -> Cond:
    return Cond({"op": "circumstance_in", "name": name, "values": list(values)})


def set_intersects(name: str, values: Sequence[str]) -> Cond:
    if isinstance(values, (str, bytes)):
        raise TypeError("set_intersects values must be a sequence of strings, not str/bytes")
    return Cond({"op": "set_intersects", "name": name, "values": list(values)})


def set_contains(name: str, values: Union[str, Sequence[str]]) -> Cond:
    if isinstance(values, str):
        return Cond({"op": "set_contains", "name": name, "value": values})
    if isinstance(values, bytes):
        raise TypeError("set_contains values must be str or sequence of str, not bytes")
    return Cond({"op": "set_contains", "name": name, "values": list(values)})


def set_subset(name: str, values: Sequence[str]) -> Cond:
    if isinstance(values, (str, bytes)):
        raise TypeError("set_subset values must be a sequence of strings, not str/bytes")
    return Cond({"op": "set_subset", "name": name, "values": list(values)})


def param_missing(name: str) -> Cond:
    return Cond({"op": "param_missing", "name": name})


def unresolved(missing: str) -> Expr:
    return Expr({"op": "unresolved", "missing": missing})


def outside_scope(boundary: str) -> Expr:
    return Expr({"op": "outside_scope", "boundary": boundary})


class GraphBuilder:
    """Fluent builder for exact `graphula/v1` formula graphs in pure Python."""

    def __init__(
        self,
        graph_id: str,
        title: str,
        description: Optional[str] = None,
        domain: Optional[str] = None,
    ) -> None:
        self._id = graph_id
        self._title = title
        self._description = description
        self._domain = domain
        self._params: List[Dict[str, Any]] = []
        self._circumstances: List[Dict[str, Any]] = []
        self._nodes: List[Dict[str, Any]] = []

    def param(
        self,
        name: str,
        *,
        min: Optional[ExactScalar] = None,
        max: Optional[ExactScalar] = None,
        default: Optional[ExactScalar] = None,
        unit: Optional[str] = None,
    ) -> Expr:
        p: Dict[str, Any] = {"name": name}
        if unit is not None:
            p["unit"] = unit
        if min is not None:
            p["min"] = exact(min)
        if max is not None:
            p["max"] = exact(max)
        if default is not None:
            p["default"] = exact(default)
        self._params.append(p)
        return param(name)

    def circumstance(
        self,
        name: str,
        values: Sequence[str],
        *,
        default: Optional[str] = None,
    ) -> str:
        c: Dict[str, Any] = {"name": name, "values": list(values)}
        if default is not None:
            c["default"] = default
        self._circumstances.append(c)
        return name

    def set_circumstance(
        self,
        name: str,
        values: Sequence[str],
        *,
        default: Optional[Sequence[str]] = None,
    ) -> str:
        if isinstance(values, (str, bytes)):
            raise TypeError("set_circumstance values must be a sequence of strings, not str/bytes")
        c: Dict[str, Any] = {"name": name, "kind": "set", "values": list(values)}
        if default is not None:
            if isinstance(default, (str, bytes)):
                raise TypeError("set_circumstance default must be a sequence of strings, not str/bytes")
            c["default"] = list(default)
        self._circumstances.append(c)
        return name

    def node(
        self,
        node_id: str,
        expr: Union[Expr, ExactScalar],
        *,
        description: Optional[str] = None,
        citations: Optional[Iterable[str]] = None,
    ) -> Expr:
        n: Dict[str, Any] = {"id": node_id, "expr": _as_expr(expr).to_dict()}
        if description is not None:
            n["description"] = description
        if citations is not None:
            n["citations"] = list(citations)
        self._nodes.append(n)
        return ref(node_id)

    def to_dict(self) -> Dict[str, Any]:
        doc: Dict[str, Any] = {
            "schema": "graphula/v1",
            "id": self._id,
            "title": self._title,
            "params": self._params,
            "circumstances": self._circumstances,
            "nodes": self._nodes,
        }
        if self._description is not None:
            doc["description"] = self._description
        if self._domain is not None:
            doc["domain"] = self._domain
        return doc

    def to_json(self, indent: Optional[int] = 2) -> str:
        return json.dumps(self.to_dict(), indent=indent)


# --- Zero-Dependency ctypes FFI Wrapper ---


def _default_lib_path() -> Path:
    env_override = os.environ.get("GRAPHULA_LIB_PATH")
    if env_override:
        return Path(env_override)
    root = Path(__file__).resolve().parents[2]
    ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
    prefix = "" if os.name == "nt" else "lib"
    rel = root / "target" / "release" / f"{prefix}graphula_ffi{ext}"
    dbg = root / "target" / "debug" / f"{prefix}graphula_ffi{ext}"
    existing = [p for p in (rel, dbg) if p.exists()]
    if len(existing) == 2:
        # Prefer the most recently built artifact (preferring release on tie) so a
        # stale release build never shadows a freshly compiled debug build.
        return rel if rel.stat().st_mtime_ns >= dbg.stat().st_mtime_ns else dbg
    if existing:
        return existing[0]
    return dbg


class GraphulaFFI:
    """Thin zero-dependency ctypes binding around libgraphula_ffi JSON-in / JSON-out C ABI."""

    _JSON_ENDPOINTS = (
        "graphula_validate_json",
        "graphula_eval_json",
        "graphula_local_cell_json",
        "graphula_atlas_json",
        "graphula_atlas2d_json",
        "graphula_optimize_json",
        "graphula_optimize2d_json",
        "graphula_flip2d_json",
        "graphula_transition_json",
        "graphula_rank_axes_json",
        "graphula_batch_json",
        "graphula_omissions_json",
        "graphula_explain_json",
        "graphula_calibrate_json",
        "graphula_tune_json",
        "graphula_tune2d_json",
        "graphula_tune_line_json",
        "graphula_descent_json",
        "graphula_export_html_json",
    )

    def __init__(self, lib_path: Optional[Union[str, Path]] = None) -> None:
        path = Path(lib_path) if lib_path is not None else _default_lib_path()
        self._lib = ctypes.CDLL(str(path))
        self._lib.graphula_version.argtypes = []
        self._lib.graphula_version.restype = ctypes.c_char_p
        self._lib.graphula_free_string.argtypes = [ctypes.c_void_p]
        self._lib.graphula_free_string.restype = None

        for fn_name in self._JSON_ENDPOINTS:
            fn = getattr(self._lib, fn_name)
            fn.argtypes = [ctypes.c_char_p]
            fn.restype = ctypes.c_void_p

    @property
    def version(self) -> str:
        return self._lib.graphula_version().decode("utf-8")

    def _call(self, fn_name: str, payload: str) -> Dict[str, Any]:
        fn = getattr(self._lib, fn_name)
        raw_ptr = fn(payload.encode("utf-8"))
        if not raw_ptr:
            raise RuntimeError(f"{fn_name} returned NULL")
        try:
            text = ctypes.cast(raw_ptr, ctypes.c_char_p).value.decode("utf-8")
        finally:
            self._lib.graphula_free_string(raw_ptr)
        return json.loads(text)

    def validate(self, graph: GraphInput) -> Dict[str, Any]:
        g = _to_graph_payload(graph)
        raw = g if isinstance(g, str) else json.dumps(g, separators=(",", ":"))
        return self._call("graphula_validate_json", raw)

    def eval_point(
        self,
        graph: GraphInput,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
        fired_only: bool = False,
    ) -> Dict[str, Any]:
        if not isinstance(fired_only, bool):
            raise TypeError(f"fired_only must be a bool, got {type(fired_only).__name__}")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if fired_only:
            req["fired_only"] = True
        return self._call("graphula_eval_json", json.dumps(req, separators=(",", ":")))

    def local_cell(
        self,
        graph: GraphInput,
        axes: Optional[Sequence[str]] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        include_param_bounds: bool = True,
        compact: bool = False,
        step_wall: Optional[int] = None,
        nudge: Optional[ExactScalar] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        if not isinstance(include_param_bounds, bool):
            raise TypeError(
                f"include_param_bounds must be a bool, got {type(include_param_bounds).__name__}"
            )
        if not isinstance(compact, bool):
            raise TypeError(f"compact must be a bool, got {type(compact).__name__}")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
            "include_param_bounds": include_param_bounds,
        }
        if axes is not None:
            if isinstance(axes, (str, bytes)):
                raise TypeError("axes must be a sequence of axis names, not str or bytes")
            req["axes"] = [str(a) for a in axes]
        if compact:
            req["compact"] = True
        if step_wall is not None:
            req["step_wall"] = _require_int("step_wall", step_wall)
        if nudge is not None:
            req["nudge"] = exact(nudge)
        _apply_strict_missing(req, strict_missing)
        return self._call("graphula_local_cell_json", json.dumps(req, separators=(",", ":")))

    def atlas(
        self,
        graph: GraphInput,
        axis: str,
        min_val: Optional[ExactScalar] = None,
        max_val: Optional[ExactScalar] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis": axis,
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_val is not None:
            req["min"] = exact(min_val)
        if max_val is not None:
            req["max"] = exact(max_val)
        return self._call("graphula_atlas_json", json.dumps(req, separators=(",", ":")))

    def atlas2d(
        self,
        graph: GraphInput,
        axis_x: str,
        axis_y: str,
        min_x: Optional[ExactScalar] = None,
        max_x: Optional[ExactScalar] = None,
        min_y: Optional[ExactScalar] = None,
        max_y: Optional[ExactScalar] = None,
        max_cells: Optional[int] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis_x": axis_x,
            "axis_y": axis_y,
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_x is not None:
            req["min_x"] = exact(min_x)
        if max_x is not None:
            req["max_x"] = exact(max_x)
        if min_y is not None:
            req["min_y"] = exact(min_y)
        if max_y is not None:
            req["max_y"] = exact(max_y)
        if max_cells is not None:
            req["max_cells"] = _require_int("max_cells", max_cells)
        return self._call("graphula_atlas2d_json", json.dumps(req, separators=(",", ":")))

    def optimize(
        self,
        graph: GraphInput,
        axis: str,
        objective: str,
        direction: str,
        constraints: Optional[List[str]] = None,
        min_val: Optional[ExactScalar] = None,
        max_val: Optional[ExactScalar] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis": axis,
            "objective": objective,
            "direction": direction,
            "constraints": constraints or [],
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_val is not None:
            req["min"] = exact(min_val)
        if max_val is not None:
            req["max"] = exact(max_val)
        return self._call("graphula_optimize_json", json.dumps(req, separators=(",", ":")))

    def optimize2d(
        self,
        graph: GraphInput,
        axis_x: str,
        axis_y: str,
        objective: str,
        direction: str,
        constraints: Optional[List[str]] = None,
        *,
        min_x: Optional[ExactScalar] = None,
        max_x: Optional[ExactScalar] = None,
        min_y: Optional[ExactScalar] = None,
        max_y: Optional[ExactScalar] = None,
        max_cells: Optional[int] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis_x": axis_x,
            "axis_y": axis_y,
            "objective": objective,
            "direction": direction,
            "constraints": constraints or [],
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_x is not None:
            req["min_x"] = exact(min_x)
        if max_x is not None:
            req["max_x"] = exact(max_x)
        if min_y is not None:
            req["min_y"] = exact(min_y)
        if max_y is not None:
            req["max_y"] = exact(max_y)
        if max_cells is not None:
            req["max_cells"] = _require_int("max_cells", max_cells)
        return self._call("graphula_optimize2d_json", json.dumps(req, separators=(",", ":")))

    def flip2d(
        self,
        graph: GraphInput,
        axis_x: str,
        axis_y: str,
        at_x: ExactScalar,
        at_y: ExactScalar,
        targets: List[str],
        weight_x: ExactScalar = "1",
        weight_y: ExactScalar = "1",
        step: Optional[ExactScalar] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        min_x: Optional[ExactScalar] = None,
        max_x: Optional[ExactScalar] = None,
        min_y: Optional[ExactScalar] = None,
        max_y: Optional[ExactScalar] = None,
        max_cells: Optional[int] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis_x": axis_x,
            "axis_y": axis_y,
            "at_x": exact(at_x),
            "at_y": exact(at_y),
            "weight_x": exact(weight_x),
            "weight_y": exact(weight_y),
            "targets": targets,
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_x is not None:
            req["min_x"] = exact(min_x)
        if max_x is not None:
            req["max_x"] = exact(max_x)
        if min_y is not None:
            req["min_y"] = exact(min_y)
        if max_y is not None:
            req["max_y"] = exact(max_y)
        if max_cells is not None:
            req["max_cells"] = _require_int("max_cells", max_cells)
        if step is not None:
            req["step"] = exact(step)
        return self._call("graphula_flip2d_json", json.dumps(req, separators=(",", ":")))

    def transition(
        self,
        graph_a: GraphInput,
        graph_b: GraphInput,
        axis: str,
        min_val: Optional[ExactScalar] = None,
        max_val: Optional[ExactScalar] = None,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph_a": _to_graph_payload(graph_a),
            "graph_b": _to_graph_payload(graph_b),
            "axis": axis,
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if min_val is not None:
            req["min"] = exact(min_val)
        if max_val is not None:
            req["max"] = exact(max_val)
        return self._call("graphula_transition_json", json.dumps(req, separators=(",", ":")))

    def rank_axes(
        self,
        graph: GraphInput,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        return self._call("graphula_rank_axes_json", json.dumps(req, separators=(",", ":")))

    def batch(
        self,
        graph: GraphInput,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        compare_graph: Optional[GraphInput] = None,
        outputs: Optional[List[str]] = None,
        strict_missing: bool = False,
        fired_only: bool = False,
    ) -> Dict[str, Any]:
        if not isinstance(fired_only, bool):
            raise TypeError(f"fired_only must be a bool, got {type(fired_only).__name__}")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "outputs": outputs or [],
        }
        _apply_strict_missing(req, strict_missing)
        if fired_only:
            req["fired_only"] = True
        if compare_graph is not None:
            req["compare_graph"] = _to_graph_payload(compare_graph)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("batch requires either records or jsonl")
        return self._call("graphula_batch_json", json.dumps(req, separators=(",", ":")))

    def omissions(
        self,
        graph: GraphInput,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        outputs: Optional[List[str]] = None,
        absent_only: bool = False,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        if not isinstance(absent_only, bool):
            raise TypeError(f"absent_only must be a bool, got {type(absent_only).__name__}")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "outputs": outputs or [],
        }
        if absent_only:
            req["absent_only"] = True
        _apply_strict_missing(req, strict_missing)
        if jsonl is not None and records is not None:
            raise ValueError("omissions accepts either records or jsonl, not both")
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("omissions requires either records or jsonl")
        return self._call("graphula_omissions_json", json.dumps(req, separators=(",", ":")))

    def explain(
        self,
        graph: GraphInput,
        circumstances: Optional[Dict[str, CircumstanceValue]] = None,
        params: Optional[Dict[str, Optional[ExactScalar]]] = None,
        outputs: Optional[List[str]] = None,
        targets: Optional[List[str]] = None,
        step: Optional[ExactScalar] = None,
        *,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "circumstances": _norm_circumstances(circumstances),
            "params": _norm_params(params),
            "outputs": outputs or [],
            "targets": targets or [],
        }
        _apply_strict_missing(req, strict_missing)
        if step is not None:
            req["step"] = exact(step)
        return self._call("graphula_explain_json", json.dumps(req, separators=(",", ":")))

    def calibrate(
        self,
        graph: GraphInput,
        output: str,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        positive: Optional[str] = None,
        compare_graph: Optional[GraphInput] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "output": output,
        }
        _apply_strict_missing(req, strict_missing)
        if positive is not None:
            req["positive"] = positive
        if compare_graph is not None:
            req["compare_graph"] = _to_graph_payload(compare_graph)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("calibrate requires either records or jsonl")
        return self._call("graphula_calibrate_json", json.dumps(req, separators=(",", ":")))

    def tune(
        self,
        graph: GraphInput,
        axis: str,
        output: str,
        positive: str,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        min_val: Optional[ExactScalar] = None,
        max_val: Optional[ExactScalar] = None,
        objective: str = "f1",
        fp_cost: ExactScalar = "1",
        fn_cost: ExactScalar = "1",
        max_fpr: Optional[ExactScalar] = None,
        min_precision: Optional[ExactScalar] = None,
        min_recall: Optional[ExactScalar] = None,
        min_margin: Optional[ExactScalar] = None,
        held_out_records: Optional[Sequence[Dict[str, Any]]] = None,
        held_out_jsonl: Optional[str] = None,
        folds: Optional[int] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis": axis,
            "output": output,
            "positive": positive,
            "objective": objective,
            "fp_cost": exact(fp_cost),
            "fn_cost": exact(fn_cost),
        }
        _apply_strict_missing(req, strict_missing)
        if min_val is not None:
            req["min"] = exact(min_val)
        if max_val is not None:
            req["max"] = exact(max_val)
        if max_fpr is not None:
            req["max_fpr"] = exact(max_fpr)
        if min_precision is not None:
            req["min_precision"] = exact(min_precision)
        if min_recall is not None:
            req["min_recall"] = exact(min_recall)
        if min_margin is not None:
            req["min_margin"] = exact(min_margin)
        if held_out_jsonl is not None:
            req["held_out_jsonl"] = held_out_jsonl
        elif held_out_records is not None:
            req["held_out_records"] = _norm_records(held_out_records)
        if folds is not None:
            req["folds"] = _require_int("folds", folds)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("tune requires either records or jsonl")
        return self._call("graphula_tune_json", json.dumps(req, separators=(",", ":")))

    def tune2d(
        self,
        graph: GraphInput,
        axis_x: str,
        axis_y: str,
        output: str,
        positive: str,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        min_x: Optional[ExactScalar] = None,
        max_x: Optional[ExactScalar] = None,
        min_y: Optional[ExactScalar] = None,
        max_y: Optional[ExactScalar] = None,
        max_cells: Optional[int] = None,
        objective: str = "f1",
        fp_cost: ExactScalar = "1",
        fn_cost: ExactScalar = "1",
        max_fpr: Optional[ExactScalar] = None,
        min_precision: Optional[ExactScalar] = None,
        min_recall: Optional[ExactScalar] = None,
        min_margin: Optional[ExactScalar] = None,
        held_out_records: Optional[Sequence[Dict[str, Any]]] = None,
        held_out_jsonl: Optional[str] = None,
        folds: Optional[int] = None,
        strict_missing: bool = False,
        max_border_records: Optional[int] = None,
        all_border_records: bool = False,
    ) -> Dict[str, Any]:
        if not isinstance(all_border_records, bool):
            raise TypeError(
                f"all_border_records must be a bool, got {type(all_border_records).__name__}"
            )
        if all_border_records and max_border_records is not None:
            raise ValueError("all_border_records and max_border_records are mutually exclusive")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "axis_x": axis_x,
            "axis_y": axis_y,
            "output": output,
            "positive": positive,
            "objective": objective,
            "fp_cost": exact(fp_cost),
            "fn_cost": exact(fn_cost),
        }
        _apply_strict_missing(req, strict_missing)
        if all_border_records:
            req["all_border_records"] = True
        elif max_border_records is not None:
            req["max_border_records"] = _require_int("max_border_records", max_border_records)
        if min_x is not None:
            req["min_x"] = exact(min_x)
        if max_x is not None:
            req["max_x"] = exact(max_x)
        if min_y is not None:
            req["min_y"] = exact(min_y)
        if max_y is not None:
            req["max_y"] = exact(max_y)
        if max_cells is not None:
            req["max_cells"] = _require_int("max_cells", max_cells)
        if max_fpr is not None:
            req["max_fpr"] = exact(max_fpr)
        if min_precision is not None:
            req["min_precision"] = exact(min_precision)
        if min_recall is not None:
            req["min_recall"] = exact(min_recall)
        if min_margin is not None:
            req["min_margin"] = exact(min_margin)
        if held_out_jsonl is not None:
            req["held_out_jsonl"] = held_out_jsonl
        elif held_out_records is not None:
            req["held_out_records"] = _norm_records(held_out_records)
        if folds is not None:
            req["folds"] = _require_int("folds", folds)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("tune2d requires either records or jsonl")
        return self._call("graphula_tune2d_json", json.dumps(req, separators=(",", ":")))

    def tune_line(
        self,
        graph: GraphInput,
        direction: Dict[str, ExactScalar],
        output: str,
        positive: str,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        origin: Optional[Dict[str, ExactScalar]] = None,
        jsonl: Optional[str] = None,
        min_val: Optional[ExactScalar] = None,
        max_val: Optional[ExactScalar] = None,
        objective: str = "f1",
        fp_cost: ExactScalar = "1",
        fn_cost: ExactScalar = "1",
        max_fpr: Optional[ExactScalar] = None,
        min_precision: Optional[ExactScalar] = None,
        min_recall: Optional[ExactScalar] = None,
        min_margin: Optional[ExactScalar] = None,
        held_out_records: Optional[Sequence[Dict[str, Any]]] = None,
        held_out_jsonl: Optional[str] = None,
        folds: Optional[int] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "direction": {str(k): exact(v) for k, v in direction.items()},
            "output": output,
            "positive": positive,
            "objective": objective,
            "fp_cost": exact(fp_cost),
            "fn_cost": exact(fn_cost),
        }
        if origin is not None:
            req["origin"] = {str(k): exact(v) for k, v in origin.items()}
        _apply_strict_missing(req, strict_missing)
        if min_val is not None:
            req["min"] = exact(min_val)
        if max_val is not None:
            req["max"] = exact(max_val)
        if max_fpr is not None:
            req["max_fpr"] = exact(max_fpr)
        if min_precision is not None:
            req["min_precision"] = exact(min_precision)
        if min_recall is not None:
            req["min_recall"] = exact(min_recall)
        if min_margin is not None:
            req["min_margin"] = exact(min_margin)
        if held_out_jsonl is not None:
            req["held_out_jsonl"] = held_out_jsonl
        elif held_out_records is not None:
            req["held_out_records"] = _norm_records(held_out_records)
        if folds is not None:
            req["folds"] = _require_int("folds", folds)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("tune_line requires either records or jsonl")
        return self._call("graphula_tune_line_json", json.dumps(req, separators=(",", ":")))

    def descent(
        self,
        graph: GraphInput,
        params: Sequence[str],
        output: str,
        positive: str,
        records: Optional[Sequence[Dict[str, Any]]] = None,
        *,
        jsonl: Optional[str] = None,
        bounds: Optional[Dict[str, Tuple[ExactScalar, ExactScalar]]] = None,
        directions_preset: Optional[str] = None,
        directions: Optional[Sequence[Dict[str, ExactScalar]]] = None,
        start: Optional[Dict[str, ExactScalar]] = None,
        seed: Optional[int] = None,
        restarts: Optional[int] = None,
        max_iters: Optional[int] = None,
        objective: str = "f1",
        fp_cost: ExactScalar = "1",
        fn_cost: ExactScalar = "1",
        max_fpr: Optional[ExactScalar] = None,
        min_precision: Optional[ExactScalar] = None,
        min_recall: Optional[ExactScalar] = None,
        min_margin: Optional[ExactScalar] = None,
        held_out_records: Optional[Sequence[Dict[str, Any]]] = None,
        held_out_jsonl: Optional[str] = None,
        strict_missing: bool = False,
    ) -> Dict[str, Any]:
        if isinstance(params, (str, bytes)):
            raise TypeError("params must be a sequence of parameter names, not str or bytes")
        req: Dict[str, Any] = {
            "graph": _to_graph_payload(graph),
            "params": [str(p) for p in params],
            "output": output,
            "positive": positive,
            "objective": objective,
            "fp_cost": exact(fp_cost),
            "fn_cost": exact(fn_cost),
        }
        _apply_strict_missing(req, strict_missing)
        if bounds is not None:
            req["bounds"] = {
                str(k): {"min": exact(lo), "max": exact(hi)} for k, (lo, hi) in bounds.items()
            }
        if directions_preset is not None:
            req["directions_preset"] = str(directions_preset)
        if directions is not None:
            req["directions"] = [
                {str(k): exact(v) for k, v in d.items()} for d in directions
            ]
        if start is not None:
            req["start"] = {str(k): exact(v) for k, v in start.items()}
        if seed is not None:
            req["seed"] = _require_int("seed", seed)
        if restarts is not None:
            req["restarts"] = _require_int("restarts", restarts)
        if max_iters is not None:
            req["max_iters"] = _require_int("max_iters", max_iters)
        if max_fpr is not None:
            req["max_fpr"] = exact(max_fpr)
        if min_precision is not None:
            req["min_precision"] = exact(min_precision)
        if min_recall is not None:
            req["min_recall"] = exact(min_recall)
        if min_margin is not None:
            req["min_margin"] = exact(min_margin)
        if held_out_jsonl is not None:
            req["held_out_jsonl"] = held_out_jsonl
        elif held_out_records is not None:
            req["held_out_records"] = _norm_records(held_out_records)
        if jsonl is not None:
            req["jsonl"] = jsonl
        elif records is not None:
            req["records"] = _norm_records(records)
        else:
            raise ValueError("descent requires either records or jsonl")
        return self._call("graphula_descent_json", json.dumps(req, separators=(",", ":")))

    def export_html(
        self,
        mode: str,
        graph: GraphInput,
        **kwargs: Any,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {"mode": mode, "graph": _to_graph_payload(graph)}
        for k, v in kwargs.items():
            if k == "strict_missing":
                _apply_strict_missing(req, v)
                continue
            if v is None:
                continue
            if k == "circumstances":
                req["circumstances"] = _norm_circumstances(v)
            elif k == "params":
                req["params"] = _norm_params(v)
            elif k == "records":
                req["records"] = _norm_records(v)
            elif k == "max_cells":
                req[k] = _require_int("max_cells", v)
            elif k in (
                "min",
                "max",
                "min_x",
                "max_x",
                "min_y",
                "max_y",
                "flip_at_x",
                "flip_at_y",
                "weight_x",
                "weight_y",
                "step",
                "fp_cost",
                "fn_cost",
                "max_fpr",
                "min_precision",
                "min_recall",
                "min_margin",
            ):
                req[k] = exact(v)
            else:
                req[k] = v
        return self._call("graphula_export_html_json", json.dumps(req, separators=(",", ":")))
