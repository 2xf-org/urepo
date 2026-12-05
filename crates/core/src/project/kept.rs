//! The answers of the language extensions to `find`, kept on the machine
//! until a file that an answer came from changes, so the second run is
//! fast.
//!
//! An answer holds while the files of the repository are the same files and
//! each file of its `read` has the same content. A kept answer that cannot
//! be read counts as not there, and one that cannot be written is not kept.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use urepo_api::{ExtensionError, FindAnswer, FindQuestion, Language};
use urepo_sys::Sys;

use crate::hash;

/// An answer, with what it holds for.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// What stands for the question and the files of the repository.
    asked: String,
    /// Each file that the answer came from, with what stands for its
    /// content, or `None` when it was not there.
    read: Vec<(String, Option<String>)>,
    /// The answer.
    answer: FindAnswer,
}

/// The answer of `language` to `question`, in a repository whose files are
/// `files`: the kept one while it holds, or else a new one, which is kept.
///
/// # Errors
///
/// What the extension reports.
pub(crate) async fn find(
    sys: &dyn Sys,
    language: &dyn Language,
    question: &FindQuestion,
    files: &[String],
) -> Result<FindAnswer, ExtensionError> {
    let asked = hash::json(&(language.name(), question, files));
    let place = place(sys, &question.root, language.name());
    if let Some(kept) = place.as_deref().and_then(|place| kept(sys, place))
        && kept.asked == asked
        && kept
            .read
            .iter()
            .all(|(file, content)| *content == self::content(sys, &question.root, file))
    {
        return Ok(kept.answer);
    }
    let answer = language.find(sys, question).await?;
    if let Some(place) = place {
        let kept = Kept {
            asked,
            read: answer
                .read
                .iter()
                .map(|file| (file.clone(), content(sys, &question.root, file)))
                .collect(),
            answer,
        };
        keep(sys, &place, &kept);
        return Ok(kept.answer);
    }
    Ok(answer)
}

/// The file that keeps the answers of `language` for the repository at
/// `root`, in `~/.urepo/projects`, or `None` when this machine has no home
/// folder.
fn place(sys: &dyn Sys, root: &Path, language: &str) -> Option<PathBuf> {
    let name = hash::json(&(root, language));
    Some(
        sys.home_folder()
            .ok()?
            .join(".urepo")
            .join("projects")
            .join(format!("{}.json", &name[..16])),
    )
}

fn kept(sys: &dyn Sys, place: &Path) -> Option<Kept> {
    serde_json::from_slice(&sys.read(place).ok()?).ok()
}

fn keep(sys: &dyn Sys, place: &Path, kept: &Kept) {
    let Ok(bytes) = serde_json::to_vec(kept) else {
        return;
    };
    if let Some(folder) = place.parent()
        && sys.create_folder(folder).is_ok()
    {
        // An answer that is not kept is asked again on the next run.
        let _kept = urepo_sys::replace(sys, place, &bytes);
    }
}

