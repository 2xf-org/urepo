//! The outputs of a task, and the one rule that says what an output may be.
//!
//! An output is a path inside the folder of its project. It is not the
//! folder itself, it holds no folder of another project, and it lies in no
//! folder of another project. It is in no git repository of its own, and it
//! holds no file that urepo or a language reads. [`check`] holds this rule
//! for the reader of the file, the projects, the plan, the run, the save,
//! and the restore, so each of them sees one output in one form.
//!
//! The rule compares names with no regard to case and in one Unicode form,
//! so `Src` is `src`, and `café` is one name in each form, on every disk.
//! What a task reads compares names exactly, byte for byte, with
//! [`urepo_api::path::inside`].

use std::path::Path;

use icu_normalizer::ComposingNormalizerBorrowed;
use urepo_api::path::join;
use urepo_sys::{Kind, Sys};

/// The names that no output holds, with no regard to case: the folder of
/// git, and the files of urepo.
const RESERVED: [&str; 3] = [".git", "urepo.toml", "urepo.lock"];

/// Why an output of a task is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It is not a path inside the folder of its project: it is empty, the
    /// folder itself, absolute, or it has `..`.
    NotInside,
    /// It holds the folder of another project, or lies in it.
    Project {
        /// The folder of the other project, from the root.
        folder: String,
        /// Whether the output holds the folder, and not lies in it.
        holds: bool,
    },
    /// It is in a folder that git keeps apart: `.git`, a submodule, or a
    /// git repository of its own.
    Git {
        /// The folder, from the root.
        folder: String,
    },
    /// It holds a file that urepo or a language reads, such as
    /// `urepo.toml` or a lockfile.
    Read {
        /// The file, from the root.
        file: String,
    },
    /// It holds a file that git tracks.
    Tracked {
        /// The file, from the root.
        file: String,
    },
    /// A symbolic link is on the way to it.
    Link {
        /// The link, from the root.
        link: String,
    },
    /// A name on the way to it is on the disk in another case or Unicode
    /// form.
    Alias {
        /// The name on the disk, from the root.
        name: String,
    },
}

impl Refusal {
    /// Why `task` cannot write `output`, as a person reads it, with the fix.
    pub(crate) fn explain(&self, task: &str, output: &str) -> String {
        let table = match task.split_once(':') {
            Some((project, name)) => format!("[project.{project}.task.{name}]"),
            None => format!("[{task}]"),
        };
        let remove = format!("remove \"{output}\" from outputs in {table}");
        match self {
            Self::NotInside => format!(
                "{task} writes {output:?}, which is not a path inside the folder of its project\n  fix: write each output of {task} as a path in the folder of its project, such as \"dist\", in urepo.toml"
            ),
            Self::Project { folder, holds } => {
                let place = if *holds { "holds" } else { "is in" };
                format!(
                    "{task} writes {output}, which {place} {folder}, the folder of another project\n  fix: give {task} an output that holds no other project and is in no other project, in urepo.toml"
                )
            }
            Self::Git { folder } => format!(
                "{task} writes {output}, which is in {folder}, a folder that git keeps apart\n  fix: {remove}"
            ),
            Self::Read { file } => format!(
                "{task} writes {output}, which holds {file}, a file that urepo reads\n  fix: {remove}"
            ),
            Self::Tracked { file } => format!(
                "{task} writes {output}, which holds {file}, a file that git tracks\n  fix: {remove}, or git rm --cached {file}"
            ),
            Self::Link { link } => format!(
                "{task} writes {output} through {link}, a symbolic link\n  fix: make {link} a folder, or {remove}"
            ),
            Self::Alias { name } => format!(
                "{task} writes {output}, and {name} differs from it only in case or Unicode form\n  fix: rename {name}, or write the output as the disk has it in urepo.toml"
            ),
        }
    }
}

