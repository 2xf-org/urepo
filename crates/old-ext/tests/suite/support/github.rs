//! A caller of GitHub's API: the token, repository and address a workflow
//! of GitHub Actions has, and the real client.

use std::path::Path;

use urepo_old_core::model::Commit;
use urepo_old_ext::Github;
use urepo_sys::sim::World;

use super::github_sim::GitHub as SimulatedGitHub;
use super::questions::ROOT;

/// The address of the API, as `GITHUB_API_URL` gives it.
pub(crate) const API: &str = "https://api.github.test";

/// Where a simulated API is served: every request under [`API`].
pub(crate) const PREFIX: &str = "https://api.github.test/";

/// The token every test uses, which must never show in an error or a trace.
pub(crate) const TOKEN: &str = "ghs_TopSecretTokenValue";

/// A world whose caller has a token, a repository and an API address.
pub(crate) fn world() -> World {
    let mut world = World::new(11);
    caller(&mut world);
    world
}

/// Gives the caller of `world` a token, the repository `acme/shop` and the
/// API address, as a workflow of GitHub Actions has, and a `PATH` that no
/// real tool lives in.
pub(crate) fn caller(world: &mut World) {
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("GITHUB_TOKEN", TOKEN);
    world.set_variable("GITHUB_REPOSITORY", "acme/shop");
    world.set_variable("GITHUB_API_URL", API);
}

/// Serves `service` as the API in `world`.
pub(crate) fn serve(world: &mut World, service: SimulatedGitHub) {
    world.serve(PREFIX, service);
}

/// The real client, for the workspace at the root.
pub(crate) fn github() -> Github {
    Github::new(Path::new(ROOT))
}

pub(crate) fn commit(text: &str) -> Commit {
    text.parse().expect("the test writes a valid commit")
}

/// A 40-digit commit of one repeated digit.
pub(crate) fn sha(digit: char) -> String {
    digit.to_string().repeat(40)
}
