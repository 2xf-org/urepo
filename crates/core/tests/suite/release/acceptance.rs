//! W13's acceptance: in a test repository a project reaches a second
//! environment while a sibling does not move.

use std::time::Duration;

use urepo_core::model::ReleaseAddress;
use urepo_core::release::{DeploymentState, ReleaseOutcome};
use urepo_sys::sim::World;

use crate::support::release::{self, Lab};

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
    world.set_wall(release::inside_window());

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

    world.advance(Duration::from_secs(3600));
    lab.request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .unwrap()
        .unwrap();
    lab.approve(&mut world, "a", "alice")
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

    let ledger = lab.ledger();
    assert!(ledger.violations.is_empty(), "{:?}", ledger.violations);
    for instance in ["east", "west"] {
        let live = ledger
            .live(&format!("prod:a:{instance}"))
            .map(|(commit, _)| commit);
        assert_eq!(live.as_ref(), Some(&change), "a reached prod on {instance}");
        let live = ledger
            .live(&format!("staging:c:{instance}"))
            .map(|(commit, _)| commit);
        assert_eq!(
            live.as_ref(),
            Some(&change),
            "c moved in staging on {instance}"
        );
    }
    let sibling_in_prod = ledger
        .records
        .iter()
        .filter(|record| record.environment.starts_with("prod:c"))
        .count();
    assert_eq!(sibling_in_prod, 0, "c never moved in prod");
    let a_in_prod: Vec<DeploymentState> = ledger
        .records
        .iter()
        .filter(|record| record.environment.starts_with("prod:"))
        .map(|record| record.state)
        .collect();
    assert_eq!(
        a_in_prod,
        [DeploymentState::Success, DeploymentState::Success]
    );
}
