// Package graphula provides a zero-dependency, CGO_ENABLED=0 Go SDK for the
// Graphula exact-rational formula discretization engine.
//
// All numeric inputs are represented as exact rationals via Scalar (integers,
// decimal strings, fractions, or *big.Rat). Raw floating-point types (float32,
// float64) have no constructors so IEEE-754 rounding drift cannot enter a graph
// or query.
package graphula

import (
	"errors"
	"fmt"
	"math/big"
	"strconv"
	"strings"
)

// SchemaV1 is the canonical Formula Graph IR schema identifier.
const SchemaV1 = "graphula/v1"

// WitnessSchemaV1 is the canonical external oracle witness schema identifier.
const WitnessSchemaV1 = "graphula.witness/v1"

// Scalar encodes an exact rational number (integer, decimal string, or
// numerator/denominator fraction) for graph definitions and CLI queries.
//
// There is intentionally no Float constructor; pass Int, Uint, Frac, Rat, or
// Dec so IEEE-754 rounding cannot enter a formula graph.
type Scalar string

// Missing marks a numeric parameter as explicitly missing in a state or batch
// record (encoded as --param name=missing on the CLI and null in JSONL).
// Missing is rejected inside formula expressions such as Const(Missing).
const Missing Scalar = "missing"

// ErrInvalidScalar reports an empty, non-rational, zero-denominator, or
// floating-point scalar literal.
var ErrInvalidScalar = errors.New("graphula: invalid exact scalar")

// maxScalarDigits caps total digit length in Validate/ParseRat to bound big.Int CPU/memory work.
const maxScalarDigits = 1024

// Int returns an exact Scalar from a signed 64-bit integer.
func Int(v int64) Scalar {
	return Scalar(strconv.FormatInt(v, 10))
}

// Uint returns an exact Scalar from an unsigned 64-bit integer.
func Uint(v uint64) Scalar {
	return Scalar(strconv.FormatUint(v, 10))
}

// Frac returns an exact rational Scalar for num/den.
// If den == 0, Frac returns a malformed sentinel ("1/0") so Build or Client
// calls fail closed with ErrInvalidScalar rather than panicking.
func Frac(num, den int64) Scalar {
	if den == 0 {
		return Scalar("1/0")
	}
	return Scalar(big.NewRat(num, den).RatString())
}

// Rat returns an exact Scalar from a *big.Rat.
// If r is nil, Rat returns an empty Scalar so validation fails closed.
func Rat(r *big.Rat) Scalar {
	if r == nil {
		return Scalar("")
	}
	return Scalar(r.RatString())
}

// Dec wraps an exact decimal, integer, or fraction string (for example "0.25",
// "-12.50", or "3/4"). Scientific notation ("1e5"), "NaN", and "Inf" are
// rejected fail-closed by Validate.
func Dec(s string) Scalar {
	return Scalar(strings.TrimSpace(s))
}

// Opt returns a pointer to s for optional Scalar fields in command option structs.
func Opt(s Scalar) *Scalar {
	return &s
}

// ParseScalar validates s as an exact rational scalar and returns it trimmed.
func ParseScalar(s string) (Scalar, error) {
	sc := Dec(s)
	if err := sc.Validate(); err != nil {
		return "", err
	}
	return sc, nil
}

// String returns the canonical string representation of s.
func (s Scalar) String() string {
	return string(s)
}

// IsMissing reports whether s is the Missing parameter sentinel.
func (s Scalar) IsMissing() bool {
	return strings.EqualFold(strings.TrimSpace(string(s)), string(Missing))
}

