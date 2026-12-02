//! A workspace and a repository of the simulated GitHub in which every
//! condition of §9 holds, and the call that checks.

use std::path::Path;

use urepo_core::check;
use urepo_core::check::{
    Check, CheckName, CheckStatus, ConfigCheckRequest, ConfigCheckView, Strictness,
};
use urepo_core::config::LockFile;
use urepo_core::tool::Catalog;
use urepo_ext::Docker;
use urepo_sys::sim::World;

use super::ci;
use super::github::{self, TOKEN};
use super::github_sim::{
    GitHub as SimulatedGitHub, GitHubEnvironment, GitHubInstallation, GitHubRuleset,
};
use super::questions::ROOT;

pub(crate) const VERSION: &str = "0.1.0";

const ROOT_FILE: &str = r#"[workspace]
name    = "shop"
urepo = "0.1.0"

[tools]
uv = "0.6.0"

[environment.staging]
source = "main"
auto   = true

[environment.prod]
after     = "staging"
approvals = 1
approvers = ["ann", "acme/owners"]
"#;

const PROJECT_FILE: &str = r#"[project]
name = "hub"

[task.pause]
run = "pause hub"

[release.prod]
apply  = "deploy {project} {environment} {instance} {commit}"
before = ["pause"]
"#;

/// The three conditions, in the order of the specification.
pub(crate) const CONDITIONS: [CheckName; 3] = [
    CheckName::DeploymentCredentials,
    CheckName::AgentIdentity,
    CheckName::ProtectedMain,
];

fn lock() -> String {
    let platform = "linux-x86_64"
        .parse::<urepo_sys::Platform>()
        .expect("a platform");
    let source = Catalog::bundled()
        .source(
            &"uv".parse().expect("a tool"),
            &"0.6.0".parse().expect("a version"),
            platform,
        )
        .expect("the catalog knows uv");
    let hash = format!("sha256:{}", "a".repeat(64));
    let text = format!(
        "v = 1\n\n[urepo]\nversion = \"{VERSION}\"\n\n[urepo.checksums]\nlinux-x86_64 = \"{hash}\"\n\n\
         [tools.uv.\"0.6.0\".linux-x86_64]\nurl = \"{}\"\nhash = \"{hash}\"\n",
        source.url
    );
    LockFile::parse(&text)
        .expect("the lock file reads")
        .to_toml()
}

/// A laptop that has a token for the repository, with the workspace.
pub(crate) fn world() -> World {
    let mut world = World::new(21);
    let files = world.files_mut();
    files.write(format!("{ROOT}/.urepo/urepo.toml"), ROOT_FILE);
    files.write(format!("{ROOT}/hub/urepo.toml"), PROJECT_FILE);
    files.write(format!("{ROOT}/.urepo/urepo.lock"), lock());
    files.write(format!("{ROOT}/.gitignore"), ".urepo/local/\n");
    world.set_current_folder(ROOT);
    github::caller(&mut world);
    world
}

/// A repository of the simulated GitHub in which every condition holds.
pub(crate) fn compliant_repository() -> SimulatedGitHub {
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN);
    service.commit("a".repeat(40), "ann");
    service.branch("main", "a".repeat(40));
    service.account("ann", "User");
    service.team("acme/owners");
    service.ruleset(
        GitHubRuleset::new("protect main")
            .including("~DEFAULT_BRANCH")
            .requiring_pull_request(1, true),
    );
    service.file(
        "main",
        ".github/CODEOWNERS",
        "/.urepo/ @acme/owners\n/hub/urepo.toml @acme/owners\n",
    );
    service.environment(GitHubEnvironment::new("prod:hub").limited_to_protected_branches());
    service.install(
        GitHubInstallation::new("urepo")
            .granting("pull_requests", "write")
            .granting("issues", "write")
            .granting("deployments", "write"),
    );
    service
}

/// Runs `urepo config check` in `world`.
pub(crate) fn check(world: &mut World, strictness: Strictness) -> ConfigCheckView {
    let running = VERSION.parse().expect("a version");
    let root = Path::new(ROOT);
    let github = github::github();
    let docker = Docker::new(root);
    let names = urepo_ext::built_in_names();
    world
        .run(async |sys| {
            let request = ConfigCheckRequest {
                running: &running,
                strictness,
                conditions: &github,
                images: &docker,
            };
            check::workspace(&ci::session_with(sys, &names), &request).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the workspace reads")
}

/// The check `name` of `view`.
pub(crate) fn find(view: &ConfigCheckView, name: CheckName) -> &Check {
    view.checks
        .iter()
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("the view has no check {name:?}"))
}

/// The status of the check `name`.
pub(crate) fn status(view: &ConfigCheckView, name: CheckName) -> CheckStatus {
    find(view, name).status
}
