//! The cases of the JavaScript extension: what a change to a pnpm, Yarn, or
//! Bun workspace runs again. They belong to step E3 of track P.

use super::*;

/// `acme` with a pnpm workspace in `shop`: `web` needs `lib` by
/// `workspace:*`, and `pnpm-lock.yaml` locks `clsx` for `lib` and
/// `left-pad` for `web`. Each task ran one time.
fn shop() -> Repo {
    let mut repo = Repo::acme();
    repo.write("shop/package.json", r#"{"private": true}"#);
    repo.write(
        "shop/pnpm-workspace.yaml",
        "packages:\n  - 'web'\n  - 'lib'\n",
    );
    repo.write("shop/pnpm-lock.yaml", PNPM_LOCK);
    repo.write(
        "shop/web/package.json",
        r#"{"name": "@shop/web", "scripts": {"test": "vitest run"}, "dependencies": {"@shop/lib": "workspace:*", "left-pad": "^1"}}"#,
    );
    repo.write(
        "shop/lib/package.json",
        r#"{"name": "@shop/lib", "scripts": {"test": "vitest run"}, "dependencies": {"clsx": "^2"}}"#,
    );
    repo.commit("shop");
    passes(&repo.urepo(&["run", "test"]));
    repo
}

const PNPM_LOCK: &str = "lockfileVersion: '9.0'

importers:

  .: {}

  lib:
    dependencies:
      clsx:
        specifier: ^2
        version: 2.1.0

  web:
    dependencies:
      '@shop/lib':
        specifier: workspace:*
        version: link:../lib
      left-pad:
        specifier: ^1
        version: 1.3.0

packages:

  clsx@2.1.0:
    resolution: {integrity: sha512-clsx}

  left-pad@1.3.0:
    resolution: {integrity: sha512-pad}

snapshots:

  clsx@2.1.0: {}

  left-pad@1.3.0: {}
";

#[test]
fn a_pnpm_workspace_installs_one_time_and_runs_each_script_with_pnpm() {
    let repo = shop();
    assert_eq!(repo.calls_of("pnpm install --frozen-lockfile").len(), 1);
    assert_eq!(repo.calls_of("pnpm run test").len(), 2);
}

#[test]
fn a_change_to_a_member_reruns_the_member_that_needs_it_by_workspace() {
    let repo = shop();
    repo.append("shop/lib/index.js", "export const x = 1;\n");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    assert_eq!(state(&run.out, "lib:test"), "ran");
    assert_eq!(state(&run.out, "web:test"), "ran");
    assert_eq!(state(&run.out, "c:test"), "cached");
}

#[test]
fn a_bump_in_the_pnpm_lockfile_reruns_only_the_member_that_uses_the_package() {
    let repo = shop();
    repo.replace("shop/pnpm-lock.yaml", "sha512-pad", "sha512-pad2");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    assert_eq!(state(&run.out, "web:test"), "ran");
    assert_eq!(state(&run.out, "lib:test"), "cached");
}

#[test]
fn a_lockfile_of_a_form_it_does_not_know_reruns_every_member_of_it() {
    let repo = shop();
    repo.replace("shop/pnpm-lock.yaml", "'9.0'", "'6.0'");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    assert_eq!(state(&run.out, "web:test"), "ran");
    assert_eq!(state(&run.out, "lib:test"), "ran");
}

#[test]
fn a_change_to_another_lockfile_or_to_the_pnpm_workspace_reruns_every_member() {
    for (path, text) in [
        ("shop/yarn.lock", "# yarn lockfile v1\n"),
        ("shop/bun.lock", "{}"),
        (
            "shop/pnpm-workspace.yaml",
            "packages:\n  - 'web'\n  - 'lib'\nonlyBuiltDependencies: []\n",
        ),
    ] {
        let repo = shop();
        repo.write(path, text);
        let run = repo.urepo(&["run", "test"]);
        passes(&run);
        assert_eq!(state(&run.out, "web:test"), "ran", "{path}");
        assert_eq!(state(&run.out, "lib:test"), "ran", "{path}");
    }
}

#[test]
fn a_yarn_and_a_bun_workspace_install_and_run_with_their_own_manager() {
    for (manager, install) in [
        ("yarn@4.5.0", "yarn install"),
        ("bun@1.3.10", "bun install"),
    ] {
        let mut repo = Repo::acme();
        repo.write(
            "shop/package.json",
            &format!(r#"{{"workspaces": ["lib"], "packageManager": "{manager}"}}"#),
        );
        repo.write(
            "shop/lib/package.json",
            r#"{"name": "@shop/lib", "scripts": {"test": "vitest run"}}"#,
        );
        repo.commit("shop");
        passes(&repo.urepo(&["run", "lib:test"]));
        assert_eq!(repo.calls_of(install).len(), 1, "{manager}");
        let program = install.split(' ').next().unwrap_or_default();
        assert_eq!(
            repo.calls_of(&format!("{program} run test")).len(),
            1,
            "{manager}"
        );
    }
}

#[test]
fn a_script_with_a_colon_runs_as_the_task_with_a_dot() {
    let mut repo = Repo::acme();
    repo.replace(
        "c/package.json",
        "\"test\": \"vitest run\",",
        "\"test\": \"vitest run\",\n    \"test:unit\": \"vitest run unit\",",
    );
    repo.commit("test:unit");
    let run = repo.urepo(&["run", "c:test.unit"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:test.unit"), "ran");
    assert_eq!(repo.calls_of("npm run test:unit").len(), 1);
}
