//! The names of a store's objects. The first two hexadecimal
//! digits of a hash form a folder.
//!
//! Records and blobs are the same on a disk and in a bucket. Failures, use
//! marks, unpacked trees and temporary files live on this machine only.

use crate::key::Key;
use crate::model::Hash;

/// The folder of every name, which changes with the layout.
pub(crate) const VERSION: &str = "v1";

/// The record of `key`: `v1/records/7d/7d19....json`.
pub(crate) fn record(key: &Key) -> String {
    sharded("records", &key.hex(), ".json")
}

/// The blob named `hash`: `v1/blobs/88/88a1...`.
pub(crate) fn blob(hash: &Hash) -> String {
    sharded("blobs", &hash.hex(), "")
}

/// The last failure of `key` on this machine, which never satisfies a
/// lookup.
pub(crate) fn failure(key: &Key) -> String {
    sharded("failures", &key.hex(), ".json")
}

/// The empty file whose modification time is when `key` was last used.
pub(crate) fn use_mark(key: &Key) -> String {
    sharded("used", &key.hex(), "")
}

/// The folder that holds the files of the archive `hash`, unpacked, for
/// restoring by cloning.
pub(crate) fn tree(hash: &Hash) -> String {
    sharded("trees", &hash.hex(), "")
}

/// What a name holds, read back from a listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// The record of a key.
    Record(Key),
    /// The failure of a key.
    Failure(Key),
    /// The use mark of a key.
    UseMark(Key),
    /// A blob.
    Blob(Hash),
    /// A file of the unpacked tree of an archive.
    Tree(Hash),
    /// A temporary file, or a file in a temporary folder.
    Partial,
    /// Anything else.
    Other,
}

/// What the object `name` holds.
pub(crate) fn parse(name: &str) -> Parsed {
    if name.contains(urepo_sys::PARTIAL) {
        return Parsed::Partial;
    }
    let mut parts = name.splitn(5, '/');
    let (Some(version), Some(kind), Some(shard), Some(file)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Parsed::Other;
    };
    let has_rest = parts.next().is_some();
    if version != VERSION || !file.starts_with(shard) {
        return Parsed::Other;
    }
    let hash = |suffix: &str| file.strip_suffix(suffix).and_then(Hash::from_hex_str);
    let parsed = match (kind, has_rest) {
        ("records", false) => hash(".json").map(|hash| Parsed::Record(Key::from_hash(hash))),
        ("failures", false) => hash(".json").map(|hash| Parsed::Failure(Key::from_hash(hash))),
        ("used", false) => hash("").map(|hash| Parsed::UseMark(Key::from_hash(hash))),
        ("blobs", false) => hash("").map(Parsed::Blob),
        ("trees", true) => hash("").map(Parsed::Tree),
        _ => None,
    };
    parsed.unwrap_or(Parsed::Other)
}

fn sharded(kind: &str, hex: &str, suffix: &str) -> String {
    format!("{VERSION}/{kind}/{}/{hex}{suffix}", &hex[..2])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn names_follow_listing_5_and_parse_back() {
        let hash = Hash::of(b"outputs");
        let key = Key::from_hash(Hash::of(b"document"));
        let hex = key.hex();
        assert_eq!(record(&key), format!("v1/records/{}/{hex}.json", &hex[..2]));
        assert_eq!(
            blob(&hash),
            format!("v1/blobs/{}/{}", &hash.hex()[..2], hash.hex())
        );
        assert_eq!(parse(&record(&key)), Parsed::Record(key));
        assert_eq!(parse(&failure(&key)), Parsed::Failure(key));
        assert_eq!(parse(&use_mark(&key)), Parsed::UseMark(key));
        assert_eq!(parse(&blob(&hash)), Parsed::Blob(hash));
        assert_eq!(parse(&format!("{}/a/b", tree(&hash))), Parsed::Tree(hash));
        let partial = urepo_sys::partial(Path::new(&record(&key)), 7);
        assert_eq!(parse(&partial.to_string_lossy()), Parsed::Partial);
        assert_eq!(parse("v1/blobs/zz/zzzz"), Parsed::Other);
    }
}
