//! The acceptance test: the example of the design, from a change to a
//! deploy, with the real `urepo` in a git repository made from
//! `examples/acme`.
//!
//! The simulated GitHub of `tests/support` plays the check and deploy
//! workflows, and stand-in programs on a private `PATH` take the place of
//! `uv`, `npm`, and `wrangler`. Each output is held against its golden file
//! in `tests/contract/golden`.

#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test makes a real repository, starts the real urepo, and serves a simulated GitHub"
)]

#[expect(dead_code, reason = "each test target uses a part of the support")]
#[path = "../support/mod.rs"]
mod support;

use crate::support::Repo;

/// The folder of the golden files, relative to the package.
const GOLDEN: &str = "tests/contract/golden";

/// The projects of `acme`.
const PROJECTS: [&str; 4] = ["a", "b", "c", "d"];

/// The projects of `acme` that are deployed.
const DEPLOYED: [&str; 3] = ["a", "b", "c"];

/// The environments of `acme`.
const ENVIRONMENTS: [&str; 3] = ["dev", "qa", "prod"];

/// `acme` as the example starts: every environment runs commit `8d2c7f0`
/// of each project, and each task ran one time.
fn start() -> Repo {
    let repo = Repo::acme();
    let start = repo.urepo(&["run"]);
    assert_eq!(start.status, 0, "{}", start.both());
    let sha = repo.head();
    for project in DEPLOYED {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo
}

/// Runs each command of the golden file `name`, and checks that it passes
/// and prints what the file holds.
fn check(repo: &Repo, name: &str) {
    for expected in support::read_golden(GOLDEN, &format!("{name}.txt")) {
        let run = repo.urepo(&expected.words());
        assert_eq!(
            run.status, 0,
            "urepo {:?} failed:\n{}",
            expected.arguments, run.err
        );
        assert_eq!(
            run.out,
            repo.shown(&expected.output),
            "urepo {} does not print what {name}.txt holds",
            expected.arguments.join(" ")
        );
    }
}

/// Plays the deploy workflow for `address`, and checks that it deploys.
fn play_deploy(repo: &Repo, address: &str) -> String {
    let run = repo.deploy_job(&["deploy", address]);
    assert_eq!(
        run.status, 0,
        "the deploy job of {address} failed:\n{}",
        run.err
    );
    run.out
}

/// Requests `address` from a laptop, and plays the deploy job of it.
fn request_and_play(repo: &Repo, address: &str) -> String {
    let run = repo.urepo(&["deploy", address]);
    assert_eq!(run.status, 0, "{}", run.err);
    assert_eq!(
        repo.github.requests().last().map(String::as_str),
        Some(address)
    );
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    let run = repo.deploy_job(&["deploy", address, "--commit", &commit]);
    assert_eq!(
        run.status, 0,
        "the deploy job of {address} failed:\n{}",
        run.err
    );
    run.out
}

/// The tools of the tutorial, with the names of their programs.
const TOOLS: [(&str, &[&str]); 3] = [
    ("node", &["node", "npm", "npx", "corepack"]),
    ("python", &["python", "python3", "pip", "pip3"]),
    ("uv", &["uv", "uvx"]),
];

/// Step 1 of the tutorial: `urepo init` in a repository with no
/// `urepo.toml`, the file that the person completes, `urepo init` again,
/// the first `urepo install`, and `urepo list`. The steps after it are the
/// tests below, in the order of the tutorial.
#[test]
#[ignore = "tools: a first urepo install asks for SHA256SUMS of the pinned urepo, which the test does not serve"]
fn the_tutorial_adds_urepo() {
    let repo = Repo::acme_without_file();
    check(&repo, "init-new-repository");
    repo.write_the_file_of_acme();
    check(&repo, "init-writes-the-deploy-workflow");
    // The test serves each tool from an archive beside the repository.
    let tables: String = TOOLS
        .iter()
        .map(|(tool, programs)| support::stand_ins::tools::serve(&repo, tool, programs))
        .collect();
    repo.append("urepo.toml", &tables);
    support::stand_ins::tools::prepare_home(&repo, &repo.outside().join("home"));
    check(&repo, "install-first-time");
    check(&repo, "list");
}

#[test]
fn c_goes_from_a_change_to_a_deploy() {
    let mut repo = start();

    // 1. A small change to c.
    repo.append("c/index.html", "<p>new</p>\n");
    check(&repo, "run-after-change-to-c");
    let sha = repo.commit("3e1f0c2");

    // The check of the merge builds c, and the deploy takes that build: c is
    // built one time for the commit.
    let check_run = repo.urepo(&["run"]);
    assert_eq!(check_run.status, 0, "{}", check_run.both());

    // While the check of the merge on main has left no marks, the deploy job
    // of dev keeps what dev runs, says what waits, and does not fail.
    let waits = repo.deploy_job(&["deploy", "all@dev"]);
    assert_eq!(waits.status, 0, "{}", waits.both());
    assert_eq!(
        waits.err,
        "c@dev waits, because the check of 3e1f0c2 on main has not passed yet.\n"
    );

    // The check of the merge passes on main, and the deploy job that follows
    // it deploys c to dev, and only c.
    repo.github.mark(&sha, &PROJECTS);
    assert_eq!(
        play_deploy(&repo, "all@dev"),
        "c@dev goes from 8d2c7f0 to 3e1f0c2. Deployed.\n"
    );
    assert_eq!(
        repo.calls_of("npm run build").len(),
        2,
        "the check and the deploy share one build: {:?}",
        repo.calls()
    );
    let dev = repo.calls_of("wrangler deploy");
    assert_eq!(dev.len(), 1);
    assert!(
        dev[0].starts_with("wrangler deploy --env dev --assets "),
        "{}",
        dev[0]
    );
    assert!(
        dev[0].ends_with("/c/dist --message urepo deploys 3e1f0c2 (in c)"),
        "{}",
        dev[0]
    );
    check(&repo, "deploy-after-change-to-c");

    // 2. Deploy c: a request from a laptop, then the deploy job.
    let mut expected = ["deploy-c-to-qa.txt", "deploy-c-to-prod.txt"]
        .into_iter()
        .flat_map(|name| support::read_golden(GOLDEN, name));
    for (address, environment) in [("c@qa", "qa"), ("c@prod", "prod")] {
        let expected = expected.next().expect("the golden file has the command");
        assert_eq!(expected.arguments, ["deploy", address]);
        let run = repo.urepo(&["deploy", address]);
        assert_eq!(run.out, repo.shown(&expected.output));
        let commit = repo
            .github
            .requested_commit()
            .expect("a request names its commit");
        let deployed = repo.deploy_job(&["deploy", address, "--commit", &commit]);
        assert_eq!(deployed.status, 0, "{}", deployed.err);
        assert!(deployed.out.ends_with("Deployed.\n"), "{}", deployed.out);
        let wrangler = repo.calls_of("wrangler deploy");
        assert!(
            wrangler.last().is_some_and(
                |call| call.starts_with(&format!("wrangler deploy --env {environment} "))
            ),
            "{wrangler:?}"
        );
    }
    // qa and prod got the build that dev runs: nothing was built again.
    assert_eq!(
        repo.calls_of("npm run build").len(),
        2,
        "{:?}",
        repo.calls()
    );
    let status = repo.urepo(&["deploy"]);
    assert_eq!(
        status.out,
        "project   dev       qa        prod\na         8d2c7f0   8d2c7f0   8d2c7f0\nb         8d2c7f0   8d2c7f0   8d2c7f0\nc         3e1f0c2   3e1f0c2   3e1f0c2\n"
    );
}

#[test]
fn a_change_to_d_runs_the_tasks_of_each_project_that_needs_it() {
    let mut repo = start();
    repo.append("c/index.html", "<p>new</p>\n");
    assert_eq!(repo.urepo(&["run", "test"]).status, 0);
    repo.commit("3e1f0c2");

    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    check(&repo, "run-dry-run");

    repo.fail("d");
    let expected = support::read_golden(GOLDEN, "run-failed.txt").remove(0);
    let failed = repo.urepo(&["run", "test"]);
    assert_eq!(failed.status, 1);
    assert_eq!(failed.out, repo.shown(&expected.output));
    repo.heal("d");

    // 3. A small change to a and to d.
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    check(&repo, "run-after-change-to-a-and-d");
    repo.commit("7b9d4a5");

    // 5. A small change to b.
    repo.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    check(&repo, "run-after-change-to-b");
}

#[test]
fn a_and_b_go_from_a_change_to_a_deploy() {
    let mut repo = start();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    play_deploy(&repo, "all@dev");
    for address in ["c@qa", "c@prod"] {
        request_and_play(&repo, address);
    }

    // 3. A small change to a and to d, merged and deployed to dev.
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    let sha = repo.commit("7b9d4a5");
    repo.github.mark(&sha, &PROJECTS);
    play_deploy(&repo, "all@dev");
    check(&repo, "deploy-after-change-to-a-and-d");

    // 4. Deploy a.
    for expected in [
        "deploy-a-to-qa.txt",
        "deploy-a-to-prod.txt",
        "deploy-after-a-to-prod.txt",
    ]
    .into_iter()
    .flat_map(|name| support::read_golden(GOLDEN, name))
    {
        let words = expected.words();
        if let [_, address] = words.as_slice() {
            let run = repo.urepo(&words);
            assert_eq!(run.out, repo.shown(&expected.output));
            let commit = repo
                .github
                .requested_commit()
                .expect("a request names its commit");
            let deployed = repo.deploy_job(&["deploy", address, "--commit", &commit]);
            assert_eq!(deployed.status, 0, "{}", deployed.err);
        } else {
            let run = repo.urepo(&words);
            assert_eq!(run.out, repo.shown(&expected.output));
        }
    }

    // 5. A small change to b, merged and deployed to dev.
    repo.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    let sha = repo.commit("a4c2e88");
    repo.github.mark(&sha, &PROJECTS);
    play_deploy(&repo, "all@dev");
    check(&repo, "deploy-status");
    check(&repo, "deploy-b-to-qa");
}