/// What [`check`] holds an output against. A part that the caller does not
/// know stays empty.
#[derive(Clone, Copy, Default)]
pub(crate) struct Against<'against> {
    /// The folders of every project of the repository, from the root.
    pub(crate) folders: &'against [&'against str],
    /// The files that urepo and the languages read, from the root, such as
    /// the manifests and the lockfiles.
    pub(crate) read: &'against [String],
    /// The files that git tracks, from the root.
    pub(crate) tracked: &'against [String],
    /// The disk, and the root of the repository on it.
    pub(crate) disk: Option<(&'against dyn Sys, &'against Path)>,
}

/// `output` of the project in the folder `project`, in its normal form: its
/// names from the folder of the project, joined with `/`, with no `.` and
/// no empty name. Or why it is refused.
///
/// # Errors
///
/// The first rule that the output breaks. A name on the way that cannot be
/// inspected counts as a link. A tracked path that holds the output, such
/// as a submodule, counts last, so that a tracked link is named as a link.
pub(crate) fn check(against: &Against<'_>, project: &str, output: &str) -> Result<String, Refusal> {
    let normal = normal(output).ok_or(Refusal::NotInside)?;
    let full = join(project, &normal);
    let nested = against
        .folders
        .iter()
        .filter(|folder| **folder != project && (project == "." || holds(project, folder)));
    for folder in nested {
        if holds(&full, folder) || holds(folder, &full) {
            return Err(Refusal::Project {
                folder: (*folder).to_owned(),
                holds: holds(&full, folder),
            });
        }
    }
    let mut walked = project.to_owned();
    for name in normal.split('/') {
        walked = join(&walked, name);
        let reserved = RESERVED.iter().find(|reserved| fold(name) == **reserved);
        match reserved {
            Some(&".git") => return Err(Refusal::Git { folder: walked }),
            Some(_) => return Err(Refusal::Read { file: walked }),
            None => {}
        }
    }
    if let Some(file) = against.read.iter().find(|file| holds(&full, file)) {
        return Err(Refusal::Read { file: file.clone() });
    }
    if let Some(file) = against.tracked.iter().find(|file| holds(&full, file)) {
        return Err(Refusal::Tracked { file: file.clone() });
    }
    if let Some((sys, root)) = against.disk {
        on_the_way(sys, root, &full)?;
    }
    if let Some(gitlink) = against.tracked.iter().find(|file| holds(file, &full)) {
        return Err(Refusal::Git {
            folder: gitlink.clone(),
        });
    }
    Ok(normal)
}

/// Whether `path` is `folder` or below it, with no regard to case, in one
/// Unicode form. Both are paths in normal form. Only the rule of outputs
/// compares names so; what a task reads compares them exactly.
pub(crate) fn holds(folder: &str, path: &str) -> bool {
    if folder == "." {
        return true;
    }
    let folder = fold(folder);
    let path = fold(path);
    path == folder || path.starts_with(&format!("{folder}/"))
}

/// `name` in lower case and in Unicode normal form C.
pub(crate) fn fold(name: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(&name.to_lowercase())
        .into_owned()
}

/// The names of `output` joined with `/`, or `None` when it is not a path
/// inside a folder.
fn normal(output: &str) -> Option<String> {
    if output.starts_with(['/', '\\']) {
        return None;
    }
    let mut names = Vec::new();
    for name in output.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." => return None,
            name if name.contains(':') => return None,
            name => names.push(name),
        }
    }
    (!names.is_empty()).then(|| names.join("/"))
}

