//! `urepo config check` (W16, §9) with the real `github` and `docker`
//! extensions. The core's `check` tests own the rules, on a fake of GitHub's
//! answers, and the `github` tests own how the client reads those answers;
//! here the real client answers the core's questions against the simulated
//! GitHub, and the docker extension checks a project's images.

use urepo_core::check::{CheckName, CheckStatus, Strictness};

use crate::support::check::{CONDITIONS, check, compliant_repository, find, status, world};
use crate::support::github::serve;

#[test]
fn when_every_condition_holds_each_is_passed_and_the_status_is_zero() {
    let mut world = world();
    serve(&mut world, compliant_repository());
    let view = check(&mut world, Strictness::Strict);
    for name in CONDITIONS.into_iter().chain([CheckName::UrepoApp]) {
        assert_eq!(status(&view, name), CheckStatus::Passed, "{name:?}");
    }
    assert_eq!(view.problems, 0, "{:#?}", view.checks);
}

#[test]
fn a_floating_base_image_is_a_problem_of_the_images_check_with_its_file_and_line() {
    let mut world = world();
    world.files_mut().write(
        "/work/web/urepo.toml",
        "[project]\nname = \"web\"\n\n[image.web]\n",
    );
    world
        .files_mut()
        .write("/work/web/Dockerfile", "FROM node:latest\n");
    serve(&mut world, compliant_repository());
    let view = check(&mut world, Strictness::Lenient);
    let images = find(&view, CheckName::Images);
    assert_eq!(images.status, CheckStatus::Failed);
    assert!(
        images.problems[0].starts_with("web/Dockerfile:1: "),
        "{images:?}"
    );
}
