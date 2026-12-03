//! The `js` extension: npm, pnpm, yarn, and bun workspaces, standalone
//! projects, relative path dependencies, local install tasks, output
//! inference, and script tasks.

use std::path::Path;

use urepo_core::extension::{Extension, ExtensionError, ProjectTask, Question};
use urepo_core::model::TaskReference;
use urepo_ext::Js;
use urepo_sys::sim::World;

use crate::support::questions::{ROOT, commands, discover, inputs, tasks, world};

fn js() -> Js {
    Js::new(Path::new(ROOT))
}

/// An npm workspace of `packages/*` and `apps/web`, with `packages/legacy`
/// excluded and `dist` ignored by git.
fn npm_workspace() -> World {
    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/package.json",
        r#"{"name": "root", "private": true, "workspaces": ["packages/*", "apps/web", "!packages/legacy"]}"#,
    );
    files.write("/work/package-lock.json", "{}");
    files.write("/work/.gitignore", "dist\n");
    files.write(
        "/work/packages/types/package.json",
        r#"{"name": "@acme/types", "version": "0.1.0", "scripts": {"test": "tsc --noEmit"}}"#,
    );
    files.write(
        "/work/packages/client/package.json",
        r#"{
          "name": "@acme/client",
          "version": "0.1.0",
          "type": "module",
          "main": "./dist/index.js",
          "types": "./dist/index.d.ts",
          "scripts": {"build": "tsc", "test": "tsc --noEmit && node --test tests/*.test.ts", "build:prod": "tsc -p prod.json"},
          "dependencies": {"@acme/types": "*", "apache-arrow": "21.2.0"},
          "devDependencies": {"typescript": "7.0.2"}
        }"#,
    );
    files.write(
        "/work/apps/web/package.json",
        r#"{
          "name": "web",
          "scripts": {"dev": "vite", "build": "vite build", "pretest": "echo hi"},
          "dependencies": {"@acme/client": "workspace:*"},
          "devDependencies": {"@acme/types": "*"},
          "optionalDependencies": {"@acme/missing": "1"}
        }"#,
    );
    files.write(
        "/work/packages/legacy/package.json",
        r#"{"name": "legacy"}"#,
    );
    files.write("/work/packages/dist/package.json", r#"{"name": "built"}"#);
    files.write("/work/packages/notes/README.md", "no manifest here");
    files.write(
        "/work/node_modules/@acme/types/package.json",
        r#"{"name": "@acme/types"}"#,
    );
    world
}

fn found(world: &mut World) -> Vec<(String, Vec<String>)> {
    discover(world, &js())
        .expect("the manifests are valid")
        .expect("the extension answers")
        .projects
        .into_iter()
        .map(|project| (project.path, project.depends))
        .collect()
}

#[test]
fn workspace_members_and_the_workspace_root_install_owner_are_discovered() {
    let mut world = npm_workspace();
    let answer = discover(&mut world, &js()).unwrap().unwrap();
    let paths: Vec<&str> = answer
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    // `.` owns workspace `install`; `legacy` is excluded by `!`, `dist` is git-ignored.
    assert_eq!(
        paths,
        [".", "apps/web", "packages/client", "packages/types"]
    );

    let install_prereq = vec![ProjectTask {
        project: ".".to_owned(),
        task: "install".parse().unwrap(),
    }];
    assert!(answer.projects[0].after.is_empty());
    for member in &answer.projects[1..] {
        assert_eq!(member.after, install_prereq, "{}", member.path);
    }
}

#[test]
fn a_dependency_on_another_members_name_is_an_edge() {
    let mut world = npm_workspace();
    let strings = |items: &[&str]| {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        found(&mut world),
        [
            (".".to_owned(), strings(&[])),
            (
                "apps/web".to_owned(),
                strings(&["packages/client", "packages/types"])
            ),
            ("packages/client".to_owned(), strings(&["packages/types"])),
            ("packages/types".to_owned(), strings(&[])),
        ]
    );
}

