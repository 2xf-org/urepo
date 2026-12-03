//! The rules of §8 and the release commands, one by one, in the simulator.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_core::model::{Commit, DryRun, Gate, ReleaseAddress};
use urepo_core::release::{
    ACTIONS_ACCOUNT, Action, CiApplyView, DeploymentState, GateReport, GateState, InstanceOutcome,
    PlanOutput, ReleaseError, ReleaseOutcome, TasksOutcome, Waiver,
};
use urepo_core::{Error, ExitStatus, Exits, Fault};
use urepo_sys::sim::{Behaviour, World};

use crate::support::release::{self, Lab};
use crate::support::world::ROOT;

/// The standard lab in a world whose clock is inside `prod`'s window.
fn standard() -> (World, Lab) {
    let mut world = World::new(5);
    let lab = Lab::standard(5);
    lab.install(&mut world);
    world.set_wall(release::inside_window());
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

fn live(lab: &Lab, name: &str) -> Option<Commit> {
    lab.ledger().live(name).map(|(commit, _)| commit)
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

/// Records a request of `project@prod` at `target` by `felipe`, waiving
/// `waived`, and `approver`'s approval of it, as two dispatches of the
/// release workflow would.
fn requested(lab: &Lab, project: &str, target: &Commit, waived: &[&str], approver: &str) {
    let waived: Vec<Gate> = waived
        .iter()
        .map(|gate| gate.parse().expect("a gate"))
        .collect();
    let mut ledger = lab.ledger();
    ledger.recorded(project, "prod", target, "felipe", &waived);
    ledger.approved(project, "prod", approver);
}

#[test]
fn an_automatic_environment_takes_the_newest_tested_commit_without_a_file() {
    let (mut world, lab) = standard();
    let first = lab.ledger().push(&["a"]);
    let second = lab.ledger().push(&["a"]);
    lab.ledger().pass("a", &first);
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(
        view.release.desired,
        Some(first.clone()),
        "{second} is untested"
    );
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(gate(&view, Gate::Approvals).state, GateState::Absent);
    assert_eq!(live(&lab, "staging:a:east"), Some(first));
}

#[test]
fn an_automatic_environment_never_rolls_back_to_an_older_passing_commit() {
    let (mut world, lab) = standard();
    lab.ledger().pass_all();
    apply(&lab, &mut world, "a@staging");
    let genesis = lab.ledger().head();
    lab.ledger().push(&["a"]);
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Live);
    assert_eq!(view.release.desired, Some(genesis));
}

#[test]
fn a_change_to_a_dependency_moves_the_dependent() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "b@staging");
    assert_eq!(view.release.desired, Some(change));
    let view = apply(&lab, &mut world, "c@staging");
    assert_ne!(
        view.release.desired,
        Some(lab.ledger().head()),
        "c does not depend on a"
    );
}

/// Three environments, where `b` skips `qa` by setting `after` in its own
/// table, `c` releases to `qa` and `prod` only, following none, and `d`
/// releases to `prod` alone without saying what it follows.
fn skipping_lab() -> (World, Lab) {
    let root = r#"[workspace]
name    = "skip"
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
            "[release.{environment}]\napply = \"deploy {{project}} {{environment}} {{instance}} {{commit}}\"\ninstances = [\"east\", \"west\"]\n{extra}"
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
    lab.ledger().recorded("b", "prod", &genesis, "felipe", &[]);
    let view = apply(&lab, &mut world, "b@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert!(gate(&view, Gate::After).reason.contains("live in dev"));
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    assert!(
        pending.releases.iter().all(|release| release.id != "b@qa"),
        "b takes no part in qa"
    );
}

#[test]
fn after_false_makes_a_release_follow_no_environment() {
    let (mut world, lab) = skipping_lab();
    lab.ledger().pass_all();
    let genesis = lab.ledger().head();
    lab.ledger().recorded("c", "qa", &genesis, "felipe", &[]);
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
    lab.ledger().recorded("d", "prod", &genesis, "felipe", &[]);
    let view = apply(&lab, &mut world, "d@prod");
    let after = gate(&view, Gate::After);
    assert_eq!(after.state, GateState::Held, "{}", after.reason);
    assert!(after.reason.contains("`false`"), "{}", after.reason);
}

#[test]
fn records_are_named_by_environment_project_and_instance() {
    let (mut world, lab) = standard();
    in_staging(&lab, &mut world, "a");
    let names: Vec<String> = lab
        .ledger()
        .records
        .iter()
        .map(|record| record.environment.clone())
        .collect();
    assert_eq!(names, ["staging:a:east", "staging:a:west"]);
}

#[test]
fn live_is_the_newest_successful_record_so_a_failure_keeps_the_old_commit() {
    let (mut world, lab) = standard();
    let first = in_staging(&lab, &mut world, "a");
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger()
        .fail_applies
        .insert("staging:a:east".to_owned());
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert_eq!(live(&lab, "staging:a:east"), Some(first));
}

#[test]
fn drift_that_current_reports_holds_the_release() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replace(
        "[release.staging]\n",
        "[release.staging]\ncurrent   = \"current {project} {environment} {instance}\"\n",
    );
    let mut world = World::new(2);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    world.process(|invocation| {
        let script = invocation.script()?;
        script
            .starts_with("current a staging")
            .then(|| Behaviour::exit(0).stdout("abcdef12\n"))
    });
    lab.install(&mut world);
    lab.ledger().pass_all();
    let view = apply(&lab, &mut world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Drift);
    assert_eq!(view.exit_status(), ExitStatus::Held);
    assert_eq!(
        view.release.instances[0].outcome,
        InstanceOutcome::Drift {
            current: Some("abcdef12".parse().unwrap())
        }
    );
    assert!(
        lab.ledger().records.is_empty(),
        "a drifted release writes no record"
    );
}

