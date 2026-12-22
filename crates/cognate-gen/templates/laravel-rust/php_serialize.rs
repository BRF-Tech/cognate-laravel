// PHP's `serialize()` / `unserialize()` for plain values (generators v0.12): what Laravel's cache
// stores write into the `cache` table (`Illuminate\Cache\DatabaseStore::serialize()`, Laravel 13.45
// `src/Illuminate/Cache/DatabaseStore.php:603-614`). The generator copies this file into the
// generated app's `src/php_cache.rs`; `tests/php_serialize.rs` checks it against values PHP's own
// `serialize()` wrote (`tests/fixtures/php-serialize-cases.json`). Objects, references and
// anything else PHP's format can hold are refused: an entry the codec can't read fails closed,
// it is never a cache miss.

/// A PHP value `serialize()` writes: `null`, booleans, integers, floats, strings (bytes) and
/// arrays of those, in their order.
#[derive(Debug, Clone, PartialEq)]
pub enum PhpValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    Array(Vec<(PhpKey, PhpValue)>),
}

/// An array key: PHP keeps a decimal integer text as an integer key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhpKey {
    Int(i64),
    Str(Vec<u8>),
}

impl PhpKey {
    /// The key PHP's array keeps for a text key (`ZEND_HANDLE_NUMERIC_STR`): an integer for a
    /// decimal integer text without a leading zero, `+` or spaces that fits in 64 bits (`"-0"`
    /// stays text), else the text.
    pub fn of_text(text: &[u8]) -> PhpKey {
        match numeric_key(text) {
            Some(i) => PhpKey::Int(i),
            None => PhpKey::Str(text.to_vec()),
        }
    }
}

fn numeric_key(text: &[u8]) -> Option<i64> {
    let digits = text.strip_prefix(b"-").unwrap_or(text);
    if digits.is_empty() || digits.len() > 20 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if digits[0] == b'0' && (digits.len() > 1 || text.len() > 1) {
        return None;
    }
    std::str::from_utf8(text).ok()?.parse::<i64>().ok()
}

/// `serialize($value)` (`ext/standard/var.c`, `php_var_serialize_intern`): floats with
/// `serialize_precision = -1`, exponent `E` (`float_export`).
pub fn php_serialize(value: &PhpValue) -> Vec<u8> {
    let mut out = Vec::new();
    serialize_into(value, &mut out);
    out
}

fn serialize_into(value: &PhpValue, out: &mut Vec<u8>) {
    match value {
        PhpValue::Null => out.extend_from_slice(b"N;"),
        PhpValue::Bool(b) => out.extend_from_slice(if *b { b"b:1;" } else { b"b:0;" }),
        PhpValue::Int(i) => out.extend_from_slice(format!("i:{i};").as_bytes()),
        PhpValue::Float(f) => out.extend_from_slice(format!("d:{};", float_export(*f)).as_bytes()),
        PhpValue::Str(s) => serialize_str(s, out),
        PhpValue::Array(items) => {
            out.extend_from_slice(format!("a:{}:{{", items.len()).as_bytes());
            for (k, v) in items {
                match k {
                    PhpKey::Int(i) => out.extend_from_slice(format!("i:{i};").as_bytes()),
                    PhpKey::Str(s) => serialize_str(s, out),
                }
                serialize_into(v, out);
            }
            out.push(b'}');
        }
    }
}

fn serialize_str(s: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(format!("s:{}:\"", s.len()).as_bytes());
    out.extend_from_slice(s);
    out.extend_from_slice(b"\";");
}

/// `unserialize($text)` of what `serialize()` writes for plain values; `Err` for anything else
/// (an object, a reference, a malformed or truncated entry, data after the value).
pub fn php_unserialize(text: &[u8]) -> Result<PhpValue, String> {
    let mut at = 0;
    let value = unserialize_at(text, &mut at, 0)?;
    if at != text.len() {
        return Err(format!("unserialize(): data after the value at offset {at}"));
    }
    Ok(value)
}

