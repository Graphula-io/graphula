#ifndef GRAPHULA_H
#define GRAPHULA_H

#ifdef __cplusplus
extern "C" {
#endif

/* Returns a static NUL-terminated version string. Do not free. */
const char *graphula_version(void);

/* Common request/response conventions for all non-validate JSON endpoints below:
 * - Every request object accepts optional "strict_missing": true|false (default false).
 *   When true, omitted parameters and circumstances stay unresolved instead of taking defaults.
 * - "circumstances" maps circumstance names to a string (scalar kind), a JSON array of strings
 *   (set kind, e.g. ["web","payment"] or []), or null (explicitly missing / unresolved).
 * - "eval", "atlas", "atlas2d", "explain", and "local_cell" responses include "defaulted": [...]
 *   listing input names filled from graph defaults; "batch" responses include "defaulted_records"
 *   (count) and per-item "defaulted": [...].
 * - Internal panics are caught at the C ABI boundary and returned as {"ok":false,"error":"..."}. */

/* Validates a graphula/v1 JSON document.
 * Returns a newly allocated UTF-8 JSON object: {"ok":true,...} or {"ok":false,"error":"..."}.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_validate_json(const char *graph_json);

/* Evaluates a graph at a point.
 * request_json: {"graph": {...}, "circumstances": {...}, "params": {...}, "outputs": [...],
 *                "fired_only": false}
 * When "fired_only" is true, non-firing tag_if :off branches are omitted from active_branches.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_eval_json(const char *request_json);

/* Computes an exact 1D regime atlas (numeric param) or discrete set-axis atlas (kind "set").
 * For kind "set" axes, omit "min" and "max" (the engine enumerates cone-of-influence subsets
 * up to 16 active members and sets "axis_kind": "set").
 * request_json: {"graph": {...}, "axis": "...", "min": "...", "max": "...",
 *                "circumstances": {...}, "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_atlas_json(const char *request_json);

/* Computes an exact 1D constrained per-regime optimum.
 * request_json: {"graph": {...}, "axis": "...", "min": "...", "max": "...",
 *                "objective": "...", "direction": "minimize"|"maximize",
 *                "constraints": ["net_cash>=32600"], "circumstances": {...},
 *                "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_optimize_json(const char *request_json);

/* Computes an exact 2D constrained polyhedral vertex optimum.
 * request_json: {"graph": {...}, "axis_x": "...", "min_x": "...", "max_x": "...",
 *                "axis_y": "...", "min_y": "...", "max_y": "...",
 *                "objective": "...", "direction": "minimize"|"maximize",
 *                "constraints": ["verdict==review"], "circumstances": {...},
 *                "params": {...}, "outputs": [...], "max_cells": 2048}
 * "max_cells" is optional (default 2048) and must be a non-negative integer no greater than
 * 1000000; larger, negative, or out-of-range values return {"ok":false,"error":...}.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_optimize2d_json(const char *request_json);

/* Computes an exact 2D weighted-L1 minimal-perturbation counterfactual flip.
 * request_json: {"graph": {...}, "axis_x": "...", "min_x": "...", "max_x": "...",
 *                "axis_y": "...", "min_y": "...", "max_y": "...",
 *                "at_x": "...", "at_y": "...", "weight_x": "1", "weight_y": "1",
 *                "step": "1", "targets": ["verdict==allow"], "circumstances": {...},
 *                "params": {...}, "outputs": [...], "max_cells": 2048}
 * "max_cells" is optional (default 2048) and must be a non-negative integer no greater than
 * 1000000; larger, negative, or out-of-range values return {"ok":false,"error":...}.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_flip2d_json(const char *request_json);

/* Ranks every bounded numeric axis (in "axes") and set-valued circumstance (in "set_axes")
 * by proximity to label/tag flips & boundaries.
 * request_json: {"graph": {...}, "circumstances": {...}, "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_rank_axes_json(const char *request_json);

/* Computes an exact 2D convex-polygon regime atlas.
 * request_json: {"graph": {...}, "axis_x": "...", "axis_y": "...",
 *                "min_x": "...", "max_x": "...", "min_y": "...", "max_y": "...",
 *                "circumstances": {...}, "params": {...}, "outputs": [...],
 *                "max_cells": 2048}
 * "max_cells" is optional (default 2048) and must be a non-negative integer no greater than
 * 1000000; larger, negative, or out-of-range values return {"ok":false,"error":...}.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_atlas2d_json(const char *request_json);

/* Computes exact 1D (numeric param) or discrete set-axis (kind "set") policy transition diff.
 * For kind "set" axes, omit "min" and "max".
 * request_json: {"graph_a": {...}, "graph_b": {...}, "axis": "...",
 *                "min": "...", "max": "...", "circumstances": {...}, "params": {...},
 *                "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_transition_json(const char *request_json);

/* Evaluates a batch of records (and optional compare_graph) deterministically.
 * request_json: {"graph": {...}, "compare_graph": {...}, "records": [...] | "jsonl": "...",
 *                "outputs": [...], "fired_only": false}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_batch_json(const char *request_json);

/* Audits omitted, missing, and default-valued inputs across a batch of records.
 * Probes each audited input one at a time (unresolved, every alternative circumstance value,
 * declared parameter bounds, and exact 1D discretization across [min, max]) plus a joint
 * unresolved check across safe candidates to catch mutually-pruning defaults; fails closed into
 * unproven_inputs for unbounded, non-affine, overflowing, or jointly-interacting inputs.
 * request_json: {"graph": {...}, "records": [...] | "jsonl": "...", "outputs": [...],
 *                "absent_only": false, "strict_missing": false}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_omissions_json(const char *request_json);

/* Generates a plain-English decision card with stability classification and recommendation.
 * request_json: {"graph": {...}, "circumstances": {...}, "params": {...},
 *                "outputs": [...], "targets": [...], "step": "1"}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_explain_json(const char *request_json);

/* Calibrates a graph against labeled records with branch blame and error margin forensics.
 * request_json: {"graph": {...}, "compare_graph": {...}, "records": [...] | "jsonl": "...",
 *                "output": "...", "positive": "..."}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_calibrate_json(const char *request_json);

/* Tunes a bounded numeric parameter continuously over a labeled corpus (exact sweep).
 * request_json: {"graph": {...}, "axis": "...", "min": "...", "max": "...",
 *                "records": [...] | "jsonl": "...", "output": "...", "positive": "...",
 *                "objective": "f1"|"cost"|"recall"|"precision"|"accuracy",
 *                "fp_cost": "1", "fn_cost": "1", "max_fpr": "...", "min_precision": "...",
 *                "min_recall": "...", "min_margin": "...",
 *                "held_out_records": [...] | "held_out_jsonl": "...", "folds": 5}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_tune_json(const char *request_json);

/* Tunes two bounded numeric parameters jointly over a labeled corpus via exact 2D polygons.
 * "max_cells" is optional (default 1048576) and must be a non-negative integer no greater than
 * 16777216; larger, negative, or out-of-range values return {"ok":false,"error":...}. Internal panics are caught at the
 * ABI boundary and also returned as {"ok":false,"error":...}.
 * request_json: {"graph": {...}, "axis_x": "...", "min_x": "...", "max_x": "...",
 *                "axis_y": "...", "min_y": "...", "max_y": "...", "max_cells": 1048576,
 *                "max_border_records": 16, "all_border_records": false,
 *                "records": [...] | "jsonl": "...", "output": "...", "positive": "...",
 *                "objective": "f1"|"cost"|"recall"|"precision"|"accuracy",
 *                "fp_cost": "1", "fn_cost": "1", "max_fpr": "...", "min_precision": "...",
 *                "min_recall": "...", "min_margin": "...",
 *                "held_out_records": [...] | "held_out_jsonl": "...", "folds": 5}
 * The response groups the polygons into regions, the largest sets of polygons joined edge to
 * edge on which no record changes class: "regions_count", "optimal_regions_count",
 * "max_border_records", "best_region" and, when the polygons are listed, "regions". A region
 * gives its exact "area", its normalized box "margin", its max-margin "witness", its "feasible"
 * flag, its "pieces", its "largest_cell", its "cells" and its "boundaries", each boundary naming
 * a neighboring region, its exact "changes_count", and up to "max_border_records" records (or
 * all when "all_border_records" is true or "max_border_records" is 0) whose class differs between
 * the two. "cells" and "boundaries" are empty when the polygons are not listed. "best" is the
 * largest polygon of "best_region".
 * When "held_out_records"/"held_out_jsonl" or "folds" are supplied, the response includes
 * "held_out" (exact evaluation at best_region.witness) and/or "kfold" (per-fold validation and
 * exact geometric consensus intersection).
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_tune2d_json(const char *request_json);

/* Tunes along an exact rational direction p(t) = origin + t * direction over a labeled corpus.
 * request_json: {"graph": {...}, "direction": {"p1": "1", "p2": "-2"},
 *                "origin": {"p1": "50", "p2": "60"}, "min": "...", "max": "...",
 *                "records": [...] | "jsonl": "...", "output": "...", "positive": "...",
 *                "objective": "f1"|"cost"|"recall"|"precision"|"accuracy",
 *                "fp_cost": "1", "fn_cost": "1", "max_fpr": "...", "min_precision": "...",
 *                "min_recall": "...", "min_margin": "...",
 *                "held_out_records": [...] | "held_out_jsonl": "...", "folds": 5}
 * Fails closed with NonAffineSweep when two parameters with non-zero direction are multiplied.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_tune_line_json(const char *request_json);

/* Runs deterministic multi-start descent built from exact directional line searches.
 * request_json: {"graph": {...}, "params": ["p1", "p2", "p3", "p4"],
 *                "bounds": {"p1": {"min": "0", "max": "100"}},
 *                "directions_preset": "coordinate"|"coordinate+diagonal" | "directions": [{...}],
 *                "start": {"p1": "50", ...}, "seed": 0, "restarts": 3, "max_iters": 50,
 *                "records": [...] | "jsonl": "...", "output": "...", "positive": "...",
 *                "objective": "f1"|"cost"|"recall"|"precision"|"accuracy",
 *                "fp_cost": "1", "fn_cost": "1", "max_fpr": "...", "min_precision": "...",
 *                "min_recall": "...", "min_margin": "...",
 *                "held_out_records": [...] | "held_out_jsonl": "..."}
 * Reports scope_label ("optimal along the searched directions (not a global optimum over >2 parameters)")
 * and a directional optimality certificate verified at final_point.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_descent_json(const char *request_json);

/* Extracts an exact multi-dimensional local half-space cell, inscribed L-infinity solid core,
 * canonical SHA-256 cell_id, discrete set-circumstance boundaries, and optional 1-hop wall
 * crossing ("step_wall") around one operating point without enumerating the full arrangement.
 * request_json: {"graph": {...}, "axes": ["p1", "p2", ...], "circumstances": {...},
 *                "params": {...}, "outputs": [...], "include_param_bounds": true,
 *                "compact": false, "step_wall": 0, "nudge": "1/1000"}
 * "compact": true omits dense per-wall and core detail fields (slack, l1_norm, linf_clearance,
 * sources, touch_point, axis_clearances, box_bounds, policy_linf_radius, policy_closed,
 * tightest_policy_walls, axis_reaches, and set_axes) and cannot be combined with "step_wall".
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_local_cell_json(const char *request_json);

/* Renders a zero-CDN interactive HTML chart (mode: "atlas1d", "atlas2d", "atlas2d_3d",
 * "tune", "tune2d", or "tune2d_3d"). Modes "atlas2d_3d" and "tune2d_3d" emit standalone
 * WebGL2 3D explorers (with automatic 2D Canvas fallback); "atlas2d_3d" accepts optional
 * "z_output" naming a numeric output node for height extrusion.
 * "max_cells" applies to "atlas2d"/"atlas2d_3d" (default 2048, at most 1000000) and
 * "tune2d"/"tune2d_3d" (default 1048576, at most 16777216).
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_export_html_json(const char *request_json);

/* Frees a UTF-8 JSON string returned by any graphula_*_json() function. Safe on NULL. */
void graphula_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* GRAPHULA_H */
