//! One run of a task at a time in a checkout. A run that needs a task that
//! another run of the same checkout runs waits for it, and then finds its
//! result.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_sys::{Created, Sys};

use crate::hash;

/// How often a run writes the time into each lock that it holds.
const BEAT: Duration = Duration::from_secs(2);

/// How old the time in a lock is when the run that held it is gone, such as
/// a run that was killed.
const GONE: Duration = Duration::from_secs(30);

/// How long a run waits before it looks at a lock again.
const POLL: Duration = Duration::from_millis(200);

/// The locks of the tasks of one checkout, in a folder of `~/.urepo`.
#[derive(Clone)]
pub(crate) struct Locks<'locks> {
    sys: &'locks dyn Sys,
    folder: PathBuf,
    held: Arc<Mutex<BTreeSet<PathBuf>>>,
    /// What this run writes in each lock that it holds, and no other run.
    stamp: Arc<Vec<u8>>,
}

/// A lock that this run holds. It is given back when it is dropped.
pub(crate) struct Held<'locks> {
    locks: Locks<'locks>,
    path: PathBuf,
}

impl<'locks> Locks<'locks> {
    /// The locks of the checkout at `root`, kept below `home`.
    pub(crate) fn new(sys: &'locks dyn Sys, home: &Path, root: &Path) -> Self {
        let checkout = hash::bytes(root.as_os_str().as_encoded_bytes());
        Self {
            sys,
            folder: home.join("locks").join(&checkout[..16.min(checkout.len())]),
            held: Arc::default(),
            stamp: Arc::new(format!("{:016x}{:016x}\n", sys.random(), sys.random()).into_bytes()),
        }
    }

    /// Takes the lock of `name`, and waits while another run holds it. A
    /// lock whose run is gone is taken over. When the folder of the locks
    /// cannot be written, the task runs with no lock.
    pub(crate) async fn take(&self, name: &str) -> Option<Held<'locks>> {
        let path = self.folder.join(hash::bytes(name.as_bytes()));
        loop {
            match self.sys.write_new(&path, &self.stamp()) {
                Ok(Created::New) => {
                    lock(&self.held).insert(path.clone());
                    return Some(Held {
                        locks: self.clone(),
                        path,
                    });
                }
                Ok(Created::Existed) => {
                    if self.gone(&path) && self.take_over(&path) {
                        continue;
                    }
                    self.sys.sleep(POLL).await;
                }
                Err(_) => return None,
            }
        }
    }

    /// Writes the time into each lock that this run holds, so that no other
    /// run takes it over. It never ends.
    pub(crate) async fn beat(&self) {
        loop {
            self.sys.sleep(BEAT).await;
            let held: Vec<PathBuf> = lock(&self.held).iter().cloned().collect();
            for path in held {
                if self.sys.read(&path).is_ok_and(|stamp| stamp == *self.stamp) {
                    let _ = urepo_sys::replace(self.sys, &path, &self.stamp());
                }
            }
        }
    }

    /// Removes the lock at `path` when the run that held it is gone, and
    /// says whether it did. Only the run that creates the file of the
    /// takeover, with one create that no other run can also make, looks
    /// again and removes the lock. So two runs that find one lock of a run
    /// that is gone never both take it.
    fn take_over(&self, path: &Path) -> bool {
        let over = path.with_extension("over");
        match self.sys.write_new(&over, &self.stamp()) {
            Ok(Created::New) => {
                let gone = self.gone(path);
                if gone {
                    let _ = self.sys.remove(path);
                }
                let _ = self.sys.remove(&over);
                gone
            }
            Ok(Created::Existed) => {
                if self.gone(&over) {
                    let _ = self.sys.remove(&over);
                }
                false
            }
            Err(_) => false,
        }
    }

    /// Whether the run that holds the lock at `path` is gone: the time in it
    /// is older than [`GONE`].
    fn gone(&self, path: &Path) -> bool {
        let Ok(Some(metadata)) = self.sys.metadata(path) else {
            return false;
        };
        let age = self
            .sys
            .wall()
            .since_epoch()
            .saturating_sub(metadata.modified.since_epoch());
        age > GONE
    }

    fn stamp(&self) -> Vec<u8> {
        self.stamp.to_vec()
    }
}

