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
use urepo_sys::{Created, Error, Found, Kind, Put, Sys};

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

/// The calls below a folder follow no symbolic link at any name of their
/// path, and refuse one on the way.
fn assert_below_contract(sys: &dyn Sys, root: &Path) {
    let file = |bytes: &'static [u8]| Put::File {
        bytes,
        executable: false,
    };
    assert_eq!(
        sys.put_below(root, Path::new("out/a/x"), file(b"x")),
        Ok(())
    );
    assert_eq!(
        sys.look_below(root, Path::new("out/a/x")),
        Ok(Some(Found::File {
            bytes: b"x".to_vec(),
            executable: false,
        }))
    );
    assert_eq!(
        sys.put_below(
            root,
            Path::new("out/run"),
            Put::File {
                bytes: b"#!",
                executable: true
            }
        ),
        Ok(())
    );
    assert!(matches!(
        sys.look_below(root, Path::new("out/run")),
        Ok(Some(Found::File {
            executable: true,
            ..
        }))
    ));
    assert_eq!(
        sys.put_below(
            root,
            Path::new("out/l"),
            Put::Link {
                target: Path::new("a/x")
            }
        ),
        Ok(())
    );
    assert_eq!(
        sys.look_below(root, Path::new("out/l")),
        Ok(Some(Found::Link {
            target: "a/x".into()
        }))
    );
    assert!(matches!(
        sys.look_below(root, Path::new("out")),
        Ok(Some(Found::Folder { entries })) if entries.len() == 3
    ));

    // A link on the way is refused by every call, and its target is untouched.
    sys.write_new(&root.join("outside/keep"), b"mine")
        .expect("writes");
    sys.link(Path::new("outside"), &root.join("swapped"))
        .expect("links");
    assert!(sys.look_below(root, Path::new("swapped/keep")).is_err());
    assert!(
        sys.put_below(root, Path::new("swapped/keep"), file(b"no"))
            .is_err()
    );
    assert!(
        sys.put_below(root, Path::new("swapped/new"), file(b"no"))
            .is_err()
    );
    assert!(sys.remove_below(root, Path::new("swapped/keep")).is_err());
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));
    assert_eq!(sys.metadata(&root.join("outside/new")), Ok(None));

    // A link at the last name is replaced or removed, never followed.
    sys.link(Path::new("outside/keep"), &root.join("out/last"))
        .expect("links");
    assert_eq!(
        sys.put_below(root, Path::new("out/last"), file(b"new")),
        Ok(())
    );
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));
    sys.remove(&root.join("out/last")).expect("removes");
    sys.link(Path::new("../outside/keep"), &root.join("out/last"))
        .expect("links");
    assert_eq!(sys.remove_below(root, Path::new("out/last")), Ok(()));
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));

    // A folder is never replaced or removed, and a missing path is nothing.
    assert!(
        sys.put_below(root, Path::new("out/a"), file(b"no"))
            .is_err()
    );
    assert!(sys.remove_below(root, Path::new("out/a")).is_err());
    assert_eq!(sys.look_below(root, Path::new("out/gone/x")), Ok(None));
    assert_eq!(sys.remove_below(root, Path::new("out/gone/x")), Ok(()));
    assert!(sys.look_below(root, Path::new("../x")).is_err());
    assert!(sys.look_below(root, Path::new("/x")).is_err());
}

#[test]
fn real_and_simulated_worlds_agree_on_the_calls_below_a_folder() {
    let temp = tempfile::tempdir().expect("a temporary folder");
    let real = Real::new().expect("the runtime starts");
    assert_below_contract(&real, temp.path());

    let mut world = World::new(42);
    let root = Path::new("/work/below");
    world.files_mut().create_folder(root);
    world
        .run(async |sys| assert_below_contract(sys, root))
        .finished()
        .expect("the run finishes");
}

/// The attack of a link swapped in while urepo writes: a thread turns a
/// folder into a link that leaves the repository and back, as fast as it
/// can, while the calls below the folder write into it. No write may land
/// at the target of the link.
#[test]
fn a_link_swapped_in_while_a_file_is_put_is_never_followed() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let temp = tempfile::tempdir().expect("a temporary folder");
    let root = temp.path().join("repo");
    let outside = temp.path().join("outside");
    std::fs::create_dir_all(root.join("c/out")).expect("makes the output");
    std::fs::create_dir_all(outside.join("dist")).expect("makes the target");
    let stop = Arc::new(AtomicBool::new(false));
    let flipper = {
        let stop = Arc::clone(&stop);
        let out = root.join("c/out");
        let outside = outside.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = std::fs::remove_dir_all(&out);
                let _ = std::os::unix::fs::symlink(&outside, &out);
                let _ = std::fs::remove_file(&out);
                let _ = std::fs::create_dir_all(&out);
            }
        })
    };
    let real = Real::new().expect("the runtime starts");
    for _ in 0..2000 {
        let _ = real.put_below(
            &root,
            Path::new("c/out/dist/made.txt"),
            Put::File {
                bytes: b"made",
                executable: false,
            },
        );
        let _ = real.remove_below(&root, Path::new("c/out/dist/keep.txt"));
    }
    stop.store(true, Ordering::Relaxed);
    flipper.join().expect("the thread ends");
    let landed: Vec<_> = std::fs::read_dir(outside.join("dist"))
        .expect("lists")
        .collect();
    assert!(landed.is_empty(), "{landed:?}");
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
