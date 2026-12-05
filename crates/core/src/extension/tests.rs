//! The extensions of the file and the programs, on the simulator.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_api::question::{Asked, Question};
use urepo_api::{
    BuildQuestion, Config, Deploy, FindAnswer, FindQuestion, FoundProject, FoundTask, Language,
    LanguageConfig, ProjectPlace, TasksAnswer, TasksQuestion, Tool,
};
use urepo_sys::sim::{self, Behaviour, Invocation, World};

use super::*;

const ROOT: &str = "/work/acme";
const ZIG: &str = "/bin/urepo-lang-zig";
const FLY: &str = "/bin/urepo-deploy-fly";

/// A world of `seed`, set up with `files`.
fn world(seed: u64, files: &[(&str, &str)]) -> World {
    let mut world = World::new(seed);
    set_up(&mut world, files);
    world
}

/// Puts `files` in the repository of `world`, sets `PATH` to `/bin`, and
/// puts the programs `urepo-lang-zig` and `urepo-deploy-fly` there.
fn set_up(world: &mut World, files: &[(&str, &str)]) {
    world.set_variable("PATH", "/bin");
    world.set_variable("SECRET", "kept");
    for (path, text) in files {
        world.files_mut().write(Path::new(ROOT).join(path), *text);
    }
    world.files_mut().write(ZIG, "#!/bin/sh\n");
    world.files_mut().write(FLY, "#!/bin/sh\n");
}

/// The files of the repository in `world`, from the root.
fn files_of(world: &mut World) -> Vec<String> {
    let mut files: Vec<String> = world
        .files()
        .paths()
        .filter_map(|path| path.strip_prefix(ROOT).ok())
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}

/// The question that the program was asked, as it reads it.
fn asked(invocation: &Invocation<'_>) -> Asked {
    let urepo_sys::Input::Bytes(bytes) = &invocation.command.input else {
        panic!("the question is written to the program");
    };
    serde_json::from_slice(bytes).expect("the question is JSON")
}

/// What the stand-in of `urepo-lang-zig` answers in `invocation`: each
/// folder with a `build.zig` is a project, whose `locked` is the content of
/// that file.
fn zig_answer(invocation: &Invocation<'_>) -> String {
    match asked(invocation).question {
        Question::Find(question) => serde_json::json!({
            "version": 1,
            "workspaces": zig_projects(invocation, &question).iter().map(|(path, _)| {
                serde_json::json!({"path": path, "files": [], "lockfile": null, "stub": [], "keep": [], "install": null})
            }).collect::<Vec<_>>(),
            "projects": zig_projects(invocation, &question).iter().map(|(path, locked)| {
                serde_json::json!({"path": path, "workspace": path, "needs": [], "locked": locked})
            }).collect::<Vec<_>>(),
            "read": zig_projects(invocation, &question).iter().map(|(path, _)| {
                urepo_api::path::join(path, "build.zig")
            }).collect::<Vec<_>>(),
        })
        .to_string(),
        Question::Tasks(question) => serde_json::json!({
            "version": 1,
            "tasks": [{"name": "test", "run": [format!("zig build test # {}", question.project.path)], "after": [], "outputs": [], "from": "zig", "tools": []}],
        })
        .to_string(),
        _ => panic!("a language is asked find and tasks"),
    }
}

/// Each folder of `question` with a `build.zig`, and its content.
fn zig_projects(invocation: &Invocation<'_>, question: &FindQuestion) -> Vec<(String, String)> {
    question
        .folders
        .iter()
        .filter_map(|folder| {
            let path = question
                .root
                .join(urepo_api::path::join(folder, "build.zig"));
            let content = invocation.read(path)?;
            Some((
                folder.clone(),
                String::from_utf8_lossy(content).into_owned(),
            ))
        })
        .collect()
}

/// Makes `urepo-lang-zig` answer as [`zig_answer`], and counts its starts.
fn serve_zig(world: &mut World) -> Arc<AtomicUsize> {
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&starts);
    world.process(move |invocation| {
        (invocation.command.program == ZIG).then(|| {
            counted.fetch_add(1, Ordering::Relaxed);
            Behaviour::exit(0).stdout(zig_answer(invocation))
        })
    });
    starts
}

/// Makes `urepo-lang-zig` answer `behaviour` to every question.
fn serve_zig_with(world: &mut World, behaviour: Behaviour) {
    world.process(move |invocation| (invocation.command.program == ZIG).then(|| behaviour.clone()));
}

/// The pinned tools of the tests: each program is installed in `/bin`.
struct InBin;