#[test]
fn checks_hold_a_release_until_every_dependency_is_tested() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a", "b"]);
    lab.ledger().pass("b", &change);
    lab.ledger()
        .recorded("b", "prod", &change, "felipe", &[Gate::After]);
    let view = apply(&lab, &mut world, "b@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    let checks = gate(&view, Gate::Checks);
    assert_eq!(checks.state, GateState::Held);
    assert!(checks.reason.ends_with("of a"), "{}", checks.reason);
}

#[test]
fn checks_and_approvals_cannot_be_waived_by_a_request() {
    let (mut world, lab) = standard();
    let head = lab.ledger().head();
    let address: ReleaseAddress = "a@prod".parse().unwrap();
    for waived in [Gate::Checks, Gate::Approvals] {
        let waiver = Waiver {
            gates: vec![waived],
            reason: Some("urgent".to_owned()),
        };
        let error = lab
            .call(&mut world, async |session, capabilities| {
                urepo_core::release::request(
                    session,
                    capabilities,
                    &address,
                    &[],
                    Some(&head),
                    &waiver,
                    DryRun::Off,
                )
                .await
            })
            .unwrap_err();
        assert_eq!(error.exit_status(), ExitStatus::Invalid);
    }
}

#[test]
fn after_holds_until_the_target_is_live_in_staging_for_the_soak() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    requested(&lab, "a", &change, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert!(
        gate(&view, Gate::After)
            .reason
            .contains("not live on every instance")
    );
    apply(&lab, &mut world, "a@staging");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    assert!(gate(&view, Gate::After).reason.contains("soak"));
    world.advance(Duration::from_secs(3600));
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
}

#[test]
fn an_override_waives_after_and_window_with_its_reason() {
    let (mut world, lab) = standard();
    world.set_wall(release::outside_window());
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    requested(&lab, "a", &change, &["after", "window"], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    for waived in [Gate::After, Gate::Window] {
        assert_eq!(gate(&view, waived).state, GateState::Waived);
        assert_eq!(gate(&view, waived).reason, "urgent");
    }
}

#[test]
fn the_window_holds_a_release_outside_its_hours_in_its_zone() {
    let (mut world, lab) = standard();
    world.set_wall(release::outside_window());
    let change = in_staging(&lab, &mut world, "a");
    requested(&lab, "a", &change, &[], "alice");
    world.advance(Duration::from_secs(3600));
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(gate(&view, Gate::Window).state, GateState::Held);
    assert_eq!(view.exit_status(), ExitStatus::Held);
    world.set_wall(release::inside_window());
    world.advance(Duration::from_secs(86_400));
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(gate(&view, Gate::Window).state, GateState::Passed);
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
}

#[test]
fn approvals_count_only_named_people_whose_runs_vouch_for_them() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    lab.request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .unwrap()
        .unwrap();
    let refused = lab
        .approve(&mut world, "a", "agent")
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("agent is not among the approvers of a@prod"),
        "{refused}"
    );
    {
        // bob's approval written by his own token, and one written by a workflow on a branch.
        let mut ledger = lab.ledger();
        let (request, _, _) = ledger.newest_request("a", "prod").unwrap();
        let inputs = release::inputs(Action::Approve, "a", "prod", &change, &[], &[]);
        let own = ledger.dispatch(&inputs, "bob", "main");
        let record = release::record_of(&inputs, "a", "bob", own, Some(request));
        ledger.write_record("prod:a", record, "bob");
        let branch = ledger.dispatch(&inputs, "bob", "feature");
        let record = release::record_of(&inputs, "a", "bob", branch, Some(request));
        ledger.write_record("prod:a", record, ACTIONS_ACCOUNT);
    }
    let view = apply(&lab, &mut world, "a@prod");
    let approvals = gate(&view, Gate::Approvals);
    assert_eq!(approvals.state, GateState::Held);
    assert!(approvals.reason.contains("0 of 1"), "{}", approvals.reason);

    lab.approve(&mut world, "a", "bob")
        .finished()
        .unwrap()
        .unwrap();
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(
        gate(&view, Gate::Approvals).state,
        GateState::Passed,
        "bob is in org/owners and approved the newest request"
    );
}

#[test]
fn an_approver_who_requests_approves_and_a_new_request_needs_approval_again() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    lab.request(&mut world, "a", &change, &[], "alice")
        .finished()
        .unwrap()
        .unwrap();
    let view = lab
        .apply(&mut world, "a@prod", DryRun::On)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(gate(&view, Gate::Approvals).state, GateState::Passed);

    lab.request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .unwrap()
        .unwrap();
    let view = lab
        .apply(&mut world, "a@prod", DryRun::On)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        gate(&view, Gate::Approvals).state,
        GateState::Held,
        "felipe's newer request has no approval yet"
    );
}

