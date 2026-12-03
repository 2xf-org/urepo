//! The release rules and the release commands, one by one, in the simulator.

use std::path::Path;
use std::sync::{Arc, Mutex};

use urepo_core::model::{Commit, DryRun, Gate, ReleaseAddress};
use urepo_core::release::{
    CiApplyView, GateReport, GateState, PlanOutput, ReleaseError, ReleaseOutcome, TasksOutcome,
};
use urepo_core::{Error, ExitStatus, Exits, Fault};
use urepo_sys::sim::{Behaviour, World};

use crate::support::release::{self, Lab, RunState};
use crate::support::world::ROOT;

fn standard() -> (World, Lab) {
    let mut world = World::new(5);
    let lab = Lab::standard(5);
    lab.install(&mut world);
    (world, lab)
}

fn apply(lab: &Lab, world: &mut World, address: &str) -> CiApplyView {
    lab.apply(world, address, DryRun::Off)
        .finished()
        .expect("no faults")
        .expect("the reconciler reports")
}

fn gate(view: &CiApplyView, gate: Gate) -> &GateReport {
    view.release
        .gates
        .iter()
        .find(|report| report.gate == gate)
        .expect("every gate is reported")
}

fn address(text: &str) -> ReleaseAddress {
    text.parse().expect("a release address")
}

/// Pushes a change to `project`, passes its checks, and releases it to
/// `staging`; returns the change.
fn in_staging(lab: &Lab, world: &mut World, project: &str) -> Commit {
    let change = lab.ledger().push(&[project]);
    lab.ledger().pass_all();
    let view = apply(lab, world, &format!("{project}@staging"));
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    change
}

/// A change of `a` live in `staging` and requested for `prod` by `felipe`.
fn ready_for_prod(lab: &Lab, world: &mut World) -> Commit {
    let change = in_staging(lab, world, "a");
    lab.ledger().requested("a", "prod", &change, "felipe", None);
    change
}

#[test]
fn an_automatic_environment_takes_the_newest_tested_commit_without_a_request() {
    let (mut world, lab) = standard();
    let first = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let second = lab.ledger().push(&["a"]);
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.desired.as_ref(), Some(&first), "{view:?}");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(view.release.requested_by, None);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.desired.as_ref(), Some(&second));
    assert_eq!(lab.ledger().live("a", "staging"), Some(second));
}

#[test]
fn an_automatic_environment_never_rolls_back_to_an_older_passing_commit() {
    let (mut world, lab) = standard();
    let live = in_staging(&lab, &mut world, "a");
    lab.ledger().push(&["a"]);
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.desired.as_ref(), Some(&live));
    assert_eq!(view.release.outcome, ReleaseOutcome::Live);
}

#[test]
fn a_change_to_a_dependency_moves_the_dependent() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "b@staging");
    assert_eq!(view.release.desired.as_ref(), Some(&change));
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
}

#[test]
fn a_request_is_the_newest_dispatched_run_on_main_that_did_not_fail() {
    let (mut world, lab) = standard();
    let older = in_staging(&lab, &mut world, "a");
    let newer = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    {
        let mut ledger = lab.ledger();
        ledger.requested("a", "prod", &older, "mara", None);
        ledger.end_runs(RunState::Succeeded);
        ledger.requested("a", "prod", &newer, "felipe", None);
        ledger.end_runs(RunState::Failed);
        let name = release::inputs("a", "prod", &newer, None).run_name();
        ledger.start_run(name.clone(), "mallory", "feature");
        let run = ledger.start_run(name.clone(), "mallory", "main");
        ledger.runs[usize::try_from(run - 1).unwrap()].event = "push".to_owned();
        ledger.start_run(format!("{name} extra"), "mallory", "main");
    }
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.desired.as_ref(), Some(&older));
    assert_eq!(view.release.requested_by.as_deref(), Some("mara"));
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);

    lab.ledger().requested("a", "prod", &newer, "felipe", None);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(
        view.release.desired.as_ref(),
        Some(&newer),
        "a running run counts"
    );
    assert_eq!(view.release.requested_by.as_deref(), Some("felipe"));
}

