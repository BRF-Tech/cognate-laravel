
/// The JSON of a float that has none, INF, -INF or NAN, in an array a service returns: no other
/// number is written so, since PHP's integers end before it. Only code that asks a number for its
/// type, its truth or its text as a key gets one; a route that asks more is PHP's.
pub(crate) fn infinite(f: f64) -> serde_json::Number {
    serde_json::Number::from(if f.is_nan() {
        u64::MAX - 2
    } else if f > 0.0 {
        u64::MAX
    } else {
        u64::MAX - 1
    })
}

/// PHP's `(string)` of a number of an array.
pub(crate) fn json_number_text(n: &serde_json::Number) -> String {
    const NEGATIVE: u64 = u64::MAX - 1;
    const NONE: u64 = u64::MAX - 2;
    match n.as_u64() {
        Some(u64::MAX) => "INF".to_owned(),
        Some(NEGATIVE) => "-INF".to_owned(),
        Some(NONE) => "NAN".to_owned(),
        _ => plain_text(Value::Number(n.clone())),
    }
}
