
/// Whether MySQL reads the value as a date whatever it read before: `2024-01-31`, with a time or
/// not, the number 20240131, or null.
pub fn a_date(v: &Value) -> bool {
    let day = |text: &str| {
        text.len() == 10
            && text.is_ascii()
            && text.as_bytes()[4] == b'-'
            && text.parse::<laravel::time::civil::Date>().is_ok()
    };
    let time = |text: &str| {
        let (clock, part) = text.split_once('.').unwrap_or((text, "0"));
        let numbers: Vec<Option<u8>> = clock
            .split(':')
            .map(|n| n.parse::<u8>().ok().filter(|_| n.len() == 2 && !n.starts_with('+')))
            .collect();
        matches!(numbers[..], [Some(0..=23), Some(0..=59), Some(0..=59)])
            && (1..=6).contains(&part.len())
            && part.bytes().all(|b| b.is_ascii_digit())
    };
    match v {
        Value::Null => true,
        Value::String(text) => match text.split_once([' ', 'T']) {
            Some((d, t)) => day(d) && time(t),
            None => day(text),
        },
        Value::Number(n) => n
            .as_i64()
            .filter(|n| (10_000_101..=99_991_231).contains(n))
            .is_some_and(|n| day(&format!("{}-{:02}-{:02}", n / 10_000, n / 100 % 100, n % 100))),
        _ => false,
    }
}
