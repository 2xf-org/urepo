//! The deploy extension of urepo for Railway: `deploy = "railway"`.
//!
//! - `build` builds one image from `{context}` with the Dockerfile of the
//!   project, pushes it to the registry that the forge gives, and answers
//!   with the image at its digest. It calls no Railway API.
//! - `run` sets the Railway service of the project to that image by its
//!   digest, starts a deploy, and waits until Railway reports it healthy or
//!   failed. It never cancels a deploy.
//!
//! The secret `RAILWAY_TOKEN` of the forge environment is a project token.
//! The token chooses the Railway project and environment, so the file names
//! no ids. `RAILWAY_REGISTRY_TOKEN`, when it is set, is the password that
//! Railway uses to pull a private image. `RAILWAY_API_URL` replaces the
//! address of the Railway API.
//!
//! It reads three keys of `[project.<name>.deploy]`: `service`, the name of
//! the Railway service in place of the name of the project; `image`, the
//! image in place of the registry of the forge; and `dockerfile`, the
//! Dockerfile from the folder of the project in place of `Dockerfile`.

mod api;
mod build;
mod run;

use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, ExtensionError, RunAnswer, RunQuestion, Tasks,
};
use urepo_sys::{BoxFuture, Sys};

/// The key of the name of the Railway service.
const SERVICE: &str = "service";

/// The key of the image, in place of the registry of the forge.
const IMAGE: &str = "image";

/// The key of the Dockerfile, from the folder of the project.
const DOCKERFILE: &str = "dockerfile";

/// The deploy extension for Railway.
#[derive(Clone, Copy, Debug, Default)]
pub struct Railway;

impl Deploy for Railway {
    fn name(&self) -> &str {
        "railway"
    }

    fn settings(&self) -> Vec<String> {
        [SERVICE, IMAGE, DOCKERFILE].map(str::to_owned).to_vec()
    }

    fn secrets(&self) -> Vec<String> {
        ["RAILWAY_TOKEN", "RAILWAY_REGISTRY_TOKEN"]
            .map(str::to_owned)
            .to_vec()
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        _tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(build::build(sys, question))
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(run::run(sys, question))
    }
}

#[cfg(test)]
mod tests;
