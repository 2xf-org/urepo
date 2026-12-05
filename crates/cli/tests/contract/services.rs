//! The golden files of `urepo up` and `urepo down`. They belong to track S.

use super::*;

#[test]
fn up_a() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let expected = support::read_golden(GOLDEN, "up-a.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &expected.words(), 2);
    assert_eq!(printed, repo.shown(&expected.output));
}

#[test]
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
fn down() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect(&repo, "down", 0);
}

#[test]
fn down_when_nothing_runs() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    expect(&repo, "down-nothing-runs", 0);
}

#[test]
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
fn down_json() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect_json(&repo, "down-json");
}

/// `c` runs with `a`, so `urepo up c` starts the services of `a`.
#[test]
fn up_starts_the_services_that_a_project_runs_with() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.append("urepo.toml", "\n[project.c.services]\nwith = [\"a\"]\n");
    repo.commit("with");
    let expected = support::read_golden(GOLDEN, "up-a.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &["up", "c"], 2);
    assert_eq!(printed, repo.shown(&expected.output));
}

/// After the table, `urepo up` follows the logs of the services.
#[test]
fn up_follows_the_logs_of_the_services() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let printed = repo.until_lines(&repo.root(), &["up", "a"], 4);
    let logs: Vec<&str> = printed.lines().skip(2).collect();
    assert_eq!(logs, ["a-1  | ready", "db-1  | ready"]);
}

/// A task reads the port of a name in the variable that the Compose file
/// reads, so it reaches the services of its own worktree.
#[test]
fn a_task_gets_the_port_that_up_gives_the_services() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.append(
        "urepo.toml",
        "\n[project.a.task]\nport = \"echo $UREPO_PORT_A_DB > port.txt\"\n",
    );
    repo.commit("port");
    let raw = repo.until_lines_raw(&repo.root(), &["up", "a"], 2);
    let run = repo.urepo(&["run", "a:port"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let ports = support::ports(&raw);
    assert_eq!(repo.read("a/port.txt").trim(), ports[1]);
}

/// `urepo down` shows each service of the worktree as stopped, also when
/// none runs.
#[test]
fn down_with_nothing_up_shows_each_service_stopped() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    expect(&repo, "down", 0);
}

/// A task with `services = true` starts the services of its project before
/// it runs.
#[test]
fn a_task_with_services_starts_them_first() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.append(
        "urepo.toml",
        "\n[project.a.task.it]\nrun      = \"echo $UREPO_PORT_A_DB > port.txt\"\nservices = true\n",
    );
    repo.commit("it");
    let run = repo.urepo(&["run", "a:it"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let calls = repo.calls_of("docker compose");
    assert!(
        calls.iter().any(|call| call.contains(" up --wait")),
        "{calls:?}"
    );
}
