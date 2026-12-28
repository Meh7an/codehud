use serde::de::{DeserializeOwned, Error as _};
use serde_json::{Map, Value};

/// A JSON object read one typed field at a time; whatever is not taken stays as extra fields,
/// so the object can be written back without losing anything.
pub(crate) struct Fields(Map<String, Value>);

impl Fields {
    pub(crate) fn new(map: Map<String, Value>) -> Self {
        Self(map)
    }

    /// Takes a field that must be present.
    pub(crate) fn required<T: DeserializeOwned>(
        &mut self,
        key: &'static str,
    ) -> Result<T, serde_json::Error> {
        let value = self
            .0
            .remove(key)
            .ok_or_else(|| serde_json::Error::missing_field(key))?;
        serde_json::from_value(value)
    }

    /// Takes a field that may be missing. A `null` stays among the extra fields, so it is
    /// written back as it came.
    pub(crate) fn optional<T: DeserializeOwned>(
        &mut self,
        key: &'static str,
    ) -> Result<Option<T>, serde_json::Error> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.required(key).map(Some),
        }
    }

    pub(crate) fn into_extra(self) -> Map<String, Value> {
        self.0
    }
}

/// Writes a field when it has a value.
pub(crate) fn put_optional<T: Into<Value>>(
    map: &mut Map<String, Value>,
    key: &str,
    value: Option<T>,
) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value.into());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("expected an object, got {other}"),
        }
    }

    #[test]
    fn test_fields_take_typed_values_and_keep_the_rest() {
        let mut fields = Fields::new(object(json!({"name": "a", "count": 2, "other": true})));

        let name: String = fields.required("name").expect("name present");
        let count: Option<u32> = fields.optional("count").expect("count parses");

        assert_eq!(name, "a");
        assert_eq!(count, Some(2));
        assert_eq!(Value::Object(fields.into_extra()), json!({"other": true}));
    }

    #[test]
    fn test_fields_required_missing_is_an_error() {
        let mut fields = Fields::new(Map::new());

        assert!(fields.required::<String>("name").is_err());
    }

    #[test]
    fn test_fields_optional_null_stays_in_extra() {
        let mut fields = Fields::new(object(json!({"name": null})));

        let name: Option<String> = fields.optional("name").expect("null is allowed");

        assert_eq!(name, None);
        assert_eq!(Value::Object(fields.into_extra()), json!({"name": null}));
    }
}
