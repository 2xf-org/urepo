//! `urepo ci jobs` on the main branch planning a contract's check, with the
//! capabilities the command builds: the real `github` client against the
//! simulated GitHub, and the repository's history read by scripted git
//! (§8.9, §12). The command's own tests run `urepo` outside the simulator, where
//! no GitHub answers, so this is where the command's path is tested.

use std::path::Path;
use std::time::Duration;

use urepo_core::Error;
use urepo_core::ci::{CiJobsView, TrustedRecords};
use urepo_core::git::Repository;
use urepo_core::model::Commit;
use urepo_core::release::{Capabilities, DeploymentState, GitHub};
use urepo_sys::Sys;
use urepo_sys::sim::Behaviour;

use crate::support::ci;
use crate::support::github::{self, TOKEN};
use crate::support::github_sim::GitHub as SimulatedGitHub;
use crate::support::questions::ROOT;

const HEAD: &str = "b0b0b0b0";
const LIVE: &str = "a1a1a1a1";

const ROOT_FILE: &str = r#"[workspace]
name    = "shop"
urepo = "0.1.0"

[store]
remote = "s3://bucket"

[environment.prod]
source = "main"

[contract.hub-portal]
paths = ["api/schema.json"]
binds = ["hub", "portal"]
check = "hub:compat"
"#;

const HUB: &str = r#"[project]
name = "hub"

[task.compat]
run  = "fake compat"
pass = ["UREPO_PEER_COMMIT"]
"#;

const PORTAL: &str = r#"[project]
name = "portal"

[release.prod]
apply = "deploy portal {commit}"
"#;

async fn plan(sys: &dyn Sys) -> Result<CiJobsView, Error> {
    let github = github::github();
    let live: Commit = LIVE.parse().expect("a commit");
    let record = github
        .create_deployment_record(sys, "prod:portal", &live)
        .await?;
    github
        .set_deployment_state(sys, record, DeploymentState::Success)
        .await?;
    let session = ci::session(sys);
    let trusted = TrustedRecords::new(&session)?;
    let history = Repository::new(Path::new(ROOT));
    let releases = Capabilities {
        github: &github,
        history: &history,
        trusted: &trusted,
    };
    urepo_core::ci::jobs(&session, releases).await
}

#[test]
fn the_peer_live_on_the_old_contract_gets_a_check_job() {
    let mut world = ci::runner(5, "AKIAMAIN", "trusted");
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN);
    service.commit(LIVE, "ann");
    service.commit(HEAD, "bob");
    service.branch("main", HEAD);
    github::serve(&mut world, service);
    for (path, text) in [
        (".urepo/urepo.toml", ROOT_FILE),
        ("apps/hub/urepo.toml", HUB),
        ("apps/portal/urepo.toml", PORTAL),
        ("api/schema.json", "v2\n"),
    ] {
        world.files_mut().write(Path::new(ROOT).join(path), text);
    }
    world.process(|invocation| {
        (invocation.command.program == "git").then(|| {
            let arguments = &invocation.command.arguments;
            let shown = arguments.iter().find(|word| word.contains(":./"));
            let stdout = if arguments.iter().any(|word| word == "HEAD") {
                format!("{HEAD}\n")
            } else if arguments.iter().any(|word| word == "ls-tree") {
                "api/schema.json\0".to_owned()
            } else if let Some(object) = shown {
                let changed = object.starts_with(HEAD);
                (if changed { "v2\n" } else { "v1\n" }).to_owned()
            } else {
                String::new()
            };
            Behaviour::exit(0).stdout(stdout)
        })
    });
    world.process(|invocation| {
        (invocation.script()? == "fake compat")
            .then(|| Behaviour::exit(0).lasting(Duration::from_millis(10)))
    });
    let view = world
        .run(async |sys| plan(sys).await)
        .finished()
        .expect("not killed")
        .expect("the plan is made");
    let ids: Vec<&str> = view.jobs.iter().map(|job| job.id.as_str()).collect();
    assert!(
        ids.contains(&format!("hub:compat+ubuntu-latest+{LIVE}").as_str()),
        "{ids:?}"
    );
}
