//! The outputs of a task, and the one rule that says what an output may be.
//!
//! An output is a path inside the folder of its project. It is not the
//! folder itself, it holds no folder of another project, and it lies in no
//! folder of another project. [`check`] holds this rule for the reader of
//! the file, the projects, the plan, the run, the save, and the restore, so
//! each of them sees one output in one form.
//!
//! A path compares with a folder of a project and with a file that git
//! tracks with no regard to case, so `Src` is `src` on every disk.

use std::path::Path;

use urepo_api::path::join;
use urepo_sys::{Kind, Sys};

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
}

impl Refusal {
    /// Why `task` cannot write `output`, as a person reads it, with the fix.
    pub(crate) fn explain(&self, task: &str, output: &str) -> String {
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
            Self::Tracked { file } => format!(
                "{task} writes {output}, which holds {file}, a file that git tracks\n  fix: remove \"{output}\" from outputs of {task} in urepo.toml, or git rm --cached {file}"
            ),
            Self::Link { link } => format!(
                "{task} writes {output} through {link}, a symbolic link\n  fix: make {link} a folder, or remove \"{output}\" from outputs of {task} in urepo.toml"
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
/// The first rule that the output breaks, in the order of [`Refusal`]. A
/// name on the way that cannot be inspected counts as a link.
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
    if let Some(file) = against.tracked.iter().find(|file| holds(&full, file)) {
        return Err(Refusal::Tracked { file: file.clone() });
    }
    if let Some((sys, root)) = against.disk
        && let Some(link) = link_on_the_way(sys, root, &full)
    {
        return Err(Refusal::Link { link });
    }
    Ok(normal)
}

/// Whether `path` is `folder` or below it, with no regard to case. Both are
/// paths in normal form.
pub(crate) fn holds(folder: &str, path: &str) -> bool {
    if folder == "." {
        return true;
    }
    let folder = folder.to_lowercase();
    let path = path.to_lowercase();
    path == folder || path.starts_with(&format!("{folder}/"))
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

/// The first name on the way from `root` to `path` that is a symbolic link,
/// as a path from `root`. Each name that is there is inspected without
/// following a link, and the walk ends at the first name that is missing or
/// is a file. A name that cannot be inspected counts as a link.
fn link_on_the_way(sys: &dyn Sys, root: &Path, path: &str) -> Option<String> {
    let mut walked = String::from(".");
    let mut at = root.to_path_buf();
    for name in path.split('/').filter(|name| *name != ".") {
        at.push(name);
        walked = join(&walked, name);
        match sys.metadata(&at) {
            Ok(Some(metadata)) if metadata.kind == Kind::Folder => {}
            Ok(Some(metadata)) if metadata.kind == Kind::File => return None,
            Ok(None) => return None,
            Ok(Some(_)) | Err(_) => return Some(walked),
        }
    }
    None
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
}