// Validate checks that s is a well-formed exact integer, decimal, or fraction
// matching Graphula's strict rational grammar (no scientific notation, no NaN
// or Inf, no zero denominator, and not the Missing sentinel).
func (s Scalar) Validate() error {
	raw := strings.TrimSpace(string(s))
	if raw == "" {
		return fmt.Errorf("%w: empty scalar", ErrInvalidScalar)
	}
	if len(raw) > maxScalarDigits {
		return fmt.Errorf("%w: scalar exceeds %d characters", ErrInvalidScalar, maxScalarDigits)
	}
	if strings.ContainsAny(raw, "eE") {
		return fmt.Errorf("%w: scientific notation is forbidden (%q)", ErrInvalidScalar, raw)
	}
	if slash := strings.IndexByte(raw, '/'); slash >= 0 {
		if strings.IndexByte(raw[slash+1:], '/') >= 0 {
			return fmt.Errorf("%w: multiple '/' in %q", ErrInvalidScalar, raw)
		}
		numStr := raw[:slash]
		denStr := raw[slash+1:]
		if !isSignedDigits(numStr) || !isSignedDigits(denStr) {
			return fmt.Errorf("%w: malformed fraction %q", ErrInvalidScalar, raw)
		}
		den, ok := new(big.Int).SetString(denStr, 10)
		if !ok || den.Sign() == 0 {
			return fmt.Errorf("%w: zero denominator in %q", ErrInvalidScalar, raw)
		}
		return nil
	}
	if dot := strings.IndexByte(raw, '.'); dot >= 0 {
		if strings.IndexByte(raw[dot+1:], '.') >= 0 {
			return fmt.Errorf("%w: multiple '.' in %q", ErrInvalidScalar, raw)
		}
		intPart := raw[:dot]
		fracPart := raw[dot+1:]
		if strings.HasPrefix(intPart, "-") || strings.HasPrefix(intPart, "+") {
			intPart = intPart[1:]
		}
		if (intPart == "" && fracPart == "") || !isDigits(intPart) || !isDigits(fracPart) {
			return fmt.Errorf("%w: malformed decimal %q", ErrInvalidScalar, raw)
		}
		return nil
	}
	if !isSignedDigits(raw) {
		return fmt.Errorf("%w: %q", ErrInvalidScalar, raw)
	}
	return nil
}

// ParseRat parses s into an exact *big.Rat in strict base-10 after validation.
// Unlike (*big.Rat).SetString, leading zeros never trigger octal parsing and
// signed denominators (such as "1/-2") are accepted identically to Graphula's
// Rust Rational::parse_exact.
func (s Scalar) ParseRat() (*big.Rat, error) {
	if err := s.Validate(); err != nil {
		return nil, err
	}
	raw := strings.TrimSpace(string(s))
	if slash := strings.IndexByte(raw, '/'); slash >= 0 {
		num, ok1 := new(big.Int).SetString(raw[:slash], 10)
		den, ok2 := new(big.Int).SetString(raw[slash+1:], 10)
		if !ok1 || !ok2 || den.Sign() == 0 {
			return nil, fmt.Errorf("%w: cannot parse %q as base-10 fraction", ErrInvalidScalar, raw)
		}
		return new(big.Rat).SetFrac(num, den), nil
	}
	if dot := strings.IndexByte(raw, '.'); dot >= 0 {
		neg := false
		body := raw
		if strings.HasPrefix(body, "-") {
			neg = true
			body = body[1:]
		} else if strings.HasPrefix(body, "+") {
			body = body[1:]
		}
		dotIdx := strings.IndexByte(body, '.')
		intPart := body[:dotIdx]
		fracPart := body[dotIdx+1:]
		digits := intPart + fracPart
		num, ok := new(big.Int).SetString(digits, 10)
		if !ok {
			return nil, fmt.Errorf("%w: cannot parse %q as base-10 decimal", ErrInvalidScalar, raw)
		}
		if neg {
			num.Neg(num)
		}
		den := new(big.Int).Exp(big.NewInt(10), big.NewInt(int64(len(fracPart))), nil)
		return new(big.Rat).SetFrac(num, den), nil
	}
	num, ok := new(big.Int).SetString(raw, 10)
	if !ok {
		return nil, fmt.Errorf("%w: cannot parse %q as base-10 integer", ErrInvalidScalar, raw)
	}
	return new(big.Rat).SetInt(num), nil
}

func isDigits(s string) bool {
	for i := 0; i < len(s); i++ {
		if s[i] < '0' || s[i] > '9' {
			return false
		}
	}
	return true
}

func isSignedDigits(s string) bool {
	if s == "" {
		return false
	}
	if s[0] == '-' || s[0] == '+' {
		s = s[1:]
	}
	return s != "" && isDigits(s)
}