impl PinnedPrograms for InBin {
    fn program<'a>(
        &'a self,
        sys: &'a dyn Sys,
        name: &'a str,
    ) -> BoxFuture<'a, Result<PathBuf, ExtensionError>> {
        Box::pin(async move {
            let path = Path::new("/bin").join(name);
            match sys.metadata(&path) {
                Ok(Some(_)) => Ok(path),
                _ => Err(ExtensionError::new(format!(
                    "the archive of {name} 1.0.0 has no program {name}\n  fix: correct url or programs in [tool.{name}] of urepo.toml"
                ))),
            }
        })
    }
}

/// The pinned tools of the tests.
fn in_bin() -> Arc<dyn PinnedPrograms> {
    Arc::new(InBin)
}

/// The language of `urepo-lang-zig` for a repository with `files`.
fn zig(files: &[String]) -> ProgramLanguage {
    ProgramLanguage {
        name: "zig".to_owned(),
        program: Program {
            name: "urepo-lang-zig".to_owned(),
            root: PathBuf::from(ROOT),
            limit: LANGUAGE_LIMIT,
            pinned: in_bin(),
        },
        kept_at: Some(PathBuf::from("/home/user/.urepo/extensions/zig.json")),
        files: hash::json(&files),
        kept: Mutex::new(None),
    }
}

/// The question `find` for the folders of `files`.
fn find_question(files: &[String]) -> FindQuestion {
    let mut folders: Vec<String> = files
        .iter()
        .map(|file| {
            file.rsplit_once('/')
                .map_or(".".to_owned(), |(folder, _)| folder.to_owned())
        })
        .collect();
    folders.sort();
    folders.dedup();
    FindQuestion {
        root: PathBuf::from(ROOT),
        folders,
    }
}

/// Asks `language` the question `find` for `files` in `world`.
fn find(
    world: &mut World,
    language: &dyn Language,
    files: &[String],
) -> Result<FindAnswer, ExtensionError> {
    let question = find_question(files);
    world
        .run(async |sys| language.find(sys, &question).await)
        .finished()
        .expect("the run finishes")
}

#[test]
fn a_language_of_the_file_finds_each_folder_with_its_file() {
    let mut world = world(
        1,
        &[
            ("e/go.mod", "module e\n"),
            ("e/main.go", ""),
            ("a/app.py", ""),
        ],
    );
    let files = files_of(&mut world);
    let go = FileLanguage {
        name: "go".to_owned(),
        detect: "go.mod".to_owned(),
    };
    let answer = find(&mut world, &go, &files).unwrap();
    assert_eq!(
        answer.projects,
        [FoundProject {
            path: "e".to_owned(),
            workspace: "e".to_owned(),
            needs: Vec::new(),
            locked: None,
            failure: None,
        }]
    );
    assert_eq!(answer.read, ["e/go.mod"]);
}

#[test]
fn a_program_is_asked_find_with_its_version_and_its_answer_is_read() {
    let mut world = world(1, &[("f/build.zig", "one"), ("f/main.zig", "")]);
    let questions = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&questions);
    world.process(move |invocation| {
        (invocation.command.program == ZIG).then(|| {
            seen.lock().unwrap().push((
                asked(invocation),
                invocation.command.variables.clone(),
                invocation.folder().to_path_buf(),
            ));
            Behaviour::exit(0).stdout(zig_answer(invocation))
        })
    });
    let files = files_of(&mut world);
    let answer = find(&mut world, &zig(&files), &files).unwrap();
    assert_eq!(answer.projects[0].path, "f");
    assert_eq!(answer.projects[0].locked.as_deref(), Some("one"));
    let questions = questions.lock().unwrap();
    let (asked, variables, folder) = &questions[0];
    assert_eq!(asked.version, urepo_api::question::VERSION);
    assert_eq!(asked.question, Question::Find(find_question(&files)));
    assert_eq!(variables.get("PATH").map(String::as_str), Some("/bin"));
    assert_eq!(
        variables.get("SECRET"),
        None,
        "a language program sees few variables"
    );
    assert_eq!(folder, Path::new(ROOT));
}

