//! The real world, on a temporary folder and real processes. The processes
//! are Unix shells, so these tests run on Unix only.
#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests check the real world against the real world"
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use urepo_sys::real::Real;
use urepo_sys::{Command, Created, Error, Exit, Input, Kind, Method, Output, Request, Stream, Sys};

fn real() -> Real {
    Real::new().expect("the runtime starts")
}

fn shell(script: &str, folder: &Path) -> Command {
    Command {
        program: "/bin/sh".to_owned(),
        arguments: vec!["-c".to_owned(), script.to_owned()],
        folder: folder.to_path_buf(),
        variables: [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into(),
        input: Input::Closed,
        output: Output::Captured,
    }
}

/// Every chunk of output, in order, until both streams end, and how the
/// process ended.
async fn output(child: &mut Box<dyn urepo_sys::Child>) -> (Vec<(Stream, String)>, Exit) {
    let mut chunks = Vec::new();
    let exit = child
        .follow(|chunk| {
            chunks.push((
                chunk.stream,
                String::from_utf8_lossy(&chunk.bytes).into_owned(),
            ));
        })
        .await
        .expect("the process ends");
    (chunks, exit)
}

#[test]
fn racing_writers_on_the_disk_leave_one_winner_and_a_whole_file() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = Arc::new(real());
    for round in 0..20 {
        let path = folder.path().join(format!("round-{round}/key"));
        let writers = 8;
        let barrier = Arc::new(Barrier::new(writers));
        let handles: Vec<_> = (0..writers)
            .map(|writer| {
                let (real, barrier, path) = (Arc::clone(&real), Arc::clone(&barrier), path.clone());
                thread::spawn(move || {
                    let bytes = format!("writer {writer} ").repeat(10_000);
                    barrier.wait();
                    (real.write_new(&path, bytes.as_bytes()), bytes)
                })
            })
            .collect();
        let handles: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("a writer finishes"))
            .collect();
        let winners: Vec<&String> = handles
            .iter()
            .filter(|(created, _)| created == &Ok(Created::New))
            .map(|(_, bytes)| bytes)
            .collect();
        assert_eq!(winners.len(), 1, "round {round}");
        let written = real.read(&path).expect("the winner's file exists");
        assert_eq!(&written, winners[0].as_bytes());
        let leftovers = real
            .list(path.parent().expect("a parent"))
            .expect("a folder");
        assert_eq!(leftovers.len(), 1, "no temporary file stays behind");
    }
}

#[test]
fn writing_over_an_existing_entry_leaves_it_alone() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let path = folder.path().join("a");
    assert_eq!(real.write_new(&path, b"first"), Ok(Created::New));
    assert_eq!(real.write_new(&path, b"second"), Ok(Created::Existed));
    assert_eq!(real.read(&path), Ok(b"first".to_vec()));
}

#[test]
fn file_calls_behave_as_the_seam_says() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let root = folder.path();
    real.write_new(&root.join("b"), b"bee").expect("written");
    real.write_new(&root.join("a/inner"), b"").expect("written");
    real.set_executable(&root.join("b"), true).expect("marked");
    real.copy(&root.join("b"), &root.join("c")).expect("copied");
    real.link(Path::new("b"), &root.join("d")).expect("linked");

    let names: Vec<(String, Kind)> = real
        .list(root)
        .expect("listed")
        .into_iter()
        .map(|entry| (entry.name, entry.kind))
        .collect();
    let expected = [
        ("a", Kind::Folder),
        ("b", Kind::File),
        ("c", Kind::File),
        ("d", Kind::Link),
    ];
    let expected: Vec<(String, Kind)> = expected
        .into_iter()
        .map(|(name, kind)| (name.to_owned(), kind))
        .collect();
    assert_eq!(names, expected);
    let copied = real
        .metadata(&root.join("c"))
        .expect("inspected")
        .expect("present");
    assert!(copied.executable, "a copy keeps the executable bit");
    assert_eq!(copied.size, 3);
    assert_eq!(real.read(&root.join("d")), Ok(b"bee".to_vec()));

    real.write_new(&root.join("e"), b"new").expect("written");
    real.rename(&root.join("e"), &root.join("c"))
        .expect("renamed");
    assert_eq!(real.read(&root.join("c")), Ok(b"new".to_vec()));

    real.remove(&root.join("a")).expect("removed");
    real.remove(&root.join("a"))
        .expect("removing nothing succeeds");
    assert_eq!(real.metadata(&root.join("a")), Ok(None));
    assert!(matches!(
        real.read(&root.join("a")),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn a_process_sees_exactly_its_environment() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let command = Command {
        program: "env".to_owned(),
        arguments: Vec::new(),
        folder: folder.path().to_path_buf(),
        variables: BTreeMap::from([
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("ONLY".to_owned(), "this".to_owned()),
        ]),
        input: Input::Closed,
        output: Output::Captured,
    };
    let printed = real.block_on(async {
        let mut child = real.spawn(command).expect("env starts");
        output(&mut child).await.0
    });
    let text: String = printed.into_iter().map(|(_, text)| text).collect();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    assert_eq!(lines, ["ONLY=this", "PATH=/usr/bin:/bin"]);
}

#[test]
fn the_callers_variables_are_listed_sorted_by_name() {
    let real = real();
    let variables = real.variables();
    let names: Vec<&str> = variables.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.is_sorted(), "{names:?}");
    let path = variables
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone());
    assert_eq!(path, real.variable("PATH"));
}

