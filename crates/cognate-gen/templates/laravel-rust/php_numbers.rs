//! Numeric expressions whose result can change type at run time.

#![allow(dead_code)]

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn double(self) -> f64 {
        match self {
            Self::Int(n) => n as f64,
            Self::Float(f) => f,
        }
    }
}

// PHP retries the operation with both operands converted to doubles on integer overflow.
fn arithmetic(
    a: Num,
    b: Num,
    ints: fn(i64, i64) -> Option<i64>,
    floats: fn(f64, f64) -> f64,
) -> Num {
    if let (Num::Int(x), Num::Int(y)) = (a, b)
        && let Some(n) = ints(x, y)
    {
        return Num::Int(n);
    }
    Num::Float(floats(a.double(), b.double()))
}

pub fn num_add(a: Num, b: Num) -> Num {
    arithmetic(a, b, i64::checked_add, |x, y| x + y)
}

pub fn num_sub(a: Num, b: Num) -> Num {
    arithmetic(a, b, i64::checked_sub, |x, y| x - y)
}

pub fn num_mul(a: Num, b: Num) -> Num {
    arithmetic(a, b, i64::checked_mul, |x, y| x * y)
}

pub fn num_neg(a: Num) -> Num {
    // Keep NAN's sign even if the optimizer replaces multiplication by negation.
    if matches!(a, Num::Float(f) if f.is_nan()) {
        return a;
    }
    num_mul(a, Num::Int(-1))
}

pub fn num_int(a: Num) -> laravel::Result<i64> {
    use crate::php_version::{Stop, float_to_int};
    match a {
        Num::Int(i) => Ok(i),
        Num::Float(f) => float_to_int(f, crate::php::float_export).map_err(|stop| match stop {
            Stop::Warns(message) => crate::errors::Exception::app(
                &["ErrorException", "Exception", "Throwable"],
                message,
                Vec::new(),
            ),
            Stop::Unsettled(why) => crate::php::not_translated(why),
        }),
    }
}

pub fn num_text(a: Num) -> laravel::Result<String> {
    match a {
        Num::Int(i) => Ok(i.to_string()),
        Num::Float(f) => crate::php::float_text(f),
    }
}

/// None means unordered: all relational tests fail, and PHP's spaceship returns 1.
pub fn num_cmp(a: Num, b: Num) -> Option<i64> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y) as i64),
        _ => a
            .double()
            .partial_cmp(&b.double())
            .map(|order| order as i64),
    }
}

pub fn num_same(a: Num, b: Num) -> bool {
    a == b
}

/// PHP json_encode returns false (None) on failure unless a flag selects
/// a partial result or a JsonException. Partial output takes precedence.
pub fn num_json(a: Num, flags: i64) -> laravel::Result<Option<String>> {
    const PARTIAL: i64 = 512;
    const PRESERVE_ZERO: i64 = 1024;
    const THROW: i64 = 4194304;
    let Num::Float(f) = a else {
        return num_text(a).map(Some);
    };
    if !f.is_finite() {
        if flags & PARTIAL != 0 {
            return Ok(Some("0".to_owned()));
        }
        if flags & THROW != 0 {
            return Err(crate::errors::Exception::app(
                &["JsonException", "Exception", "Throwable"],
                "Inf and NaN cannot be JSON encoded",
                Vec::new(),
            ));
        }
        return Ok(None);
    }
    let mut text = crate::php::float_repr(f);
    if flags & PRESERVE_ZERO != 0 && !text.contains(['.', 'e']) {
        text.push_str(".0");
    }
    Ok(Some(text))
}

/// Decode one JSON number. The integer path also makes -0 an integer zero.
/// Parsing the double directly allows exponents beyond the finite range.
pub fn num_from_json(text: &str) -> laravel::Result<Num> {
    let s = text.trim_matches([' ', '\t', '\r', '\n']);
    let invalid = || crate::php::not_translated("expected a JSON number");
    let mut rest = s.strip_prefix('-').unwrap_or(s);
    let digits = |c: char| c.is_ascii_digit();
    if let Some(tail) = rest.strip_prefix('0') {
        rest = tail;
    } else {
        let tail = rest.trim_start_matches(digits);
        if rest == tail {
            return Err(invalid());
        }
        rest = tail;
    }
    if rest.is_empty()
        && let Ok(i) = s.parse::<i64>()
    {
        return Ok(Num::Int(i));
    }
    if let Some(tail) = rest.strip_prefix('.') {
        rest = tail.trim_start_matches(digits);
        if rest == tail {
            return Err(invalid());
        }
    }
    if let Some(tail) = rest.strip_prefix(['e', 'E']) {
        let exponent = tail.strip_prefix(['+', '-']).unwrap_or(tail);
        rest = exponent.trim_start_matches(digits);
        if rest == exponent {
            return Err(invalid());
        }
    }
    if !rest.is_empty() {
        return Err(invalid());
    }
    s.parse().map(Num::Float).map_err(|_| invalid())
}
