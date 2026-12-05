//! Blobs: content named by its hash, kept compressed.

use crate::model::Hash;

/// The zstd level of blobs: zstd's own default, which favours speed.
const LEVEL: i32 = 3;

/// Some content ready to keep in a store.
///
/// Its name is the hash of the content itself, not of the compressed bytes,
/// so that equal content has one name whatever the zstd version. A reader
/// decompresses a blob and checks it against its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    hash: Hash,
    stored: Vec<u8>,
}

impl Blob {
    /// The blob of `content`.
    ///
    /// # Panics
    ///
    /// When zstd cannot compress bytes held in memory, which it always can.
    #[must_use]
    pub fn new(content: &[u8]) -> Self {
        Self::from_hashed(Hash::of(content), content)
    }

    /// The blob of `content` when the caller already computed its BLAKE3 `hash`.
    ///
    /// # Panics
    ///
    /// When zstd cannot compress bytes held in memory, which it always can.
    #[must_use]
    pub(crate) fn from_hashed(hash: Hash, content: &[u8]) -> Self {
        debug_assert_eq!(hash, Hash::of(content), "blob hash must match content");
        let stored =
            zstd::stream::encode_all(content, LEVEL).expect("zstd compresses bytes in memory");
        Self { hash, stored }
    }

    /// The hash of the content, which names the blob.
    #[must_use]
    pub const fn hash(&self) -> Hash {
        self.hash
    }

    /// The bytes a store keeps.
    #[must_use]
    pub fn stored(&self) -> &[u8] {
        &self.stored
    }

    /// The content of the kept bytes `stored`, or `None` when they do not
    /// decompress to content whose hash is `hash`.
    #[must_use]
    pub fn open(hash: &Hash, stored: &[u8]) -> Option<Vec<u8>> {
        let content = zstd::stream::decode_all(stored).ok()?;
        (Hash::of(&content) == *hash).then_some(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_opens_to_its_content_and_only_under_its_name() {
        let blob = Blob::new(b"captured output\n");
        assert_eq!(blob.hash(), Hash::of(b"captured output\n"));
        assert_eq!(
            Blob::open(&blob.hash(), blob.stored()).as_deref(),
            Some(&b"captured output\n"[..])
        );
        assert_eq!(Blob::open(&Hash::of(b"other"), blob.stored()), None);
        assert_eq!(Blob::open(&blob.hash(), b"not zstd"), None);
    }
}
