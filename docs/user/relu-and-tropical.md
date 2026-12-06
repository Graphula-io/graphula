# ReLU Networks and Tropical Geometry with Graphula

Graphula models any piecewise-affine function over exact rationals (`i128`), making it a natural fit for exact 2D **feedforward ReLU safety-envelope verification** and **tropical polynomial / Gröbner-fan chamber decomposition**.

The bundled clean-room synthetic fixtures are:
- [fixtures/relu-2d-safety.json](../../fixtures/relu-2d-safety.json) — 2-layer ReLU safety-envelope classifier with 3 hidden neurons, a tunable `safety_margin`, a discrete `shield_mode` override, and multi-label `active_neurons` tags.
- [fixtures/tropical-grobner-fan.json](../../fixtures/tropical-grobner-fan.json) — 2D tropical polynomial (`min` of 6 affine monomial weight forms) and its 6 maximal Gröbner-fan initial-monomial chambers.

---

## 1. Exact 2D ReLU Safety-Envelope Verification (`relu-2d-safety.json`)

The network defines three hidden ReLU units over `(x1, x2) ∈ [-10, 10] × [-10, 10]`:

- `h1 = max(0, 2*x1 - x2 - 2)`
- `h2 = max(0, -x1 + 2*x2 - 2)`
- `h3 = max(0, x1 + x2 - 4)`
- `unsafe_logit = (3/2)*h1 + (3/2)*h2 - 2*h3 - 1`

Each unit's boundary hyperplane cuts the input plane into linear activation chambers (tracked as `active_neurons` tag sets `{h1_on, h2_on, h3_on}`), while `verdict` classifies `"bypassed"` when `shield_mode == "bypass"`, `"unsafe"` when `unsafe_logit > safety_margin`, and `"safe"` otherwise. Because `h3` carries a negative output weight (`-2`), activating `h3` suppresses `unsafe_logit` back into `"safe"` at high `(x1, x2)` (for example at `(5, 5)`).

### Inspect the exact 2D activation & safety atlas (`atlas2d`)

```sh
cargo run -p graphula-cli -- atlas2d fixtures/relu-2d-safety.json \
  --axis-x x1 --axis-y x2 \
  --output verdict --output active_neurons
```

### Find the shortest counterfactual escape to safety (`flip2d`)

Starting from the unsafe state `(x1=4, x2=0)` (where only `h1` is active and `unsafe_logit = 8`), `flip2d` finds the exact minimal weighted-L1 perturbation to `verdict == "safe"`:

```sh
cargo run -p graphula-cli -- flip2d fixtures/relu-2d-safety.json \
  --axis-x x1 --axis-y x2 --at-x 4 --at-y 0 \
  --target "verdict==safe" \
  --output unsafe_logit --output active_neurons
```

Rather than moving left along `x1` (distance `8/3`), `flip2d` discovers the shorter exact path `(4, 0) -> (4, 16/7)` (L1 distance `16/7`), activating `h3` to pull `unsafe_logit` down to `0`.

### Slice kinks and label flips along a single axis (`cliffs`)

```sh
cargo run -p graphula-cli -- cliffs fixtures/relu-2d-safety.json \
  --axis x1 --param x2=4 \
  --output unsafe_logit --output verdict
```

### Export an interactive 2D SVG polygon explorer (`export-html`)

```sh
cargo run -p graphula-cli -- export-html fixtures/relu-2d-safety.json \
  --axis-x x1 --axis-y x2 \
  --flip-at-x 4 --flip-at-y 0 --target "verdict==safe" \
  --output verdict --output active_neurons \
  --out relu-2d-safety.html
```

---

## 2. Tropical Polynomial & Gröbner-Fan Decomposition (`tropical-grobner-fan.json`)

For a fixed 2-variable polynomial support `{1, x, y, xy, x^2, y^2}` with weight vector `(wx, wy) ∈ [-6, 6] × [-6, 6]` and offset `c_shift ∈ [-4, 4]` (default `0`), the tropical polynomial evaluates the minimum affine weight:

- `w_1 = 0`
- `w_x = wx + 2`
- `w_y = wy + 2`
- `w_xy = wx + wy + 1 + c_shift`
- `w_x2 = 2*wx + 5`
- `w_y2 = 2*wy + 5`
- `trop_val = min(w_1, w_x, w_y, w_xy, w_x2, w_y2)`

Where two or more monomials tie for the minimum, `trop_val` bends along the **tropical hypersurface** (the 1-skeleton of the Gröbner fan), partitioning the `(wx, wy)` plane into six maximal **Gröbner cones** (`m_1`, `m_x`, `m_y`, `m_xy`, `m_x2`, `m_y2`).

### Encoding chamber membership for `atlas2d`

In `graphula/v1`, a 2D regime polygon represents its **strict interior**: `atlas2d` treats `==` between two expressions whose difference varies over the cell as false everywhere in the interior (since an equality locus has zero 2D area). Consequently, testing `trop_val == w_1` in `first_match` would never match a 2D chamber interior. Instead, `initial_monomial` identifies each cone via pairwise `<=` inequalities (`w_i <= w_j` for all `j != i`), which hold strictly on every maximal Gröbner cone interior and separate along the exact tropical rays.

```sh
cargo run -p graphula-cli -- atlas2d fixtures/tropical-grobner-fan.json \
  --axis-x wx --axis-y wy \
  --output trop_val --output initial_monomial
```

You can also shift the `xy` monomial weight (`--param c_shift=-2`) to watch the central `m_xy` chamber expand across the fan, or compute the exact minimal weight perturbation across tropical rays:

```sh
cargo run -p graphula-cli -- flip2d fixtures/tropical-grobner-fan.json \
  --axis-x wx --axis-y wy --at-x 0 --at-y 0 \
  --target "initial_monomial==m_xy" \
  --output trop_val
```

---

## 3. Exact Piecewise-Affine Scope vs. General Algebraic Geometry

Graphula's engine (`graphula-core`) performs exact `Rational` (`i128`) polyhedral cell decomposition in **1D intervals** and **2D convex polygons**:

- **In scope (exact, zero approximation):** Feedforward ReLU / `min` / `max` / `clamp` networks with rational weights, tropical polynomials over fixed monomial supports, linear-weight Gröbner fans, and exact L1 counterfactuals (`flip`, `flip2d`) or linear objectives (`optimize`, `optimize2d`) over 1D/2D slices of higher-dimensional parameter spaces.
- **Out of scope (fail-closed):**
  - **Nonlinear products on swept axes:** Multiplying two expressions that both vary along active sweep axes returns `NonAffineSweep` rather than approximating curved semi-algebraic boundaries (such as quadratic decision surfaces or circular constraints).
  - **Symbolic ideal elimination:** Graphula evaluates fixed affine monomial weight forms; it does not compute Buchberger's algorithm, polynomial ideal quotients, or Gröbner bases for arbitrary symbolic polynomial ideals.
  - **3D+ full polyhedral sweeps:** `atlas2d` and `flip2d` slice exactly across any chosen 2D plane while holding remaining parameters fixed (or using `rank-axes` to identify sensitive pairs first).
