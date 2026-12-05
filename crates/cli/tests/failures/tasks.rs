//! The failure cases of the run and the cache. They belong to track T.

use super::*;

/// CI has a shallow clone, and the commit to compare with is not in it:
/// urepo runs every check task, and says why.
#[test]
#[ignore = "T1: the reason of a shallow clone is not built yet"]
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
#[ignore = "T1: two runs at once are not built yet"]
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
