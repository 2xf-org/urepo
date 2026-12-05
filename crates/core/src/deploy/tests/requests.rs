//! Approvals, `--force`, a rollback, and `all@<environment>` in the order
//! of the links.

use super::*;

/// The person `login`, as the forge tells it.
fn person(login: &str) -> Option<Person> {
    Some(Person {
        login: login.to_owned(),
        again: None,
    })
}

/// The environments of the tests, where `mara` approves each deploy to
/// `prod`.
fn approving() -> Config {
    let mut config = config(false);
    config.environments[2].approve = vec!["mara".to_owned()];
    config
}

/// A forge where `qa` runs `CHANGE_D` of `c`, and `login` asks.
fn forge_with_qa(here: bool, login: &str) -> TestForge {
    let mut forge = forge(here, &["a", "c", "d"]);
    forge.person = person(login);
    let mut held = forge.held();
    for environment in ["dev", "qa"] {
        let id = held.deployments.len().to_string();
        held.deployments.push(DeployRecord {
            id,
            environment: environment.to_owned(),
            build: Build {
                project: "c".to_owned(),
                commit: commit(CHANGE_D),
                digest: "sha256:c".to_owned(),
                keep: Vec::new(),
                image: Some("registry/c@sha256:c".to_owned()),
            },
            state: DeployState::Succeeded,
            by: None,
            force: None,
        });
    }
    drop(held);
    forge
}

fn ask(
    world: &mut World,
    config: &Config,
    extensions: &Extensions,
    address: &str,
    options: &Options,
) -> Result<Deploys, DeployError> {
    deploy_with(
        world,
        &TestHistory::default(),
        &projects(),
        config,
        extensions,
        &TestTasks::default(),
        address,
        options,
    )
}

#[test]
fn a_request_from_a_person_that_approve_does_not_name_waits() {
    sim::check(|world| {
        let forge = forge_with_qa(false, "ann");
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let deploys = ask(
            world,
            &approving(),
            &extensions,
            "c@prod",
            &Options::default(),
        )
        .unwrap();
        let step = &deploys.steps[0];
        assert_eq!(step.action, Action::Waiting);
        assert_eq!(step.by, ["mara"]);
        assert_eq!(held.lock().unwrap().requests, ["c@prod 7b9d4a5"]);
    });
}

#[test]
fn only_a_named_person_approves() {
    sim::check(|world| {
        let forge = forge_with_qa(false, "ann");
        let held = Arc::clone(&forge.held);
        let asking = extensions(forge, None);
        let approve = Options {
            approve: true,
            ..Options::default()
        };
        let refused = ask(world, &approving(), &asking, "c@prod", &approve).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "ann cannot approve a deploy to prod\n  fix: ask mara to run urepo deploy c@prod --approve"
        );
        assert!(held.lock().unwrap().requests.is_empty());
        let named = extensions(forge_with_qa(false, "mara"), None);
        let approved = ask(world, &approving(), &named, "c@prod", &approve).unwrap();
        assert_eq!(approved.steps[0].action, Action::Approved);
        assert_eq!(approved.steps[0].by, ["mara"]);
        let refused = ask(world, &config(false), &asking, "c@prod", &approve).unwrap_err();
        assert!(
            matches!(refused, DeployError::NoApproval { .. }),
            "{refused}"
        );
    });
}

#[test]
fn a_deploy_job_for_a_person_that_approve_does_not_name_records_it_and_does_not_run_it() {
    sim::check(|world| {
        let forge = forge_with_qa(true, "ann");
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let options = Options {
            commit: Some(commit(CHANGE_D)),
            ..Options::default()
        };
        let deploys = ask(world, &approving(), &extensions, "c@prod", &options).unwrap();
        assert_eq!(deploys.steps[0].action, Action::Waiting);
        let held = held.lock().unwrap();
        let last = held.deployments.last().unwrap();
        assert_eq!(
            (last.environment.as_str(), last.state, last.by.as_deref()),
            ("prod", DeployState::Waiting, Some("ann"))
        );
    });
}

#[test]
fn a_person_that_cannot_be_told_is_refused_where_someone_approves() {
    sim::check(|world| {
        let mut forge = forge_with_qa(false, "ann");
        forge.person = None;
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let refused = ask(
            world,
            &approving(),
            &extensions,
            "c@prod",
            &Options::default(),
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            "the forge cannot tell who asks\n  fix: log in"
        );
        assert!(held.lock().unwrap().requests.is_empty());
    });
}