#[test]
fn a_request_names_its_commit_by_any_abbreviation_of_main() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let short: Commit = change.as_str()[..10].parse().unwrap();
    lab.ledger().requested("a", "prod", &short, "felipe", None);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.desired.as_ref(), Some(&change));
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(lab.ledger().live("a", "prod"), Some(change));
}

#[test]
fn a_request_for_a_commit_off_main_desires_nothing() {
    let (mut world, lab) = standard();
    let stranger: Commit = "beefbeef".parse().unwrap();
    lab.ledger()
        .requested("a", "prod", &stranger, "felipe", None);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Nothing);
    let reason = view.release.reason.unwrap_or_default();
    assert!(reason.contains("not a commit of `main`"), "{reason}");
}

#[test]
fn live_is_the_newest_deployment_whose_newest_status_is_a_success() {
    let (mut world, lab) = standard();
    let live = in_staging(&lab, &mut world, "a");
    let failed = lab.ledger().push(&["a"]);
    lab.ledger().deploy("a", "staging", &failed, false);
    lab.ledger().deploy("b", "staging", &failed, true);
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.live.as_ref(), Some(&live));
}

#[test]
fn checks_hold_a_release_until_every_dependency_is_tested() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass("b", &change);
    lab.ledger().requested("b", "prod", &change, "felipe", None);
    let view = apply(&lab, &mut world, "b@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    let checks = gate(&view, Gate::Checks);
    assert_eq!(checks.state, GateState::Held);
    assert!(checks.reason.contains("of a"), "{}", checks.reason);
    assert_eq!(
        view.exit_status(),
        ExitStatus::Success,
        "a held release is no failure"
    );
    assert!(lab.ledger().applies.is_empty());
}

#[test]
fn after_holds_until_the_target_is_live_in_the_preceding_environment() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger().requested("a", "prod", &change, "felipe", None);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    assert!(view.release.reason.unwrap().contains("not live in staging"));
    apply(&lab, &mut world, "a@staging");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(gate(&view, Gate::After).state, GateState::Passed);
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
}

#[test]
fn a_request_waives_after_with_its_reason() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger()
        .requested("a", "prod", &change, "felipe", Some("staging is down"));
    let view = apply(&lab, &mut world, "a@prod");
    let after = gate(&view, Gate::After);
    assert_eq!(after.state, GateState::Waived);
    assert_eq!(after.reason, "staging is down");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
}

fn skipping_lab() -> (World, Lab) {
    let root = r#"[workspace]
name  = "skip"
urepo = "0.1.0"

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after = "qa"
"#;
    let table = |environment: &str, extra: &str| {
        format!(
            "[release.{environment}]\napply = \"deploy {{project}} {{environment}} {{commit}}\"\n{extra}"
        )
    };
    let a = format!(
        "[project]\nname = \"a\"\n\n{}\n{}\n{}",
        table("dev", ""),
        table("qa", ""),
        table("prod", "")
    );
    let b = format!(
        "[project]\nname = \"b\"\n\n{}\n{}",
        table("dev", ""),
        table("prod", "after = \"dev\"\n")
    );
    let c = format!(
        "[project]\nname = \"c\"\n\n{}\n{}",
        table("qa", "after = false\n"),
        table("prod", "")
    );
    let files = vec![
        (format!("{ROOT}/.urepo/urepo.toml"), root.to_owned()),
        (format!("{ROOT}/a/urepo.toml"), a),
        (format!("{ROOT}/b/urepo.toml"), b),
        (format!("{ROOT}/c/urepo.toml"), c),
        (
            format!("{ROOT}/d/urepo.toml"),
            format!("[project]\nname = \"d\"\n\n{}", table("prod", "")),
        ),
    ];
    let mut world = World::new(1);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &[]), ("c", &[]), ("d", &[])]);
    lab.install(&mut world);
    (world, lab)
}

