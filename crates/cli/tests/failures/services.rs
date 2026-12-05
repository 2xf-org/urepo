//! The failure cases of local services. They belong to track S.

use super::*;

/// Two worktrees run `urepo up` at the same moment: each one gets its own
/// ports.
#[test]
#[ignore = "S1: ports are not built yet"]
fn two_worktrees_that_start_at_one_moment_get_their_own_ports() {
    let mut repo = Repo::acme();
    repo.write(
        "a/compose.yaml",
        "services:\n  db:\n    image: postgres:18\n    ports:\n      - \"${UREPO_PORT_A_DB}:5432\"\n",
    );
    repo.append(
        "urepo.toml",
        "\n[project.a.services]\ncompose = \"compose.yaml\"\nports   = [\"db\"]\n",
    );
    repo.commit("services");
    let other = repo.worktree("acme-2");
    let mut children: Vec<_> = [repo.root(), other]
        .iter()
        .map(|folder| {
            repo.command(folder, &["up", "a"], &[])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("urepo starts")
        })
        .collect();
    let mut ports = Vec::new();
    for child in &mut children {
        let mut line = String::new();
        let stdout = child.stdout.as_mut().expect("the output is piped");
        let mut reader = std::io::BufReader::new(stdout);
        std::io::BufRead::read_line(&mut reader, &mut line).expect("urepo prints a line");
        ports.push(support::ports(&line));
    }
    for mut child in children {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(ports[0].len(), 1, "{ports:?}");
    assert_ne!(ports[0], ports[1], "two worktrees share a port");
}
