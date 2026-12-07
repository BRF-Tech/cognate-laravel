//! What generated clients use. Not a public API: it changes with the generator.

pub use serde;
pub use serde_json;

use serde::de::{DeserializeOwned, Error as _};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::error::BridgeError;

/// An argument as JSON.
///
/// # Errors
///
/// Fails when the value can't be serialized, which generated types never do.
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Value, BridgeError> {
    serde_json::to_value(value)
        .map_err(|error| BridgeError::Config(format!("couldn't encode an argument: {error}")))
}

/// A result decoded into its generated type.
///
/// # Errors
///
/// Fails when the result doesn't fit the type.
pub fn decode<T: DeserializeOwned>(value: Value) -> Result<T, BridgeError> {
    T::deserialize(value).map_err(|error| BridgeError::Decode(error.to_string()))
}

/// Writes a model reference: `{"type": alias, "id": key}`.
///
/// # Errors
///
/// Fails when the serializer does.
pub fn serialize_model_ref<S: Serializer, Id: Serialize>(
    alias: &'static str,
    id: &Id,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut reference = serializer.serialize_struct("ModelRef", 2)?;
    reference.serialize_field("type", alias)?;
    reference.serialize_field("id", id)?;
    reference.end()
}

/// Reads a model reference, refusing another model's alias.
///
/// # Errors
///
/// Fails when the value isn't `{"type": alias, "id": key}` with this alias.
pub fn deserialize_model_ref<'de, D: Deserializer<'de>, Id: Deserialize<'de>>(
    alias: &'static str,
    deserializer: D,
) -> Result<Id, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reference<Id> {
        #[serde(rename = "type")]
        model_type: String,
        id: Id,
    }

    let reference = Reference::<Id>::deserialize(deserializer)?;
    if reference.model_type != alias {
        return Err(D::Error::custom(format!(
            "expected a `{alias}` reference, got `{}`",
            reference.model_type
        )));
    }

    Ok(reference.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, PartialEq)]
    struct PostRef(i64);

    impl Serialize for PostRef {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serialize_model_ref("post", &self.0, serializer)
        }
    }

    impl<'de> Deserialize<'de> for PostRef {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserialize_model_ref("post", deserializer).map(Self)
        }
    }

    #[test]
    fn model_references_round_trip_and_check_the_alias() {
        assert_eq!(
            encode(&PostRef(3)).unwrap(),
            json!({ "type": "post", "id": 3 })
        );
        assert_eq!(
            decode::<PostRef>(json!({ "type": "post", "id": 3 })).unwrap(),
            PostRef(3)
        );
        assert!(decode::<PostRef>(json!({ "type": "user", "id": 3 })).is_err());
        assert!(decode::<PostRef>(json!({ "type": "post", "id": "3" })).is_err());
        assert!(decode::<PostRef>(json!({ "type": "post", "id": 3, "extra": 1 })).is_err());
    }
}
