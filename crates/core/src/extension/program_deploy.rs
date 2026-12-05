//! A deploy extension that is a program, such as `urepo-deploy-fly`.
//!
//! The program starts in the root of the repository of the question: at the
//! commit of the build for `build`, and in the folder of the build for `run`
//! and `verify`. It sees `PATH`, `HOME`, and the secrets that the `secrets`
//! of the deploy table of the project names, and no other variable, so
//! never the token of the forge.

use urepo_api::question::Question;
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, ProjectPlace, RunAnswer, RunQuestion, Tasks,
};
use urepo_sys::{BoxFuture, Sys};

use crate::extension::program::Program;

/// The questions of the Deploy point, asked of a program. Each question
/// starts the program again, and no answer is kept.
pub(crate) struct ProgramDeploy {
    /// The name that `deploy` writes, such as `fly`.
    pub(crate) name: String,
    /// The program.
    pub(crate) program: Program,
}

impl ProgramDeploy {
    /// Asks `question` of the program about `project`, in `folder`.
    async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        sys: &dyn Sys,
        question: Question,
        project: &ProjectPlace,
        folder: &std::path::Path,
    ) -> Result<T, ExtensionError> {
        let secrets: Vec<&str> = project.secrets.iter().map(String::as_str).collect();
        self.program.ask_in(sys, question, folder, &secrets).await
    }
}

impl Deploy for ProgramDeploy {
    fn name(&self) -> &str {
        &self.name
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        _tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(self.ask(
            sys,
            Question::Build(question.clone()),
            &question.project,
            &question.root,
        ))
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(self.ask(
            sys,
            Question::Run(question.clone()),
            &question.project,
            &question.root,
        ))
    }

    fn verify<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(self.ask(
            sys,
            Question::Verify(question.clone()),
            &question.project,
            &question.root,
        ))
    }
}
