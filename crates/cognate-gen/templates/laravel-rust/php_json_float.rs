
// ---------------------------------------------------------------------------------------------
// JSON answers' text
// ---------------------------------------------------------------------------------------------

/// The writer of a JSON answer ([`Json`]): serde_json's compact writer, the one
/// `serde_json::to_vec` (laravel-rust's `Json`) uses, with PHP's text for a float, as
/// `json_encode` writes it with `serialize_precision=-1` ([`float_repr`]: `12.0` is `12`,
/// `1.0E+17` is `1.0e+17`), and with `/` as `\\/` and a character outside ASCII as `\\uXXXX`
/// (UTF-16), which `json_encode` writes without flags. Every other byte is serde_json's.
/// serde_json writes `null` for a NAN or an INF without asking the writer: [`json_is_finite`]
/// finds them first.
pub struct PhpJsonText;

impl serde_json::ser::Formatter for PhpJsonText {
    fn write_string_fragment<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        let mut plain = 0;
        for (at, c) in fragment.char_indices() {
            if c != '/' && c.is_ascii() {
                continue;
            }
            writer.write_all(&fragment.as_bytes()[plain..at])?;
            plain = at + c.len_utf8();
            if c == '/' {
                writer.write_all(b"\\/")?;
            } else {
                for unit in c.encode_utf16(&mut [0_u16; 2]) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        writer.write_all(&fragment.as_bytes()[plain..])
    }

    fn write_f64<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        value: f64,
    ) -> std::io::Result<()> {
        writer.write_all(float_repr(value).as_bytes())
    }

    /// An `f32` is a PostgreSQL `real`, which PHP reads as the column's text: its shortest
    /// digits, read as a double.
    fn write_f32<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        value: f32,
    ) -> std::io::Result<()> {
        let read = value.to_string().parse::<f64>().unwrap_or(f64::NAN);
        serde_json::ser::Formatter::write_f64(self, writer, read)
    }
}

/// Whether `json_encode` writes `v`: false when a NAN or an INF is in it anywhere (the value, an
/// element, a field), which PHP refuses ("Inf and NaN cannot be JSON encoded").
pub fn json_is_finite<T: ?Sized + serde::Serialize>(v: &T) -> bool {
    !matches!(v.serialize(FiniteProbe), Err(ProbeError::NotFinite))
}

/// A pass over a value as serde sees it that stops at the first NAN or INF.
#[derive(Clone, Copy)]
struct FiniteProbe;

/// Eloquent's date cast is applied on access. Keep the diagnostic independent of the cell.
pub const SQLITE_DATE_GAP: &str = "SQLite date cast outside Y-m-d or Y-m-d 00:00:00";
pub const SQLITE_TINY_GAP: &str = "SQLite tinyint(1) value outside INTEGER or NULL storage";
/// What `crate::clock::out_of_range` says of a date near the end of the year 9999.
pub const DATE_RANGE_GAP: &str = "a date beyond the years -9999..9999 isn't translated";
pub const JSON_NUMBER_GAP: &str =
    "a JSON number past a float's range, which PHP reads as INF, isn't used";

/// Why the probe stopped, with unrelated serialization errors left to the writer.
#[derive(Debug)]
enum ProbeError {
    NotFinite,
    SqliteDate,
    SqliteTiny,
    DateRange,
    Other,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::NotFinite => f.write_str("Inf and NaN cannot be JSON encoded"),
            ProbeError::SqliteDate => f.write_str(SQLITE_DATE_GAP),
            ProbeError::SqliteTiny => f.write_str(SQLITE_TINY_GAP),
            ProbeError::DateRange => f.write_str(DATE_RANGE_GAP),
            ProbeError::Other => f.write_str("the value can't be serialized"),
        }
    }
}

impl std::error::Error for ProbeError {}

impl serde::ser::Error for ProbeError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        match msg.to_string().as_str() {
            SQLITE_DATE_GAP => ProbeError::SqliteDate,
            SQLITE_TINY_GAP => ProbeError::SqliteTiny,
            DATE_RANGE_GAP => ProbeError::DateRange,
            JSON_NUMBER_GAP => ProbeError::NotFinite,
            _ => ProbeError::Other,
        }
    }
}

impl serde::Serializer for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    type SerializeSeq = FiniteProbe;
    type SerializeTuple = FiniteProbe;
    type SerializeTupleStruct = FiniteProbe;
    type SerializeTupleVariant = FiniteProbe;
    type SerializeMap = FiniteProbe;
    type SerializeStruct = FiniteProbe;
    type SerializeStructVariant = FiniteProbe;

    fn serialize_bool(self, _v: bool) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_i8(self, _v: i8) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_i16(self, _v: i16) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_i32(self, _v: i32) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_i64(self, _v: i64) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_i128(self, _v: i128) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_u8(self, _v: u8) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_u16(self, _v: u16) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_u32(self, _v: u32) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_u64(self, _v: u64) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_u128(self, _v: u128) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<(), ProbeError> {
        serde::Serializer::serialize_f64(self, f64::from(v))
    }
    fn serialize_f64(self, v: f64) -> Result<(), ProbeError> {
        if v.is_finite() {
            Ok(())
        } else {
            Err(ProbeError::NotFinite)
        }
    }
    fn serialize_char(self, _v: char) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_str(self, _v: &str) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_none(self) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + serde::Serialize>(self, value: &T) -> Result<(), ProbeError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
    ) -> Result<(), ProbeError> {
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(self)
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_tuple(self, _len: usize) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<FiniteProbe, ProbeError> {
        Ok(self)
    }
}

impl serde::ser::SerializeSeq for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeTuple for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeTupleStruct for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_field<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeTupleVariant for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_field<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeMap for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_key<T: ?Sized + serde::Serialize>(&mut self, key: &T) -> Result<(), ProbeError> {
        key.serialize(*self)
    }
    fn serialize_value<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeStruct for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}

impl serde::ser::SerializeStructVariant for FiniteProbe {
    type Ok = ();
    type Error = ProbeError;
    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), ProbeError> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), ProbeError> {
        Ok(())
    }
}
