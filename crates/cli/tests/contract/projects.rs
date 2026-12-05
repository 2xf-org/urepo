//! The golden files of `urepo list`. They belong to track P.

use super::*;

#[test]
fn list() {
    expect(&started(), "list", 0);
}

#[test]
fn list_a() {
    expect(&started(), "list-a", 0);
}

#[test]
fn list_folded_workspaces() {
    expect(&Repo::fixture("large"), "list-folded-workspaces", 0);
}

#[test]
fn list_engine() {
    expect(&Repo::fixture("large"), "list-engine", 0);
}

#[test]
fn list_json() {
    expect_json(&started(), "list-json");
}

#[test]
fn list_a_json() {
    expect_json(&started(), "list-a-json");
}

/// The `large` repository, with more links and tasks than a terminal shows
/// in one line: each cell shows the shortest names that fit, and the count
/// of the others.
#[test]
fn list_wide() {
    let mut repo = Repo::fixture("large");
    repo.replace(
        "urepo.toml",
        "[project.admin]\n",
        "[project.admin]\nneeds = [\"auth\", \"bench\", \"cache\", \"client\", \"codec\", \"exec\", \"index\", \"metrics\", \"storage\"]\n",
    );
    repo.append(
        "urepo.toml",
        "\n[lang.js.task]\ne2e-chromium = \"playwright test --project chromium\"\ne2e-firefox = \"playwright test --project firefox\"\nstorybook = \"storybook build\"\n\n[project.ui.task]\nvisual = \"playwright test visual\"\n",
    );
    repo.commit("wide");
    expect(&repo, "list-wide", 0);
}
