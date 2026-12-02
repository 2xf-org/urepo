//! `urepo ci result` keeping its comment through the real `github` client,
//! against the simulated GitHub and bucket (§12).

use std::path::Path;
use std::time::Duration;

use urepo_core::Error;
use urepo_core::ci::{CiResultView, TrustedRecords};
use urepo_core::git::Repository;
use urepo_core::release::Capabilities;
use urepo_core::run::{RunOutcome, Unobserved};
use urepo_sys::Sys;
use urepo_sys::sim::Behaviour;

use crate::support::ci;
use crate::support::github::{self, PREFIX, TOKEN};
use crate::support::github_sim::GitHub;
use crate::support::questions::ROOT;

/// Runs `urepo ci jobs`, `urepo ci run` for each job, and `urepo ci result`.
async fn check(sys: &dyn Sys) -> Result<CiResultView, Error> {
    let session = ci::session(sys);
    let github = github::github();
    let history = Repository::new(Path::new(ROOT));
    let trusted = TrustedRecords::new(&session)?;
    let releases = Capabilities {
        github: &github,
        history: &history,
        trusted: &trusted,
    };
    for job in urepo_core::ci::jobs(&session, releases).await?.jobs {
        urepo_core::ci::run(&session, &job.id, &Unobserved).await?;
    }
    urepo_core::ci::result(&session, &github::github()).await
}

#[test]
fn a_second_result_edits_the_comment_of_the_first() {
    let mut world = ci::runner(3, "AKIAPR", "pr/7");
    let mut service = GitHub::new("acme/shop", TOKEN);
    service.commit("d".repeat(40), "dave");
    service.open_pull_request(7, "carol", "feature", "d".repeat(40));
    github::serve(&mut world, service);
    let files = [
        (
            ".urepo/urepo.toml",
            "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\n\n[store]\nremote = \"s3://bucket\"\n",
        ),
        (
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[task.test]\nrun = \"fake test\"\n",
        ),
    ];
    for (path, text) in files {
        world.files_mut().write(Path::new(ROOT).join(path), text);
    }
    world.process(|invocation| (invocation.command.program == "git").then(|| Behaviour::exit(0)));
    world.process(|invocation| {
        (invocation.script()? == "fake test")
            .then(|| Behaviour::exit(0).lasting(Duration::from_millis(1_250)))
    });

    let first = world
        .run(async |sys| check(sys).await)
        .finished()
        .expect("not killed");
    assert_eq!(
        first.expect("the check runs").outcome,
        RunOutcome::Succeeded
    );
    world.set_variable("GITHUB_RUN_ID", "101");
    let second = world
        .run(async |sys| check(sys).await)
        .finished()
        .expect("not killed");
    let second = second.expect("the check runs");

    let service = world.service_mut::<GitHub>(PREFIX).expect("served");
    let comments = service.comments();
    assert_eq!(comments.len(), 1, "one comment, edited");
    assert!(
        comments[0]
            .body
            .contains("No task ran; 1 task was current."),
        "{}",
        comments[0].body
    );
    assert!(comments[0].body.ends_with(&second.comment));
}
