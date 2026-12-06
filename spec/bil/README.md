# bil reference model of the graphula math kernel

`kernel.bil` is a reference model of graphula's exact-arithmetic and piecewise-affine core,
written in [bil](https://github.com/bsommers/bil) (a verification language with an exact
`Rat` type). Every function cites the Rust it mirrors. `vectors.bil` is generated from the Rust
implementation and checks the model against it.

bil is **optional**. Nothing in `cargo test` or `sh hack/ci.sh` needs it, except that the Rust
test `bil_vectors` keeps `vectors.bil` in sync with the Rust code. `hack/ci.sh` calls
`hack/bil.sh`, which prints `bil: skipped` when no `bil` binary is found.

## Run it

```sh
BIL=/path/to/bil sh hack/bil.sh          # check + verify + run (or `bil` on PATH)
BIL_PROVER=z3 sh hack/bil.sh             # use z3 instead of the in-repo bil-smt

bil check  spec/bil/kernel.bil
bil verify spec/bil/kernel.bil --prover bil-smt --allow-bounded
bil run    spec/bil/vectors.bil          # kernel + differential vectors
```

Needs a bil with the `Rat` type (branch `feat/rational` of the bil repository).

`hack/bil.sh` fails closed: `bil verify` must exit 0, report at least one PROVED obligation, and
mark every obligation it counts as PROVED or BOUNDED. Any other status (UNKNOWN, REFUTED, an error,
a timeout) or a count that does not match the reported total fails the check.

## Regenerate the vectors

```sh
GRAPHULA_BLESS=1 cargo test -p graphula-core --test bil_vectors
```

Without `GRAPHULA_BLESS=1` the test fails with the first differing line if the committed file
drifted from the Rust output or from `kernel.bil`. `vectors.bil` embeds `kernel.bil` verbatim
(bil has no include), so editing the kernel requires re-blessing.

## What is modelled

| Area | bil | Rust |
|---|---|---|
| Rational normalization (sign flip, gcd) | `q_sign_*`, `gcd_u`, `q_new*` | `rational.rs` `Rational::new` |
| checked `+ - * /`, neg, abs, cmp | `r_*` | `rational.rs` |
| Interval endpoint rules, midpoint | `iv_contains`, `point_contains`, `open_contains`, `midpoint` | `pwa.rs` `Interval` |
| Affine evaluation and algebra | `aff_*` | `pwa.rs` `Affine` |
| `first_match` (fold and loop forms) | `fm_step`, `fm3`, `fm3_loop` | `engine.rs` `eval_first_match` |
| 1D interval splitting | `atoms_partition3`, `atom_step`, `keep_point` | `pwa.rs` `build_atoms` |
| Progressive brackets | `bracket3`, `tax_rel`, tiers | `pwa.rs` `pwa_brackets` |

`first_match` is modelled pointwise: at one `x`, guards are booleans and the result is the first
true case's value, else the default. The vectors compare this against `eval_point` both pointwise
and through the 1D sweep (`discretize_1d`), which must agree.

## Proved vs bounded

`bil verify spec/bil/kernel.bil --allow-bounded`, 101 obligations:

| Prover | PROVED | BOUNDED | Unknown/refuted |
|---|---|---|---|
| `bil-smt` (in-repo, no external solver) | 86 | 15 | 0 |
| `z3` (also `auto` when z3 is installed) | 89 | 12 | 0 |

PROVED means proved over the unbounded rationals/integers by the SMT backend. Examples:
normalized sign and positive denominator; add/sub/neg/abs/min/max/sign laws; total order and
transitivity; midpoint strictly inside; endpoint open/closed rules; first_match fold and loop
agree with "first true guard, else default" (loop invariant and variant proved); the five atoms
`[t0] (t0,t1) [t1] (t1,t2) [t2]` cover `[t0,t2]` exactly once with no gaps or overlaps;
`bracket3` is single-valued, monotone, continuous at both caps, and bounded by its rates.

BOUNDED means only checked on a finite sample (no counterexample found, not a proof). These are
the nonlinear (variable times variable, division by a variable) or modular contracts:

- `gcd_u` loop preservation/variant/exit, `q_new`, `q_new_num`, `q_new_den` (`%`, `/` by variables)
- `r_mul`, `r_div`, `r_mul_distrib`, `cmp_cross` (`a/b < c/d <=> a*d < c*b`)
- `aff_eval`, `aff_add_eval`, `aff_scale2_eval`, `aff_root`, `aff_monotone` (slope times x)
  (`z3` proves `aff_eval`, `aff_add_eval`, `aff_scale2_eval`; `bil-smt` is linear-only)
- `tax_rel` under `z3` only (its proof certificate does not validate; `bil-smt` proves it)

Multiplication by a literal is linear, so the brackets and the literal-slope affine cases are
fully proved.

## What the proofs do not say

- Proofs are over unbounded rationals. graphula (and bil's `Rat`) use checked `i128`, and
  overflow is an error in both. The vectors cover that instead: 255 cases where graphula returns
  an error appear as `// rust-err ... | r_op(a, b)` comments, and each was confirmed to also
  raise a runtime error in bil (bil cannot assert on an error, so these are not assert lines).
- The rational comparison fallback (continued fractions, `impl Ord for Rational` in `rational.rs`) is not proved;
  it is checked differentially with values whose cross products overflow `i128`.
- The splitting model is for three breakpoints (five atoms) plus a one-step lemma. Generalizing to
  `n` breakpoints needs induction over a list, which bil cannot index (see gaps).
- Rates and caps in `bracket3` are synthetic.

## Discrepancies between model and Rust

None found. All 1858 vector assertions pass, and every Rust error case also errors in bil.

## bil gaps worked around

- No list indexing, head or tail, so `first_match` over `n` cases is modelled for three cases.
- A recursive ADT (`type Cases = CNil | CCons(Bool, Rat, Cases)`) makes `bil verify` overflow its
  stack even when no function recurses over it.
- A call to a function whose body is an `if ... fi` is not encoded in the SMT query (the caller
  becomes BOUNDED). Properties are therefore stated inline or via relations (`tax_rel`,
  `exactly_one5`) instead of by calling the `if`-bodied function.
- `ensures` that calls the function being defined is not encoded.
- No `include`, so `vectors.bil` embeds the kernel.
- Runtime errors cannot be caught, so Rust error cases cannot be asserted in bil.
- `Rat` literals are `i64`; values beyond `i64` are rebuilt from 32-bit chunks.
