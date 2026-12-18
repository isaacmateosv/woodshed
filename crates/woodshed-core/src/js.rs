//! Numeric helpers that reproduce JavaScript semantics where the web engine relies on them, so
//! the port gives the same answers (tie-breaking in rounding, `toFixed`, quantile indexing).

/// `Math.round`: halves round toward +infinity (Rust's `round` goes away from zero).
#[inline]
pub fn jround(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// `Math.round` as an integer.
#[inline]
pub fn jround_i(x: f64) -> i64 {
    jround(x) as i64
}

/// `+x.toFixed(n)`, exactly: `toFixed` rounds the *exact* binary value of `x` (half away from
/// zero), so `1.45.toFixed(1)` is "1.4" because 1.45 is stored as 1.4499999999999999556. The
/// shortcut `(x * 10^n).round()` rounds the already-rounded product and says 1.5.
pub fn fixed(x: f64, n: i32) -> f64 {
    debug_assert!((0..=15).contains(&n));
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let bits = x.abs().to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (m, e) = if exp == 0 { (frac, -1074) } else { (frac | (1u64 << 52), exp - 1075) };
    if e >= 0 {
        return x; // an integer already
    }
    let p = 10u128.pow(n as u32);
    let sh = (-e) as u32;
    // |x| < 2^53 * 2^-120: far below half a unit in the last kept place
    if sh >= 120 || (m as u128).checked_mul(p).is_none() {
        let q = 10f64.powi(n);
        return (x * q).round() / q;
    }
    let v = m as u128 * p; // exact: |x| * 10^n * 2^sh
    let mut q = v >> sh;
    let r = v - (q << sh);
    if 2 * r >= (1u128 << sh) {
        q += 1;
    }
    // q and 10^n are exact doubles here, so the division is the correctly rounded parse of the
    // decimal string, as `+"…"` would give
    let out = q as f64 / p as f64;
    if x < 0.0 { -out } else { out }
}

/// Total order for floats with NaN last, as a typed-array sort does.
#[inline]
pub fn cmp_f64(a: &f64, b: &f64) -> std::cmp::Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => a.partial_cmp(b).unwrap(),
    }
}

#[inline]
pub fn cmp_f32(a: &f32, b: &f32) -> std::cmp::Ordering {
    cmp_f64(&(*a as f64), &(*b as f64))
}

pub fn sorted(v: &[f64]) -> Vec<f64> {
    let mut s = v.to_vec();
    s.sort_by(cmp_f64);
    s
}

/// Store into a `Float32Array` slot: compute in f64, round on store.
#[inline]
pub fn f32s(x: f64) -> f32 {
    x as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_fixed_rounds_the_exact_binary_value() {
        assert_eq!(fixed(1.45, 1), 1.4); // stored just below the tie
        assert_eq!(fixed(1.005, 2), 1.0);
        assert_eq!(fixed(0.125, 2), 0.13); // an exact tie rounds up
        assert_eq!(fixed(2.5, 0), 3.0);
        assert_eq!(fixed(-2.5, 0), -3.0);
        assert_eq!(fixed(-1.45, 1), -1.4);
        assert_eq!(fixed(0.1 + 0.2, 2), 0.3);
        assert_eq!(fixed(123.456789, 4), 123.4568);
        assert_eq!(fixed(1e-30, 3), 0.0);
        assert_eq!(fixed(5e15, 2), 5e15);
        assert!(fixed(f64::NAN, 2).is_nan());
    }

    #[test]
    fn math_round_ties_go_up() {
        assert_eq!(jround(2.5), 3.0);
        assert_eq!(jround(-2.5), -2.0);
        assert_eq!(jround(-0.4), 0.0);
    }
}