#[test]
fn the_answer_is_kept_until_a_file_that_the_program_read_changes() {
    let mut world = world(1, &[("f/build.zig", "one"), ("f/main.zig", "")]);
    let starts = serve_zig(&mut world);
    let files = files_of(&mut world);
    let tasks_of = |world: &mut World, language: &ProgramLanguage| {
        let question = TasksQuestion {
            root: PathBuf::from(ROOT),
            project: find(world, language, &files).unwrap().projects[0].clone(),
        };
        world
            .run(async |sys| language.tasks(sys, &question).await)
            .finished()
            .unwrap()
            .unwrap()
    };
    tasks_of(&mut world, &zig(&files));
    assert_eq!(starts.load(Ordering::Relaxed), 2, "find and tasks");
    tasks_of(&mut world, &zig(&files));
    assert_eq!(starts.load(Ordering::Relaxed), 2, "both answers are kept");
    world
        .files_mut()
        .write(Path::new(ROOT).join("f/main.zig"), "fn main() {}");
    tasks_of(&mut world, &zig(&files));
    assert_eq!(
        starts.load(Ordering::Relaxed),
        2,
        "a file the program did not read"
    );
    world
        .files_mut()
        .write(Path::new(ROOT).join("f/build.zig"), "two");
    let answer = find(&mut world, &zig(&files), &files).unwrap();
    assert_eq!(starts.load(Ordering::Relaxed), 3, "a file the program read");
    assert_eq!(answer.projects[0].locked.as_deref(), Some("two"));
}

#[test]
fn a_kept_answer_is_the_answer_of_the_program_over_many_seeds() {
    sim::check(|world| {
        set_up(world, &[("f/build.zig", "v"), ("f/main.zig", "")]);
        let starts = serve_zig(world);
        let mut state = world.seed().wrapping_mul(6_364_136_223_846_793_005) | 1;
        for step in 0..8 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let folder = ["f", "g", "h"][usize::try_from(state >> 62).unwrap() % 3];
            match (state >> 40) % 4 {
                0 => world.files_mut().write(
                    Path::new(ROOT).join(folder).join("build.zig"),
                    format!("v{step}"),
                ),
                1 => world
                    .files_mut()
                    .remove(Path::new(ROOT).join(folder).join("build.zig")),
                2 => world.files_mut().write(
                    Path::new(ROOT).join(folder).join("main.zig"),
                    format!("m{step}"),
                ),
                _ => {}
            }
            let files = files_of(world);
            let before = starts.load(Ordering::Relaxed);
            let kept = find(world, &zig(&files), &files);
            let fresh_language = ProgramLanguage {
                kept_at: None,
                ..zig(&files)
            };
            let fresh = find(world, &fresh_language, &files);
            assert_eq!(kept, fresh, "step {step}");
            assert!(
                starts.load(Ordering::Relaxed) > before,
                "the fresh answer asks"
            );
        }
    });
}

/// What `find` of `urepo-lang-zig` gives when it behaves as `behaviour`.
fn failed_find(behaviour: Behaviour) -> String {
    let mut world = world(1, &[("f/build.zig", "one")]);
    serve_zig_with(&mut world, behaviour);
    let files = files_of(&mut world);
    find(&mut world, &zig(&files), &files)
        .unwrap_err()
        .to_string()
}