#[test]
fn the_object_form_of_workspaces_is_read_too() {
    let mut world = world();
    world.files_mut().write(
        "/work/package.json",
        r#"{"workspaces": {"packages": ["packages/types"]}}"#,
    );
    world.files_mut().write(
        "/work/packages/types/package.json",
        r#"{"name": "@acme/types", "scripts": {"test": "tsc"}}"#,
    );
    let paths: Vec<String> = found(&mut world)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    // No dependencies and no lockfile: root has no install task and no scripts.
    assert_eq!(paths, ["packages/types"]);
}

#[test]
fn a_root_workspace_with_scripts_runs_them_after_install() {
    let mut world = npm_workspace();
    world.files_mut().write(
        "/work/package.json",
        r#"{"name": "root", "private": true, "workspaces": ["packages/*", "apps/web", "!packages/legacy"], "scripts": {"check": "eslint ."}}"#,
    );
    let answer = tasks(&mut world, &js(), ".").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            ("check".to_owned(), vec!["npm run check".to_owned()]),
            ("install".to_owned(), vec!["npm ci".to_owned()]),
        ]
    );
    let install = &answer.tasks[&"install".parse().unwrap()];
    assert_eq!(install.local, Some(true));
    assert_eq!(install.cache, Some(true));
    assert_eq!(install.inputs, Some(Vec::new()));

    let check = &answer.tasks[&"check".parse().unwrap()];
    assert_eq!(
        check.after.as_deref(),
        Some(
            &[
                TaskReference::Local("install".parse().unwrap()),
                TaskReference::Dependencies("build".parse().unwrap()),
            ][..]
        )
    );
}

#[test]
fn standalone_mini_apps_connect_through_relative_path_deps_and_mix_package_managers() {
    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/packages/ui/package.json",
        r#"{
          "name": "@acme/ui",
          "main": "./dist/index.js",
          "scripts": {"build": "tsup", "test": "vitest run"},
          "devDependencies": {"tsup": "8.0.0"}
        }"#,
    );
    files.write(
        "/work/packages/ui/pnpm-lock.yaml",
        "lockfileVersion: '9.0'\n",
    );
    files.write(
        "/work/apps/web/package.json",
        r#"{
          "name": "web",
          "packageManager": "bun@1.4.5",
          "scripts": {"build": "bun build src/index.ts", "test": "bun test"},
          "dependencies": {"@acme/ui": "file:../../packages/ui"}
        }"#,
    );
    files.write("/work/apps/web/bun.lock", "{}");
    // A bare stub package.json with only `type` is ignored.
    files.write(
        "/work/packages/ui/cjs/package.json",
        r#"{"type": "commonjs"}"#,
    );

    assert_eq!(
        found(&mut world),
        [
            ("apps/web".to_owned(), vec!["packages/ui".to_owned()]),
            ("packages/ui".to_owned(), Vec::new()),
        ]
    );

    // `packages/ui` auto-detects pnpm from `pnpm-lock.yaml`, infers `dist` output, caches `build`.
    let ui_tasks = tasks(&mut world, &js(), "packages/ui").unwrap().unwrap();
    assert_eq!(
        commands(&ui_tasks),
        [
            ("build".to_owned(), vec!["pnpm run build".to_owned()]),
            (
                "install".to_owned(),
                vec!["pnpm install --frozen-lockfile".to_owned()]
            ),
            ("test".to_owned(), vec!["pnpm run test".to_owned()]),
        ]
    );
    let ui_build = &ui_tasks.tasks[&"build".parse().unwrap()];
    assert_eq!(ui_build.outputs.as_deref(), Some(&["dist".to_owned()][..]));
    assert_eq!(ui_build.cache, Some(true));
    assert_eq!(
        ui_build.after.as_deref(),
        Some(
            &[
                TaskReference::Local("install".parse().unwrap()),
                TaskReference::Dependencies("build".parse().unwrap()),
            ][..]
        )
    );

    // `apps/web` auto-detects bun from `packageManager`, waits on local `install` + `^build`,
    // and keeps `build` uncached because `package.json` declares no output path.
    let web_tasks = tasks(&mut world, &js(), "apps/web").unwrap().unwrap();
    assert_eq!(
        commands(&web_tasks),
        [
            ("build".to_owned(), vec!["bun run build".to_owned()]),
            (
                "install".to_owned(),
                vec!["bun install --frozen-lockfile".to_owned()]
            ),
            ("test".to_owned(), vec!["bun run test".to_owned()]),
        ]
    );
    let web_build = &web_tasks.tasks[&"build".parse().unwrap()];
    assert_eq!(web_build.outputs.as_deref(), Some(&[][..]));
    assert_eq!(web_build.cache, Some(false));

    // Each standalone app hashes its own enclosing lockfile.
    let web_inputs = inputs(&mut world, &js(), "apps/web:build")
        .unwrap()
        .unwrap();
    assert_eq!(web_inputs.files, ["apps/web/bun.lock"]);

    // `install` inputs include manifest, lockfile, absolute root, and `node_modules` presence.
    let web_install = inputs(&mut world, &js(), "apps/web:install")
        .unwrap()
        .unwrap();
    assert_eq!(
        web_install.files,
        ["apps/web/package.json", "apps/web/bun.lock"]
    );
    assert_eq!(
        web_install.values.get("install_root").map(String::as_str),
        Some("/work/apps/web")
    );
    assert_eq!(web_install.present, ["apps/web/node_modules"]);
}

