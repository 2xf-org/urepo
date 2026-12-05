//! The acceptance test: the example of the design, from a change to a
//! deploy, with the real `urepo` in a git repository made from
//! `examples/acme`.
//!
//! A simulated GitHub on a local port plays the check and deploy workflows,
//! and stand-in programs on a private `PATH` take the place of `uv`, `npm`,
//! and `wrangler`. Each output is held against its golden file, which is a
//! copy of the design.

#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test makes a real repository, starts the real urepo, and serves a simulated GitHub"
)]

mod acme;
mod github;
mod golden;

use crate::acme::Acme;

/// The projects of `acme`.
const PROJECTS: [&str; 4] = ["a", "b", "c", "d"];

/// The projects of `acme` that are deployed.
const DEPLOYED: [&str; 3] = ["a", "b", "c"];

/// The environments of `acme`.
const ENVIRONMENTS: [&str; 3] = ["dev", "qa", "prod"];

/// `acme` as the example starts: every environment runs commit `8d2c7f0`
/// of each project, and each task ran one time.
fn start() -> Acme {
    let acme = Acme::new();
    let start = acme.urepo(&["run"]);
    assert_eq!(start.status, 0, "{}{}", start.out, start.err);
    let sha = git_head(&acme);
    for project in DEPLOYED {
        for environment in ENVIRONMENTS {
            acme.github.deployed(project, environment, &sha);
        }
    }
    acme
}