#[test]
fn a_project_skips_an_environment_with_after_in_its_own_table() {
    let (mut world, lab) = skipping_lab();
    lab.ledger().pass_all();
    let genesis = lab.ledger().head();
    apply(&lab, &mut world, "b@dev");
    lab.ledger()
        .requested("b", "prod", &genesis, "felipe", None);
    let view = apply(&lab, &mut world, "b@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert!(gate(&view, Gate::After).reason.contains("live in dev"));
}

#[test]
fn after_false_makes_a_release_follow_no_environment() {
    let (mut world, lab) = skipping_lab();
    lab.ledger().pass_all();
    let genesis = lab.ledger().head();
    lab.ledger().requested("c", "qa", &genesis, "felipe", None);
    let view = apply(&lab, &mut world, "c@qa");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    let after = gate(&view, Gate::After);
    assert_eq!(after.state, GateState::Absent);
    assert!(
        after.reason.contains("follows no environment"),
        "{}",
        after.reason
    );
}

#[test]
fn a_project_missing_from_the_preceding_environment_is_held_with_the_way_out() {
    let (mut world, lab) = skipping_lab();
    lab.ledger().pass_all();
    let genesis = lab.ledger().head();
    lab.ledger()
        .requested("d", "prod", &genesis, "felipe", None);
    let view = apply(&lab, &mut world, "d@prod");
    let after = gate(&view, Gate::After);
    assert_eq!(after.state, GateState::Held, "{}", after.reason);
    assert!(after.reason.contains("`false`"), "{}", after.reason);
}

#[test]
fn a_failed_apply_records_nothing_and_exits_1() {
    let (mut world, lab) = standard();
    let live = in_staging(&lab, &mut world, "a");
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger().fail_applies.insert("staging:a".to_owned());
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert_eq!(view.exit_status(), ExitStatus::TaskFailed);
    assert_eq!(view.release.reason.as_deref(), Some("`apply` failed"));
    assert_eq!(lab.ledger().live("a", "staging"), Some(live));
    assert_eq!(lab.ledger().deployments.len(), 1);
}

#[test]
fn a_release_prepares_its_checkout_before_it_applies() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(view.release.prepare, Some(TasksOutcome::Succeeded));
    assert_eq!(
        lab.ledger().prepared,
        [(Path::new(ROOT).to_path_buf(), vec!["a:build".to_owned()])]
    );
}

#[test]
fn a_failing_prepare_fails_the_release_before_it_applies() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    lab.ledger().fail_prepare = true;
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert_eq!(
        view.release.reason.as_deref(),
        Some("a task of `prepare` failed")
    );
    assert!(
        lab.ledger()
            .applies
            .iter()
            .all(|line| !line.contains(" prod "))
    );
    assert_eq!(lab.ledger().live("a", "prod"), None);
}

#[test]
fn a_dry_run_evaluates_everything_and_applies_nothing() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    let view = lab
        .apply(&mut world, "a@prod", DryRun::On)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.release.outcome, ReleaseOutcome::WouldApply);
    assert_eq!(view.release.gates.len(), 2);
    let ledger = lab.ledger();
    assert!(ledger.prepared.is_empty());
    assert_eq!(ledger.live("a", "prod"), None);
}

#[test]
fn an_image_placeholder_takes_the_trusted_digest_or_holds_checks() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "[release.staging]\napply = \"deploy {project} {environment} {commit}\"",
        "[release.staging]\napply = \"ship {image:api}\"",
        1,
    );
    let mut world = World::new(4);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    let shipped = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shipped);
    world.process(move |invocation| {
        let script = invocation.script()?;
        script.starts_with("ship ").then(|| {
            seen.lock().unwrap().push(script.to_owned());
            Behaviour::exit(0)
        })
    });
    lab.install(&mut world);
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    assert!(gate(&view, Gate::Checks).reason.contains("image `api`"));
    lab.ledger().images.insert(
        ("a".to_owned(), "api".to_owned(), change),
        "sha256:41d7".to_owned(),
    );
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(*shipped.lock().unwrap(), ["ship sha256:41d7"]);
}

