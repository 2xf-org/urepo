//! The trait every extension implements, built in or local.

use std::future;

use urepo_sys::{BoxFuture, Sys};

use crate::extension::extension_error::ExtensionError;
use crate::extension::message::{
    ApplyAnswer, ApplyRequest, CurrentAnswer, CurrentRequest, DiscoverAnswer, DiscoverRequest,
    InputsAnswer, InputsRequest, InstancesAnswer, InstancesRequest, PlanAnswer, PlanRequest,
    TasksAnswer, TasksRequest,
};
use crate::model::ExtensionName;

/// What a question returns: the answer, `None` when the extension does not
/// answer that question, or why it failed.
pub type Reply<'call, T> = BoxFuture<'call, Result<Option<T>, ExtensionError>>;

/// An extension: teaches urepo about a kind of project or a way to deploy
/// by answering any subset of the seven extension questions.
///
/// Each question has a default that does not answer it, so an extension
/// implements only the questions it answers. The core holds extensions as
/// `&dyn Extension` and polls their replies; it never spawns them.
pub trait Extension: Send + Sync {
    /// The name the root file enables it by.
    fn name(&self) -> &ExtensionName;

    /// The version of its key schema, which the key of each task it
    /// supplies records; it changes only when the meaning of its tasks does.
    fn schema(&self) -> u32;

    /// Manifest file names whose appearance or removal anywhere in the
    /// workspace invalidates a cached `discover` answer.
    fn detect_files(&self) -> &[&str] {
        &[]
    }

    /// Marks every answer the extension cached as unchecked, so that it
    /// checks each against the workspace before reusing it. urepo calls it
    /// as each pass over the keys of the workspace begins.
    fn recheck(&self) {}

    /// Projects, the edges between them, and the files read to find them.
    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// The tasks of one project.
    fn tasks<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// Extra files and values for the key of one task.
    fn inputs<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// The instances of a project in an environment.
    fn instances<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InstancesRequest,
    ) -> Reply<'call, InstancesAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// The commit live for one instance.
    fn current<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call CurrentRequest,
    ) -> Reply<'call, CurrentAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// The steps a release would take, for display.
    fn plan<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call PlanRequest,
    ) -> Reply<'call, PlanAnswer> {
        let _ = (sys, request);
        unanswered()
    }

    /// Carries out the release of one instance.
    fn apply<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call ApplyRequest,
    ) -> Reply<'call, ApplyAnswer> {
        let _ = (sys, request);
        unanswered()
    }
}

/// The reply of a question the extension does not answer.
fn unanswered<'call, T: Send + 'call>() -> Reply<'call, T> {
    Box::pin(future::ready(Ok(None)))
}
