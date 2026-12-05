//! What the cache keeps of one result: each file of its outputs, by the
//! hash of its bytes, and the rules that an entry must keep before urepo
//! puts it back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_api::path::inside;
use urepo_sys::MODE_BITS;

use crate::{files, hash};

/// One file of the outputs of a task, as urepo knows it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Piece {
    /// A regular file.
    File {
        /// The hash of its bytes, which also names its bytes in the cache.
        hash: String,
        /// Its permission bits.
        mode: u32,
    },
    /// A symbolic link.
    Link {
        /// Its target, as the link writes it.
        target: String,
    },
}

/// The files of the outputs of a task, by their paths from the folder of
/// the project.
pub(crate) type Pieces = BTreeMap<String, Piece>;

/// What the cache holds for a task that passed. It names the key that it
/// was saved under, and the hash of its files, so that an entry that was
/// swapped, renamed, or changed counts as not there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// The key of the task.
    pub(crate) key: String,
    /// The hash of the JSON of `files` and `folders`.
    pub(crate) holds: String,
    /// Each file of the outputs.
    pub(crate) files: Pieces,
    /// The permission bits of each folder of the outputs, by its path.
    pub(crate) folders: Folders,
}

/// The permission bits of the folders of the outputs of a task, by their
/// paths from the folder of the project.
pub(crate) type Folders = BTreeMap<String, u32>;

impl Entry {
    /// The entry of `key` that holds `files` and `folders`.
    pub(crate) fn new(key: &str, files: Pieces, folders: Folders) -> Self {
        Self {
            key: key.to_owned(),
            holds: hash::json(&(&files, &folders)),
            files,
            folders,
        }
    }

    /// The entry in `bytes`, when it is the entry of `key`, holds what it
    /// says, and is one that urepo can put back in `outputs`, as
    /// [`Entry::fits`] says.
    pub(crate) fn read(bytes: &[u8], key: &str, outputs: &[String]) -> Option<Self> {
        let entry: Self = serde_json::from_slice(bytes).ok()?;
        let holds = hash::json(&(&entry.files, &entry.folders));
        (entry.key == key && entry.holds == holds && entry.fits(outputs)).then_some(entry)
    }

    /// The JSON of the entry.
    pub(crate) fn json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("an entry is JSON")
    }

    /// Whether urepo can put the entry back in `outputs` on any disk: each
    /// path is a path of names in one of `outputs`, with its exact case; no
    /// two paths fold into one name on a disk that ignores case; no path is
    /// on the way to another; each file is named by a hash, with only
    /// permission bits; and each link stays in its output.
    pub(crate) fn fits(&self, outputs: &[String]) -> bool {
        self.unfit(outputs).is_none()
    }

    /// The first path of the entry that breaks a rule of
    /// [`Entry::fits`], or `None` when it fits.
    pub(crate) fn unfit(&self, outputs: &[String]) -> Option<String> {
        let mut folded = BTreeMap::new();
        for (path, piece) in &self.files {
            let held = is_names(path) && outputs.iter().any(|output| inside(path, output));
            if !held || folded.insert(path.to_lowercase(), path).is_some() {
                return Some(path.clone());
            }
            let fits = match piece {
                Piece::File { hash, mode } => is_hash(hash) && mode & !MODE_BITS == 0,
                Piece::Link { target } => stays(outputs, &self.files, path, target),
            };
            if !fits {
                return Some(path.clone());
            }
        }
        if let Some((path, _)) = self.folders.iter().find(|(path, mode)| {
            !is_names(path)
                || **mode & !MODE_BITS != 0
                || !outputs.iter().any(|output| inside(path, output))
        }) {
            return Some(path.clone());
        }
        let paths: Vec<(&String, &&String)> = folded.iter().collect();
        paths
            .windows(2)
            .find(|pair| pair[1].0.starts_with(&format!("{}/", pair[0].0)))
            .map(|pair| (*pair[1].1).clone())
    }
}

