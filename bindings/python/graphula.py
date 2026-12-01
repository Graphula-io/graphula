"""Zero-dependency Python 3 ctypes wrapper for libgraphula_ffi."""
from __future__ import annotations

import ctypes
import json
import os
from pathlib import Path
import sys
from typing import Any, Dict, List, Optional


def _default_lib_path() -> Path:
    root = Path(__file__).resolve().parents[2]
    ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
    prefix = "" if os.name == "nt" else "lib"
    for profile in ("release", "debug"):
        cand = root / "target" / profile / f"{prefix}graphula_ffi{ext}"
        if cand.exists():
            return cand
    return root / "target" / "debug" / f"{prefix}graphula_ffi{ext}"


class GraphulaFFI:
    """Thin ctypes binding around libgraphula_ffi JSON-in / JSON-out C ABI."""

    def __init__(self, lib_path: Optional[str | Path] = None) -> None:
        path = Path(lib_path) if lib_path is not None else _default_lib_path()
        self._lib = ctypes.CDLL(str(path))
        self._lib.graphula_version.argtypes = []
        self._lib.graphula_version.restype = ctypes.c_char_p
        self._lib.graphula_free_string.argtypes = [ctypes.c_void_p]
        self._lib.graphula_free_string.restype = None

        for fn_name in (
            "graphula_validate_json",
            "graphula_eval_json",
            "graphula_atlas_json",
            "graphula_optimize_json",
            "graphula_flip2d_json",
            "graphula_rank_axes_json",
        ):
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

    def validate(self, graph: Dict[str, Any] | str) -> Dict[str, Any]:
        raw = graph if isinstance(graph, str) else json.dumps(graph, separators=(",", ":"))
        return self._call("graphula_validate_json", raw)

    def eval_point(
        self,
        graph: Dict[str, Any],
        circumstances: Optional[Dict[str, str]] = None,
        params: Optional[Dict[str, Optional[str]]] = None,
        outputs: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        req = {
            "graph": graph,
            "circumstances": circumstances or {},
            "params": params or {},
            "outputs": outputs or [],
        }
        return self._call("graphula_eval_json", json.dumps(req, separators=(",", ":")))

    def atlas(
        self,
        graph: Dict[str, Any],
        axis: str,
        min_val: Optional[str] = None,
        max_val: Optional[str] = None,
        circumstances: Optional[Dict[str, str]] = None,
        params: Optional[Dict[str, Optional[str]]] = None,
        outputs: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": graph,
            "axis": axis,
            "circumstances": circumstances or {},
            "params": params or {},
            "outputs": outputs or [],
        }
        if min_val is not None:
            req["min"] = min_val
        if max_val is not None:
            req["max"] = max_val
        return self._call("graphula_atlas_json", json.dumps(req, separators=(",", ":")))

    def optimize(
        self,
        graph: Dict[str, Any],
        axis: str,
        objective: str,
        direction: str,
        constraints: Optional[List[str]] = None,
        min_val: Optional[str] = None,
        max_val: Optional[str] = None,
        circumstances: Optional[Dict[str, str]] = None,
        params: Optional[Dict[str, Optional[str]]] = None,
        outputs: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": graph,
            "axis": axis,
            "objective": objective,
            "direction": direction,
            "constraints": constraints or [],
            "circumstances": circumstances or {},
            "params": params or {},
            "outputs": outputs or [],
        }
        if min_val is not None:
            req["min"] = min_val
        if max_val is not None:
            req["max"] = max_val
        return self._call("graphula_optimize_json", json.dumps(req, separators=(",", ":")))

    def flip2d(
        self,
        graph: Dict[str, Any],
        axis_x: str,
        axis_y: str,
        at_x: str,
        at_y: str,
        targets: List[str],
        weight_x: str = "1",
        weight_y: str = "1",
        step: Optional[str] = None,
        circumstances: Optional[Dict[str, str]] = None,
        params: Optional[Dict[str, Optional[str]]] = None,
        outputs: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        req: Dict[str, Any] = {
            "graph": graph,
            "axis_x": axis_x,
            "axis_y": axis_y,
            "at_x": at_x,
            "at_y": at_y,
            "weight_x": weight_x,
            "weight_y": weight_y,
            "targets": targets,
            "circumstances": circumstances or {},
            "params": params or {},
            "outputs": outputs or [],
        }
        if step is not None:
            req["step"] = step
        return self._call("graphula_flip2d_json", json.dumps(req, separators=(",", ":")))

    def rank_axes(
        self,
        graph: Dict[str, Any],
        circumstances: Optional[Dict[str, str]] = None,
        params: Optional[Dict[str, Optional[str]]] = None,
        outputs: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        req = {
            "graph": graph,
            "circumstances": circumstances or {},
            "params": params or {},
            "outputs": outputs or [],
        }
        return self._call("graphula_rank_axes_json", json.dumps(req, separators=(",", ":")))
