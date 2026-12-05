//! The failure cases of the run and the cache. They belong to track T.

use super::*;

/// CI has a shallow clone, and the commit to compare with is not in it:
/// urepo runs every check task, and says why.
#[test]
#[ignore = "T1: a run compares keys, not commits, so a shallow clone has nothing to say; the lead decides the words"]
fn a_shallow_clone_runs_every_check_task_and_says_why() {
    let mut repo = started();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.append("c/index.html", "<p>new</p>\n");
    repo.commit("3e1f0c2");
    let clone = shallow_clone(&repo, "feature", "clone");
    let home = repo.outside().join("ci-home");
    fs::create_dir_all(&home).expect("a folder is made");
    let home = home.display().to_string();
    let run = repo.run_in(
        &clone,
        &["run", "--dry-run"],
        &[
            ("CI", "true"),
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_REF", "refs/pull/1/merge"),
            ("GITHUB_BASE_REF", "main"),
            ("GITHUB_HEAD_REF", "feature"),
            ("HOME", &home),
        ],
    );
    passes(&run);
    assert!(
        run.both().contains("is not in this clone"),
        "{}",
        run.both()
    );
    for task in [
        "a:test", "a:lint", "b:test", "b:lint", "c:build", "c:test", "c:lint", "d:test", "d:lint",
    ] {
        assert_eq!(state(&run.out, task), "would", "{task}");
    }
}

/// A person stops a run while a task hangs: urepo ends every task and its
/// children, and records nothing for them.
#[test]
fn a_stop_ends_every_task_and_its_children_and_records_nothing() {
    let repo = Repo::acme();
    repo.hang("d");
    let mut child = repo
        .command(&repo.root(), &["run", "test"], &[])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("urepo starts");
    let pid_file = repo.outside().join("flags/d.child");
    wait_until("the task of d starts its child", || pid_file.is_file());
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill starts");
    assert!(status.success());
    let _ = child.wait();
    wait_until("the child of the task ends", || !repo.child_runs("d"));
    repo.heal("d");
    let run = repo.urepo(&["run", "d:test"]);
    passes(&run);
    assert_eq!(
        state(&run.out, "d:test"),
        "ran",
        "nothing was recorded for d:test"
    );
}

/// The bucket does not answer: urepo runs the task, and warns one time.
#[test]
#[ignore = "T2: the bucket is not built yet"]
fn a_bucket_that_does_not_answer_runs_the_tasks_and_warns_one_time() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[cache]\nbucket   = \"s3://acme-cache\"\nendpoint = \"http://127.0.0.1:9\"\n",
    );
    repo.commit("bucket");
    let run = repo.urepo_with(
        &["run", "test"],
        &[
            ("AWS_ACCESS_KEY_ID", "acme"),
            ("AWS_SECRET_ACCESS_KEY", "acme"),
        ],
    );
    passes(&run);
    for task in ["a:test", "b:test", "c:test", "d:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert_eq!(run.err.matches("does not answer").count(), 1, "{}", run.err);
}

/// An entry of the cache is damaged: urepo runs the task, and does not
/// fail.
#[test]
fn a_damaged_entry_of_the_cache_counts_as_not_there() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "test"]));
    damage(&repo.outside().join("home/.urepo/cache"));
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["a:test", "b:test", "c:test", "d:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
}

/// Two runs start in one checkout at the same time: each task runs at most
/// one time.
#[test]
fn two_runs_at_the_same_time_run_each_task_one_time() {
    let repo = Repo::acme();
    for project in PROJECTS {
        repo.slow(project);
    }
    let children: Vec<_> = (0..2)
        .map(|_| {
            repo.command(&repo.root(), &["run", "test"], &[])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("urepo starts")
        })
        .collect();
    for mut child in children {
        assert!(child.wait().expect("urepo ends").success());
    }
    for project in PROJECTS {
        let runs = repo
            .calls()
            .iter()
            .filter(|call| call.ends_with(&format!("(in {project})")) && !call.starts_with("done"))
            .filter(|call| call.contains(" test") || call.contains("pytest"))
            .count();
        assert_eq!(
            runs,
            1,
            "{project}:test ran {runs} times: {:?}",
            repo.calls()
        );
    }
}

/// A task that is not a check task and has no outputs runs every time.
#[test]
fn a_task_that_is_not_a_check_task_and_has_no_outputs_runs_every_time() {
    let repo = Repo::acme();
    for _ in 0..2 {
        let run = repo.urepo(&["run", "c:dev"]);
        passes(&run);
        assert_eq!(state(&run.out, "c:dev"), "ran", "{}", run.out);
    }
}