#[test]
fn pnpm_workspace_yaml_expands_sub_workspace_and_uses_pnpm() {
    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/apps/portal/pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n  - '!packages/old'\n",
    );
    files.write(
        "/work/apps/portal/pnpm-lock.yaml",
        "lockfileVersion: '9.0'\n",
    );
    files.write(
        "/work/apps/portal/packages/core/package.json",
        r#"{"name": "@portal/core", "exports": {".": "./dist/index.js"}, "scripts": {"build": "tsc"}}"#,
    );
    files.write(
        "/work/apps/portal/packages/app/package.json",
        r#"{
          "name": "@portal/app",
          "scripts": {"test": "vitest run"},
          "dependencies": {"@portal/core": "workspace:*"}
        }"#,
    );
    files.write(
        "/work/apps/portal/packages/old/package.json",
        r#"{"name": "@portal/old", "scripts": {"test": "echo old"}}"#,
    );

    let answer = discover(&mut world, &js()).unwrap().unwrap();
    let edges: Vec<(&str, Vec<&str>, Vec<String>)> = answer
        .projects
        .iter()
        .map(|project| {
            (
                project.path.as_str(),
                project.depends.iter().map(String::as_str).collect(),
                project
                    .after
                    .iter()
                    .map(|task| format!("{}:{}", task.project, task.task))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        edges,
        [
            ("apps/portal", vec![], vec![]),
            (
                "apps/portal/packages/app",
                vec!["apps/portal/packages/core"],
                vec!["apps/portal:install".to_owned()]
            ),
            (
                "apps/portal/packages/core",
                vec![],
                vec!["apps/portal:install".to_owned()]
            ),
        ]
    );

    let root_tasks = tasks(&mut world, &js(), "apps/portal").unwrap().unwrap();
    assert_eq!(
        commands(&root_tasks),
        [(
            "install".to_owned(),
            vec!["pnpm install --frozen-lockfile".to_owned()]
        )]
    );
    let app_tasks = tasks(&mut world, &js(), "apps/portal/packages/app")
        .unwrap()
        .unwrap();
    assert_eq!(
        commands(&app_tasks),
        [("test".to_owned(), vec!["pnpm run test".to_owned()])]
    );

    let root_install_inputs = inputs(&mut world, &js(), "apps/portal:install")
        .unwrap()
        .unwrap();
    assert_eq!(
        root_install_inputs.files,
        [
            "apps/portal/pnpm-workspace.yaml",
            "apps/portal/pnpm-lock.yaml",
            "apps/portal/packages/app/package.json",
            "apps/portal/packages/core/package.json",
        ]
    );
    assert_eq!(root_install_inputs.present, ["apps/portal/node_modules"]);

    let app_inputs = inputs(&mut world, &js(), "apps/portal/packages/app:test")
        .unwrap()
        .unwrap();
    assert_eq!(
        app_inputs.files,
        [
            "apps/portal/pnpm-lock.yaml",
            "apps/portal/pnpm-workspace.yaml",
        ]
    );
}

#[test]
fn yarn_is_detected_from_yarn_lock() {
    let mut world = world();
    world.files_mut().write("/work/yarn.lock", "");
    world.files_mut().write(
        "/work/package.json",
        r#"{"name": "app", "scripts": {"lint": "eslint ."}, "devDependencies": {"eslint": "9.0.0"}}"#,
    );
    let answer = tasks(&mut world, &js(), ".").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            (
                "install".to_owned(),
                vec!["yarn install --immutable".to_owned()]
            ),
            ("lint".to_owned(), vec!["yarn run lint".to_owned()]),
        ]
    );
}

