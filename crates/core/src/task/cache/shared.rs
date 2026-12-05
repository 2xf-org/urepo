//! The bucket of `[cache]` in front of the cache of this machine: a run
//! reads it, only a run on `main` writes it, and a bucket that does not
//! answer is left alone for the rest of the run, with one warning.

use std::sync::atomic::{AtomicBool, Ordering};

use urepo_api::Bucket;

/// The bucket, as one run uses it.
pub(crate) struct Shared<'bucket> {
    bucket: Box<dyn Bucket + 'bucket>,
    address: String,
    writes: bool,
    silent: AtomicBool,
}

impl<'bucket> Shared<'bucket> {
    /// The bucket at `address`, which this run writes when `writes` says
    /// so.
    pub(crate) fn new(bucket: Box<dyn Bucket + 'bucket>, address: String, writes: bool) -> Self {
        Self {
            bucket,
            address,
            writes,
            silent: AtomicBool::new(false),
        }
    }

    /// Whether this run writes the bucket.
    pub(crate) const fn writes(&self) -> bool {
        self.writes
    }

    /// The file `name`, or `None` when the bucket does not have it or does
    /// not answer.
    pub(crate) async fn get(&self, name: &str) -> Option<Vec<u8>> {
        if self.silent.load(Ordering::Relaxed) {
            return None;
        }
        match self.bucket.get(name).await {
            Ok(found) => found,
            Err(_) => {
                self.silent.fetch_or(true, Ordering::Relaxed);
                None
            }
        }
    }

    /// Keeps `bytes` as the file `name`, and says whether it did.
    pub(crate) async fn put(&self, name: &str, bytes: &[u8]) -> bool {
        if self.silent.load(Ordering::Relaxed) {
            return false;
        }
        let put = self.bucket.put(name, bytes).await.is_ok();
        if !put {
            self.silent.fetch_or(true, Ordering::Relaxed);
        }
        put
    }

    /// The warning of this run, when the bucket did not answer.
    pub(crate) fn warning(&self) -> Option<String> {
        self.silent.load(Ordering::Relaxed).then(|| {
            format!(
                "{} does not answer, so urepo uses only the cache of this machine",
                self.address
            )
        })
    }
}
