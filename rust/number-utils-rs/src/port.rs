//! Rust port of `clampInt`.

#![forbid(unsafe_code)]

use num_bigint::BigUint;
use num_traits::ToPrimitive;

pub fn clamp_int(value: String, min: f64, max: f64, fallback: f64) -> Result<f64, String> {
    let parsed = parse_number(&value);
    let rounded = if parsed.is_finite() {
        round(parsed)
    } else {
        fallback
    };
    Ok(extremum(max, extremum(min, rounded, true), false))
}

fn parse_number(value: &str) -> f64 {
    let value = value.trim_matches(js_whitespace);
    let radix = [
        ("0x", 16),
        ("0X", 16),
        ("0b", 2),
        ("0B", 2),
        ("0o", 8),
        ("0O", 8),
    ];
    for (prefix, base) in radix {
        if let Some(digits) = value.strip_prefix(prefix) {
            return BigUint::parse_bytes(digits.as_bytes(), base)
                .and_then(|number| number.to_f64())
                .unwrap_or(f64::NAN);
        }
    }
    value.parse().unwrap_or(f64::NAN)
}

fn js_whitespace(ch: char) -> bool {
    (ch.is_whitespace() && ch != '\u{0085}') || ch == '\u{feff}'
}

fn round(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        value
    } else if (-0.5..0.0).contains(&value) {
        -0.0
    } else {
        (value + 0.5).floor()
    }
}

fn extremum(a: f64, b: f64, greatest: bool) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == 0.0 && b == 0.0 {
        let negative = if greatest {
            a.is_sign_negative() && b.is_sign_negative()
        } else {
            a.is_sign_negative() || b.is_sign_negative()
        };
        return if negative { -0.0 } else { 0.0 };
    }
    if greatest { a.max(b) } else { a.min(b) }
}