#[test]
fn an_empty_repo_has_no_projects_and_watches_both_manifest_names() {
    let mut world = world();
    let answer = discover(&mut world, &js()).unwrap().unwrap();
    assert!(answer.projects.is_empty());
    assert_eq!(answer.read, ["package.json", "pnpm-workspace.yaml"]);
}

#[test]
fn a_manifest_that_does_not_parse_is_an_error_that_names_the_file() {
    let mut world = npm_workspace();
    world
        .files_mut()
        .write("/work/packages/types/package.json", "{");
    let error = discover(&mut world, &js()).unwrap_err();
    assert!(
        matches!(
            &error,
            ExtensionError::Failed {
                question: Question::Discover,
                ..
            }
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("packages/types/package.json"),
        "{error}"
    );
}

#[test]
fn each_script_maps_colons_to_hyphens_and_infers_build_outputs_and_after() {
    let mut world = npm_workspace();
    let answer = tasks(&mut world, &js(), "packages/client")
        .unwrap()
        .unwrap();
    assert_eq!(
        commands(&answer),
        [
            ("build".to_owned(), vec!["npm run build".to_owned()]),
            (
                "build-prod".to_owned(),
                vec!["npm run build:prod".to_owned()]
            ),
            ("test".to_owned(), vec!["npm run test".to_owned()]),
        ]
    );
    let renamed = &answer.tasks[&"build-prod".parse().unwrap()];
    assert_eq!(
        renamed.description.as_deref(),
        Some("npm script `build:prod`: tsc -p prod.json")
    );
    // A `build-*` script may build something else than package.json describes (a Storybook
    // into storybook-static/, say), so it infers no outputs and stays uncached until a project
    // file extends it with its own.
    assert_eq!(renamed.outputs.as_deref(), Some(&[][..]));
    assert_eq!(renamed.cache, Some(false));

    let build = &answer.tasks[&"build".parse().unwrap()];
    assert_eq!(build.description.as_deref(), Some("npm script: tsc"));
    assert_eq!(build.outputs.as_deref(), Some(&["dist".to_owned()][..]));
    assert_eq!(build.cache, Some(true));
    assert_eq!(
        build.after.as_deref(),
        Some(&[TaskReference::Dependencies("build".parse().unwrap())][..])
    );

    // `apps/web:build` has no output fields in package.json so it defaults to cache = false.
    let web = tasks(&mut world, &js(), "apps/web").unwrap().unwrap();
    let web_build = &web.tasks[&"build".parse().unwrap()];
    assert_eq!(web_build.cache, Some(false));
    assert_eq!(web_build.outputs.as_deref(), Some(&[][..]));
}

#[test]
fn two_scripts_that_give_one_task_name_are_an_error_that_names_both() {
    let mut world = npm_workspace();
    world.files_mut().write(
        "/work/packages/client/package.json",
        r#"{"name": "client", "scripts": {"build:prod": "a", "build-prod": "b"}}"#,
    );
    let error = tasks(&mut world, &js(), "packages/client").unwrap_err();
    assert!(
        error.to_string().contains(
            "packages/client/package.json: the scripts `build-prod` and `build:prod` both give the task `build-prod`"
        ),
        "{error}"
    );
}

#[test]
fn a_script_whose_name_gives_no_task_name_is_an_error() {
    let mut world = npm_workspace();
    world.files_mut().write(
        "/work/packages/client/package.json",
        r#"{"name": "client", "scripts": {"build": "tsc", "-x": "y"}}"#,
    );
    let error = tasks(&mut world, &js(), "packages/client").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the script `-x` gives no task name"),
        "{error}"
    );
}