/// A release command runs in the release job, so it sees the deployment
/// credentials whatever the deploy tooling calls them.
#[test]
fn a_release_command_sees_the_callers_whole_environment() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "[release.staging]\napply = \"deploy {project} {environment} {commit}\"",
        "[release.staging]\napply = \"ship\"",
        1,
    );
    let mut world = World::new(4);
    world.set_variable("FLY_API_TOKEN", "secret");
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    let tokens = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&tokens);
    world.process(move |invocation| {
        let script = invocation.script()?;
        (script == "ship").then(|| {
            let token = invocation.variable("FLY_API_TOKEN").map(str::to_owned);
            seen.lock().unwrap().push(token);
            Behaviour::exit(0)
        })
    });
    lab.install(&mut world);
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(*tokens.lock().unwrap(), [Some("secret".to_owned())]);
}

#[test]
fn the_list_names_the_releases_whose_gates_pass_and_holds_the_rest() {
    let (mut world, lab) = standard();
    lab.ledger().pass_all();
    for project in ["a", "b", "c"] {
        apply(&lab, &mut world, &format!("{project}@staging"));
    }
    let change = lab.ledger().push(&["c"]);
    lab.ledger().pass_all();
    lab.ledger().requested("c", "prod", &change, "felipe", None);
    world.set_variable("GITHUB_STEP_SUMMARY", "/runner/summary");
    let listed = lab.list(&mut world).finished().unwrap().unwrap();
    let entries: Vec<(&str, &str)> = listed
        .releases
        .iter()
        .map(|release| (release.id.as_str(), release.group.as_str()))
        .collect();
    assert_eq!(entries, [("c@staging", "urepo-staging-c")]);
    let json = serde_json::to_value(&listed.releases[0]).unwrap();
    assert_eq!(json["env"], "staging");
    assert_eq!(json["runner"], "ubuntu-latest");
    assert_eq!(listed.held.len(), 1);
    assert_eq!(listed.held[0].gate.gate, Gate::After);
    let summary = world.files().read("/runner/summary").expect("the summary");
    let summary = String::from_utf8(summary.to_vec()).unwrap();
    assert!(summary.contains("| `c@prod` |"), "{summary}");
    assert!(summary.contains("| after |"), "{summary}");
}

#[test]
fn a_pending_release_runs_on_its_tables_runner() {
    let mut files = release::standard_files();
    files[2].1 = files[2].1.replacen(
        "[release.staging]\n",
        "[release.staging]\nrunner = \"deploy-arm\"\n",
        1,
    );
    let mut world = World::new(5);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    lab.install(&mut world);
    lab.ledger().push(&["b"]);
    lab.ledger().pass_all();
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    let runners: Vec<(&str, &str)> = pending
        .releases
        .iter()
        .map(|release| (release.id.as_str(), release.runner.as_str()))
        .collect();
    assert!(
        runners.contains(&("b@staging", "deploy-arm")),
        "{runners:?}"
    );
}

/// The release workflow reads the matrix from the step's outputs.
#[test]
fn the_list_is_written_to_github_output() {
    let (mut world, lab) = standard();
    lab.ledger().pass_all();
    world.set_variable("GITHUB_OUTPUT", "/runner/output");
    world.files_mut().write("/runner/output", "earlier=1\n");
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    assert_eq!(
        pending.github_output.as_deref(),
        Some(Path::new("/runner/output"))
    );
    assert_eq!(pending.step_summary, None, "nothing is held");
    let written = world.files().read("/runner/output").expect("the file");
    let text = String::from_utf8(written.to_vec()).unwrap();
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("releases="))
        .unwrap_or_else(|| panic!("a releases line in {text}"));
    assert_eq!(line, serde_json::to_string(&pending.releases).unwrap());
    assert!(text.starts_with("earlier=1\n"), "{text}");
}

