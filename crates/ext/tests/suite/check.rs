//! `urepo config check` with the real `docker` extension, which checks a
//! project's images. The core's `check` tests own the other rules.

use urepo_core::check::{CheckName, CheckStatus};

use crate::support::check::{check, find, world};

#[test]
fn a_workspace_whose_files_hold_has_no_problems() {
    let mut world = world();
    let view = check(&mut world);
    assert_eq!(view.problems, 0, "{:#?}", view.checks);
}

#[test]
fn a_floating_base_image_is_a_note_of_the_images_check_with_its_file_and_line() {
    let mut world = world();
    world.files_mut().write(
        "/work/web/urepo.toml",
        "[project]\nname = \"web\"\n\n[image.web]\n",
    );
    world
        .files_mut()
        .write("/work/web/Dockerfile", "FROM node:latest\n");
    let view = check(&mut world);
    let images = find(&view, CheckName::Images);
    assert_eq!(images.status, CheckStatus::Passed, "{images:?}");
    assert!(
        images.notes[0].starts_with("web/Dockerfile:1: base image node:latest"),
        "{images:?}"
    );
}