fn unserialize_at(text: &[u8], at: &mut usize, depth: usize) -> Result<PhpValue, String> {
    if depth > 512 {
        return Err("unserialize(): nested too deep".to_owned());
    }
    let tag = *text
        .get(*at)
        .ok_or_else(|| format!("unserialize(): the value ends at offset {at}"))?;
    match tag {
        b'N' => {
            expect(text, at, b"N;")?;
            Ok(PhpValue::Null)
        }
        b'b' => {
            expect(text, at, b"b:")?;
            let v = match text.get(*at) {
                Some(b'0') => false,
                Some(b'1') => true,
                _ => return Err(format!("unserialize(): a boolean at offset {at}")),
            };
            *at += 1;
            expect(text, at, b";")?;
            Ok(PhpValue::Bool(v))
        }
        b'i' => {
            expect(text, at, b"i:")?;
            let i = int_until(text, at, b';')?;
            Ok(PhpValue::Int(i))
        }
        b'd' => {
            expect(text, at, b"d:")?;
            let raw = until(text, at, b';')?;
            Ok(PhpValue::Float(float_text(raw)?))
        }
        b's' => Ok(PhpValue::Str(str_at(text, at)?)),
        b'a' => {
            expect(text, at, b"a:")?;
            let n = int_until(text, at, b':')?;
            if n < 0 {
                return Err(format!("unserialize(): an array of {n} items"));
            }
            expect(text, at, b"{")?;
            let mut items: Vec<(PhpKey, PhpValue)> = Vec::new();
            for _ in 0..n {
                let key = match text.get(*at) {
                    Some(b'i') => {
                        expect(text, at, b"i:")?;
                        PhpKey::Int(int_until(text, at, b';')?)
                    }
                    Some(b's') => PhpKey::of_text(&str_at(text, at)?),
                    _ => return Err(format!("unserialize(): an array key at offset {at}")),
                };
                if items.iter().any(|(k, _)| *k == key) {
                    return Err(format!("unserialize(): a repeated array key at offset {at}"));
                }
                let value = unserialize_at(text, at, depth + 1)?;
                items.push((key, value));
            }
            expect(text, at, b"}")?;
            Ok(PhpValue::Array(items))
        }
        other => Err(format!(
            "unserialize(): `{}` at offset {at} isn't a plain value (an object, an enum, a reference or another type)",
            other as char
        )),
    }
}

fn expect(text: &[u8], at: &mut usize, want: &[u8]) -> Result<(), String> {
    if text.get(*at..*at + want.len()) == Some(want) {
        *at += want.len();
        Ok(())
    } else {
        Err(format!(
            "unserialize(): expected `{}` at offset {at}",
            String::from_utf8_lossy(want)
        ))
    }
}

fn until<'t>(text: &'t [u8], at: &mut usize, end: u8) -> Result<&'t [u8], String> {
    let start = *at;
    let len = text[start..]
        .iter()
        .position(|b| *b == end)
        .ok_or_else(|| format!("unserialize(): unterminated value at offset {start}"))?;
    *at = start + len + 1;
    Ok(&text[start..start + len])
}

/// An integer as `serialize()` writes it: an optional `-`, then digits.
fn int_until(text: &[u8], at: &mut usize, end: u8) -> Result<i64, String> {
    let start = *at;
    let raw = until(text, at, end)?;
    let digits = raw.strip_prefix(b"-").unwrap_or(raw);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(format!("unserialize(): an integer at offset {start}"));
    }
    std::str::from_utf8(raw)
        .ok()
        .and_then(|t| t.parse::<i64>().ok())
        .ok_or_else(|| format!("unserialize(): an integer out of range at offset {start}"))
}

/// A float as `serialize()` writes it: `INF`, `-INF`, `NAN` or a decimal with an optional `E`
/// exponent; it reads back as the same float (the shortest text that does).
fn float_text(raw: &[u8]) -> Result<f64, String> {
    match raw {
        b"INF" => return Ok(f64::INFINITY),
        b"-INF" => return Ok(f64::NEG_INFINITY),
        b"NAN" => return Ok(f64::NAN),
        _ => {}
    }
    let ok = !raw.is_empty()
        && raw
            .iter()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'E'));
    let text = std::str::from_utf8(raw).ok().filter(|_| ok);
    text.and_then(|t| t.parse::<f64>().ok())
        .ok_or_else(|| format!("unserialize(): the float `{}`", String::from_utf8_lossy(raw)))
}

fn str_at(text: &[u8], at: &mut usize) -> Result<Vec<u8>, String> {
    expect(text, at, b"s:")?;
    let n = int_until(text, at, b':')?;
    let n = usize::try_from(n).map_err(|_| format!("unserialize(): a string of {n} bytes"))?;
    expect(text, at, b"\"")?;
    let bytes = text
        .get(*at..*at + n)
        .ok_or_else(|| format!("unserialize(): a string of {n} bytes runs past the end"))?
        .to_vec();
    *at += n;
    expect(text, at, b"\";")?;
    Ok(bytes)
}

/// `base64_encode()`.
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `base64_decode()` of what `base64_encode()` wrote; `None` for any other text (PHP's lenient
/// decoder would skip characters; an entry no encoder wrote fails closed instead).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let value = |c: u8| -> Option<u32> {
        let v: u8 = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        Some(u32::from(v))
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.chunks(4).count();
    for (i, chunk) in bytes.chunks(4).enumerate() {
        let pad = chunk.iter().rev().take_while(|c| **c == b'=').count();
        if pad > 2 || (pad > 0 && i + 1 != chunks) {
            return None;
        }
        let mut n = 0u32;
        for (j, c) in chunk.iter().enumerate() {
            let v = if j >= 4 - pad { 0 } else { value(*c)? };
            n = (n << 6) | v;
        }
        let got = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&got[..3 - pad]);
    }
    Some(out)
}