#[test]
fn a_plan_shows_the_target_the_commits_the_steps_and_the_gates() {
    let (mut world, lab) = standard();
    let first = in_staging(&lab, &mut world, "a");
    lab.ledger().requested("a", "prod", &first, "felipe", None);
    apply(&lab, &mut world, "a@prod");
    let second = in_staging(&lab, &mut world, "a");
    let plan = lab
        .plan(&mut world, &address("a@prod"), None)
        .expect("the plan is made");
    assert_eq!(plan.target, second, "by default the commit live in staging");
    assert_eq!(plan.live.as_ref(), Some(&first));
    assert_eq!(plan.commits, std::slice::from_ref(&second));
    assert_eq!(
        plan.steps,
        Some(PlanOutput::Text(format!(
            "would deploy a '{first}' {second}\n"
        )))
    );
    assert!(!plan.held, "{:?}", plan.gates);
    assert_eq!(lab.ledger().prepared.len(), 2, "the release and the plan");

    lab.ledger().fail_prepare = true;
    let error = lab
        .plan(&mut world, &address("a@prod"), None)
        .expect_err("the tasks of prepare fail");
    assert!(
        matches!(error, Error::Release(ReleaseError::Prepare { .. })),
        "{error}"
    );
}

#[test]
fn a_plan_of_a_commit_not_live_upstream_is_held_and_exits_3() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let plan = lab
        .plan(&mut world, &address("a@prod"), Some(&change))
        .expect("the plan is made");
    assert!(plan.held);
    assert_eq!(plan.exit_status(), ExitStatus::Held);
}

#[test]
fn a_request_dispatches_the_workflow_for_the_commit_live_upstream() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let view = lab
        .request(&mut world, "a", None, None, "mara")
        .finished()
        .unwrap()
        .expect("the request is dispatched");
    assert_eq!(view.inputs.commit, change);
    assert_eq!(view.run_name, format!("release a@prod {change}"));
    let ledger = lab.ledger();
    assert_eq!(ledger.dispatches.len(), 1);
    assert_eq!(ledger.dispatches[0].0, "main");
    let (run, inputs) = ledger
        .newest_request("a", "prod")
        .expect("the run is the request");
    assert_eq!(run.actor, "mara");
    assert_eq!(inputs.commit, change);
}

#[test]
fn a_request_names_a_commit_of_main_in_full() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    let short: Commit = change.as_str()[..12].parse().unwrap();
    let view = lab
        .request(&mut world, "a", Some(&short), Some("hotfix"), "mara")
        .finished()
        .unwrap()
        .expect("the request is dispatched");
    assert_eq!(view.inputs.commit, change);
    assert_eq!(
        view.run_name,
        format!("release a@prod {change} override after because hotfix")
    );
}

#[test]
fn a_request_refuses_what_it_cannot_ask_for() {
    let (mut world, lab) = standard();
    let head = lab.ledger().head();
    let refusal = |result: Result<_, Error>| match result {
        Err(Error::Release(error)) => error,
        Err(other) => panic!("not a release error: {other}"),
        Ok(_) => panic!("the request was dispatched"),
    };
    let none = refusal(
        lab.request(&mut world, "a", None, None, "mara")
            .finished()
            .unwrap(),
    );
    assert!(matches!(none, ReleaseError::NoTarget { .. }), "{none}");
    let stranger: Commit = "beefbeef".parse().unwrap();
    let off = refusal(
        lab.request(&mut world, "a", Some(&stranger), None, "mara")
            .finished()
            .unwrap(),
    );
    assert!(matches!(off, ReleaseError::NotOnBranch { .. }), "{off}");
    assert_eq!(off.exit_status(), ExitStatus::Invalid);
    let blank = refusal(
        lab.request(&mut world, "a", Some(&head), Some(" "), "mara")
            .finished()
            .unwrap(),
    );
    assert!(matches!(blank, ReleaseError::Override { .. }), "{blank}");
    assert!(lab.ledger().dispatches.is_empty());
}

