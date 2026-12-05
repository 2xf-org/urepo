//! What the cache keeps of one result: each file of its outputs, by the
//! hash of its bytes, and the rules that an entry must keep before urepo
//! puts it back.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use urepo_api::path::{inside, resolve};
use urepo_sys::MODE_BITS;

use crate::hash;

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

/// What the cache holds for a task that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// Each file of the outputs.
    pub(crate) files: Pieces,
}

impl Entry {
    /// The entry in `bytes`, when it is one that urepo can put back in
    /// `outputs`, as [`Entry::fits`] says.
    pub(crate) fn read(bytes: &[u8], outputs: &[String]) -> Option<Self> {
        let entry: Self = serde_json::from_slice(bytes).ok()?;
        entry.fits(outputs).then_some(entry)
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
        let mut folded = BTreeSet::new();
        for (path, piece) in &self.files {
            let held = is_names(path) && outputs.iter().any(|output| inside(path, output));
            if !held || !folded.insert(path.to_lowercase()) {
                return false;
            }
            let fits = match piece {
                Piece::File { hash, mode } => is_hash(hash) && mode & !MODE_BITS == 0,
                Piece::Link { target } => stays(outputs, path, target),
            };
            if !fits {
                return false;
            }
        }
        let paths: Vec<String> = folded.into_iter().collect();
        !paths
            .windows(2)
            .any(|pair| pair[1].starts_with(&format!("{}/", pair[0])))
    }
}

/// Whether the link at `path` with `target` points to a path in the output
/// that holds `path`.
pub(crate) fn stays(outputs: &[String], path: &str, target: &str) -> bool {
    let folder = path.rsplit_once('/').map_or(".", |(folder, _)| folder);
    resolve(folder, target).is_some_and(|resolved| {
        outputs
            .iter()
            .any(|output| inside(path, output) && inside(&resolved, output))
    })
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
        Entry {
            files: files
                .iter()
                .map(|(path, piece)| ((*path).to_owned(), piece.clone()))
                .collect(),
        }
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
        for target in ["../x", "/etc/passwd", "../../dist/a"] {
            assert!(
                !entry(&[("dist/l", link(target))]).fits(&outputs),
                "{target}"
            );
        }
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
