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

/// The bytes of the regular file at `path` below `root`, read in pieces,
/// and its permission bits.
fn read_below(sys: &dyn Sys, root: &Path, path: &str) -> Option<(Vec<u8>, u32)> {
    let mut bytes = Vec::new();
    let mode = sys
        .read_below(root, Path::new(path), &mut |piece| {
            bytes.extend_from_slice(piece);
        })
        .expect("reads");
    mode.map(|mode| (bytes, mode))
}

/// The calls below a folder follow no symbolic link at any name of their
/// path, and refuse one on the way.
fn assert_below_contract(sys: &dyn Sys, root: &Path) {
    let from = root.join("source");
    sys.write_new(&from, b"x").expect("writes the source");
    let file = |mode: u32| Put::File { from: &from, mode };
    assert_eq!(
        sys.put_below(root, Path::new("out/a/x"), file(0o640)),
        Ok(())
    );
    assert_eq!(
        sys.look_below(root, Path::new("out/a/x")),
        Ok(Some(Found::File { mode: 0o640 }))
    );
    assert_eq!(
        read_below(sys, root, "out/a/x"),
        Some((b"x".to_vec(), 0o640))
    );
    assert_eq!(
        sys.put_below(root, Path::new("out/run"), file(0o700)),
        Ok(())
    );
    assert!(
        sys.create_below(root, Path::new("out/run"), file(0o600))
            .is_err(),
        "a create keeps what is there"
    );
    assert!(
        sys.create_below(
            root,
            Path::new("out/run"),
            Put::Link {
                target: Path::new("a/x")
            }
        )
        .is_err(),
        "a create keeps what is there"
    );
    assert_eq!(
        sys.create_below(root, Path::new("out/new/one"), file(0o644)),
        Ok(())
    );
    assert_eq!(
        read_below(sys, root, "out/new/one"),
        Some((b"x".to_vec(), 0o644))
    );
    assert_eq!(sys.remove_below(root, Path::new("out/new/one")), Ok(()));
    assert_eq!(sys.remove_below(root, Path::new("out/new")), Ok(()));
    assert_eq!(
        sys.look_below(root, Path::new("out/run")),
        Ok(Some(Found::File { mode: 0o700 }))
    );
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
    assert!(
        sys.read_below(root, Path::new("out/l"), &mut |_| {})
            .is_err()
    );
    assert!(matches!(
        sys.look_below(root, Path::new("out")),
        Ok(Some(Found::Folder { entries, .. })) if entries.len() == 3
    ));

    // A folder gets exactly the permission bits that it is given.
    assert_eq!(
        sys.set_folder_mode_below(root, Path::new("out/a"), 0o710),
        Ok(())
    );
    assert!(matches!(
        sys.look_below(root, Path::new("out/a")),
        Ok(Some(Found::Folder { mode: 0o710, .. }))
    ));
    assert!(
        sys.set_folder_mode_below(root, Path::new("out/l"), 0o700)
            .is_err()
    );
    assert_eq!(
        sys.set_folder_mode_below(root, Path::new("out/a"), 0o755),
        Ok(())
    );

    // A copy below a folder makes a new file that only its owner can read.
    let mut copied = Vec::new();
    assert_eq!(
        sys.copy_below(
            root,
            Path::new("out/a/x"),
            &root.join("kept/x"),
            &mut |piece| {
                copied.extend_from_slice(piece);
            }
        ),
        Ok(Some(0o640))
    );
    assert_eq!(copied, b"x");
    assert_eq!(sys.read(&root.join("kept/x")), Ok(b"x".to_vec()));
    assert_eq!(
        read_below(sys, root, "kept/x").map(|(_, mode)| mode),
        Some(0o600)
    );
    assert!(
        sys.copy_below(
            root,
            Path::new("out/a/x"),
            &root.join("kept/x"),
            &mut |_| {}
        )
        .is_err()
    );
    assert_eq!(
        sys.copy_below(
            root,
            Path::new("out/gone"),
            &root.join("kept/y"),
            &mut |_| {}
        ),
        Ok(None)
    );
    assert_eq!(read_below(sys, root, "out/gone"), None);

    // A link on the way is refused by every call, and its target is untouched.
    sys.write_new(&root.join("outside/keep"), b"mine")
        .expect("writes");
    sys.link(Path::new("outside"), &root.join("swapped"))
        .expect("links");
    assert!(sys.look_below(root, Path::new("swapped/keep")).is_err());
    assert!(
        sys.read_below(root, Path::new("swapped/keep"), &mut |_| {})
            .is_err()
    );
    assert!(
        sys.copy_below(
            root,
            Path::new("swapped/keep"),
            &root.join("kept/z"),
            &mut |_| {}
        )
        .is_err()
    );
    assert!(
        sys.put_below(root, Path::new("swapped/keep"), file(0o644))
            .is_err()
    );
    assert!(
        sys.put_below(root, Path::new("swapped/new"), file(0o644))
            .is_err()
    );
    assert!(sys.remove_below(root, Path::new("swapped/keep")).is_err());
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));
    assert_eq!(sys.metadata(&root.join("outside/new")), Ok(None));
    assert_eq!(sys.metadata(&root.join("kept/z")), Ok(None));

    // A link at the last name is replaced or removed, never followed: its
    // target exists, so a call that followed it would change it.
    sys.link(&root.join("outside/keep"), &root.join("out/last"))
        .expect("links");
    assert_eq!(
        sys.put_below(root, Path::new("out/last"), file(0o644)),
        Ok(())
    );
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));
    assert_eq!(sys.read(&root.join("out/last")), Ok(b"x".to_vec()));
    sys.remove(&root.join("out/last")).expect("removes");
    sys.link(&root.join("outside/keep"), &root.join("out/last"))
        .expect("links");
    assert_eq!(sys.remove_below(root, Path::new("out/last")), Ok(()));
    assert_eq!(sys.metadata(&root.join("out/last")), Ok(None));
    assert_eq!(sys.read(&root.join("outside/keep")), Ok(b"mine".to_vec()));

    // An empty folder below a folder is removed, and a full one is not.
    sys.create_folder(&root.join("out/empty"))
        .expect("makes the folder");
    assert_eq!(sys.remove_below(root, Path::new("out/empty")), Ok(()));
    assert_eq!(sys.metadata(&root.join("out/empty")), Ok(None));

    // A file below a folder is removed.
    assert_eq!(sys.remove_below(root, Path::new("out/run")), Ok(()));
    assert_eq!(sys.metadata(&root.join("out/run")), Ok(None));

    // A folder is never replaced or removed, and a missing path is nothing.
    assert!(
        sys.put_below(root, Path::new("out/a"), file(0o644))
            .is_err()
    );
    assert!(sys.remove_below(root, Path::new("out/a")).is_err());
    assert_eq!(sys.look_below(root, Path::new("out/gone/x")), Ok(None));
    assert_eq!(sys.remove_below(root, Path::new("out/gone/x")), Ok(()));
    assert!(sys.look_below(root, Path::new("../x")).is_err());
    assert!(sys.look_below(root, Path::new("/x")).is_err());
    assert!(
        sys.read_below(root, Path::new("../source"), &mut |_| {})
            .is_err()
    );

    // A private folder opens only for its owner.
    sys.create_private_folder(&root.join("private/cache"))
        .expect("makes the folder");
    assert!(matches!(
        sys.look_below(root, Path::new("private/cache")),
        Ok(Some(Found::Folder { .. }))
    ));
}

