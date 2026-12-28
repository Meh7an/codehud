use std::{fmt::Debug, fs, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/claude-code/2.1.345")
}

/// Every fixture file's name, sorted.
pub(crate) fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixtures_dir())
        .expect("fixtures folder is readable")
        .map(|entry| {
            entry
                .expect("fixture entry is readable")
                .file_name()
                .into_string()
                .expect("fixture name is UTF-8")
        })
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort();
    names
}

/// One fixture file as JSON.
pub(crate) fn fixture(name: &str) -> Value {
    let text = fs::read_to_string(fixtures_dir().join(name)).expect("fixture is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// Asserts that `value` comes back equal from JSON text.
pub(crate) fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let text = serde_json::to_string(value).expect("serializes");
    let back: T = serde_json::from_str(&text).expect("deserializes");
    assert_eq!(&back, value, "changed in a round trip: {text}");
}
