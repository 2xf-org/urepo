//! The results of tasks: `~/.urepo/cache` on this machine, as
//! [`Results`](urepo_api::Results), with the bucket of `[cache]` in front
//! of it, as [`Bucket`](urepo_api::Bucket).

mod cache;
mod clone;
mod entry;
mod folder;
mod s3;
mod shared;
mod trim;
mod walk;

pub use cache::Cache;
pub use s3::S3;
use urepo_api::{CacheConfig, ExtensionError, Job};
use urepo_sys::Sys;

use crate::checkout::Checkout;

/// The cache of `checkout`, with the bucket of `[cache]` in front of it.
/// Only a job of the forge for `main` writes the bucket. A `[cache]` that
/// names no bucket leaves the run with the cache of this machine, and one
/// warning.
#[must_use]
pub fn open<'checkout>(checkout: &Checkout<'checkout>) -> Cache<'checkout> {
    let sys = checkout.sys;
    let cache = Cache::new(sys, checkout.home.join("cache"), checkout.root);
    let Some(config) = &checkout.config.cache else {
        return cache;
    };
    match S3::open(sys, config) {
        Ok(bucket) => {
            let writes = writes(&checkout.extensions.forge.job(sys));
            let address = bucket.address();
            cache.with_bucket(Box::new(bucket), address, writes)
        }
        Err(error) => {
            cache.warn(error.to_string());
            cache
        }
    }
}

/// Whether a run in `job` writes the bucket: only a job of the forge for
/// `main` does, so a pull request or a laptop cannot put a false result
/// there.
fn writes(job: &Job) -> bool {
    matches!(job, Job::Ci { branch, .. } if branch == "main")
}

/// The bucket of `[cache]`, which also keeps the files of builds, or
/// `None` when the file names none.
///
/// # Errors
///
/// When `[cache]` does not name a bucket, with the fix.
pub fn bucket<'sys>(
    sys: &'sys dyn Sys,
    cache: Option<&CacheConfig>,
) -> Result<Option<S3<'sys>>, ExtensionError> {
    cache.map(|cache| S3::open(sys, cache)).transpose()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod writes_tests {
    use super::*;

    #[test]
    fn only_a_job_of_the_forge_for_main_writes_the_bucket() {
        let ci = |branch: &str, deploys| Job::Ci {
            branch: branch.to_owned(),
            deploys,
        };
        assert!(writes(&ci("main", /* deploys */ false)));
        assert!(writes(&ci("main", /* deploys */ true)));
        assert!(!writes(&ci("feature", /* deploys */ false)));
        assert!(!writes(&ci("Main", /* deploys */ false)));
        assert!(!writes(&Job::Laptop));
    }
}
