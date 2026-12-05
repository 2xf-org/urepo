//! A language extension that is a program, such as `urepo-lang-go`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use urepo_api::path::resolve;
use urepo_api::question::Question;
use urepo_api::{ExtensionError, FindAnswer, FindQuestion, Language, TasksAnswer, TasksQuestion};
use urepo_sys::{BoxFuture, Sys};

use crate::extension::kept::Kept;
use crate::extension::program::Program;
use crate::hash;

/// The questions of the Language point, asked of a program. The answer to
/// `find` and the answers to `tasks` are kept on the machine until a file
/// that the answer of `find` came from changes, or the program, the
/// question, or the files of the repository change.
pub(crate) struct ProgramLanguage {
    /// The name that `lang` writes, such as `go`.
    pub(crate) name: String,
    /// The program.
    pub(crate) program: Program,
    /// The file that keeps its answers, or `None` when the machine has no
    /// place for them.
    pub(crate) kept_at: Option<PathBuf>,
    /// What stands for the list of the files of the repository, so a new or
    /// a removed file asks again.
    pub(crate) files: String,
    /// The answers of this run.
    pub(crate) kept: Mutex<Option<Kept>>,
}

impl ProgramLanguage {
    /// What the answers of the program to `question` hold for.
    async fn asked(
        &self,
        sys: &dyn Sys,
        question: &FindQuestion,
    ) -> Result<String, ExtensionError> {
        let path = self.program.locate(sys).await?;
        let program = match sys.metadata(&path) {
            Ok(Some(metadata)) => {
                format!("{} {} {}", path.display(), metadata.size, metadata.modified)
            }
            _ => path.display().to_string(),
        };
        Ok(hash::json(&(program, question, &self.files)))
    }

    /// Checks that `answer` names only folders of `question`, and only
    /// files of the repository in `read`.
    fn check(&self, question: &FindQuestion, answer: &FindAnswer) -> Result<(), ExtensionError> {
        let folders = answer
            .projects
            .iter()
            .map(|project| &project.path)
            .chain(answer.workspaces.iter().map(|workspace| &workspace.path));
        for folder in folders {
            if !question.folders.contains(folder) {
                return Err(self.program.wrong(
                    "find",
                    &format!("it names the folder {folder}, which is not a folder of the question"),
                ));
            }
        }
        if let Some(file) = answer
            .read
            .iter()
            .find(|file| resolve(".", file).as_deref() != Some(file.as_str()))
        {
            return Err(self.program.wrong(
                "find",
                &format!("it read {file}, which is not a path from the root of the repository"),
            ));
        }
        Ok(())
    }

    /// The kept answers of this run. Each holder of the lock only reads
    /// or moves a value, and never waits or fails while it holds it.
    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Kept>> {
        self.kept
            .lock()
            .expect("a holder of the kept answers only reads or moves a value")
    }

    /// Keeps `kept` on the machine. A machine that cannot keep it asks
    /// again next time.
    fn save(&self, sys: &dyn Sys, kept: &Kept) {
        if let Some(path) = &self.kept_at {
            let _ = kept.save(sys, path);
        }
    }

    fn root(&self) -> &Path {
        &self.program.root
    }
}

impl Language for ProgramLanguage {
    fn name(&self) -> &str {
        &self.name
    }

    fn find<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
        Box::pin(async move {
            let asked = self.asked(sys, question).await?;
            let found = self
                .kept_at
                .as_ref()
                .and_then(|path| Kept::open(sys, self.root(), path, &asked));
            if let Some(kept) = found {
                let answer = kept.find.clone();
                *self.kept() = Some(kept);
                return Ok(answer);
            }
            let answer: FindAnswer = self
                .program
                .ask(sys, Question::Find(question.clone()))
                .await?;
            self.check(question, &answer)?;
            let kept = Kept::new(sys, self.root(), asked, answer.clone());
            if let Some(kept) = &kept {
                self.save(sys, kept);
            }
            *self.kept() = kept;
            Ok(answer)
        })
    }

    fn tasks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        Box::pin(async move {
            let path = &question.project.path;
            let known = self
                .kept()
                .as_ref()
                .and_then(|kept| kept.tasks.get(path).cloned());
            if let Some(answer) = known {
                return Ok(answer);
            }
            let answer: TasksAnswer = self
                .program
                .ask(sys, Question::Tasks(question.clone()))
                .await?;
            let kept = self.kept().as_mut().map(|kept| {
                kept.tasks.insert(path.clone(), answer.clone());
                kept.clone()
            });
            if let Some(kept) = &kept {
                self.save(sys, kept);
            }
            Ok(answer)
        })
    }
}
