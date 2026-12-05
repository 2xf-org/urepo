//! The golden files of `urepo up` and `urepo down`. They belong to track S.

use super::*;

#[test]
#[ignore = "S1: urepo up is not built yet"]
fn up_a() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let expected = support::read_golden(GOLDEN, "up-a.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &expected.words(), 2);
    assert_eq!(printed, repo.shown(&expected.output));
}

#[test]
#[ignore = "S1: ports are not built yet"]
fn up_two_worktrees() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let other = repo.worktree("acme-2");
    let mut expected = support::read_golden(GOLDEN, "up-two-worktrees.txt").into_iter();
    let mut ports = Vec::new();
    for folder in [repo.root(), other] {
        let command = expected.next().expect("two commands");
        let raw = repo.until_lines_raw(&folder, &command.words(), 2);
        assert_eq!(repo.shown(&raw), repo.shown(&command.output));
        ports.push(support::ports(&raw));
    }
    assert_eq!(ports[0].len(), 2);
    assert!(
        ports[0].iter().all(|port| !ports[1].contains(port)),
        "two worktrees share a port: {ports:?}"
    );
}

#[test]
#[ignore = "S1: urepo down is not built yet"]
fn down() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect(&repo, "down", 0);
}

#[test]
#[ignore = "S1: urepo up is not built yet"]
fn up_json() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let expected = support::read_golden(GOLDEN, "up-json.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &expected.words(), 4);
    let printed: Value = serde_json::from_str(&printed).expect("urepo prints JSON");
    let wanted: Value = serde_json::from_str(&repo.shown(&expected.output)).expect("JSON");
    assert_eq!(printed, wanted);
}

#[test]
#[ignore = "S1: urepo down is not built yet"]
fn down_json() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect_json(&repo, "down-json");
}
