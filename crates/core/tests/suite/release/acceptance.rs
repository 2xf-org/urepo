//! W13's acceptance: in a test repository a project reaches a second
//! environment while a sibling does not move.

use urepo_core::model::ReleaseAddress;
use urepo_core::release::ReleaseOutcome;
use urepo_sys::sim::World;

use crate::support::release::{Lab, RunState};

fn addresses(texts: &[&str]) -> Vec<ReleaseAddress> {
    texts
        .iter()
        .map(|text| text.parse().expect("an address"))
        .collect()
}

#[test]
fn a_project_reaches_prod_while_its_sibling_stays_where_it_was() {
    let mut world = World::new(3);
    let lab = Lab::standard(3);
    lab.install(&mut world);
    lab.ledger().oracle = true;

    let change = lab.ledger().push(&["a", "c"]);
    lab.ledger().pass_all();
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    let ids: Vec<&str> = pending
        .releases
        .iter()
        .map(|release| release.id.as_str())
        .collect();
    assert_eq!(ids, ["a@staging", "b@staging", "c@staging"]);
    for view in lab.round(&mut world, &addresses(&ids)).finished().unwrap() {
        assert_eq!(view.unwrap().release.outcome, ReleaseOutcome::Applied);
    }

    lab.request(&mut world, "a", None, None, "felipe")
        .finished()
        .unwrap()
        .unwrap();
    let pending = lab.list(&mut world).finished().unwrap().unwrap();
    let ids: Vec<&str> = pending
        .releases
        .iter()
        .map(|release| release.id.as_str())
        .collect();
    assert_eq!(ids, ["a@prod"], "only the requested release is pending");
    let views = lab.round(&mut world, &addresses(&ids)).finished().unwrap();
    assert_eq!(
        views[0].as_ref().unwrap().release.outcome,
        ReleaseOutcome::Applied
    );
    lab.ledger().end_runs(RunState::Succeeded);

    let ledger = lab.ledger();
    assert!(ledger.violations.is_empty(), "{:?}", ledger.violations);
    assert_eq!(ledger.live("a", "prod"), Some(change.clone()));
    assert_eq!(ledger.live("c", "staging"), Some(change));
    assert_eq!(ledger.live("c", "prod"), None, "c was never requested");
}