/// A change to the command of `build` reruns `test`, which waits for it.
#[test]
fn a_change_to_the_command_of_build_reruns_test() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.c.task.test]\nrun   = \"npm run test\"\nafter = [\"build\"]\n",
    );
    repo.commit("after");
    passes(&repo.urepo(&["run", "c:test"]));
    repo.append(
        "urepo.toml",
        "\n[project.c.task.build]\nrun = \"npm run build -- --minify\"\n",
    );
    let run = repo.urepo(&["run", "c:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:build"), "ran", "{}", run.out);
    assert_eq!(state(&run.out, "c:test"), "ran", "{}", run.out);
}

/// A change of the executable bit of a file reruns the tasks that read it.
#[test]
fn a_change_of_the_executable_bit_reruns() {
    let mut repo = Repo::acme();
    passes(&repo.urepo(&["run", "c:test"]));
    repo.chmod("c/index.html", 0o755);
    repo.commit("mode");
    let run = repo.urepo(&["run", "c:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:test"), "ran", "{}", run.out);
}

/// A failed task is never cached.
#[test]
fn a_failed_task_is_never_cached() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "d:test"]));
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.forget_calls();
    repo.fail("d");
    for _ in 0..2 {
        let run = repo.urepo(&["run", "d:test"]);
        assert_eq!(run.status, 1, "{}", run.both());
        assert_eq!(state(&run.out, "d:test"), "failed", "{}", run.out);
    }
    assert_eq!(repo.calls_of("uv run --locked pytest (in d)").len(), 2);
    repo.heal("d");
    let run = repo.urepo(&["run", "d:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "d:test"), "ran", "{}", run.out);
}

/// A link to a folder does not stop a run.
#[test]
fn a_link_to_a_folder_does_not_stop_a_run() {
    let mut repo = Repo::acme();
    repo.symlink("../d", "c/shared");
    repo.commit("link");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
}

/// The check job of `main` and a run on a laptop see the same projects.
#[test]
fn a_job_of_the_check_runs_what_a_laptop_runs() {
    let repo = Repo::acme();
    let laptop = repo.urepo(&["run", "--dry-run"]);
    let job = repo.check_job(&["run", "--dry-run"]);
    passes(&laptop);
    passes(&job);
    assert_eq!(laptop.out, job.out);
}

// The attacks of the fourth review on outputs, saves, and restores. Each
// one runs the real urepo on a real disk, as the review did.

/// `acme` where `c` has a tracked `src/app.js`, an ignored `src/local.env`,
/// and a task `gen` with `outputs`, whose command is `run`.
fn generating(outputs: &str, run: &str) -> Repo {
    let mut repo = Repo::acme();
    repo.write("c/src/app.js", "original\n");
    repo.append(".gitignore", "c/src/local.env\n");
    repo.append(
        "urepo.toml",
        &format!("\n[project.c.task.gen]\nrun     = \"{run}\"\noutputs = [{outputs}]\n"),
    );
    repo.commit("8d2c7f0");
    repo
}

/// An output written as `./src`, `src/.`, `src/`, or `Src` that holds a
/// tracked file fails before it runs, in every form and on every disk, so
/// no restore ever rewrites the tracked file or removes an ignored one.
#[test]
fn an_output_in_another_form_or_case_never_restores_over_a_tracked_file() {
    for form in ["./src", "src/.", "src/", "Src"] {
        let repo = generating(
            &format!("{form:?}"),
            "echo formatted > src/app.js && echo gen > src/gen.txt",
        );
        repo.write("c/src/local.env", "secret\n");
        for _ in 0..2 {
            let run = repo.urepo(&["run", "c:gen"]);
            assert_eq!(run.status, 1, "{form}: {}", run.both());
            assert_eq!(state(&run.out, "c:gen"), "failed", "{form}");
            assert!(
                run.out
                    .contains("which holds c/src/app.js, a file that git tracks"),
                "{form}: {}",
                run.out
            );
        }
        let planned = repo.urepo(&["run", "c:gen", "--dry-run"]);
        assert!(
            row(&planned.out, "c:gen").contains("would fail"),
            "{form}: {}",
            planned.out
        );
        assert_eq!(repo.read("c/src/app.js"), "original\n", "{form}");
        assert_eq!(repo.read("c/src/local.env"), "secret\n", "{form}");
        assert_eq!(repo.git(&["status", "--porcelain", "c/src"]), "", "{form}");
    }
}

/// An output that holds the folder of another project is an error of every
/// command, so no restore deletes a file of that project.
#[test]
fn an_output_that_holds_another_project_is_an_error_of_every_command() {
    for (outputs, place) in [("\"sub\"", "holds"), ("\"sub/dist\"", "is in")] {
        let repo = generating(outputs, "mkdir -p sub && echo gen > sub/gen.txt");
        repo.write("c/sub/package.json", r#"{"name": "sub", "private": true}"#);
        repo.write("c/sub/work.txt", "mine\n");
        for arguments in [&["list"][..], &["run", "c:gen"], &["run", "--dry-run"]] {
            let run = repo.urepo(arguments);
            assert_eq!(run.status, 2, "{arguments:?}: {}", run.both());
            assert!(
                run.err.contains(&format!(
                    "which {place} c/sub, the folder of another project"
                )),
                "{arguments:?}: {}",
                run.err
            );
        }
        assert_eq!(repo.read("c/sub/work.txt"), "mine\n");
    }
}

/// An output that becomes a symbolic link after its result was kept is
/// refused before the run and in `--dry-run`, and nothing is written at
/// the target of the link.
#[test]
fn a_result_is_never_put_back_through_an_output_that_became_a_link() {
    let repo = generating("\"gen\"", "mkdir -p gen && echo made > gen/made.txt");
    repo.write("d/dist/keep.txt", "mine\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.remove("c/gen");
    repo.symlink("../d/dist", "c/gen");
    for (arguments, status) in [
        (&["run", "c:gen"][..], 1),
        (&["run", "c:gen", "--dry-run"], 0),
    ] {
        let run = repo.urepo(arguments);
        assert_eq!(run.status, status, "{}", run.both());
        assert!(
            run.out
                .contains("c:gen writes gen through c/gen, a symbolic link"),
            "{}",
            run.out
        );
        assert!(!run.out.contains("no cached result"), "{}", run.out);
    }
    assert_eq!(repo.read("d/dist/keep.txt"), "mine\n");
    assert!(!repo.root().join("d/dist/made.txt").exists());
}

/// A file in an output that urepo did not put there blocks the restore:
/// the task runs, the reason names the file, and the file stays. It is
/// never urepo's, so it blocks each restore until it is gone.
#[test]
fn a_file_that_urepo_did_not_write_blocks_the_restore_and_is_the_reason() {
    let repo = generating("\"gen\"", "mkdir -p gen && echo made > gen/made.txt");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/gen/mine.txt", "mine\n");
    let planned = repo.urepo(&["run", "c:gen", "--dry-run"]);
    assert_eq!(
        row(&planned.out, "c:gen"),
        "c:gen   would run   gen/mine.txt is not from this task",
        "{}",
        planned.out
    );
    for _ in 0..2 {
        let run = repo.urepo(&["run", "c:gen"]);
        passes(&run);
        assert!(
            row(&run.out, "c:gen").ends_with("gen/mine.txt is not from this task"),
            "{}",
            run.out
        );
        assert_eq!(repo.read("c/gen/mine.txt"), "mine\n");
    }
    repo.remove("c/gen/mine.txt");
    assert_eq!(state(&repo.urepo(&["run", "c:gen"]).out, "c:gen"), "cached");
}

/// A restore over a file of the outputs that is a hard link to a file
/// outside them writes a new file, and the file that it linked to keeps its
/// bytes.
#[test]
fn a_hard_link_in_an_output_never_changes_the_file_that_it_links_to() {
    let repo = generating("\"gen\"", "mkdir -p gen && cp input.txt gen/x.py");
    repo.write("c/input.txt", "A\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/input.txt", "B\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("d/prices.py", "B\n");
    repo.remove("c/gen/x.py");
    fs::hard_link(
        repo.root().join("d/prices.py"),
        repo.root().join("c/gen/x.py"),
    )
    .expect("a hard link is made");
    repo.write("c/input.txt", "A\n");
    let run = repo.urepo(&["run", "c:gen"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:gen"), "cached", "{}", run.out);
    assert_eq!(repo.read("c/gen/x.py"), "A\n");
    assert_eq!(repo.read("d/prices.py"), "B\n");
}

/// A folder on the way to an output that a process turns into a link and
/// back while urepo restores: no restore writes through the link.
#[test]
fn a_link_swapped_in_while_urepo_restores_is_never_followed() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let repo = generating(
        "\"out/dist\"",
        "mkdir -p out/dist && echo made > out/dist/made.txt",
    );
    repo.write("d/keep.txt", "mine\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    let stop = Arc::new(AtomicBool::new(false));
    let flipper = {
        let stop = Arc::clone(&stop);
        let out = repo.root().join("c/out");
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = fs::remove_dir_all(&out);
                let _ = std::os::unix::fs::symlink("../d", &out);
                thread::sleep(Duration::from_micros(200));
                let _ = fs::remove_file(&out);
                let _ = fs::create_dir_all(out.join("dist"));
                thread::sleep(Duration::from_micros(200));
            }
        })
    };
    let mut restores = 0;
    for _ in 0..300 {
        if restores == 20 {
            break;
        }
        let _ = fs::remove_dir_all(repo.root().join("d/dist"));
        let run = repo.urepo(&["run", "c:gen"]);
        // A task that runs writes through the link itself; only a restore is urepo's write.
        if run
            .out
            .lines()
            .any(|line| line.starts_with("c:gen   cached"))
        {
            restores += 1;
            assert!(
                !repo.root().join("d/dist").exists(),
                "a restore wrote through the link"
            );
        }
    }
    stop.store(true, Ordering::Relaxed);
    flipper.join().expect("the thread ends");
    assert_eq!(repo.read("d/keep.txt"), "mine\n");
    assert!(restores > 0, "no run restored");
}

// The attacks of the fifth review that got through, each by its number.

/// `generating` with an input `c/input.txt` that `gen` copies to
/// `gen/out.txt`.
fn copying() -> Repo {
    let repo = generating("\"gen\"", "mkdir -p gen && cat input.txt > gen/out.txt");
    repo.write("c/input.txt", "1\n");
    repo
}

/// Attack 7: a file that the user adds in an output after the first run
/// stays when an older result is put back.
#[test]
fn a_file_that_the_user_adds_in_an_output_survives_a_restore_of_an_older_result() {
    let repo = copying();
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/gen/mine.txt", "mine\n");
    repo.write("c/input.txt", "2\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/input.txt", "1\n");
    let run = repo.urepo(&["run", "c:gen"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:gen"), "ran", "{}", run.out);
    assert!(
        row(&run.out, "c:gen").ends_with("gen/mine.txt is not from this task"),
        "{}",
        run.out
    );
    assert_eq!(repo.read("c/gen/mine.txt"), "mine\n");
    assert_eq!(repo.read("c/gen/out.txt"), "1\n");
}

/// Attack 8: a file of the user that was in an output before the first run,
/// and that the user edits later, keeps the edit when an older result is
/// put back.
#[test]
fn an_edit_to_a_file_of_the_user_in_an_output_survives_a_restore_of_an_older_result() {
    let repo = copying();
    repo.write("c/gen/mine.txt", "v1\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/gen/mine.txt", "v2\n");
    repo.write("c/input.txt", "2\n");
    passes(&repo.urepo(&["run", "c:gen"]));
    repo.write("c/input.txt", "1\n");
    let run = repo.urepo(&["run", "c:gen"]);
    passes(&run);
    assert_ne!(state(&run.out, "c:gen"), "cached", "{}", run.out);
    assert_eq!(repo.read("c/gen/mine.txt"), "v2\n");
    let cache = repo.outside().join("home/.urepo/cache/tasks");
    for entry in fs::read_dir(cache)
        .expect("the cache has results")
        .flatten()
    {
        assert!(!entry.path().join("files/gen/mine.txt").exists());
    }
}

/// `acme` where `c` has the tasks `one` and `two`, whose outputs are
/// `first` and `second`.
fn two_outputs(first: &str, second: &str) -> Repo {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        &format!(
            "\n[project.c.task.one]\nrun = \"mkdir -p {first} && echo 1 > {first}/one.txt\"\noutputs = [\"{first}\"]\n[project.c.task.two]\nrun = \"mkdir -p {second} && echo 2 > {second}/two.txt\"\noutputs = [\"{second}\"]\n"
        ),
    );
    repo.commit("8d2c7f0");
    repo
}

/// Attack 11: two tasks whose outputs differ only in Unicode form name one
/// folder on the disks of macOS, so they are an error of every command.
#[test]
fn two_tasks_whose_outputs_differ_only_in_unicode_form_are_an_error_of_every_command() {
    let repo = two_outputs("caf\u{e9}", "cafe\u{301}");
    for arguments in [&["list"][..], &["run", "c:one"]] {
        let run = repo.urepo(arguments);
        assert_eq!(run.status, 2, "{arguments:?}: {}", run.both());
        assert!(
            run.err.contains("so one holds the other"),
            "{arguments:?}: {}",
            run.err
        );
    }
}

/// Attack 12: an output in NFD over a tracked file in a folder in NFC fails
/// before it runs, and the tracked file is not changed.
#[test]
fn an_output_in_another_unicode_form_over_a_tracked_file_fails_before_it_runs() {
    let nfd = "cafe\u{301}";
    let mut repo = Repo::acme();
    repo.write("c/caf\u{e9}/app.js", "original\n");
    repo.append(
        "urepo.toml",
        &format!(
            "\n[project.c.task.gen]\nrun = \"mkdir -p {nfd} && echo formatted > {nfd}/app.js\"\noutputs = [\"{nfd}\"]\n"
        ),
    );
    repo.commit("8d2c7f0");
    let run = repo.urepo(&["run", "c:gen"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert_eq!(state(&run.out, "c:gen"), "failed");
    assert!(run.out.contains("a file that git tracks"), "{}", run.out);
    assert_eq!(repo.read("c/caf\u{e9}/app.js"), "original\n");
}

/// Attack 13: an output in NFD over the folder of a project in NFC is an
/// error of every command.
#[test]
fn an_output_in_another_unicode_form_over_a_project_is_an_error_of_every_command() {
    let nfd = "cafe\u{301}";
    let mut repo = Repo::acme();
    repo.write(
        "c/caf\u{e9}/package.json",
        r#"{"name": "cafe", "private": true}"#,
    );
    repo.write("c/caf\u{e9}/work.txt", "mine\n");
    repo.append(
        "urepo.toml",
        &format!(
            "\n[project.c.task.gen]\nrun = \"mkdir -p {nfd} && echo gen > {nfd}/gen.txt\"\noutputs = [\"{nfd}\"]\n"
        ),
    );
    repo.commit("8d2c7f0");
    for arguments in [&["list"][..], &["run", "c:gen"]] {
        let run = repo.urepo(arguments);
        assert_eq!(run.status, 2, "{arguments:?}: {}", run.both());
        assert!(
            run.err.contains("the folder of another project"),
            "{arguments:?}: {}",
            run.err
        );
    }
    assert_eq!(repo.read("c/caf\u{e9}/work.txt"), "mine\n");
}

/// Attack 14: an output named `.git`, below `.git`, `urepo.toml`, or a
/// manifest that a language reads is an error of every command.
#[test]
fn an_output_in_a_folder_of_git_or_over_a_file_that_urepo_reads_is_an_error() {
    for (output, says) in [
        (".git", "c/.git, a folder that git keeps apart"),
        (".git/hooks", "c/.git, a folder that git keeps apart"),
        ("urepo.toml", "c/urepo.toml, a file that urepo reads"),
        ("Package.json", "c/package.json, a file that urepo reads"),
    ] {
        let repo = generating(
            &format!("{output:?}"),
            "mkdir -p .git/hooks && echo hook > .git/hooks/x",
        );
        let run = repo.urepo(&["run", "c:gen"]);
        assert_eq!(run.status, 2, "{output}: {}", run.both());
        assert!(run.err.contains(says), "{output}: {}", run.err);
        assert!(!repo.root().join("c/.git").exists(), "{output}");
    }
}

/// Attack 16: an output inside a nested repository, which the parent tracks
/// as a gitlink, fails before it runs, so no restore puts back a file that
/// the nested repository tracks.
#[test]
fn an_output_inside_a_nested_repository_fails_before_it_runs() {
    let mut repo = Repo::acme();
    let nested = repo.root().join("c/nested");
    fs::create_dir_all(nested.join("dist")).expect("a folder is made");
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(arguments)
            .current_dir(&nested)
            .stdout(Stdio::null())
            .status()
            .expect("git starts");
        assert!(status.success());
    };
    git(&["init", "-q"]);
    fs::write(nested.join("dist/x.txt"), "v1\n").expect("a file is written");
    git(&["add", "."]);
    git(&["commit", "-qm", "nested"]);
    repo.write("c/input.txt", "1\n");
    repo.append(
        "urepo.toml",
        "\n[project.c.task.gen]\nrun = \"cat input.txt > nested/dist/gen.txt\"\noutputs = [\"nested/dist\"]\n",
    );
    repo.commit("8d2c7f0");
    for input in ["1\n", "2\n", "1\n"] {
        repo.write("c/input.txt", input);
        let run = repo.urepo(&["run", "c:gen"]);
        assert_eq!(run.status, 1, "{}", run.both());
        assert!(
            run.out.contains("c/nested, a folder that git keeps apart"),
            "{}",
            run.out
        );
        fs::write(nested.join("dist/x.txt"), "user v2\n").expect("a file is written");
    }
    assert_eq!(repo.read("c/nested/dist/x.txt"), "user v2\n");
    assert!(!nested.join("dist/gen.txt").exists());
}

/// A dry run changes nothing: it installs no tool, and writes no
/// `urepo.lock`, also when the lock is gone.
#[test]
fn a_dry_run_installs_no_tool_and_writes_no_lock() {
    let repo = Repo::acme();
    let lock = repo.root().join("urepo.lock");
    let _ = fs::remove_file(&lock);
    let tools = repo.outside().join("home/.urepo/tools");
    let _ = fs::remove_dir_all(&tools);
    let run = repo.urepo(&["run", "--dry-run"]);
    passes(&run);
    assert!(!lock.exists(), "a dry run wrote urepo.lock");
    assert!(!tools.exists(), "a dry run installed a tool");
    for task in ["a:test", "c:build", "d:test"] {
        assert_eq!(state(&run.out, task), "would", "{task}: {}", run.out);
    }
}

/// `--all` runs the cached tasks too.
#[test]
fn all_runs_the_cached_tasks_too() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "d:test"]));
    assert_eq!(
        state(&repo.urepo(&["run", "d:test"]).out, "d:test"),
        "cached"
    );
    let run = repo.urepo(&["run", "d:test", "--all"]);
    passes(&run);
    assert_eq!(
        row(&run.out, "d:test").split_whitespace().last(),
        Some("--all")
    );
}

/// The words after `--` reach the command of the task that was named, and
/// change what it reads.
#[test]
fn the_words_after_two_dashes_reach_the_command_of_the_task() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "d:test"]));
    repo.forget_calls();
    let run = repo.urepo(&["run", "d:test", "--", "-k", "tax rate"]);
    passes(&run);
    assert_eq!(state(&run.out, "d:test"), "ran", "{}", run.out);
    assert!(
        row(&run.out, "d:test").ends_with("command changed"),
        "{}",
        run.out
    );
    let calls = repo.calls_of("uv run --locked pytest");
    assert!(
        calls.iter().any(|call| call.contains("-k tax rate")),
        "{calls:?}"
    );
}