#[test]
fn status_shows_live_desired_who_asked_and_the_gate_that_holds_it() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let newer = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger().requested("a", "prod", &newer, "mara", None);
    let projects = vec![lab.graph.project(&"a".parse().unwrap()).unwrap()];
    let view = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::status(session, capabilities, &projects).await
        })
        .expect("the status reads");
    let rows: Vec<_> = view
        .rows
        .iter()
        .map(|row| {
            (
                row.environment.as_str(),
                row.live.clone(),
                row.desired.clone(),
                row.requested_by.clone(),
                row.held_by.as_ref().map(|gate| gate.gate),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("staging", Some(change), Some(newer.clone()), None, None),
            (
                "prod",
                None,
                Some(newer),
                Some("mara".to_owned()),
                Some(Gate::After)
            ),
        ]
    );
}

#[test]
fn list_shows_past_releases_newest_first() {
    let (mut world, lab) = standard();
    let first = in_staging(&lab, &mut world, "a");
    let second = in_staging(&lab, &mut world, "a");
    let view = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::list(session, capabilities.github, &address("a@staging")).await
        })
        .expect("the list reads");
    let commits: Vec<&Commit> = view
        .releases
        .iter()
        .map(|release| &release.commit)
        .collect();
    assert_eq!(commits, [&second, &first]);
}

fn tooled_lab(installed: bool) -> (World, Lab, Arc<Mutex<Vec<String>>>) {
    const HASH: &str = "7d19c04e55ab31f8e26c0d94a7b3f15e8c20d6a49b7e13f5c8a2d0e64b91f37a";
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "[release.staging]\napply = \"deploy {project} {environment} {commit}\"",
        "[release.staging]\napply = \"ship '{from}'\"",
        1,
    );
    files[1].1.push_str("\n[tools]\npulumi = \"3.140.0\"\n");
    files.push((
        format!("{ROOT}/.urepo/urepo.lock"),
        format!(
            "v = 1\n\n[tools.pulumi.\"3.140.0\".linux-x86_64]\n\
             url  = \"https://get.pulumi.com/releases/sdk/pulumi-v3.140.0-linux-x64.tar.gz\"\n\
             hash = \"sha256:{HASH}\"\n"
        ),
    ));
    let mut world = World::new(4);
    world.set_variable("PATH", "/usr/bin");
    if installed {
        world.files_mut().write(
            format!("/home/user/.urepo/tools/pulumi-3.140.0-{HASH}/pulumi/pulumi"),
            "",
        );
    }
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    let shipped = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shipped);
    world.process(move |invocation| {
        let script = invocation.script()?;
        script.starts_with("ship ").then(|| {
            let path = invocation.variable("PATH").unwrap_or_default();
            seen.lock()
                .expect("no test panicked holding it")
                .push(format!("{script} with {path}"));
            Behaviour::exit(0)
        })
    });
    lab.install(&mut world);
    (world, lab, shipped)
}

#[test]
fn a_release_command_finds_the_projects_tools_first_on_the_path() {
    let (mut world, lab, shipped) = tooled_lab(true);
    let first = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    assert_eq!(
        apply(&lab, &mut world, "a@staging").release.outcome,
        ReleaseOutcome::Applied
    );
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    assert_eq!(
        apply(&lab, &mut world, "a@staging").release.outcome,
        ReleaseOutcome::Applied
    );
    let path = "/home/user/.urepo/tools/pulumi-3.140.0-\
                7d19c04e55ab31f8e26c0d94a7b3f15e8c20d6a49b7e13f5c8a2d0e64b91f37a/pulumi:/usr/bin";
    assert_eq!(
        *shipped.lock().unwrap(),
        [
            format!("ship '' with {path}"),
            format!("ship '{first}' with {path}"),
        ]
    );
}

#[test]
fn a_release_installs_its_missing_tools_and_stops_before_it_applies_when_it_cannot() {
    let (mut world, lab, shipped) = tooled_lab(false);
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let error = lab
        .apply(&mut world, "a@staging", DryRun::Off)
        .finished()
        .expect("no faults")
        .expect_err("no service serves pulumi");
    assert!(
        error
            .to_string()
            .starts_with("cannot download pulumi 3.140.0 from https://get.pulumi.com/"),
        "{error}"
    );
    assert_eq!(error.exit_status(), ExitStatus::Failed);
    assert!(lab.ledger().deployments.is_empty());
    assert!(shipped.lock().unwrap().is_empty());
}