#[test]
fn a_member_without_scripts_has_no_tasks() {
    let mut world = npm_workspace();
    let answer = tasks(&mut world, &js(), "packages/legacy")
        .unwrap()
        .unwrap();
    assert!(answer.tasks.is_empty());
}

#[test]
fn inputs_add_the_enclosing_lock_file_and_workspace_manifest() {
    let mut world = npm_workspace();
    let answer = inputs(&mut world, &js(), "apps/web:dev").unwrap().unwrap();
    assert_eq!(answer.files, ["package-lock.json", "package.json"]);
}

#[test]
fn the_extension_has_name_js_and_schema_1() {
    assert_eq!(js().name().as_str(), "js");
    assert_eq!(js().schema(), 1);
    assert_eq!(js().detect_files(), ["package.json", "pnpm-workspace.yaml"]);
}

#[test]
fn hidden_dot_folders_are_skipped_during_discovery() {
    let mut world = world();
    world.files_mut().write(
        "/work/apps/cloud/.railway/package.json",
        r#"{"name": "cloud-railway", "devDependencies": {"railway": "3.19.1"}}"#,
    );
    world.files_mut().write(
        "/work/apps/cloud/web/package.json",
        r#"{"name": "cloud-web", "scripts": {"build": "vite build"}}"#,
    );
    assert_eq!(
        found(&mut world),
        [("apps/cloud/web".to_owned(), Vec::new())]
    );
}

#[test]
fn watching_and_cache_clearing_scripts_stay_local_whatever_their_prefix() {
    let mut world = world();
    world.files_mut().write(
        "/work/apps/site/package.json",
        r#"{
          "name": "site",
          "scripts": {
            "test": "vitest run",
            "watch": "tsc --watch",
            "test:watch": "vitest",
            "test:cache-clear": "vitest --clearCache",
            "build:clean": "rm -rf dist"
          }
        }"#,
    );
    let answer = tasks(&mut world, &js(), "apps/site").unwrap().unwrap();
    let test = &answer.tasks[&"test".parse().unwrap()];
    assert_eq!(test.local, None);
    assert_eq!(test.cache, Some(true));
    for name in ["watch", "test-watch", "test-cache-clear", "build-clean"] {
        let task = &answer.tasks[&name.parse().unwrap()];
        assert_eq!(task.local, Some(true), "{name}");
        assert_eq!(task.cache, Some(false), "{name}");
        assert_eq!(task.after, None, "{name}");
    }
}

#[test]
fn non_check_scripts_stay_local_and_uncached_while_deploy_requires_confirmation() {
    let mut world = world();
    world.files_mut().write(
        "/work/apps/site/package.json",
        r#"{
          "name": "site",
          "scripts": {
            "build": "vite build",
            "check": "svelte-check",
            "dev": "vite dev",
            "preview": "vite preview",
            "format": "prettier --write .",
            "icons": "node scripts/icons.ts",
            "deploy": "wrangler deploy"
          }
        }"#,
    );
    let answer = tasks(&mut world, &js(), "apps/site").unwrap().unwrap();

    let check = &answer.tasks[&"check".parse().unwrap()];
    assert_eq!(check.local, None);
    assert_eq!(check.cache, Some(true));
    assert_eq!(check.confirm, None);

    let dev = &answer.tasks[&"dev".parse().unwrap()];
    assert_eq!(dev.local, Some(true));
    assert_eq!(dev.cache, Some(false));
    assert_eq!(dev.confirm, None);
    assert_eq!(
        dev.after.as_deref(),
        Some(&[TaskReference::Dependencies("build".parse().unwrap())][..])
    );

    let preview = &answer.tasks[&"preview".parse().unwrap()];
    assert_eq!(preview.local, Some(true));
    assert_eq!(preview.cache, Some(false));
    assert_eq!(
        preview.after.as_deref(),
        Some(&[TaskReference::Dependencies("build".parse().unwrap())][..])
    );

    let format = &answer.tasks[&"format".parse().unwrap()];
    assert_eq!(format.local, Some(true));
    assert_eq!(format.cache, Some(false));
    assert_eq!(format.after, None);

    let icons = &answer.tasks[&"icons".parse().unwrap()];
    assert_eq!(icons.local, Some(true));
    assert_eq!(icons.cache, Some(false));
    assert_eq!(icons.after, None);

    let deploy = &answer.tasks[&"deploy".parse().unwrap()];
    assert_eq!(deploy.local, Some(true));
    assert_eq!(deploy.cache, Some(false));
    assert!(deploy.confirm.is_some());
}