#[test]
fn an_answer_of_a_version_that_urepo_does_not_read_is_refused() {
    assert_eq!(
        failed_find(
            Behaviour::exit(0)
                .stdout(r#"{"version": 2, "workspaces": [], "projects": [], "read": []}"#)
        ),
        "urepo-lang-zig answered find: the answer has version 2, and this urepo reads versions 1 to 1\n  fix: use a version of the extension that answers version 1"
    );
}

#[test]
fn an_answer_that_is_not_json_is_refused() {
    let error = failed_find(Behaviour::exit(0).stdout("projects: f"));
    assert!(
        error.starts_with(
            "urepo-lang-zig answered find: the answer is not the JSON that urepo expects"
        ),
        "{error}"
    );
    assert!(
        error.ends_with(
            "\n  fix: use a version of the extension that answers the questions of this urepo"
        ),
        "{error}"
    );
}

#[test]
fn an_answer_with_a_folder_that_was_not_asked_is_refused() {
    assert_eq!(
        failed_find(Behaviour::exit(0).stdout(
            r#"{"version": 1, "workspaces": [{"path": "../x", "files": [], "lockfile": null, "stub": [], "keep": [], "install": null}], "projects": [{"path": "../x", "workspace": "../x", "needs": [], "locked": null}], "read": []}"#
        )),
        "urepo-lang-zig cannot answer find: it names the folder ../x, which is not a folder of the question\n  fix: correct urepo-lang-zig, or pin a version of it that answers"
    );
}

#[test]
fn a_program_that_fails_shows_the_end_of_its_errors() {
    assert_eq!(
        failed_find(
            Behaviour::exit(3).stderr("reading f/build.zig\nf/build.zig:1: unexpected token\n")
        ),
        "urepo-lang-zig cannot answer find: it exited with status 3\n    reading f/build.zig\n    f/build.zig:1: unexpected token\n  fix: correct urepo-lang-zig, or pin a version of it that answers"
    );
}

#[test]
fn a_program_that_hangs_is_stopped_at_the_limit() {
    assert_eq!(
        failed_find(Behaviour::exit(0).lasting(Duration::from_secs(24 * 60 * 60))),
        "urepo-lang-zig cannot answer find: it did not answer in 5m\n  fix: correct urepo-lang-zig, or pin a version of it that answers"
    );
}

#[test]
fn a_program_that_its_tool_does_not_give_names_the_fix() {
    let mut world = world(1, &[("f/build.zig", "one")]);
    world.files_mut().remove(ZIG);
    let files = files_of(&mut world);
    assert_eq!(
        find(&mut world, &zig(&files), &files)
            .unwrap_err()
            .to_string(),
        "the archive of urepo-lang-zig 1.0.0 has no program urepo-lang-zig\n  fix: correct url or programs in [tool.urepo-lang-zig] of urepo.toml"
    );
}

/// A deploy program sees `PATH`, `HOME`, and the secrets that the deploy
/// table of the project names, and never the token of the forge, and starts
/// in the root of the question.
#[test]
fn a_deploy_program_sees_only_the_secrets_of_its_project() {
    let mut world = world(1, &[("c/index.html", "")]);
    world.set_variable("HOME", "/home/user");
    world.set_variable("GITHUB_TOKEN", "forge-token");
    world.set_variable("OTHER", "of-another-project");
    let asks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asks);
    world.process(move |invocation| {
        (invocation.command.program == FLY).then(|| {
            let asked = asked(invocation);
            let mut names: Vec<&str> = invocation
                .command
                .variables
                .keys()
                .map(String::as_str)
                .collect();
            names.sort_unstable();
            assert_eq!(names, ["HOME", "PATH", "SECRET"]);
            assert_eq!(invocation.command.folder, PathBuf::from("/tree/acme"));
            let answer = match asked.question {
                Question::Build(_) => {
                    r#"{"version": 1, "keep": [], "image": "registry.fly.io/c@sha256:5b0e"}"#
                }
                _ => r#"{"version": 1}"#,
            };
            seen.lock().unwrap().push(asked.question);
            Behaviour::exit(0).stdout(answer)
        })
    });
    let fly = ProgramDeploy {
        name: "fly".to_owned(),
        program: Program {
            name: "urepo-deploy-fly".to_owned(),
            root: PathBuf::from(ROOT),
            limit: DEPLOY_LIMIT,
            pinned: in_bin(),
        },
    };
    let question = BuildQuestion {
        root: PathBuf::from("/tree/acme"),
        context: PathBuf::from("/context"),
        project: ProjectPlace {
            name: "c".to_owned(),
            path: "c".to_owned(),
            settings: BTreeMap::new(),
            outputs: BTreeMap::new(),
            secrets: vec!["SECRET".to_owned()],
        },
        commit: "3e1f0c2".parse().unwrap(),
        environment: None,
        registry: None,
        registry_login: None,
    };
    let answer = world
        .run(async |sys| fly.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.image.as_deref(),
        Some("registry.fly.io/c@sha256:5b0e")
    );
    assert_eq!(*asks.lock().unwrap(), [Question::Build(question)]);
}

/// Tasks that a deploy program never asks.
struct NoTasks;

impl urepo_api::Tasks for NoTasks {
    fn run<'a>(
        &'a self,
        _: &'a urepo_api::TaskName,
    ) -> BoxFuture<'a, Result<urepo_api::TaskOutcome, urepo_api::TasksError>> {
        unreachable!("a deploy program runs no task")
    }

    fn install<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<(), urepo_api::TasksError>> {
        unreachable!("a deploy program installs nothing")
    }
}

/// A language that ships, named `name`.
struct Shipped(&'static str);

impl Language for Shipped {
    fn name(&self) -> &str {
        self.0
    }

    fn find<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
        Box::pin(async { Ok(FindAnswer::default()) })
    }

    fn tasks<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        Box::pin(async { Ok(TasksAnswer::default()) })
    }
}