#[test]
fn a_record_its_run_does_not_vouch_for_is_never_desired() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    {
        let mut ledger = lab.ledger();
        let inputs = release::inputs(Action::Request, "a", "prod", &change, &[], &[]);
        // Written by a person's token, by a workflow on a branch, and by a run that asked for
        // another commit.
        let run = ledger.dispatch(&inputs, "alice", "main");
        let record = release::record_of(&inputs, "a", "alice", run, None);
        ledger.write_record("prod:a", record, "alice");
        let run = ledger.dispatch(&inputs, "alice", "feature");
        let record = release::record_of(&inputs, "a", "alice", run, None);
        ledger.write_record("prod:a", record, ACTIONS_ACCOUNT);
        let genesis = ledger.main[0].id.clone();
        let other = release::inputs(Action::Request, "a", "prod", &genesis, &[], &[]);
        let run = ledger.dispatch(&other, "alice", "main");
        let record = release::record_of(&inputs, "a", "alice", run, None);
        ledger.write_record("prod:a", record, ACTIONS_ACCOUNT);
    }
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Nothing);
    assert_eq!(view.release.desired, None);
}

#[test]
fn a_record_written_long_after_its_run_ended_is_a_replay() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    let run = lab.ledger().recorded("a", "prod", &change, "alice", &[]);
    {
        let mut ledger = lab.ledger();
        let index = usize::try_from(run - 1).unwrap();
        ledger.runs[index].completed = true;
        let ended = ledger.runs[index].updated;
        ledger.release_records.clear();
        ledger.wall =
            urepo_sys::Timestamp::from_unix(ended.since_epoch() + Duration::from_secs(3600));
        let inputs = release::inputs(Action::Request, "a", "prod", &change, &[], &[]);
        let record = release::record_of(&inputs, "a", "alice", run, None);
        ledger.write_record("prod:a", record, ACTIONS_ACCOUNT);
    }
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(
        view.release.desired, None,
        "the record replays a finished run"
    );
}

#[test]
fn approvals_are_read_from_the_main_branch_not_the_working_tree() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    {
        let mut ledger = lab.ledger();
        let main = release::project_file("a", &[]).replace(
            "finally   = [\"resume\"]\n",
            "finally   = [\"resume\"]\napprovals = 2\n",
        );
        ledger.constant.insert("a/urepo.toml".into(), main);
    }
    requested(&lab, "a", &change, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert!(gate(&view, Gate::Approvals).reason.contains("1 of 2"));
}

/// A main branch from before the root file moved into `.urepo` fails with
/// the error that says where the file lives now, never as a missing table.
#[test]
fn a_main_branch_with_the_root_file_in_the_old_place_is_refused() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    {
        let mut ledger = lab.ledger();
        let root = ledger
            .constant
            .remove(Path::new(".urepo/urepo.toml"))
            .expect("the standard world has a root file");
        ledger.constant.insert("urepo.toml".into(), root);
    }
    let error = lab
        .request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .expect("no faults")
        .expect_err("the old root file is refused");
    assert!(
        error
            .to_string()
            .contains("the root file of a workspace is .urepo/urepo.toml"),
        "{error}"
    );
}

#[test]
fn a_held_release_writes_no_record_and_runs_no_task() {
    let (mut world, lab) = standard();
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    lab.ledger().recorded("a", "prod", &change, "felipe", &[]);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    assert!(
        view.release
            .instances
            .iter()
            .all(|entry| entry.outcome == InstanceOutcome::Held)
    );
    let ledger = lab.ledger();
    assert!(ledger.records.is_empty());
    assert!(ledger.jobs.iter().all(|job| job.task_runs == 0));
}

/// `a` ready for `prod` at a new commit, its gates passing.
fn ready_for_prod(lab: &Lab, world: &mut World) -> Commit {
    let change = in_staging(lab, world, "a");
    world.advance(Duration::from_secs(3600));
    requested(lab, "a", &change, &[], "alice");
    change
}

#[test]
fn a_failure_ends_the_release_before_later_waves_and_finally_runs() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    lab.ledger().fail_applies.insert("prod:a:east".to_owned());
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert_eq!(view.exit_status(), ExitStatus::TaskFailed);
    assert!(matches!(
        view.release.instances[0].outcome,
        InstanceOutcome::Failed { .. }
    ));
    assert_eq!(
        view.release.instances[1].outcome,
        InstanceOutcome::NotStarted
    );
    assert!(view.release.finally.is_some());
    let ledger = lab.ledger();
    assert!(!ledger.applies.iter().any(|line| line.contains("prod west")));
    let states: Vec<DeploymentState> = ledger
        .records
        .iter()
        .filter(|record| record.environment.starts_with("prod:"))
        .map(|record| record.state)
        .collect();
    assert_eq!(states, [DeploymentState::Failure, DeploymentState::Failure]);
}

#[test]
fn a_release_stopped_halfway_is_continued_from_what_is_live() {
    let (mut world, lab) = standard();
    let change = ready_for_prod(&lab, &mut world);
    lab.ledger().fail_applies.insert("prod:a:west".to_owned());
    apply(&lab, &mut world, "a@prod");
    assert_eq!(live(&lab, "prod:a:east"), Some(change.clone()));
    lab.ledger().fail_applies.clear();
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.instances[0].outcome, InstanceOutcome::Live);
    assert_eq!(view.release.instances[1].outcome, InstanceOutcome::Applied);
    let east = lab
        .ledger()
        .applies
        .iter()
        .filter(|line| line.contains("prod east"))
        .count();
    assert_eq!(east, 1, "east is not applied again");
}

