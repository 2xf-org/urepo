//! Shared file-seam conformance checks executed identically against both
//! `Real` and `sim::World`, catching behavioral drift between them.
#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests check Real against sim::World on a real temporary folder"
)]

use std::path::Path;

use urepo_sys::real::Real;
use urepo_sys::sim::World;
use urepo_sys::{Created, Error, Kind, Sys};

fn assert_file_seam_contract(sys: &dyn Sys, root: &Path) {
    assert_eq!(sys.write_new(&root.join("b"), b"bee"), Ok(Created::New));
    assert_eq!(
        sys.write_new(&root.join("b"), b"other"),
        Ok(Created::Existed)
    );
    assert_eq!(sys.read(&root.join("b")), Ok(b"bee".to_vec()));

    assert_eq!(
        sys.write_new(&root.join("a/inner"), b"hi"),
        Ok(Created::New)
    );
    assert_eq!(sys.set_executable(&root.join("b"), true), Ok(()));
    assert_eq!(sys.copy(&root.join("b"), &root.join("c")), Ok(()));
    assert_eq!(sys.link(Path::new("b"), &root.join("d")), Ok(()));

    let entries: Vec<(String, Kind)> = sys
        .list(root)
        .expect("root lists")
        .into_iter()
        .map(|entry| (entry.name, entry.kind))
        .collect();
    assert_eq!(
        entries,
        [
            ("a".to_owned(), Kind::Folder),
            ("b".to_owned(), Kind::File),
            ("c".to_owned(), Kind::File),
            ("d".to_owned(), Kind::Link),
        ]
    );

    let copied = sys
        .metadata(&root.join("c"))
        .expect("metadata reads")
        .expect("copied file exists");
    assert_eq!(copied.kind, Kind::File);
    assert_eq!(copied.size, 3);
    assert!(copied.executable);
    assert_eq!(sys.read(&root.join("d")), Ok(b"bee".to_vec()));

    // Missing destination parent attributes NotFound to `to`, not `from`.
    let missing_dest = root.join("nope/target");
    assert!(matches!(
        sys.copy(&root.join("b"), &missing_dest),
        Err(Error::NotFound { path }) if path == missing_dest
    ));

    // Missing source attributes NotFound to `from`.
    let missing_src = root.join("missing");
    assert!(matches!(
        sys.copy(&missing_src, &root.join("out")),
        Err(Error::NotFound { path }) if path == missing_src
    ));

    // Atomic file replace and folder placement behave identically.
    urepo_sys::replace(sys, &root.join("c"), b"replaced").expect("replaces");
    assert_eq!(sys.read(&root.join("c")), Ok(b"replaced".to_vec()));

    let placed = urepo_sys::place_folder(sys, &root.join("pkg"), |staging| {
        sys.write_new(&staging.join("bin/tool"), b"exec")?;
        sys.set_executable(&staging.join("bin/tool"), true)
    })
    .expect("places folder");
    assert_eq!(placed, Created::New);
    assert_eq!(sys.read(&root.join("pkg/bin/tool")), Ok(b"exec".to_vec()));

    assert_eq!(sys.remove(&root.join("a")), Ok(()));
    assert_eq!(sys.remove(&root.join("a")), Ok(()));
    assert_eq!(sys.metadata(&root.join("a")), Ok(None));
    assert!(matches!(
        sys.read(&root.join("a")),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn real_and_simulated_worlds_agree_on_the_file_seam_contract() {
    let temp = tempfile::tempdir().expect("a temporary folder");
    let real = Real::new().expect("the runtime starts");
    assert_file_seam_contract(&real, temp.path());

    let mut world = World::new(42);
    let root = Path::new("/work/conformance");
    world.files_mut().write(root.join(".keep"), "");
    world
        .run(async |sys| {
            sys.remove(&root.join(".keep")).expect("removes marker");
            assert_file_seam_contract(sys, root);
        })
        .finished()
        .expect("the run finishes");
}
