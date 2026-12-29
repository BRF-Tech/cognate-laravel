
/// Why a column doesn't take a sum of PHP's: the integer is too large for its type, or PHP has a
/// float past 64 bits.
#[derive(Debug, PartialEq)]
enum Unsaved {
    Range(i64, &'static str),
    Float(f64),
}

/// `$m->column += $n` (`minus`: `-=`) of a column of `bits` bits with PHP's integers, for `save()`.
fn sum_to_save(a: i64, b: i64, minus: bool, bits: usize) -> Result<i64, Unsaved> {
    let sum = if minus { a.checked_sub(b) } else { a.checked_add(b) };
    let Some(n) = sum else {
        let (x, y) = (a as f64, b as f64);
        let f = if minus { x - y } else { x + y };
        // As the column's integer it is the one it was: `save()` has nothing to write.
        return if a == i64::MIN && f == x { Ok(a) } else { Err(Unsaved::Float(f)) };
    };
    match bits {
        16 if i16::try_from(n).is_err() => Err(Unsaved::Range(n, "smallint")),
        32 if i32::try_from(n).is_err() => Err(Unsaved::Range(n, "integer")),
        _ => Ok(n),
    }
}