/// The standard world, where the release of `a` to prod also prepares
/// `a:compat` in its checkout.
fn preparing() -> (World, Lab) {
    let mut files = release::standard_files();
    let a = files
        .iter_mut()
        .find(|(path, _)| path.ends_with("/a/urepo.toml"))
        .expect("the standard world has a");
    a.1 = a.1.replace(
        "before    = [\"pause\"]",
        "prepare   = [\"compat\"]\nbefore    = [\"pause\"]",
    );
    let mut world = World::new(5);
    let graph = release::load_graph(&files);
    let lab = Lab::with_graph(files, graph, &[("a", &[]), ("b", &["a"]), ("c", &[])], 5);
    lab.ledger().bound = vec!["a".to_owned(), "c".to_owned()];
    lab.install(&mut world);
    world.set_wall(release::inside_window());
    (world, lab)
}

/// `prepare` runs in the checkout the release deploys from, before `before`
/// and before any instance is applied.
#[test]
fn a_release_prepares_its_checkout_before_it_applies() {
    let (mut world, lab) = preparing();
    ready_for_prod(&lab, &mut world);
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(view.release.prepare, Some(TasksOutcome::Succeeded));
    let ledger = lab.ledger();
    assert_eq!(
        ledger.prepared,
        [(Path::new(ROOT).to_path_buf(), vec!["a:compat".to_owned()])]
    );
}

/// A failing `prepare` fails the release: neither `before` nor any instance
/// runs, and `finally` still does.
#[test]
fn a_failing_prepare_fails_the_release_before_anything_runs() {
    let (mut world, lab) = preparing();
    ready_for_prod(&lab, &mut world);
    lab.ledger().fail_prepare = true;
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert_eq!(
        view.release.reason.as_deref(),
        Some("a task of `prepare` failed")
    );
    assert_eq!(view.release.before, None);
    assert!(view.release.finally.is_some());
    assert!(
        lab.ledger()
            .applies
            .iter()
            .all(|line| !line.contains(" prod "))
    );
}

/// A plan prepares the checkout before its `plan` command, and a failing
/// `prepare` is the plan's error.
#[test]
fn a_plan_prepares_its_checkout_first() {
    let (mut world, lab) = preparing();
    let change = ready_for_prod(&lab, &mut world);
    let address: ReleaseAddress = "a@prod".parse().unwrap();
    lab.plan(&mut world, &address, Some(&change), None)
        .expect("the plan is made");
    assert_eq!(lab.ledger().prepared.len(), 1);

    lab.ledger().fail_prepare = true;
    let error = lab
        .plan(&mut world, &address, Some(&change), None)
        .expect_err("the tasks of prepare fail");
    assert!(
        matches!(error, Error::Release(ReleaseError::Prepare { .. })),
        "{error}"
    );
}

/// A request may name any commit of main, reviewed or not, and runs with no
/// deployment credentials, so it runs neither `prepare` nor the `plan`
/// command: no code of the commit runs before its release is approved.
#[test]
fn a_request_runs_no_code_of_the_commit() {
    let mut files = release::standard_files();
    let a = files
        .iter_mut()
        .find(|(path, _)| path.ends_with("/a/urepo.toml"))
        .expect("the standard world has a");
    a.1 = a.1.replace(
        "before    = [\"pause\"]",
        "prepare   = [\"compat\"]\nplan      = \"explain\"\nbefore    = [\"pause\"]",
    );
    let mut world = World::new(5);
    world.process(|invocation| {
        let script = invocation.script()?;
        (script == "explain").then(|| Behaviour::exit(1))
    });
    let graph = release::load_graph(&files);
    let lab = Lab::with_graph(files, graph, &[("a", &[]), ("b", &["a"]), ("c", &[])], 5);
    lab.install(&mut world);
    world.set_wall(release::inside_window());
    let change = in_staging(&lab, &mut world, "a");
    let view = lab
        .request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .unwrap()
        .expect("the request is recorded");
    assert!(lab.ledger().prepared.is_empty());
    assert!(
        view.plan
            .expect("a request shows its plan")
            .instances
            .iter()
            .all(|planned| planned.steps.is_none())
    );
}

#[test]
fn a_failing_before_fails_the_release_and_finally_still_runs() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    lab.ledger().fail_before = true;
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert!(view.release.finally.is_some());
    assert!(
        lab.ledger()
            .applies
            .iter()
            .all(|line| !line.contains(" prod "))
    );
}

/// A store that does not answer during `before` is urepo's or the world's
/// failure, not a failed release: the run exits 4, leaves no record in
/// progress, and still runs `finally`.
#[test]
fn a_before_that_cannot_run_is_an_error_and_finally_still_runs() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    lab.ledger().before_unreachable = true;
    let error = lab
        .apply(&mut world, "a@prod", DryRun::Off)
        .finished()
        .expect("no faults")
        .expect_err("the tasks of before cannot run");
    assert_eq!(error.exit_status(), ExitStatus::Failed);
    assert!(
        matches!(&error, Error::Release(ReleaseError::Tasks { .. })),
        "{error}"
    );
    let ledger = lab.ledger();
    let job = ledger.jobs.last().expect("the job of a@prod");
    assert!(job.before_ran && job.finally_ran, "{job:?}");
    assert!(
        ledger
            .records
            .iter()
            .all(|record| record.state != DeploymentState::InProgress),
        "every record of the run was closed"
    );
    assert!(ledger.applies.iter().all(|line| !line.contains(" prod ")));
}

#[test]
fn a_dry_run_evaluates_everything_and_applies_nothing() {
    let (mut world, lab) = standard();
    ready_for_prod(&lab, &mut world);
    let records = lab.ledger().records.len();
    let view = lab
        .apply(&mut world, "a@prod", DryRun::On)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.release.outcome, ReleaseOutcome::WouldApply);
    assert_eq!(lab.ledger().records.len(), records);
    assert!(
        lab.ledger()
            .applies
            .iter()
            .all(|line| !line.contains(" prod "))
    );
}