/// Whether the link at `path` with `target` stays in the output that holds
/// it, as [`files::link_stays`] says, with the links of `files` as the
/// links of the output.
pub(crate) fn stays(outputs: &[String], files: &Pieces, path: &str, target: &str) -> bool {
    let is_link = |at: &str| matches!(files.get(at), Some(Piece::Link { .. }));
    outputs
        .iter()
        .any(|output| inside(path, output) && files::link_stays(output, path, target, is_link))
}

/// Whether `path` is names joined with `/`, with no `.`, `..`, empty name,
/// `\`, or control character.
fn is_names(path: &str) -> bool {
    path.split('/').all(|name| {
        !matches!(name, "" | "." | "..")
            && !name.contains(['\\', ':'])
            && !name.contains(char::is_control)
    })
}

/// Whether `text` is a hash as [`hash::bytes`] writes it.
pub(crate) fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The fixed-form name of `parts` in the cache: the hash of their JSON. A
/// name that a person wrote, such as the name of a task, never becomes a
/// path of the cache by itself.
pub(crate) fn name(parts: &[&str]) -> String {
    hash::json(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(hash: char) -> Piece {
        Piece::File {
            hash: hash.to_string().repeat(64),
            mode: 0o644,
        }
    }

    fn entry(files: &[(&str, Piece)]) -> Entry {
        Entry::new(
            "k",
            files
                .iter()
                .map(|(path, piece)| ((*path).to_owned(), piece.clone()))
                .collect(),
            Folders::new(),
        )
    }

    #[test]
    fn an_entry_reads_only_under_its_own_key_with_what_it_holds() {
        let outputs = ["dist".to_owned()];
        let kept = entry(&[("dist/a", file('a'))]);
        let bytes = kept.json();
        assert_eq!(Entry::read(&bytes, "k", &outputs), Some(kept.clone()));
        assert_eq!(
            Entry::read(&bytes, "other", &outputs),
            None,
            "a swapped entry"
        );
        let mut changed = kept;
        changed.files.insert("dist/b".to_owned(), file('b'));
        assert_eq!(Entry::read(&changed.json(), "k", &outputs), None);
        assert_eq!(Entry::read(br#"{"files":{}}"#, "k", &outputs), None);
    }

    #[test]
    fn an_entry_fits_only_paths_of_names_in_its_outputs() {
        let outputs = ["dist".to_owned()];
        assert!(entry(&[("dist/a.js", file('a'))]).fits(&outputs));
        for path in [
            "dist/../a",
            "dist/./a",
            "dist//a",
            "src/a",
            "Dist/a",
            "dist\\a",
            "dist/a\n",
            "/dist/a",
        ] {
            assert!(!entry(&[(path, file('a'))]).fits(&outputs), "{path:?}");
        }
    }

    #[test]
    fn two_names_that_fold_into_one_or_a_file_on_the_way_do_not_fit() {
        let outputs = ["gen".to_owned()];
        assert!(!entry(&[("gen/A.txt", file('a')), ("gen/a.txt", file('b'))]).fits(&outputs));
        assert!(!entry(&[("gen/a", file('a')), ("gen/a/b", file('b'))]).fits(&outputs));
        assert!(entry(&[("gen/a", file('a')), ("gen/ab", file('b'))]).fits(&outputs));
    }

    #[test]
    fn a_file_fits_with_a_hash_and_permission_bits_and_a_link_that_stays() {
        let outputs = ["dist".to_owned()];
        let piece = |hash: &str, mode| Piece::File {
            hash: hash.to_owned(),
            mode,
        };
        assert!(!entry(&[("dist/a", piece("../x", 0o644))]).fits(&outputs));
        assert!(!entry(&[("dist/a", piece(&"A".repeat(64), 0o644))]).fits(&outputs));
        assert!(!entry(&[("dist/a", piece(&"a".repeat(64), 0o4755))]).fits(&outputs));
        let link = |target: &str| Piece::Link {
            target: target.to_owned(),
        };
        assert!(entry(&[("dist/l", link("a/b"))]).fits(&outputs));
        for target in ["../x", "/etc/passwd", "../../dist/a", ".", "..", "l"] {
            assert!(
                !entry(&[("dist/l", link(target))]).fits(&outputs),
                "{target}"
            );
        }
    }

    #[test]
    fn a_link_never_passes_through_another_link_of_the_output() {
        let outputs = ["dist".to_owned()];
        let link = |target: &str| Piece::Link {
            target: target.to_owned(),
        };
        let escape = entry(&[
            ("dist/s", link("x")),
            ("dist/a", link("s/s/s/../../../home/secret")),
        ]);
        assert!(!escape.fits(&outputs));
        assert!(entry(&[("dist/sub/l", link("../a")), ("dist/a", file('a'))]).fits(&outputs));
        assert!(!entry(&[("dist/sub/l", link("../../c/dist/a"))]).fits(&outputs));
    }

    /// Where `path` leads in an output that holds `files`, followed name by
    /// name as the system follows it, each link by its target, or `None`
    /// when it leaves the folder of the project or loops.
    fn followed(files: &Pieces, path: &str) -> Option<Vec<String>> {
        let mut at: Vec<String> = Vec::new();
        let mut rest: std::collections::VecDeque<String> =
            path.split('/').map(str::to_owned).collect();
        let mut links = 0;
        while let Some(name) = rest.pop_front() {
            match name.as_str() {
                "" | "." => continue,
                ".." => {
                    at.pop()?;
                    continue;
                }
                _ => at.push(name),
            }
            if let Some(Piece::Link { target }) = files.get(&at.join("/")) {
                links += 1;
                if links > 40 || target.starts_with('/') {
                    return None;
                }
                at.pop();
                for name in target.split('/').rev() {
                    rest.push_front(name.to_owned());
                }
            }
        }
        Some(at)
    }

    /// Random entries of links, with `.`, `..`, absolute targets, and
    /// links through links: each one that fits leads only into its output.
    #[test]
    fn a_link_of_an_entry_that_fits_never_leads_out_of_its_output() {
        const NAMES: [&str; 5] = ["a", "b", "s", "dist", "x"];
        const TARGETS: [&str; 8] = [".", "..", "a", "s", "b/a", "../dist/a", "/etc", "s/../.."];
        let outputs = ["dist".to_owned()];
        let mut fitting = 0;
        for seed in 0..5000_u64 {
            let mut state = seed;
            let mut next = |below: usize| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                usize::try_from((state >> 33) % below as u64).expect("small")
            };
            let mut files = Pieces::new();
            for _ in 0..1 + next(4) {
                let depth = 1 + next(3);
                let path: Vec<&str> = std::iter::once("dist")
                    .chain((0..depth).map(|_| NAMES[next(NAMES.len())]))
                    .collect();
                let target: Vec<&str> = (0..1 + next(3))
                    .map(|_| TARGETS[next(TARGETS.len())])
                    .collect();
                files.insert(
                    path.join("/"),
                    Piece::Link {
                        target: target.join("/"),
                    },
                );
            }
            let kept = Entry::new("k", files.clone(), Folders::new());
            if !kept.fits(&outputs) {
                continue;
            }
            fitting += 1;
            for path in files.keys() {
                let to = followed(&files, path);
                assert!(
                    to.as_ref()
                        .is_some_and(|to| to.first().map(String::as_str) == Some("dist")),
                    "seed {seed}: {path} leads to {to:?} in {files:?}"
                );
            }
        }
        assert!(fitting > 200, "only {fitting} entries fit");
    }

    #[test]
    fn a_name_of_the_cache_has_one_form_for_any_parts() {
        let named = name(&["/repo", "c", "../../../victim"]);
        assert!(is_hash(&named));
        assert_ne!(named, name(&["/repo", "c/..", "../../victim"]));
        assert_eq!(hash::bytes(b"x").len(), 64);
        assert!(is_hash(&hash::bytes(b"x")));
    }
}