impl Held<'_> {
    /// Whether this run still holds the lock: no other run took it over,
    /// such as while a long save kept the beat from writing its time.
    pub(crate) fn still_held(&self) -> bool {
        self.locks
            .sys
            .read(&self.path)
            .is_ok_and(|stamp| stamp == *self.locks.stamp)
    }

    /// Writes the time into the lock now, when this run still holds it, and
    /// says whether it does.
    pub(crate) fn refresh(&self) -> bool {
        self.still_held()
            && urepo_sys::replace(self.locks.sys, &self.path, &self.locks.stamp).is_ok()
    }
}

impl Drop for Held<'_> {
    /// Gives the lock back, unless another run took it over.
    fn drop(&mut self) {
        lock(&self.locks.held).remove(&self.path);
        if self.still_held() {
            let _ = self.locks.sys.remove(&self.path);
        }
    }
}

fn lock(held: &Mutex<BTreeSet<PathBuf>>) -> std::sync::MutexGuard<'_, BTreeSet<PathBuf>> {
    held.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures::future::{self, Either};
    use urepo_sys::sim;

    use super::*;

    #[test]
    fn a_second_run_waits_until_the_first_gives_the_lock_back() {
        sim::check(|world| {
            let order = world
                .run(async |sys| {
                    let locks = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let other = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let events = Mutex::new(Vec::new());
                    let first = async {
                        let held = locks.take("a:test").await;
                        events.lock().unwrap().push("first takes");
                        sys.sleep(Duration::from_secs(5)).await;
                        events.lock().unwrap().push("first gives back");
                        drop(held);
                    };
                    let second = async {
                        sys.sleep(Duration::from_secs(1)).await;
                        let _held = other.take("a:test").await;
                        events.lock().unwrap().push("second takes");
                    };
                    let beat = async {
                        future::join(locks.beat(), other.beat()).await;
                    };
                    let work = future::join(first, second);
                    match future::select(Box::pin(work), Box::pin(beat)).await {
                        Either::Left(_) | Either::Right(_) => {}
                    }
                    events.into_inner().unwrap()
                })
                .finished()
                .unwrap();
            assert_eq!(order, ["first takes", "first gives back", "second takes"]);
        });
    }

    #[test]
    fn two_runs_that_find_one_lock_of_a_run_that_is_gone_never_both_take_it() {
        sim::check(|world| {
            let held = world
                .run(async |sys| {
                    let gone = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    std::mem::forget(gone.take("a:test").await);
                    sys.sleep(GONE + BEAT).await;
                    let first = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let second = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let path = second.folder.join(hash::bytes(b"a:test"));
                    let second_saw_it_gone = second.gone(&path);
                    let taken = first.take("a:test").await;
                    let second_took_it_over = second.take_over(&path);
                    (second_saw_it_gone, taken.is_some(), second_took_it_over)
                })
                .finished()
                .unwrap();
            assert_eq!(held, (true, true, false));
        });
    }

    /// FILES2-3: a run whose beat stopped, such as during a long save,
    /// loses its lock to another run, knows that it lost it, and never
    /// removes the lock of the other run.
    #[test]
    fn a_run_that_lost_its_lock_knows_it_and_leaves_the_lock_of_the_other() {
        sim::check(|world| {
            let seen = world
                .run(async |sys| {
                    let slow = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let held = slow.take("a:test").await.unwrap();
                    let before = held.refresh();
                    sys.sleep(GONE + BEAT).await;
                    let other = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let taken = other.take("a:test").await.unwrap();
                    let lost = !held.still_held() && !held.refresh();
                    drop(held);
                    (before, lost, taken.still_held())
                })
                .finished()
                .unwrap();
            assert_eq!(seen, (true, true, true));
        });
    }

    #[test]
    fn a_lock_whose_run_is_gone_is_taken_over() {
        sim::check(|world| {
            let taken = world
                .run(async |sys| {
                    let locks = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    std::mem::forget(locks.take("a:test").await);
                    let other = Locks::new(sys, Path::new("/home"), Path::new("/repo"));
                    let start = sys.now();
                    other.take("a:test").await.is_some() && sys.now().duration_since(start) > GONE
                })
                .finished()
                .unwrap();
            assert!(taken);
        });
    }
}