#[test]
fn force_skips_only_the_second_rule_and_says_who_and_why() {
    sim::check(|world| {
        let forge = forge_with_qa(true, "mara");
        let held = Arc::clone(&forge.held);
        {
            let mut held = held.lock().unwrap();
            let id = held.deployments.len().to_string();
            held.deployments.push(DeployRecord {
                id,
                environment: "qa".to_owned(),
                build: Build {
                    project: "c".to_owned(),
                    commit: commit(CHANGE_C),
                    digest: "sha256:hotfix".to_owned(),
                    keep: Vec::new(),
                    image: Some("registry/c@sha256:hotfix".to_owned()),
                },
                state: DeployState::Failed,
                by: None,
                force: None,
            });
        }
        let extensions = extensions(forge, None);
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let forced = Options {
            commit: Some(commit(CHANGE_C)),
            force: Some("hotfix".to_owned()),
            ..Options::default()
        };
        let deploys = deploy_with(
            world,
            &TestHistory {
                checkout: Some(commit(CHANGE_C)),
                ..TestHistory::default()
            },
            &projects(),
            &config(false),
            &extensions,
            &TestTasks::default(),
            "c@prod",
            &forced,
        )
        .unwrap();
        let step = &deploys.steps[0];
        assert_eq!(
            (step.action, step.source, step.by.as_slice()),
            (Action::Deployed, Source::Never, &["mara".to_owned()][..])
        );
        let last = held.lock().unwrap().deployments.last().unwrap().clone();
        assert_eq!(last.force.as_deref(), Some("hotfix"));
        assert_eq!(last.by.as_deref(), Some("mara"));
        held.lock()
            .unwrap()
            .marks
            .get_mut(&commit(CHANGE_C))
            .unwrap()
            .projects
            .insert("c".to_owned(), Mark::Failed);
        let refused = ask(world, &config(false), &extensions, "c@qa", &forced).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "c@qa cannot take 3e1f0c2: the check of c failed at 3e1f0c2\n  fix: correct c, and merge the fix"
        );
    });
}

#[test]
fn a_rollback_takes_a_build_that_the_environment_before_ran() {
    sim::check(|world| {
        let forge = forge_with_qa(false, "mara");
        let extensions = extensions(forge, None);
        let options = Options {
            commit: Some(commit(START)),
            ..Options::default()
        };
        let deploys = ask(world, &config(false), &extensions, "c@prod", &options).unwrap();
        let step = &deploys.steps[0];
        assert_eq!(
            (step.action, step.source, step.to.short()),
            (Action::Runs, Source::Ran, START)
        );
        let deploys = ask(world, &config(false), &extensions, "c@qa", &options).unwrap();
        let step = &deploys.steps[0];
        assert_eq!(
            (
                step.action,
                step.source,
                step.from.as_ref().map(Commit::short)
            ),
            (Action::Requested, Source::Ran, Some(CHANGE_D))
        );
    });
}

#[test]
fn a_project_that_is_not_deployed_is_refused_in_every_environment() {
    sim::check(|world| {
        let extensions = extensions(forge(false, &["a", "c", "d"]), None);
        for address in ["d@dev", "d@qa", "d@prod"] {
            let refused = ask(
                world,
                &config(false),
                &extensions,
                address,
                &Options::default(),
            );
            assert!(
                matches!(refused, Err(DeployError::NotDeployed { .. })),
                "{address}: {refused:?}"
            );
        }
    });
}

