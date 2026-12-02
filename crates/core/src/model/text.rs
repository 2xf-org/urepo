//! Serde for values that are written as text, through their `Display` and `FromStr`.

/// Implements `Serialize` through `Display` and `Deserialize` through `FromStr`
/// for each type, so that a value reads the same in TOML, in JSON, and in
/// messages.
macro_rules! text_serde {
    ($($type:ty),+ $(,)?) => {$(
        impl ::serde::Serialize for $type {
            fn serialize<S: ::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $type {
            fn deserialize<D: ::serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = <String as ::serde::Deserialize>::deserialize(deserializer)?;
                text.parse().map_err(::serde::de::Error::custom)
            }
        }
    )+};
}

pub(crate) use text_serde;
