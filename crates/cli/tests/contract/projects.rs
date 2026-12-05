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
#[ignore = "integration: needs P1, P2, P3"]
fn list_folded_workspaces() {
    expect(&Repo::fixture("large"), "list-folded-workspaces", 0);
}

#[test]
#[ignore = "integration: needs P1, P2, P3"]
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