#[test]
fn an_image_placeholder_takes_the_trusted_digest_or_holds_checks() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "apply     = \"deploy {project} {environment} {instance} {commit}\"",
        "apply     = \"ship {instance} {image:api}\"",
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
    assert_eq!(
        *shipped.lock().unwrap(),
        ["ship east sha256:41d7", "ship west sha256:41d7"]
    );
}

/// A release command runs in the release job, so it sees the deployment
/// credentials whatever the deploy tooling calls them.
#[test]
fn a_release_command_sees_the_callers_whole_environment() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "apply     = \"deploy {project} {environment} {instance} {commit}\"",
        "apply     = \"ship {instance}\"",
        1,
    );
    let mut world = World::new(4);
    world.set_variable("FLY_API_TOKEN", "secret");
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    let tokens = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&tokens);
    world.process(move |invocation| {
        let script = invocation.script()?;
        script.starts_with("ship ").then(|| {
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
    let secret = Some("secret".to_owned());
    assert_eq!(*tokens.lock().unwrap(), [secret.clone(), secret]);
}

#[test]
fn the_pending_list_names_each_release_with_its_group() {
    let (mut world, lab) = standard();
    lab.ledger().push(&["c"]);
    lab.ledger().pass_all();
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    let entries: Vec<(&str, &str)> = pending
        .releases
        .iter()
        .map(|release| (release.id.as_str(), release.group.as_str()))
        .collect();
    assert_eq!(
        entries,
        [
            ("a@staging", "urepo-staging-a+c"),
            ("b@staging", "urepo-staging-b"),
            ("c@staging", "urepo-staging-a+c")
        ]
    );
    let json = serde_json::to_value(&pending.releases[0]).unwrap();
    assert_eq!(json["env"], "staging");
    assert_eq!(json["runner"], "ubuntu-latest");
}

#[test]
fn a_pending_release_runs_on_its_tables_runner() {
    let mut files = release::standard_files();
    files[2].1 = files[2].1.replacen(
        "[release.staging]\n",
        "[release.staging]\nrunner    = \"deploy-arm\"\n",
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

/// The release workflow reads the matrix from the step's outputs, which
/// the core writes, as it does for `urepo ci jobs`.
#[test]
fn the_pending_list_is_written_to_github_output() {
    let (mut world, lab) = standard();
    lab.ledger().pass_all();
    world.set_variable("GITHUB_OUTPUT", "/runner/output");
    world.files_mut().write("/runner/output", "earlier=1\n");
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    assert_eq!(
        pending.github_output.as_deref(),
        Some(Path::new("/runner/output"))
    );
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
fn a_plan_shows_the_target_the_commits_the_steps_and_what_it_leaves_alone() {
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replace(
        "[release.prod]\n",
        "[release.prod]\nplan      = \"explain {project} {instance} {commit}\"\n",
    );
    let mut world = World::new(6);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    world.process(|invocation| {
        let script = invocation.script()?;
        script
            .starts_with("explain ")
            .then(|| Behaviour::exit(0).stdout(format!("would run {script}\n")))
    });
    lab.install(&mut world);
    world.set_wall(release::inside_window());
    let genesis = lab.ledger().head();
    let change = in_staging(&lab, &mut world, "a");
    let address: ReleaseAddress = "a@prod".parse().unwrap();
    let plan = lab.plan(&mut world, &address, None, None).unwrap();
    assert_eq!(plan.target, change);
    assert_eq!(
        plan.commits,
        [change.clone(), genesis],
        "nothing is live in prod yet"
    );
    let unaffected: Vec<&str> = plan.unaffected.iter().map(|name| name.as_str()).collect();
    assert_eq!(unaffected, ["b", "c"]);
    assert_eq!(
        plan.instances[0].steps,
        Some(PlanOutput::Text(format!(
            "would run explain a east {change}\n"
        )))
    );
    assert!(plan.held, "no approved release file sets the target yet");
    assert!(plan.markdown().contains("| approvals | holds |"));
}

#[test]
fn a_request_asks_the_release_workflow_for_a_commit_of_main() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let address: ReleaseAddress = "a@prod".parse().unwrap();
    let view = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::request(
                session,
                capabilities,
                &address,
                &[],
                None,
                &Waiver::default(),
                DryRun::Off,
            )
            .await
        })
        .unwrap();
    assert_eq!(
        view.inputs.commit, change,
        "the default target is live in staging"
    );
    assert_eq!(lab.ledger().dispatches.len(), 1);

    let unreasoned = Waiver {
        gates: vec![Gate::Window],
        reason: None,
    };
    let error = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::request(
                session,
                capabilities,
                &address,
                &[],
                None,
                &unreasoned,
                DryRun::Off,
            )
            .await
        })
        .unwrap_err();
    assert_eq!(error.exit_status(), ExitStatus::Invalid);

    let stranger: Commit = "deadbeef".parse().unwrap();
    let error = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::request(
                session,
                capabilities,
                &address,
                &[],
                Some(&stranger),
                &Waiver::default(),
                DryRun::On,
            )
            .await
        })
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("is not a commit of the branch `main`"),
        "{error}"
    );
    assert_eq!(
        lab.ledger().dispatches.len(),
        1,
        "refusals and dry runs dispatch nothing"
    );
}