#[test]
fn a_program_missing_from_the_given_path_does_not_start() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let mut command = shell("", folder.path());
    command.program = "sh".to_owned();
    command.variables.clear();
    let started = real.block_on(async { real.spawn(command).map(|_| ()) });
    assert!(matches!(started, Err(Error::Process { .. })));
}

#[test]
fn output_arrives_in_the_order_it_was_written() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let script = "echo one; sleep 0.2; echo two >&2; sleep 0.2; echo three; pwd";
    let (printed, exit) = real.block_on(async {
        let mut child = real.spawn(shell(script, folder.path())).expect("sh starts");
        output(&mut child).await
    });
    let folder = folder.path().canonicalize().expect("the folder exists");
    let expected = vec![
        (Stream::Out, "one\n".to_owned()),
        (Stream::Error, "two\n".to_owned()),
        (Stream::Out, format!("three\n{}\n", folder.display())),
    ];
    let joined: Vec<(Stream, String)> =
        printed
            .into_iter()
            .fold(Vec::new(), |mut joined, (stream, text)| {
                match joined.last_mut() {
                    Some((last, so_far)) if *last == stream => so_far.push_str(&text),
                    _ => joined.push((stream, text)),
                }
                joined
            });
    assert_eq!(joined, expected);
    assert_eq!(exit, Exit { status: Some(0) });
}

#[test]
fn a_process_reads_the_bytes_it_was_given() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let mut command = shell("cat", folder.path());
    command.input = Input::Bytes(b"given".to_vec());
    let printed = real.block_on(async {
        let mut child = real.spawn(command).expect("cat starts");
        output(&mut child).await.0
    });
    assert_eq!(printed, [(Stream::Out, "given".to_owned())]);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads one chunk, stops the process, then waits: the steps that `follow` joins"
)]
fn stopping_a_process_ends_what_it_started() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let script = "sleep 30 & echo $!; wait";
    let alive = real.block_on(async {
        let mut child = real.spawn(shell(script, folder.path())).expect("sh starts");
        let first = child.next().await.expect("sh prints the sleeper");
        let sleeper = String::from_utf8_lossy(&first.bytes).trim().to_owned();
        child.stop().expect("the group stops");
        let exit = child.wait().await.expect("sh ends");
        assert_eq!(exit.status, None, "a signal ended sh");
        for _ in 0..50 {
            let probe = shell(&format!("kill -0 {sleeper}"), folder.path());
            let mut probe = real.spawn(probe).expect("the probe starts");
            if !output(&mut probe).await.1.success() {
                return false;
            }
            real.sleep(Duration::from_millis(100)).await;
        }
        true
    });
    assert!(!alive, "the grandchild outlived stop");
}

#[test]
fn a_sleep_takes_its_time() {
    let real = real();
    let start = real.now();
    real.block_on(real.sleep(Duration::from_millis(50)));
    assert!(real.now().duration_since(start) >= Duration::from_millis(50));
}

#[test]
fn a_request_nobody_answers_is_a_network_error() {
    let real = real();
    let request = Request {
        method: Method::Get,
        url: "http://127.0.0.1:9/".to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let response = real.block_on(real.http(request));
    assert!(
        matches!(response, Err(Error::Network { .. })),
        "{response:?}"
    );
}

#[test]
fn a_link_reads_as_its_target_and_is_not_followed() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let real = real();
    let link = folder.path().join("link");
    real.link(Path::new("../elsewhere"), &link)
        .expect("a link is made");
    assert_eq!(
        real.read_link(&link),
        Ok(Path::new("../elsewhere").to_path_buf())
    );
    assert!(matches!(
        real.read_link(&folder.path().join("missing")),
        Err(Error::NotFound { .. })
    ));
    real.write_new(&folder.path().join("file"), b"x")
        .expect("a file is made");
    assert!(matches!(
        real.read_link(&folder.path().join("file")),
        Err(Error::File { .. })
    ));
}

/// A sparse file stays sparse through a copy below a folder and a put
/// below a folder, where the disk allows holes.
#[test]
fn a_sparse_file_stays_sparse_through_the_cache_calls() {
    use std::os::unix::fs::MetadataExt as _;
    let sys = real();
    let root = tempfile::tempdir().expect("a temporary folder");
    let root = root.path();
    let size: u64 = 64 * 1024 * 1024;
    let file = std::fs::File::create(root.join("big")).expect("a file");
    file.set_len(size).expect("a length");
    drop(file);
    let allocated = |path: &Path| std::fs::metadata(path).expect("a file").blocks() * 512;
    if allocated(&root.join("big")) >= size {
        return;
    }
    let kept = root.join("kept/big");
    let copied = sys.copy_below(root, Path::new("big"), &kept, &mut |_| {});
    assert!(matches!(copied, Ok(Some(_))), "{copied:?}");
    assert_eq!(std::fs::metadata(&kept).expect("a copy").len(), size);
    assert!(allocated(&kept) < size / 2, "the copy is dense");
    let put = sys.put_below(
        root,
        Path::new("out/big"),
        urepo_sys::Put::File {
            from: &kept,
            mode: 0o644,
        },
    );
    assert_eq!(put, Ok(()));
    assert_eq!(
        std::fs::metadata(root.join("out/big"))
            .expect("a file")
            .len(),
        size
    );
    assert!(
        allocated(&root.join("out/big")) < size / 2,
        "the restored file is dense"
    );
}