#[test]
fn all_deploys_each_project_after_the_projects_that_it_needs_and_the_others_together() {
    sim::check(|world| {
        let forge = forge(true, &["a", "b", "c", "d"]);
        for marks in forge.held().marks.values_mut() {
            marks.projects.insert("b".to_owned(), Mark::Passed);
        }
        let deploy = Arc::new(TestDeploy {
            seconds: 5,
            ..test_deploy(None, None)
        });
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(Shared(Arc::clone(&deploy)))],
            forge: Box::new(forge),
            services: Box::new(NoServices),
        };
        for project in ["a", "b", "c"] {
            world
                .files_mut()
                .write(format!("/repo/{project}/dist/index.html"), project);
        }
        let deploys = deploy_with(
            world,
            &TestHistory::default(),
            &linked(),
            &config(false),
            &extensions,
            &TestTasks::default(),
            "all@dev",
            &Options::default(),
        )
        .unwrap();
        assert_eq!(
            shown(&deploys.steps),
            [
                "c@dev 8d2c7f0 to 7b9d4a5 Deployed",
                "a@dev 8d2c7f0 to 7b9d4a5 Deployed",
                "b@dev none to 7b9d4a5 Deployed"
            ]
        );
        let spans = deploy.spans.lock().unwrap();
        let span = |address: &str| {
            spans
                .iter()
                .find(|(found, _, _)| found == address)
                .map(|(_, start, end)| (*start, *end))
                .unwrap()
        };
        let (a_start, a_end) = span("a@dev");
        let (b_start, _) = span("b@dev");
        let (c_start, c_end) = span("c@dev");
        assert!(b_start >= a_end, "b goes after a, which it needs");
        assert!(c_start < a_end && a_start < c_end, "a and c go together");
    });
}

/// `--commit` names one whole commit of the repository, or is refused: a
/// commit that is not there with one error and one fix, and digits that
/// name two commits with both to choose from.
#[test]
fn a_commit_is_one_whole_commit_of_the_repository_or_is_refused() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let history = TestHistory {
            more: vec![Change {
                commit: commit("3e1f9aa"),
                parent: None,
                files: vec!["d/prices.py".to_owned()],
            }],
            ..TestHistory::default()
        };
        let named = |world: &mut World, digits: &str| {
            deploy_with(
                world,
                &history,
                &projects(),
                &config(false),
                &extensions,
                &tasks,
                "c@qa",
                &Options {
                    commit: Some(commit(digits)),
                    ..Options::default()
                },
            )
            .unwrap_err()
            .to_string()
        };
        assert_eq!(
            named(world, "0000000000000000000000000000000000000000"),
            "0000000000000000000000000000000000000000 names no commit of this repository\n  fix: git fetch origin main, and give a commit of main"
        );
        assert_eq!(
            named(world, "3e1f"),
            "3e1f names more than one commit: 3e1f0c2, 3e1f9aa\n  fix: give more digits, such as 3e1f0c2"
        );
    });
}

/// In the job of a request of `all`, a project whose environment before
/// runs a newer commit than the request showed is refused, and the others
/// go.
#[test]
fn the_job_of_all_deploys_only_what_the_request_showed() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        deploy(world, &config(false), &extensions, &tasks, &["c@dev"])[0]
            .as_ref()
            .unwrap();
        let results = deploy_all(
            world,
            &TestHistory::default(),
            &projects(),
            &config(false),
            &extensions,
            &tasks,
            &[&format!("all@qa {START}")],
        );
        let deploys = results[0].as_ref().unwrap();
        assert!(deploys.steps.is_empty(), "{:?}", deploys.steps);
        let held: Vec<String> = deploys
            .held
            .iter()
            .map(|held| match &held.why {
                Why::Failed(error) => format!("{} {error}", held.project),
                why => format!("{} {why:?}", held.project),
            })
            .collect();
        assert_eq!(
            held,
            [
                "c c@qa cannot take 7b9d4a5: the request showed what dev ran at 8d2c7f0, and dev runs a newer commit now\n  fix: urepo deploy all@qa"
            ]
        );
    });
}

/// A project that no environment runs yet is not behind in a later
/// environment: `all@qa` deploys the others, and fails for nothing.
#[test]
fn all_at_a_later_environment_skips_a_project_that_is_new() {
    sim::check(|world| {
        let mut projects = projects();
        projects.push(project("e", &[], /* deployed */ true));
        let extensions = extensions(forge(true, &["a", "c", "d", "e"]), None);
        let tasks = TestTasks::default();
        let results = deploy_all(
            world,
            &TestHistory::default(),
            &projects,
            &config(false),
            &extensions,
            &tasks,
            &["all@qa"],
        );
        let deploys = results[0].as_ref().unwrap();
        assert!(deploys.held.is_empty(), "{:?}", deploys.held);
        assert!(!deploys.failed());
    });
}