#[test]
fn ci_request_records_what_its_run_asks_for() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let view = lab
        .request(&mut world, "a", &change, &["window"], "felipe")
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.written.len(), 1);
    let record = &view.records[0];
    assert_eq!(record.commit, change);
    assert_eq!(record.actor, "felipe");
    assert_eq!(record.overrides, [Gate::Window]);
    assert_eq!(
        record.run_name(),
        format!("request a@prod {change} override window")
    );
    assert!(view.plan.is_some());
    let ledger = lab.ledger();
    let [(environment, found)] = ledger.release_records.as_slice() else {
        panic!("one record is written");
    };
    assert_eq!(environment, "prod:a");
    assert_eq!(found.creator, ACTIONS_ACCOUNT);
}

#[test]
fn ci_request_refuses_what_its_run_does_not_ask_for() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    let fakes = lab.fakes(None);
    let inputs = release::inputs(Action::Request, "a", "prod", &change, &[], &[]);
    let refusals: Vec<String> = [("main", "another"), ("feature", "felipe")]
        .into_iter()
        .map(|(branch, actor)| {
            let run = lab.ledger().dispatch(&inputs, "felipe", branch);
            let request = urepo_core::release::ReleaseRequest {
                inputs: inputs.clone(),
                actor: actor.to_owned(),
                run,
            };
            world
                .run(async |sys| {
                    urepo_core::release::ci_request(
                        &lab.session(sys),
                        fakes.capabilities(),
                        &request,
                        DryRun::Off,
                    )
                    .await
                })
                .finished()
                .unwrap()
                .unwrap_err()
                .to_string()
        })
        .collect();
    assert!(refusals[0].contains("does not ask for"), "{}", refusals[0]);
    assert!(
        refusals[1].contains("dispatch it on `main`"),
        "{}",
        refusals[1]
    );
    assert!(lab.ledger().release_records.is_empty());
}

#[test]
fn status_shows_live_desired_and_the_gate_that_holds_each_instance() {
    let (mut world, lab) = standard();
    let change = in_staging(&lab, &mut world, "a");
    lab.ledger().recorded("a", "prod", &change, "felipe", &[]);
    let projects: Vec<_> = lab
        .graph
        .projects()
        .filter(|project| project.name.as_str() == "a")
        .collect();
    let status = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::status(session, capabilities, &projects).await
        })
        .unwrap();
    let rows: Vec<(String, Option<Gate>)> = status
        .rows
        .iter()
        .map(|row| {
            let instance = row
                .instance
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            (
                format!("{}@{} {instance}", row.project, row.environment),
                row.held_by.as_ref().map(|gate| gate.gate),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("a@staging east".to_owned(), None),
            ("a@staging west".to_owned(), None),
            ("a@prod east".to_owned(), Some(Gate::After)),
            ("a@prod west".to_owned(), Some(Gate::After)),
        ]
    );
    assert_eq!(status.rows[0].live, Some(change.clone()));
    assert_eq!(status.rows[2].desired, Some(change));
}

#[test]
fn list_shows_past_releases_newest_first() {
    let (mut world, lab) = standard();
    in_staging(&lab, &mut world, "a");
    let second = in_staging(&lab, &mut world, "a");
    let address: ReleaseAddress = "a@staging".parse().unwrap();
    let list = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::list(session, capabilities.github, &address, None).await
        })
        .unwrap();
    assert_eq!(list.releases.len(), 4);
    assert_eq!(list.releases[0].commit, second);
    assert!(list.releases.windows(2).all(|pair| pair[0].id > pair[1].id));
}

/// §2: `--instance` selects one instance of `release list` and `release plan`.
#[test]
fn an_instance_limits_the_list_and_the_plan_to_itself() {
    let (mut world, lab) = standard();
    in_staging(&lab, &mut world, "a");
    let address: ReleaseAddress = "a@staging".parse().unwrap();
    let west = "west".parse().unwrap();
    let list = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::list(session, capabilities.github, &address, Some(&west)).await
        })
        .unwrap();
    let plan = lab.plan(&mut world, &address, None, Some(&west)).unwrap();
    assert_eq!(list.releases.len(), 1);
    assert_eq!(list.releases[0].instance.as_ref(), Some(&west));
    let planned: Vec<_> = plan.instances.iter().map(|entry| &entry.instance).collect();
    assert_eq!(planned, [&Some(west)]);
}

#[test]
fn an_unknown_instance_is_a_wrong_command() {
    let (mut world, lab) = standard();
    let address: ReleaseAddress = "a@staging".parse().unwrap();
    let north = "north".parse().unwrap();
    let error = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::list(session, capabilities.github, &address, Some(&north)).await
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "a@staging has no instance `north`");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

#[test]
fn instances_come_from_a_json_file_and_the_rollout_must_place_each() {
    let mut files = release::standard_files();
    files[3].1 = files[3].1.replacen(
        "instances = [\"east\", \"west\"]\n",
        "instances = \"instances.json\"\nrollout   = [[\"north\"]]\n",
        1,
    );
    files.push((
        format!("{ROOT}/c/instances.json"),
        "[\"north\", \"south\"]".to_owned(),
    ));
    let mut world = World::new(7);
    let lab = Lab::custom(files, &[("a", &[]), ("b", &["a"]), ("c", &[])]);
    lab.install(&mut world);
    lab.ledger().pass_all();
    let error = lab
        .apply(&mut world, "c@staging", DryRun::Off)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        error.to_string().contains("`south` is in no wave"),
        "{error}"
    );
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