/// The whole output of each task is kept in a log below `~/.urepo/logs`.
#[test]
fn the_log_of_each_task_is_kept() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "d:test"]));
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.fail("d");
    let run = repo.urepo(&["run", "d:test"]);
    assert_eq!(run.status, 1, "{}", run.both());
    let logs = repo.outside().join("home/.urepo/logs");
    let found: Vec<String> = walk(&logs)
        .into_iter()
        .filter(|path| path.ends_with("d%3Atest.log"))
        .map(|path| fs::read_to_string(path).expect("a log is read"))
        .collect();
    assert_eq!(found.len(), 1, "{:?}", walk(&logs));
    assert!(found[0].contains("FAILED"), "{}", found[0]);
}

/// Each file below `folder`.
fn walk(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// `--watch` runs again when a file changes, until a signal stops it.
#[test]
fn watch_runs_again_when_a_file_changes() {
    use std::io::Read as _;

    let repo = Repo::acme();
    let mut child = repo
        .command(&repo.root(), &["run", "d:test", "--watch"], &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("urepo starts");
    let runs = || {
        repo.calls()
            .iter()
            .filter(|call| call.starts_with("uv run --locked pytest") && call.ends_with("(in d)"))
            .count()
    };
    wait_until("the first run", || runs() == 1);
    thread::sleep(Duration::from_secs(1));
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    wait_until("the run after the change", || runs() == 2);
    thread::sleep(Duration::from_secs(2));
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill starts");
    assert!(status.success());
    let status = child.wait().expect("urepo ends");
    assert!(!status.success());
    let mut out = String::new();
    child
        .stdout
        .take()
        .expect("the output is piped")
        .read_to_string(&mut out)
        .expect("the output is read");
    assert_eq!(out.matches("d:test").count(), 2, "{out}");
    assert!(out.contains("prices.py changed"), "{out}");
}
