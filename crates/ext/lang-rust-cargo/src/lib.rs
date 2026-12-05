//! The language extension of urepo for Cargo workspaces: `lang = "rust"`.
//!
//! It is not built yet. A repository with no `Cargo.toml` has no Rust
//! project, and one with a `Cargo.toml` is refused, so no crate goes
//! untested.

use urepo_api::path::join;
use urepo_api::{ExtensionError, FindAnswer, FindQuestion, Language, TasksAnswer, TasksQuestion};
use urepo_sys::{BoxFuture, Sys};

/// The manifest of a Cargo package or workspace.
const MANIFEST: &str = "Cargo.toml";

/// The language extension for Cargo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cargo;

impl Language for Cargo {
    fn name(&self) -> &str {
        "rust"
    }

    fn find<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
        Box::pin(async move {
            let found = question.folders.iter().any(|folder| {
                let manifest = question.root.join(join(folder, MANIFEST));
                sys.metadata(&manifest).ok().flatten().is_some()
            });
            if found {
                return Err(ExtensionError::not_built("the language rust"));
            }
            Ok(FindAnswer::default())
        })
    }

    fn tasks<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        ExtensionError::later("the tasks of a Cargo project")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_sys::sim::World;

    use super::*;

    fn find(world: &mut World) -> Result<FindAnswer, ExtensionError> {
        let question = FindQuestion {
            root: PathBuf::from("/repo"),
            folders: vec![".".to_owned(), "engine".to_owned()],
        };
        world
            .run(async |sys| Cargo.find(sys, &question).await)
            .finished()
            .unwrap()
    }

    #[test]
    fn a_repository_without_cargo_has_no_rust_project() {
        let mut world = World::new(1);
        world
            .files_mut()
            .write("/repo/a/pyproject.toml", "[project]");
        assert_eq!(find(&mut world), Ok(FindAnswer::default()));
    }

    #[test]
    fn a_cargo_manifest_is_refused_until_cargo_is_built() {
        let mut world = World::new(1);
        world
            .files_mut()
            .write("/repo/engine/Cargo.toml", "[package]");
        assert_eq!(
            find(&mut world).unwrap_err().to_string(),
            "the language rust is not built yet in this urepo\n  fix: use a urepo that has the language rust"
        );
    }
}
