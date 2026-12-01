#ifndef GRAPHULA_H
#define GRAPHULA_H

#ifdef __cplusplus
extern "C" {
#endif

/* Returns a static NUL-terminated version string. Do not free. */
const char *graphula_version(void);

/* Validates a graphula/v1 JSON document.
 * Returns a newly allocated UTF-8 JSON object: {"ok":true,...} or {"ok":false,"error":"..."}.
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_validate_json(const char *graph_json);

/* Evaluates a graph at a point.
 * request_json: {"graph": {...}, "circumstances": {...}, "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_eval_json(const char *request_json);

/* Computes an exact 1D regime atlas.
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

/* Computes an exact 2D weighted-L1 minimal-perturbation counterfactual flip.
 * request_json: {"graph": {...}, "axis_x": "...", "min_x": "...", "max_x": "...",
 *                "axis_y": "...", "min_y": "...", "max_y": "...",
 *                "at_x": "...", "at_y": "...", "weight_x": "1", "weight_y": "1",
 *                "step": "1", "targets": ["verdict==allow"], "circumstances": {...},
 *                "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_flip2d_json(const char *request_json);

/* Ranks every bounded numeric axis by normalized proximity to label flips & boundaries.
 * request_json: {"graph": {...}, "circumstances": {...}, "params": {...}, "outputs": [...]}
 * Caller MUST free the returned pointer with graphula_free_string(). */
char *graphula_rank_axes_json(const char *request_json);

/* Frees a UTF-8 JSON string returned by any graphula_*_json() function. Safe on NULL. */
void graphula_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* GRAPHULA_H */