fn git_head(acme: &Acme) -> String {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(acme.root())
        .output()
        .expect("git starts");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Plays the deploy workflow for `address`, and checks that it deploys.
fn play_deploy(acme: &Acme, address: &str) -> String {
    let run = acme.deploy_job(&["deploy", address]);
    assert_eq!(
        run.status, 0,
        "the deploy job of {address} failed:\n{}",
        run.err
    );
    run.out
}

/// The calls of the stand-in `program` that start with `start`.
fn calls(acme: &Acme, start: &str) -> Vec<String> {
    acme.calls()
        .into_iter()
        .filter(|call| call.starts_with(start))
        .collect()
}

#[test]
fn help_is_the_help_of_the_design() {
    let acme = Acme::new();
    golden::check(&acme, "help");
    golden::check(&acme, "run-help");
}

#[test]
fn list_shows_the_projects_and_where_each_link_and_task_comes_from() {
    let acme = start();
    golden::check(&acme, "list");
    golden::check(&acme, "list-a");
}

#[test]
fn a_word_that_is_a_project_and_a_task_is_not_guessed() {
    let mut acme = Acme::new();
    acme.write(
        "docs/package.json",
        r#"{"name": "docs", "scripts": {"docs": "vitepress build"}}"#,
    );
    acme.commit("docs");
    for expected in golden::read("run-docs") {
        let arguments: Vec<&str> = expected.arguments.iter().map(String::as_str).collect();
        let run = acme.urepo(&arguments);
        assert_eq!(run.status, 2);
        assert_eq!(run.err, expected.output);
    }
}

#[test]
fn c_goes_from_a_change_to_a_deploy() {
    let mut acme = start();

    // 1. A small change to c.
    acme.append("c/index.html", "<p>new</p>\n");
    golden::check(&acme, "example-1-run");
    let sha = acme.commit("3e1f0c2");

    // The check of the merge builds c, and the deploy takes that build: c is
    // built one time for the commit.
    let check = acme.urepo(&["run"]);
    assert_eq!(check.status, 0, "{}{}", check.out, check.err);

    // The deploy job refuses a commit whose check left no marks on main.
    let refused = acme.deploy_job(&["deploy", "all@dev"]);
    assert_eq!(refused.status, 1, "{}", refused.out);
    assert_eq!(
        refused.err,
        "c@dev cannot take 3e1f0c2: no check of 3e1f0c2 on main left marks\n  fix: run the check of 3e1f0c2 on main again\n"
    );

    // The check of the merge passes on main, and the deploy job that follows
    // it deploys c to dev, and only c.
    acme.github.mark(&sha, &PROJECTS);
    assert_eq!(
        play_deploy(&acme, "all@dev"),
        "c@dev goes from 8d2c7f0 to 3e1f0c2. Deployed.\n"
    );
    assert_eq!(
        calls(&acme, "npm run build").len(),
        2,
        "the check and the deploy share one build: {:?}",
        acme.calls()
    );
    let dev = calls(&acme, "wrangler deploy");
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
    golden::check(&acme, "example-1-deploy");

    // 2. Deploy c: a request from a laptop, then the deploy job.
    let mut expected = golden::read("example-2-deploy").into_iter();
    for (address, environment) in [("c@qa", "qa"), ("c@prod", "prod")] {
        let expected = expected.next().expect("the golden file has the command");
        assert_eq!(expected.arguments, ["deploy", address]);
        let run = acme.urepo(&["deploy", address]);
        assert_eq!(run.status, 0, "{}", run.err);
        assert_eq!(run.out, expected.output);
        assert_eq!(
            acme.github.requests().last().map(String::as_str),
            Some(address)
        );
        let commit = acme
            .github
            .requested_commit()
            .expect("a request names its commit");
        let run = acme.deploy_job(&["deploy", address, "--commit", &commit]);
        assert_eq!(
            run.status, 0,
            "the deploy job of {address} failed:\n{}",
            run.err
        );
        let deployed = run.out;
        assert!(deployed.ends_with("Deployed.\n"), "{deployed}");
        let wrangler = calls(&acme, "wrangler deploy");
        assert!(
            wrangler.last().is_some_and(
                |call| call.starts_with(&format!("wrangler deploy --env {environment} "))
            ),
            "{wrangler:?}"
        );
    }
    // qa and prod got the build that dev runs: nothing was built again.
    assert_eq!(calls(&acme, "npm run build").len(), 2, "{:?}", acme.calls());
    let status = acme.urepo(&["deploy"]);
    assert_eq!(
        status.out,
        "project   dev       qa        prod\na         8d2c7f0   8d2c7f0   8d2c7f0\nb         8d2c7f0   8d2c7f0   8d2c7f0\nc         3e1f0c2   3e1f0c2   3e1f0c2\n"
    );
}

#[test]
fn a_change_to_d_runs_the_tasks_of_each_project_that_needs_it() {
    let mut acme = start();
    acme.append("c/index.html", "<p>new</p>\n");
    assert_eq!(acme.urepo(&["run", "test"]).status, 0);
    acme.commit("3e1f0c2");

    acme.append("d/prices.py", "\n\nTAX = 0.2\n");
    golden::check(&acme, "run-dry-run");

    acme.fail("d");
    let expected = golden::read("run-failed").remove(0);
    let failed = acme.urepo(&["run", "test"]);
    assert_eq!(failed.status, 1);
    assert_eq!(failed.out, acme.shown(&expected.output));
    acme.heal("d");

    // 3. A small change to a and to d.
    acme.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    golden::check(&acme, "example-3-run");
    acme.commit("7b9d4a5");

    // 5. A small change to b.
    acme.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    golden::check(&acme, "example-5-run");
}

#[test]
#[ignore = "wave 2: a and b deploy with urepo-deploy-railway"]
fn a_and_b_go_from_a_change_to_a_deploy() {
    let mut acme = start();
    acme.append("c/index.html", "<p>new</p>\n");
    let sha = acme.commit("3e1f0c2");
    acme.github.mark(&sha, &PROJECTS);
    play_deploy(&acme, "all@dev");
    for address in ["c@qa", "c@prod"] {
        acme.urepo(&["deploy", address]);
        play_deploy(&acme, address);
    }

    // 3. A small change to a and to d, merged and deployed to dev.
    acme.append("d/prices.py", "\n\nTAX = 0.2\n");
    acme.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    let sha = acme.commit("7b9d4a5");
    acme.github.mark(&sha, &PROJECTS);
    play_deploy(&acme, "all@dev");
    golden::check(&acme, "example-3-deploy");

    // 4. Deploy a.
    for expected in golden::read("example-4-deploy") {
        let arguments: Vec<&str> = expected.arguments.iter().map(String::as_str).collect();
        let run = acme.urepo(&arguments);
        assert_eq!(run.out, acme.shown(&expected.output));
        if let [_, address] = arguments.as_slice() {
            play_deploy(&acme, address);
        }
    }

    // 5. A small change to b, merged and deployed to dev.
    acme.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    let sha = acme.commit("a4c2e88");
    acme.github.mark(&sha, &PROJECTS);
    play_deploy(&acme, "all@dev");
    golden::check(&acme, "deploy-live");
    golden::check(&acme, "example-5-deploy");
}