/// What stands for the content of `file`, from `root`, or `None` when it
/// cannot be read.
fn content(sys: &dyn Sys, root: &Path, file: &str) -> Option<String> {
    sys.read(&root.join(file))
        .ok()
        .map(|bytes| hash::bytes(&bytes))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use urepo_api::{FoundLink, FoundProject, TasksAnswer, TasksQuestion, Workspace};
    use urepo_sys::BoxFuture;
    use urepo_sys::sim::{self, World};

    use super::*;

    /// A language whose projects are the folders with a file `manifest`,
    /// each line of which is the folder of a project that it needs. It
    /// counts the times that it is asked.
    #[derive(Default)]
    struct Manifests {
        asked: AtomicUsize,
    }

    impl Language for Manifests {
        fn name(&self) -> &str {
            "manifests"
        }

        fn find<'a>(
            &'a self,
            sys: &'a dyn Sys,
            question: &'a FindQuestion,
        ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
            Box::pin(async move {
                self.asked.fetch_add(1, Ordering::Relaxed);
                let mut answer = FindAnswer::default();
                for folder in &question.folders {
                    let manifest = format!("{folder}/manifest");
                    let Ok(bytes) = sys.read(&question.root.join(&manifest)) else {
                        continue;
                    };
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    answer.workspaces.push(Workspace {
                        path: folder.clone(),
                        ..Workspace::default()
                    });
                    answer.projects.push(FoundProject {
                        path: folder.clone(),
                        workspace: folder.clone(),
                        needs: text
                            .lines()
                            .map(|needed| FoundLink {
                                path: needed.to_owned(),
                                from: manifest.clone(),
                            })
                            .collect(),
                        locked: None,
                    });
                    answer.read.push(manifest);
                }
                Ok(answer)
            })
        }

        fn tasks<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a TasksQuestion,
        ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
            Box::pin(async { Ok(TasksAnswer::default()) })
        }
    }

    const ROOT: &str = "/repo";

    /// The files of the repository, from its root.
    fn files(world: &mut World) -> Vec<String> {
        world
            .files()
            .paths()
            .filter_map(|path| path.strip_prefix(ROOT).ok())
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| path.to_string_lossy().into_owned())
            .filter(|path| path.contains('/') || path.ends_with("manifest"))
            .collect()
    }

    /// Asks through what is kept, and asks again with nothing kept, and
    /// gives both answers.
    fn ask(world: &mut World, language: &Manifests) -> (FindAnswer, FindAnswer) {
        let listed = files(world);
        let mut folders: Vec<String> = vec![".".to_owned()];
        for file in &listed {
            if let Some((folder, _)) = file.rsplit_once('/') {
                folders.push(folder.to_owned());
            }
        }
        folders.sort();
        folders.dedup();
        let question = FindQuestion {
            root: PathBuf::from(ROOT),
            folders,
        };
        world
            .run(async |sys| {
                let kept = find(sys, language, &question, &listed).await.unwrap();
                let fresh = language.find(sys, &question).await.unwrap();
                (kept, fresh)
            })
            .finished()
            .unwrap()
    }

    #[test]
    fn an_answer_is_asked_again_only_when_a_file_that_it_read_changes() {
        let mut world = World::new(1);
        world.set_home_folder("/home");
        world.files_mut().write("/repo/a/manifest", "d\n");
        world.files_mut().write("/repo/d/manifest", "");
        let language = Manifests::default();
        let asked = |language: &Manifests| language.asked.load(Ordering::Relaxed);
        ask(&mut world, &language);
        assert_eq!(asked(&language), 2);
        ask(&mut world, &language);
        assert_eq!(asked(&language), 3, "the kept answer holds");
        world.files_mut().write("/repo/d/manifest", "a\n");
        let (kept, fresh) = ask(&mut world, &language);
        assert_eq!(asked(&language), 5, "a changed manifest asks again");
        assert_eq!(kept, fresh);
    }

    #[test]
    fn a_renamed_or_deleted_project_leaves_nothing_behind() {
        let mut world = World::new(1);
        world.set_home_folder("/home");
        world.files_mut().write("/repo/a/manifest", "d\n");
        world.files_mut().write("/repo/d/manifest", "");
        let language = Manifests::default();
        ask(&mut world, &language);
        world.files_mut().remove("/repo/d");
        world.files_mut().write("/repo/prices/manifest", "");
        world.files_mut().write("/repo/a/manifest", "prices\n");
        let (kept, fresh) = ask(&mut world, &language);
        assert_eq!(kept, fresh);
        let paths: Vec<&str> = kept
            .projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        assert_eq!(paths, ["a", "prices"]);
        let place = world
            .files()
            .paths()
            .find(|path| path.starts_with("/home/.urepo/projects") && path.extension().is_some())
            .map(Path::to_path_buf)
            .unwrap();
        let written = String::from_utf8(world.files().read(&place).unwrap().to_vec()).unwrap();
        assert!(!written.contains("\"d\""), "{written}");
        assert!(!written.contains("d/manifest"), "{written}");
    }

    /// Over many seeds, the kept answer is the answer that the language
    /// gives now, after each change of a random series.
    #[test]
    fn the_kept_answer_is_always_the_answer_of_now() {
        sim::check(|world| {
            world.set_home_folder("/home");
            let language = Manifests::default();
            let mut state = world.seed().wrapping_mul(6_364_136_223_846_793_005) | 1;
            let mut next = |below: u64| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) % below
            };
            let folders = ["a", "b", "c", "d"];
            for _ in 0..8 {
                let folder = folders[usize::try_from(next(4)).unwrap()];
                let manifest = format!("/repo/{folder}/manifest");
                match next(4) {
                    0 => world.files_mut().remove(format!("/repo/{folder}")),
                    1 => world
                        .files_mut()
                        .write(format!("/repo/{folder}/app.py"), "x"),
                    _ => {
                        let needed = folders[usize::try_from(next(4)).unwrap()];
                        world.files_mut().write(&manifest, format!("{needed}\n"));
                    }
                }
                let (kept, fresh) = ask(world, &language);
                assert_eq!(kept, fresh);
            }
        });
    }
}