/// A FIFO below a folder is found as what it is, and never opened: a read
/// or a copy of it fails at once and never waits for a writer.
fn assert_a_fifo_is_never_opened(sys: &dyn Sys, root: &Path) {
    assert_eq!(
        sys.look_below(root, Path::new("out/pipe")),
        Ok(Some(Found::Other))
    );
    assert!(
        sys.read_below(root, Path::new("out/pipe"), &mut |_| {})
            .is_err()
    );
    assert!(
        sys.copy_below(root, Path::new("out/pipe"), &root.join("kept"), &mut |_| {})
            .is_err()
    );
    assert_eq!(sys.metadata(&root.join("kept")), Ok(None));
}

#[test]
fn real_and_simulated_worlds_never_open_a_fifo() {
    let temp = tempfile::tempdir().expect("a temporary folder");
    std::fs::create_dir(temp.path().join("out")).expect("makes the folder");
    let made = std::process::Command::new("mkfifo")
        .arg(temp.path().join("out/pipe"))
        .status()
        .expect("mkfifo starts");
    assert!(made.success());
    let real = Real::new().expect("the runtime starts");
    assert_a_fifo_is_never_opened(&real, temp.path());

    let mut world = World::new(42);
    let root = Path::new("/work/below");
    world.files_mut().make_fifo(root.join("out/pipe"));
    world
        .run(async |sys| assert_a_fifo_is_never_opened(sys, root))
        .finished()
        .expect("the run finishes");
}

#[test]
fn a_private_folder_is_private_on_both_worlds() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().expect("a temporary folder");
    let real = Real::new().expect("the runtime starts");
    real.create_private_folder(&temp.path().join("cache"))
        .expect("makes the folder");
    let mode = std::fs::metadata(temp.path().join("cache"))
        .expect("the folder exists")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);

    let mut world = World::new(42);
    world
        .run(async |sys| sys.create_private_folder(Path::new("/home/a/.urepo/cache")))
        .finished()
        .expect("the run finishes")
        .expect("makes the folder");
    assert!(world.files().is_private("/home/a/.urepo/cache"));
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
    let from = temp.path().join("made");
    std::fs::write(&from, b"made").expect("writes the source");
    for _ in 0..2000 {
        let _ = real.put_below(
            &root,
            Path::new("c/out/dist/made.txt"),
            Put::File {
                from: &from,
                mode: 0o644,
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