/// `a` and `c`, bound by the contract `api`, live on the first commit in
/// `staging` and `prod`; returns that commit.
fn both_live_everywhere(lab: &Lab, world: &mut World) -> Commit {
    lab.ledger().pass_all();
    let genesis = lab.ledger().head();
    for address in ["a@staging", "c@staging"] {
        apply(lab, world, address);
    }
    world.advance(Duration::from_secs(3600));
    requested(lab, "a", &genesis, &[], "alice");
    requested(lab, "c", &genesis, &[], "alice");
    for address in ["a@prod", "c@prod"] {
        assert_eq!(
            apply(lab, world, address).release.outcome,
            ReleaseOutcome::Applied
        );
    }
    genesis
}

/// A commit that changes the contract file and `a`, live on both bound
/// projects in `staging` through one joint release there, and soaked.
fn contract_change_in_staging(lab: &Lab, world: &mut World) -> Commit {
    let change = lab.ledger().push_contract(&["a"]);
    lab.ledger().pass_all();
    let view = apply(lab, world, "a@staging");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    let partners: Vec<&str> = view
        .release
        .partners
        .iter()
        .map(|partner| partner.project.as_str())
        .collect();
    assert_eq!(partners, ["c"], "staging moves c with a");
    world.advance(Duration::from_secs(3600));
    change
}