#[test]
fn end_to_end_standalone_mini_apps_install_build_restore_and_recover_missing_node_modules() {
    use std::sync::{Arc, Mutex};

    use urepo_core::extension::ExtensionCatalog;
    use urepo_core::run::{Reason, RunObserver, TaskRunRequest, TaskState};
    use urepo_core::session::{Outside, Session};
    use urepo_ext::{Compose, available, built_in, built_in_names};
    use urepo_sys::sim::Behaviour;

    struct Silent;
    impl RunObserver for Silent {}

    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/.urepo/urepo.toml",
        "[workspace]\nname = \"mono\"\nurepo = \"0.1.0\"\nextensions = [\"js\"]\n",
    );
    files.write("/work/.gitignore", "dist/\nout/\nnode_modules/\n");
    files.write(
        "/work/packages/ui/package.json",
        r#"{
          "name": "@acme/ui",
          "main": "./dist/index.js",
          "scripts": {"build": "tsup"},
          "devDependencies": {"tsup": "8.0.0"}
        }"#,
    );
    files.write(
        "/work/packages/ui/pnpm-lock.yaml",
        "lockfileVersion: '9.0'\n",
    );
    files.write("/work/packages/ui/src/index.ts", "export const x = 1;\n");
    files.write(
        "/work/apps/web/package.json",
        r#"{
          "name": "web",
          "packageManager": "bun@1.4.5",
          "scripts": {"build": "bun build"},
          "dependencies": {"@acme/ui": "file:../../packages/ui"}
        }"#,
    );
    files.write("/work/apps/web/bun.lock", "{}");
    files.write(
        "/work/apps/web/src/main.ts",
        "import { x } from '@acme/ui';\n",
    );

    let executed: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&executed);
    world.process(|invocation| (invocation.command.program == "git").then(|| Behaviour::exit(0)));
    world.process(move |invocation| {
        let script = invocation.script()?;
        let folder = invocation.folder().to_string_lossy().replace('\\', "/");
        log.lock().unwrap().push((folder, script.to_owned()));
        match script {
            "pnpm install --frozen-lockfile" => {
                Some(Behaviour::exit(0).writes("node_modules/.modules.yaml", "ok\n"))
            }
            "bun install --frozen-lockfile" => {
                Some(Behaviour::exit(0).writes("node_modules/.bun", "ok\n"))
            }
            "pnpm run build" => {
                assert!(
                    invocation
                        .read("/work/packages/ui/node_modules/.modules.yaml")
                        .is_some(),
                    "packages/ui:install must finish before packages/ui:build"
                );
                Some(Behaviour::exit(0).writes("dist/index.js", "export const x = 1;\n"))
            }
            "bun run build" => {
                assert!(
                    invocation
                        .read("/work/apps/web/node_modules/.bun")
                        .is_some(),
                    "apps/web:install must finish before apps/web:build"
                );
                assert!(
                    invocation.read("/work/packages/ui/dist/index.js").is_some(),
                    "packages/ui:build must produce dist/index.js before apps/web:build"
                );
                Some(Behaviour::exit(0))
            }
            _ => None,
        }
    });

    let run_build = |world: &mut World| {
        let names = built_in_names();
        let stacks = Compose::new();
        world
            .run(async |sys| {
                let catalog = ExtensionCatalog {
                    built_in_names: &names,
                    built_in: &built_in,
                    available: &available,
                };
                let session =
                    Session::open(sys, Path::new(ROOT), catalog, Outside { stacks: &stacks });
                let scheduler = session.scheduler().await?;
                let tasks = scheduler
                    .graph()
                    .select_tasks("build", None, Path::new(ROOT))?;
                scheduler
                    .run(sys, &tasks, &TaskRunRequest::default(), &Silent)
                    .await
            })
            .finished()
            .unwrap()
            .unwrap()
    };

    // Cold run installs both mini-apps and builds ui before web.
    let cold = run_build(&mut world);
    let states = |view: &urepo_core::run::TaskRunView| -> Vec<(String, TaskState)> {
        view.tasks
            .iter()
            .map(|report| (report.task.to_string(), report.state))
            .collect()
    };
    assert_eq!(
        states(&cold),
        [
            ("apps/web:install".to_owned(), TaskState::Ran),
            ("packages/ui:install".to_owned(), TaskState::Ran),
            ("packages/ui:build".to_owned(), TaskState::Ran),
            ("apps/web:build".to_owned(), TaskState::Ran),
        ]
    );
    let cold_log: Vec<(String, String)> = executed.lock().unwrap().drain(..).collect();
    let position = |folder: &str, script: &str| {
        cold_log
            .iter()
            .position(|(logged_folder, logged_script)| {
                logged_folder == folder && logged_script == script
            })
            .unwrap_or_else(|| panic!("missing ({folder}, {script}) in {cold_log:?}"))
    };
    assert_eq!(cold_log.len(), 4);
    let ui_install_index = position("/work/packages/ui", "pnpm install --frozen-lockfile");
    let web_install_index = position("/work/apps/web", "bun install --frozen-lockfile");
    let ui_build_index = position("/work/packages/ui", "pnpm run build");
    let web_build_index = position("/work/apps/web", "bun run build");
    assert!(ui_install_index < ui_build_index);
    assert!(web_install_index < web_build_index);
    assert!(ui_build_index < web_build_index);

    // Warm run hits cache for installs and ui:build; web:build stays uncached
    // because package.json declares no output directory.
    let warm = run_build(&mut world);
    assert_eq!(
        states(&warm),
        [
            ("apps/web:install".to_owned(), TaskState::Current),
            ("packages/ui:install".to_owned(), TaskState::Current),
            ("packages/ui:build".to_owned(), TaskState::Current),
            ("apps/web:build".to_owned(), TaskState::Ran),
        ]
    );
    assert_eq!(
        executed.lock().unwrap().drain(..).collect::<Vec<_>>(),
        [("/work/apps/web".to_owned(), "bun run build".to_owned())]
    );

    // Deleting `packages/ui/dist` still hits cache and restores `dist/index.js`
    // before `apps/web:build` runs.
    world.files_mut().remove("/work/packages/ui/dist");
    assert!(
        world
            .files()
            .read("/work/packages/ui/dist/index.js")
            .is_none()
    );
    let restored = run_build(&mut world);
    assert_eq!(
        restored
            .tasks
            .iter()
            .find(|task| task.task.to_string() == "packages/ui:build")
            .unwrap()
            .state,
        TaskState::Current
    );
    assert!(
        world
            .files()
            .read("/work/packages/ui/dist/index.js")
            .is_some()
    );
    assert_eq!(
        executed.lock().unwrap().drain(..).collect::<Vec<_>>(),
        [("/work/apps/web".to_owned(), "bun run build".to_owned())]
    );

    // Deleting `packages/ui/node_modules` re-runs only `packages/ui:install`
    // with `Reason::Missing` while keeping `packages/ui:build` current.
    world.files_mut().remove("/work/packages/ui/node_modules");
    let recovered = run_build(&mut world);
    let ui_install = recovered
        .tasks
        .iter()
        .find(|task| task.task.to_string() == "packages/ui:install")
        .unwrap();
    assert_eq!(ui_install.state, TaskState::Ran);
    assert_eq!(
        ui_install.reason,
        Reason::Missing {
            path: "packages/ui/node_modules".to_owned()
        }
    );
    let ui_build = recovered
        .tasks
        .iter()
        .find(|task| task.task.to_string() == "packages/ui:build")
        .unwrap();
    assert_eq!(ui_build.state, TaskState::Current);
    assert_eq!(
        executed.lock().unwrap().drain(..).collect::<Vec<_>>(),
        [
            (
                "/work/packages/ui".to_owned(),
                "pnpm install --frozen-lockfile".to_owned()
            ),
            ("/work/apps/web".to_owned(), "bun run build".to_owned()),
        ]
    );
}