/// Checks each name on the way from `root` to `path` on the disk, without
/// following a link: it is not a link, the folder that holds it has no
/// other name of its case or Unicode form, and a folder on the way is no
/// git repository of its own. The walk ends at the first name that is
/// missing or is a file. A name that cannot be inspected counts as a link.
fn on_the_way(sys: &dyn Sys, root: &Path, path: &str) -> Result<(), Refusal> {
    let mut walked = String::from(".");
    let mut at = root.to_path_buf();
    for name in path.split('/').filter(|name| *name != ".") {
        let entries = sys.list(&at).map_err(|_| Refusal::Link {
            link: walked.clone(),
        })?;
        if let Some(other) = entries
            .iter()
            .find(|entry| entry.name != name && fold(&entry.name) == fold(name))
        {
            return Err(Refusal::Alias {
                name: join(&walked, &other.name),
            });
        }
        at.push(name);
        walked = join(&walked, name);
        match sys.metadata(&at) {
            Ok(Some(metadata)) if metadata.kind == Kind::Folder => {}
            Ok(Some(metadata)) if metadata.kind == Kind::File => return Ok(()),
            Ok(None) => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err(Refusal::Link { link: walked }),
        }
        match sys.metadata(&at.join(".git")) {
            Ok(None) => {}
            Ok(Some(_)) | Err(_) => return Err(Refusal::Git { folder: walked }),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    fn plain(project: &str, output: &str) -> Result<String, Refusal> {
        check(&Against::default(), project, output)
    }

    #[test]
    fn each_way_to_write_one_output_has_one_form() {
        for output in [
            "src", "./src", "src/.", "src/", "./src/./", "src//", "src\\",
        ] {
            assert_eq!(plain("c", output), Ok("src".to_owned()), "{output}");
        }
        assert_eq!(plain("c", "x//y"), Ok("x/y".to_owned()));
        for output in [
            "", ".", "./", "./.", "src/..", "../a", "/etc", "C:/x", "\\x", "a/../b",
        ] {
            assert_eq!(plain("c", output), Err(Refusal::NotInside), "{output:?}");
        }
    }

    #[test]
    fn an_output_holds_no_project_and_lies_in_none() {
        let folders = [".", "c", "c/sub", "d"];
        let against = Against {
            folders: &folders,
            ..Against::default()
        };
        let refused = |folder: &str, holds: bool| {
            Err(Refusal::Project {
                folder: folder.to_owned(),
                holds,
            })
        };
        assert_eq!(
            check(&against, "c", "sub"),
            refused("c/sub", /* holds */ true)
        );
        assert_eq!(
            check(&against, "c", "SUB/dist"),
            refused("c/sub", /* holds */ false)
        );
        assert_eq!(
            check(&against, "c", "./sub/."),
            refused("c/sub", /* holds */ true)
        );
        assert_eq!(
            check(&against, ".", "c/dist"),
            refused("c", /* holds */ false)
        );
        assert_eq!(check(&against, ".", "."), Err(Refusal::NotInside));
        assert_eq!(check(&against, "c", "dist"), Ok("dist".to_owned()));
        assert_eq!(check(&against, "c/sub", "dist"), Ok("dist".to_owned()));
        assert_eq!(check(&against, "c", "subway"), Ok("subway".to_owned()));
    }

    #[test]
    fn an_output_that_holds_a_tracked_file_in_any_case_is_refused() {
        let tracked = ["c/src/app.js".to_owned()];
        let against = Against {
            tracked: &tracked,
            ..Against::default()
        };
        for output in ["src", "./src", "src/.", "Src", "SRC/", "src/app.js"] {
            assert_eq!(
                check(&against, "c", output),
                Err(Refusal::Tracked {
                    file: "c/src/app.js".to_owned()
                }),
                "{output}"
            );
        }
        assert_eq!(check(&against, "c", "srcs"), Ok("srcs".to_owned()));
    }

    #[test]
    fn a_link_on_the_way_to_an_output_is_refused() {
        let mut world = World::new(1);
        world.files_mut().write("/repo/d/dist/keep.txt", "mine");
        world.files_mut().link("../d", "/repo/c/out");
        world.files_mut().write("/repo/c/file", "x");
        let found = world
            .run(async |sys| {
                let against = Against {
                    disk: Some((sys, Path::new("/repo"))),
                    ..Against::default()
                };
                [
                    check(&against, "c", "out/dist"),
                    check(&against, "c", "./out"),
                    check(&against, "c", "gen"),
                    check(&against, "c", "file/x"),
                ]
            })
            .finished()
            .unwrap();
        let link = Err(Refusal::Link {
            link: "c/out".to_owned(),
        });
        assert_eq!(
            found,
            [
                link.clone(),
                link,
                Ok("gen".to_owned()),
                Ok("file/x".to_owned())
            ]
        );
    }

    #[test]
    fn the_rule_compares_names_in_one_unicode_form() {
        let nfc = "caf\u{e9}";
        let nfd = "cafe\u{301}";
        let folders = [".", "c", "c/caf\u{e9}"];
        let tracked = ["c/CAF\u{c9}/app.js".to_owned()];
        let projects = Against {
            folders: &folders,
            ..Against::default()
        };
        assert_eq!(
            check(&projects, "c", nfd),
            Err(Refusal::Project {
                folder: format!("c/{nfc}"),
                holds: true
            })
        );
        let files = Against {
            tracked: &tracked,
            ..Against::default()
        };
        assert_eq!(
            check(&files, "c", nfd),
            Err(Refusal::Tracked {
                file: tracked[0].clone()
            })
        );
        assert!(holds(nfc, nfd) && holds(nfd, &format!("{nfc}/x")));
        assert!(!holds(nfc, "cafe"));
    }

    #[test]
    fn an_output_in_a_folder_of_git_or_over_a_file_that_urepo_reads_is_refused() {
        for (output, folder) in [
            (".git", "c/.git"),
            (".git/hooks", "c/.git"),
            ("x/.GIT/y", "c/x/.GIT"),
        ] {
            assert_eq!(
                plain("c", output),
                Err(Refusal::Git {
                    folder: folder.to_owned()
                }),
                "{output}"
            );
        }
        for (output, file) in [
            ("urepo.toml", "c/urepo.toml"),
            ("x/Urepo.lock", "c/x/Urepo.lock"),
        ] {
            assert_eq!(
                plain("c", output),
                Err(Refusal::Read {
                    file: file.to_owned()
                }),
                "{output}"
            );
        }
        let read = ["c/package.json".to_owned(), "uv.lock".to_owned()];
        let tracked = ["c/nested".to_owned()];
        let against = Against {
            read: &read,
            tracked: &tracked,
            ..Against::default()
        };
        assert_eq!(
            check(&against, "c", "Package.json"),
            Err(Refusal::Read {
                file: "c/package.json".to_owned()
            })
        );
        assert_eq!(
            check(&against, "c", "nested/dist"),
            Err(Refusal::Git {
                folder: "c/nested".to_owned()
            })
        );
        assert_eq!(check(&against, "c", "dist"), Ok("dist".to_owned()));
    }

    #[test]
    fn a_name_on_the_disk_in_another_case_or_form_or_a_repository_on_the_way_is_refused() {
        let mut world = World::new(1);
        world.files_mut().write("/repo/c/Gen/x.txt", "input");
        world
            .files_mut()
            .write("/repo/c/cafe\u{301}/x.txt", "input");
        world.files_mut().write("/repo/c/nested/.git/HEAD", "ref");
        world.files_mut().write("/repo/c/dist/x.txt", "made");
        let found = world
            .run(async |sys| {
                let against = Against {
                    disk: Some((sys, Path::new("/repo"))),
                    ..Against::default()
                };
                [
                    check(&against, "c", "gen"),
                    check(&against, "c", "caf\u{e9}/out"),
                    check(&against, "c", "nested/dist"),
                    check(&against, "c", "Gen"),
                    check(&against, "c", "dist"),
                ]
            })
            .finished()
            .unwrap();
        assert_eq!(
            found,
            [
                Err(Refusal::Alias {
                    name: "c/Gen".to_owned()
                }),
                Err(Refusal::Alias {
                    name: "c/cafe\u{301}".to_owned()
                }),
                Err(Refusal::Git {
                    folder: "c/nested".to_owned()
                }),
                Ok("Gen".to_owned()),
                Ok("dist".to_owned()),
            ]
        );
    }
}