/// The names of the languages and deploys that `config` gives beside
/// `python`, or the error.
fn added(config: &Config) -> Result<(Vec<String>, Vec<String>), String> {
    let mut world = world(1, &[]);
    world
        .run(async |sys| {
            let mut languages: Vec<Box<dyn Language>> = vec![Box::new(Shipped("python"))];
            let mut deploys: Vec<Box<dyn Deploy>> = Vec::new();
            add_programs(
                sys,
                Path::new(ROOT),
                &[],
                config,
                &in_bin(),
                &mut languages,
                &mut deploys,
            )
            .and_then(|()| add_file_languages(config, &mut languages))
            .map_err(|error| error.to_string())?;
            Ok((
                languages
                    .iter()
                    .map(|language| language.name().to_owned())
                    .collect(),
                deploys
                    .iter()
                    .map(|deploy| deploy.name().to_owned())
                    .collect(),
            ))
        })
        .finished()
        .unwrap()
}

fn pinned(names: &[&str]) -> Config {
    Config {
        tools: names
            .iter()
            .map(|name| Tool {
                name: (*name).to_owned(),
                version: "1.0.0".to_owned(),
            })
            .collect(),
        ..Config::default()
    }
}

fn language(detect: Option<&str>) -> LanguageConfig {
    LanguageConfig {
        detect: detect.map(str::to_owned),
        tasks: BTreeMap::new(),
    }
}

#[test]
fn the_file_and_the_pinned_programs_add_extensions() {
    let mut config = pinned(&["node", "urepo-lang-zig", "urepo-deploy-fly"]);
    config
        .languages
        .insert("go".to_owned(), language(Some("go.mod")));
    config.languages.insert("python".to_owned(), language(None));
    config.languages.insert("zig".to_owned(), language(None));
    assert_eq!(
        added(&config),
        Ok((
            ["python", "zig", "go"].map(str::to_owned).to_vec(),
            vec!["fly".to_owned()]
        ))
    );
}

#[test]
fn a_language_program_is_named_by_the_word_after_lang() {
    assert_eq!(
        added(&pinned(&["urepo-lang-go-mod"])).map(|(languages, _)| languages),
        Ok(["python", "go"].map(str::to_owned).to_vec())
    );
}

#[test]
fn an_extension_that_another_already_gives_is_refused() {
    assert_eq!(
        added(&pinned(&["urepo-lang-python"])),
        Err("urepo.toml: tools.urepo-lang-python gives lang = \"python\", and another extension gives it too\n  fix: remove tools.urepo-lang-python, or give it another name".to_owned())
    );
    let mut config = pinned(&["urepo-lang-go"]);
    config
        .languages
        .insert("go".to_owned(), language(Some("go.mod")));
    assert_eq!(
        added(&config),
        Err("urepo.toml: lang.go.detect is set, and an extension already gives go\n  fix: remove lang.go.detect".to_owned())
    );
    let mut config = pinned(&["urepo-deploy-fly"]);
    config
        .deploys
        .insert("fly".to_owned(), urepo_api::DeployCommands::default());
    assert!(
        added(&config)
            .unwrap_err()
            .starts_with("urepo.toml: tools.urepo-deploy-fly gives deploy = \"fly\"")
    );
}

#[test]
fn a_language_of_the_file_with_no_extension_needs_detect() {
    let mut config = Config::default();
    config.languages.insert("go".to_owned(), language(None));
    assert_eq!(
        added(&config),
        Err("urepo.toml: [lang.go] has no detect, and no extension gives go\n  fix: add detect to [lang.go], or pin urepo-lang-go in [tools]".to_owned())
    );
}

#[test]
fn a_program_with_no_name_after_its_point_is_refused() {
    assert_eq!(
        added(&pinned(&["urepo-deploy-"])),
        Err("urepo.toml: tools.urepo-deploy- names no extension\n  fix: write the name of the extension after urepo-deploy-, such as urepo-deploy-fly".to_owned())
    );
}

#[test]
fn a_task_of_a_program_is_read_as_found() {
    let mut world = world(1, &[("f/build.zig", "one")]);
    serve_zig(&mut world);
    let files = files_of(&mut world);
    let language = zig(&files);
    let project = find(&mut world, &language, &files).unwrap().projects[0].clone();
    let question = TasksQuestion {
        root: PathBuf::from(ROOT),
        project,
    };
    let answer = world
        .run(async |sys| language.tasks(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.tasks,
        [FoundTask {
            name: "test".to_owned(),
            run: vec!["zig build test # f".to_owned()],
            after: Vec::new(),
            outputs: Vec::new(),
            from: "zig".to_owned(),
            tools: Vec::new(),
            together: None,
        }]
    );
}
