//! A deploy extension that is a program, such as `urepo-deploy-fly`.

use urepo_api::question::Question;
use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, Tasks,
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
        Box::pin(self.program.ask(sys, Question::Build(question.clone())))
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(self.program.ask(sys, Question::Run(question.clone())))
    }

    fn verify<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(self.program.ask(sys, Question::Verify(question.clone())))
    }
}