#[test]
fn end_to_end_pnpm_workspace_runs_root_install_once_before_members() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use urepo_core::extension::ExtensionCatalog;
    use urepo_core::run::{RunObserver, TaskRunRequest, TaskState};
    use urepo_core::session::{Outside, Session};
    use urepo_ext::{Compose, available, built_in, built_in_names};
    use urepo_sys::sim::Behaviour;

    struct Silent;
    impl RunObserver for Silent {}

    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/.urepo/urepo.toml",
        "[workspace]\nname = \"acme\"\nurepo = \"0.1.0\"\nextensions = [\"js\"]\n",
    );
    files.write("/work/.gitignore", "dist/\nnode_modules/\n");
    files.write(
        "/work/pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n  - 'apps/*'\n",
    );
    files.write("/work/pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
    files.write(
        "/work/packages/ui/package.json",
        r#"{
          "name": "@acme/ui",
          "main": "./dist/index.js",
          "scripts": {"build": "tsc"},
          "devDependencies": {"typescript": "5.8.0"}
        }"#,
    );
    files.write(
        "/work/apps/web/package.json",
        r#"{
          "name": "web",
          "main": "./dist/app.js",
          "scripts": {"build": "vite build"},
          "dependencies": {"@acme/ui": "workspace:*"}
        }"#,
    );

    let installs = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&installs);
    world.process(|invocation| (invocation.command.program == "git").then(|| Behaviour::exit(0)));
    world.process(move |invocation| match invocation.script()? {
        "pnpm install --frozen-lockfile" => {
            assert_eq!(invocation.folder(), Path::new(ROOT));
            count.fetch_add(1, Ordering::SeqCst);
            Some(Behaviour::exit(0).writes("node_modules/.modules.yaml", "ok\n"))
        }
        "pnpm run build" => {
            assert!(
                invocation
                    .read("/work/node_modules/.modules.yaml")
                    .is_some(),
                "root install must finish before member builds"
            );
            if invocation.folder() == Path::new("/work/packages/ui") {
                Some(Behaviour::exit(0).writes("dist/index.js", "ui\n"))
            } else {
                assert!(
                    invocation.read("/work/packages/ui/dist/index.js").is_some(),
                    "packages/ui:build must run before apps/web:build"
                );
                Some(Behaviour::exit(0).writes("dist/app.js", "web\n"))
            }
        }
        _ => None,
    });

    let names = built_in_names();
    let stacks = Compose::new();
    let view = world
        .run(async |sys| {
            let catalog = ExtensionCatalog {
                built_in_names: &names,
                built_in: &built_in,
                available: &available,
            };
            let session = Session::open(sys, Path::new(ROOT), catalog, Outside { stacks: &stacks });
            let scheduler = session.scheduler().await?;
            let tasks = scheduler
                .graph()
                .select_tasks("build", None, Path::new(ROOT))?;
            scheduler
                .run(sys, &tasks, &TaskRunRequest::default(), &Silent)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();

    assert_eq!(installs.load(Ordering::SeqCst), 1);
    let states: Vec<(String, TaskState)> = view
        .tasks
        .iter()
        .map(|report| (report.task.to_string(), report.state))
        .collect();
    assert_eq!(
        states,
        [
            ("acme:install".to_owned(), TaskState::Ran),
            ("packages/ui:build".to_owned(), TaskState::Ran),
            ("apps/web:build".to_owned(), TaskState::Ran),
        ]
    );
}
