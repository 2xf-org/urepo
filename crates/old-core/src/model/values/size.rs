//! A size on disk, such as the `keep` limit of the local store.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// The units a size may be written in, with the bytes each one holds. Decimal
/// units are powers of 1000 and binary units powers of 1024.
const UNITS: [(&str, u64); 9] = [
    ("TiB", 1 << 40),
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("TB", 1_000_000_000_000),
    ("GB", 1_000_000_000),
    ("MB", 1_000_000),
    ("KB", 1_000),
    ("B", 1),
];

/// A number of bytes, written as a whole number and a unit with no space:
/// `B`, `KB`, `MB`, `GB` and `TB` count in powers of 1000, and `KiB`, `MiB`,
/// `GiB` and `TiB` in powers of 1024, so `"40GB"` is 40 000 000 000 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Size {
    bytes: u64,
}

impl Size {
    /// The size of `bytes` bytes.
    #[must_use]
    pub const fn from_bytes(bytes: u64) -> Self {
        Self { bytes }
    }

    /// The number of bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.bytes
    }

    /// The size for a person: in the largest decimal unit it reaches, rounded
    /// to one decimal, which is left out when it is zero, so that `12345678`
    /// bytes read `12.3MB` and a `keep` of `40GB` reads as it was written.
    #[must_use]
    pub fn approximate(self) -> String {
        let decimal = UNITS[4..UNITS.len() - 1].iter();
        let Some((unit, scale)) = decimal.copied().find(|(_, scale)| self.bytes >= *scale) else {
            return format!("{}B", self.bytes);
        };
        let tenths = (u128::from(self.bytes) * 10 + u128::from(scale) / 2) / u128::from(scale);
        if tenths % 10 == 0 {
            format!("{}{unit}", tenths / 10)
        } else {
            format!("{}.{}{unit}", tenths / 10, tenths % 10)
        }
    }
}

impl FromStr for Size {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = |reason: &str| NameError::new(text, "size", reason);
        let digits_end = text
            .find(|character: char| !character.is_ascii_digit())
            .ok_or_else(|| refuse("it ends with a unit such as `GB`"))?;
        let (number, unit) = text.split_at(digits_end);
        let number: u64 = number
            .parse()
            .map_err(|_| refuse("it starts with a whole number"))?;
        let (_, scale) = UNITS
            .iter()
            .find(|(name, _)| *name == unit)
            .ok_or_else(|| refuse("the unit is one of B, KB, MB, GB, TB, KiB, MiB, GiB, TiB"))?;
        let bytes = number
            .checked_mul(*scale)
            .ok_or_else(|| refuse("it is too large"))?;
        Ok(Self { bytes })
    }
}

/// Writes the size in the largest unit that divides it, preferring decimal
/// units, so that `"40GB"` prints as it was written.
impl Display for Size {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let decimal_first = UNITS[4..].iter().chain(&UNITS[..4]);
        for (unit, scale) in decimal_first {
            if self.bytes != 0 && *scale != 1 && self.bytes.is_multiple_of(*scale) {
                return write!(formatter, "{}{unit}", self.bytes / scale);
            }
        }
        write!(formatter, "{}B", self.bytes)
    }
}

text_serde!(Size);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_counts_decimal_and_binary_units() {
        assert_eq!("40GB".parse::<Size>().unwrap().bytes(), 40_000_000_000);
        assert_eq!("2KiB".parse::<Size>().unwrap().bytes(), 2048);
        assert_eq!("0B".parse::<Size>().unwrap().bytes(), 0);
    }

    #[test]
    fn a_size_prints_as_it_was_written() {
        for text in ["40GB", "20GB", "2KiB", "1500B", "0B", "3TiB"] {
            assert_eq!(text.parse::<Size>().unwrap().to_string(), text);
        }
    }

    #[test]
    fn an_approximate_size_has_one_decimal_unless_it_is_zero() {
        let approximate = |bytes| Size::from_bytes(bytes).approximate();
        assert_eq!(approximate(40_000_000_000), "40GB");
        assert_eq!(approximate(12_345_678), "12.3MB");
        assert_eq!(approximate(1_950), "2KB");
        assert_eq!(approximate(2_048), "2KB");
        assert_eq!(approximate(999), "999B");
        assert_eq!(approximate(0), "0B");
        assert_eq!(approximate(3_500_000_000_000), "3.5TB");
    }

    #[test]
    fn a_size_needs_a_whole_number_and_a_known_unit() {
        for text in [
            "",
            "40",
            "GB",
            "40 GB",
            "4.5GB",
            "40gb",
            "40G",
            "-1GB",
            "99999999999TB",
        ] {
            assert!(text.parse::<Size>().is_err(), "{text:?} was accepted");
        }
    }
}
