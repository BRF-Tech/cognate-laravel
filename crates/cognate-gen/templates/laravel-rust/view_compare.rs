/// A value `==`, `!=`, `<`, `<=`, `>` and `>=` compare in a view.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scalar<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(&'a str),
}

impl Scalar<'_> {
    fn truthy(self) -> bool {
        match self {
            Scalar::Null => false,
            Scalar::Bool(b) => b,
            Scalar::Int(i) => i != 0,
            Scalar::Float(f) => f != 0.0,
            Scalar::Text(s) => !matches!(s, "" | "0"),
        }
    }

    /// Its text next to a text that isn't a number; only for a number.
    fn text(self) -> String {
        match self {
            Scalar::Int(i) => i.to_string(),
            Scalar::Float(f) => crate::php::float_to_string(f),
            _ => String::new(),
        }
    }
}

/// The number a whole text is (blanks around it allowed), with where an integer that fits no int
/// overflowed: 1 above, -1 below, 0 if it didn't (`_is_numeric_string_ex`'s `oflow_info`: an
/// integer part of 20 digits or more counts as one, a fraction after it or not).
fn whole_number(s: &str) -> Option<(Scalar<'static>, i32)> {
    match crate::php::numeric_prefix(s.as_bytes()) {
        Some((crate::php::Numeric::Int(i), true)) => Some((Scalar::Int(i), 0)),
        Some((crate::php::Numeric::Float(f), true)) => {
            let text = s.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
            let digits = text.trim_start_matches(['+', '-']);
            let long = digits
                .trim_start_matches('0')
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count()
                >= 20;
            let overflow = long || digits.bytes().all(|c| c.is_ascii_digit());
            let side = if text.starts_with('-') { -1 } else { 1 };
            Some((Scalar::Float(f), if overflow { side } else { 0 }))
        }
        _ => None,
    }
}

fn order<T: Ord + ?Sized>(a: &T, b: &T) -> i32 {
    a.cmp(b) as i32
}

/// `ZEND_THREEWAY_COMPARE`: 1 where neither is smaller, NAN included.
fn order_floats(a: f64, b: f64) -> i32 {
    if a == b {
        0
    } else if a < b {
        -1
    } else {
        1
    }
}

fn order_numbers(a: Scalar, b: Scalar) -> i32 {
    match (a, b) {
        (Scalar::Int(x), Scalar::Int(y)) => order(&x, &y),
        (Scalar::Int(x), Scalar::Float(y)) => order_floats(x as f64, y),
        (Scalar::Float(x), Scalar::Int(y)) => order_floats(x, y as f64),
        (Scalar::Float(x), Scalar::Float(y)) => order_floats(x, y),
        _ => 1,
    }
}

/// `zend_compare` of two values that aren't arrays or objects (PHP 8, Zend/zend_operators.c):
/// numbers by value; a number and a numeric string, or two numeric strings, by value; any other
/// two texts, a number's included, byte by byte; null next to a string as `""`; a bool, or a
/// null next to anything else, by truthiness. php/tests/fixtures/view-comparisons.json is PHP's
/// answer to every pair of its values.
fn zend_compare(a: Scalar, b: Scalar) -> i32 {
    use Scalar::*;
    match (a, b) {
        (Int(_) | Float(_), Int(_) | Float(_)) => order_numbers(a, b),
        (Text(x), Text(y)) => match (whole_number(x), whole_number(y)) {
            (Some((n, over_x)), Some((m, over_y))) => {
                let texts = order(x.as_bytes(), y.as_bytes());
                match (n, m) {
                    // Two floats alike that are both infinite, or integers past the same end.
                    (Float(f), Float(g))
                        if f == g && (f.is_infinite() || over_x != 0 && over_x == over_y) =>
                    {
                        texts
                    }
                    (Int(_), Float(_)) if over_y != 0 => -over_y,
                    (Float(_), Int(_)) if over_x != 0 => over_x,
                    _ => order_numbers(n, m),
                }
            }
            _ => order(x.as_bytes(), y.as_bytes()),
        },
        (Float(f), Text(_)) | (Text(_), Float(f)) if f.is_nan() => 1,
        (Int(_) | Float(_), Text(s)) => match whole_number(s) {
            Some((n, _)) => order_numbers(a, n),
            None => order(a.text().as_bytes(), s.as_bytes()),
        },
        (Text(s), Int(_) | Float(_)) => match whole_number(s) {
            Some((n, _)) => order_numbers(n, b),
            None => order(s.as_bytes(), b.text().as_bytes()),
        },
        (Null, Text(s)) => -i32::from(!s.is_empty()),
        (Text(s), Null) => i32::from(!s.is_empty()),
        _ => order(&a.truthy(), &b.truthy()),
    }
}

/// `$a <op> $b`; PHP compiles `>` and `>=` as `<` and `<=` with the operands swapped, which NAN
/// shows.
pub(crate) fn compares(op: &str, a: Scalar, b: Scalar) -> bool {
    match op {
        "==" => zend_compare(a, b) == 0,
        "!=" => zend_compare(a, b) != 0,
        "<" => zend_compare(a, b) < 0,
        "<=" => zend_compare(a, b) <= 0,
        ">" => zend_compare(b, a) < 0,
        _ => zend_compare(b, a) <= 0,
    }
}
