/// Declares an enum of known string values that keeps any other value in `Unknown`, so a value
/// added by a newer Claude Code or CodeHUD survives a read and a write unchanged.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident => $text:literal, )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        $vis enum $name {
            $( $(#[$variant_meta])* $variant, )+
            /// A value this version of CodeHUD does not know, kept as it was sent.
            Unknown(String),
        }

        impl $name {
            /// The value as it appears on the wire.
            pub fn as_str(&self) -> &str {
                match self {
                    $( Self::$variant => $text, )+
                    Self::Unknown(text) => text,
                }
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                match text {
                    $( $text => Self::$variant, )+
                    other => Self::Unknown(other.to_owned()),
                }
            }
        }

        impl From<$name> for serde_json::Value {
            fn from(value: $name) -> Self {
                match value {
                    $name::Unknown(text) => Self::String(text),
                    known => Self::String(known.as_str().to_owned()),
                }
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let text = <String as serde::Deserialize>::deserialize(deserializer)?;
                Ok(Self::from(text.as_str()))
            }
        }
    };
}

pub(crate) use string_enum;

#[cfg(test)]
mod tests {
    string_enum! {
        /// A sample enum for the macro's own tests.
        pub enum Sample {
            /// The first known value.
            First => "first",
            /// The second known value.
            Second => "second_value",
        }
    }

    #[test]
    fn test_string_enum_known_value_round_trips() {
        let value: Sample = serde_json::from_str("\"second_value\"").expect("known value parses");

        assert_eq!(value, Sample::Second);
        assert_eq!(
            serde_json::to_string(&value).expect("serializes"),
            "\"second_value\""
        );
    }

    #[test]
    fn test_string_enum_unknown_value_is_kept() {
        let value: Sample = serde_json::from_str("\"third\"").expect("unknown value parses");

        assert_eq!(value, Sample::Unknown("third".to_owned()));
        assert_eq!(
            serde_json::to_string(&value).expect("serializes"),
            "\"third\""
        );
        assert_eq!(serde_json::Value::from(value), serde_json::json!("third"));
    }

    #[test]
    fn test_string_enum_non_string_is_an_error() {
        assert!(serde_json::from_str::<Sample>("7").is_err());
    }
}