#[test]
fn a_release_that_leaves_the_contract_files_alone_passes_the_contract_gate() {
    let (mut world, lab) = standard();
    both_live_everywhere(&lab, &mut world);
    let change = in_staging(&lab, &mut world, "a");
    world.advance(Duration::from_secs(3600));
    requested(&lab, "a", &change, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(gate(&view, Gate::Contract).state, GateState::Passed);
    assert!(view.release.partners.is_empty());
    let address: ReleaseAddress = "b@prod".parse().unwrap();
    let plan = lab.plan(&mut world, &address, Some(&change), None).unwrap();
    let contract = plan
        .gates
        .iter()
        .find(|gate| gate.gate == Gate::Contract)
        .unwrap();
    assert_eq!(contract.state, GateState::Absent, "no contract binds b");
}

/// W14's acceptance: a change to a contract file holds a release until its
/// peer targets a matching commit.
#[test]
fn a_change_to_a_contract_file_holds_a_release_until_its_peer_targets_a_matching_commit() {
    let (mut world, lab) = standard();
    let genesis = both_live_everywhere(&lab, &mut world);
    let change = contract_change_in_staging(&lab, &mut world);
    requested(&lab, "a", &change, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Held);
    assert_eq!(view.exit_status(), ExitStatus::Held);
    let contract = gate(&view, Gate::Contract);
    assert!(contract.reason.contains("joint"), "{}", contract.reason);
    assert_eq!(live(&lab, "prod:a:east"), Some(genesis.clone()));

    let address: ReleaseAddress = "a@prod".parse().unwrap();
    let plan = lab.plan(&mut world, &address, None, None).unwrap();
    let joint = plan
        .joint
        .as_ref()
        .expect("the plan says the release is joint");
    assert_eq!(joint.partners[0].project.as_str(), "c");
    assert!(!joint.partners[0].ready);
    assert_eq!(
        joint.alone,
        Some(genesis),
        "the first commit has the live contract"
    );
    let unaffected: Vec<&str> = plan.unaffected.iter().map(|name| name.as_str()).collect();
    assert_eq!(unaffected, ["b"], "c moves with a");
    assert!(plan.markdown().contains("### Joint release"));

    requested(&lab, "c", &change, &[], "alice");
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    let entry = pending
        .releases
        .iter()
        .find(|release| release.environment.as_str() == "prod")
        .expect("the joint release is pending");
    let projects: Vec<&str> = entry.projects.iter().map(|name| name.as_str()).collect();
    assert_eq!(
        (entry.id.as_str(), entry.group.as_str()),
        ("a@prod", "urepo-prod-a+c")
    );
    assert_eq!(projects, ["a", "c"]);
    assert_eq!(
        pending
            .releases
            .iter()
            .filter(|release| release.environment.as_str() == "prod")
            .count(),
        1,
        "a joint release is one entry"
    );

    let tasks_before = lab.ledger().ran_tasks.len();
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(gate(&view, Gate::Contract).state, GateState::Passed);
    let partner = &view.release.partners[0];
    assert_eq!(partner.project.as_str(), "c");
    assert_eq!(
        partner
            .gates
            .iter()
            .find(|gate| gate.gate == Gate::Approvals)
            .unwrap()
            .state,
        GateState::Passed,
        "the partner's own gates are evaluated"
    );
    for name in ["prod:a:east", "prod:a:west", "prod:c:east", "prod:c:west"] {
        assert_eq!(live(&lab, name), Some(change.clone()), "{name}");
    }
    let ran = lab.ledger().ran_tasks[tasks_before..].to_vec();
    assert_eq!(
        ran,
        [
            vec!["a:pause".to_owned(), "c:pause".to_owned()],
            vec!["a:resume".to_owned(), "c:resume".to_owned()]
        ],
        "one before and one finally cover both projects"
    );
}

#[test]
fn a_compatible_check_lets_a_contract_change_go_alone() {
    let (mut world, lab) = standard();
    let genesis = both_live_everywhere(&lab, &mut world);
    let change = contract_change_in_staging(&lab, &mut world);
    lab.ledger()
        .compatible
        .insert(("a:compat".to_owned(), change.clone(), genesis.clone()));
    requested(&lab, "a", &change, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert!(view.release.partners.is_empty());
    assert!(gate(&view, Gate::Contract).reason.contains("a:compat"));
    assert_eq!(live(&lab, "prod:c:east"), Some(genesis), "c does not move");
}

#[test]
fn an_override_waives_the_contract_gate() {
    let (mut world, lab) = standard();
    both_live_everywhere(&lab, &mut world);
    let change = contract_change_in_staging(&lab, &mut world);
    requested(&lab, "a", &change, &["contract"], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(gate(&view, Gate::Contract).state, GateState::Waived);
    assert_eq!(view.release.outcome, ReleaseOutcome::Applied);
    assert!(view.release.partners.is_empty());
}

#[test]
fn a_joint_release_that_fails_on_one_project_leaves_a_legible_disagreement() {
    let (mut world, lab) = standard();
    let genesis = both_live_everywhere(&lab, &mut world);
    let change = contract_change_in_staging(&lab, &mut world);
    requested(&lab, "a", &change, &[], "alice");
    requested(&lab, "c", &change, &[], "alice");
    lab.ledger().fail_applies.insert("prod:c:east".to_owned());
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(view.release.outcome, ReleaseOutcome::Failed);
    assert!(
        view.release.finally.is_some(),
        "finally covers both after the failure"
    );
    let partner = &view.release.partners[0];
    assert!(matches!(
        partner.instances[0].outcome,
        InstanceOutcome::Failed { .. }
    ));
    assert_eq!(partner.instances[1].outcome, InstanceOutcome::NotStarted);
    assert_eq!(live(&lab, "prod:a:east"), Some(change.clone()));
    assert_eq!(live(&lab, "prod:c:east"), Some(genesis.clone()));

    lab.ledger().fail_applies.clear();
    requested(&lab, "c", &genesis, &[], "alice");
    let projects: Vec<_> = lab.graph.projects().collect();
    let status = lab
        .call(&mut world, async |session, capabilities| {
            urepo_core::release::status(session, capabilities, &projects).await
        })
        .unwrap();
    let east: Vec<_> = status
        .disagreements
        .iter()
        .filter(|disagreement| {
            disagreement.environment.as_str() == "prod"
                && disagreement
                    .instance
                    .as_ref()
                    .map(ToString::to_string)
                    .as_deref()
                    == Some("east")
        })
        .collect();
    assert_eq!(east.len(), 1, "{:?}", status.disagreements);
    let sides: Vec<(&str, Option<DeploymentState>)> = east[0]
        .projects
        .iter()
        .map(|side| (side.project.as_str(), side.latest))
        .collect();
    assert_eq!(
        sides,
        [
            ("a", Some(DeploymentState::Success)),
            ("c", Some(DeploymentState::Failure))
        ]
    );
    assert_ne!(east[0].projects[0].hash, east[0].projects[1].hash);
    assert!(
        east[0]
            .reason
            .contains("released again or its release file is moved")
    );
    let c_row = status
        .rows
        .iter()
        .find(|row| row.project.as_str() == "c" && row.environment.as_str() == "prod")
        .unwrap();
    assert_eq!(
        c_row.contracts.len(),
        1,
        "the row shows the live contract hash"
    );

    let next = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    apply(&lab, &mut world, "a@staging");
    world.advance(Duration::from_secs(3600));
    requested(&lab, "a", &next, &[], "alice");
    let view = apply(&lab, &mut world, "a@prod");
    assert_eq!(
        gate(&view, Gate::Contract).state,
        GateState::Held,
        "the contract holds a"
    );
    lab.ledger().check_agreement();
    assert!(
        lab.ledger().violations.is_empty(),
        "a failure record is outside agreement"
    );
}

/// The lab with `pulumi` pinned for `a`, locked, and installed when
/// `installed`; `a` ships with `ship {instance} {from}`, and each `ship`
/// is recorded with the `PATH` it saw.
fn tooled_lab(installed: bool) -> (World, Lab, Arc<Mutex<Vec<String>>>) {
    const HASH: &str = "7d19c04e55ab31f8e26c0d94a7b3f15e8c20d6a49b7e13f5c8a2d0e64b91f37a";
    let mut files = release::standard_files();
    files[1].1 = files[1].1.replacen(
        "apply     = \"deploy {project} {environment} {instance} {commit}\"",
        "apply     = \"ship {instance} '{from}'\"",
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
    let second = lab.ledger().push(&["a"]);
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
            format!("ship east '' with {path}"),
            format!("ship west '' with {path}"),
            format!("ship east '{first}' with {path}"),
            format!("ship west '{first}' with {path}"),
        ],
        "the second release, of {second}, runs from the first"
    );
}

#[test]
fn a_release_whose_tools_are_not_installed_stops_before_any_record() {
    let (mut world, lab, shipped) = tooled_lab(false);
    lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    let error = lab
        .apply(&mut world, "a@staging", DryRun::Off)
        .finished()
        .expect("no faults")
        .expect_err("pulumi is not installed");
    assert!(error.to_string().contains("is not installed"), "{error}");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert!(lab.ledger().records.is_empty());
    assert!(shipped.lock().unwrap().is_empty());
}

#[test]
fn before_and_finally_see_the_release_they_bracket() {
    let (mut world, lab) = standard();
    let first = in_staging(&lab, &mut world, "a");
    let second = in_staging(&lab, &mut world, "a");
    let contexts = lab.ledger().contexts.clone();
    assert_eq!(
        contexts,
        [
            format!("a staging {first} ''"),
            format!("a staging {first} ''"),
            format!("a staging {second} '{first}'"),
            format!("a staging {second} '{first}'"),
        ]
    );
    assert!(lab.ledger().violations.is_empty());
}
