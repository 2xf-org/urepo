//! Builds: `{context}`, the paths that a build keeps, the bucket, one build
//! for each environment, the commands of the file, and a `run` that is
//! never stopped halfway.

use urepo_api::{Builds, DeployCommands};
use urepo_sys::sim::Behaviour;

use super::*;
use crate::files;

/// A bucket that keeps what it is given, in memory.
#[derive(Default)]
struct MemoryBucket(Mutex<BTreeMap<String, Vec<u8>>>);

impl Bucket for MemoryBucket {
    fn get<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>> {
        Box::pin(async move { Ok(self.0.lock().unwrap().get(name).cloned()) })
    }

    fn put<'a>(
        &'a self,
        name: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .insert(name.to_owned(), bytes.to_vec());
            Ok(())
        })
    }
}

/// A deploy extension whose build keeps `keep`, and notes the files of
/// `{context}`.
struct Keeping {
    keep: Vec<String>,
    context: Mutex<Vec<String>>,
}

impl Keeping {
    fn new(keep: &[&str]) -> Self {
        Self {
            keep: keep.iter().map(|kept| (*kept).to_owned()).collect(),
            context: Mutex::new(Vec::new()),
        }
    }
}

impl Deploy for Keeping {
    fn name(&self) -> &str {
        "test"
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        _: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async move {
            let found = files::below(sys, &question.context).unwrap();
            *self.context.lock().unwrap() = found
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            Ok(BuildAnswer {
                keep: self.keep.clone(),
                image: None,
            })
        })
    }
}

/// `a`, `b`, and `d` in one uv workspace at the root, where `a` needs `d`,
/// and `c` in its own folder.
fn workspace() -> Vec<Project> {
    let mut projects = linked();
    for project in &mut projects {
        if project.name != "c" {
            project.workspace = Workspace {
                path: ".".to_owned(),
                files: vec!["pyproject.toml".to_owned(), "uv.lock".to_owned()],
                stub: vec!["pyproject.toml".to_owned()],
                empty: vec!["__init__.py".to_owned()],
                ..Workspace::default()
            };
        }
    }
    projects
}

/// The files that git tracks in the repository of [`workspace`].
fn tracked() -> Vec<String> {
    [
        "pyproject.toml",
        "uv.lock",
        "a/app.py",
        "a/pyproject.toml",
        "b/app.py",
        "b/pyproject.toml",
        "c/index.html",
        "d/prices.py",
        "d/pyproject.toml",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Makes a build of `project` at `START` with `deploy` on the machine of
/// `home`, and returns it and the folder of its files there.
#[expect(clippy::too_many_arguments, reason = "each part of a build of a test")]
fn make(
    world: &mut World,
    home: &str,
    projects: &[Project],
    tracked: &[String],
    deploy: &dyn Deploy,
    project: &str,
    bucket: Option<&MemoryBucket>,
    found: Option<&Build>,
) -> Result<(Build, Option<PathBuf>), ExtensionError> {
    let config = config(false);
    let extensions = extensions(forge(true, &[]), None);
    let tasks = TestTasks::default();
    world
        .run(async |sys| {
            let checkout = Checkout {
                sys,
                root: Path::new("/repo"),
                home: Path::new(home),
                config: &config,
                files: tracked,
                tracked,
                projects,
                extensions: &extensions,
            };
            let local = Local::new(
                &checkout,
                &tasks,
                bucket.map(|bucket| bucket as &dyn Bucket),
                &PLAIN,
            );
            let project = projects.iter().find(|found| found.name == project).unwrap();
            let build = match found {
                Some(build) => build.clone(),
                None => local.make(project, deploy, &commit(START), None).await?,
            };
            let files = local.files(&build).await?;
            Ok((build, files))
        })
        .finished()
        .unwrap()
}

fn write_tracked(world: &mut World, tracked: &[String]) {
    for file in tracked {
        world
            .files_mut()
            .write(format!("/repo/{file}"), file.clone());
    }
}

#[test]
fn the_context_holds_the_project_what_it_needs_its_root_files_and_the_stubs_of_the_others() {
    // `b/__init__.py` is written empty beside the stub of `b`.
    sim::check(|world| {
        let tracked = tracked();
        write_tracked(world, &tracked);
        world.files_mut().write("/repo/a/dist/app.js", "built");
        world.files_mut().write("/repo/a/.venv/lib.py", "installed");
        let deploy = Keeping::new(&["a/dist"]);
        make(
            world,
            "/home",
            &workspace(),
            &tracked,
            &deploy,
            "a",
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            *deploy.context.lock().unwrap(),
            [
                "a/app.py",
                "a/pyproject.toml",
                "b/__init__.py",
                "b/pyproject.toml",
                "d/prices.py",
                "d/pyproject.toml",
                "pyproject.toml",
                "uv.lock"
            ]
        );
    });
}

#[test]
fn a_build_keeps_only_paths_inside_its_project_and_writes_nothing_else() {
    for kept in [
        "../etc",
        "/etc/passwd",
        "c/../a/dist",
        "a/dist",
        "c",
        "c/index.html",
        "c/link/dist",
        "",
    ] {
        sim::check(|world| {
            let tracked = tracked();
            write_tracked(world, &tracked);
            world.files_mut().write("/repo/a/dist/app.js", "a");
            world.files_mut().write("/etc/passwd", "root");
            world.files_mut().link("/etc", "/repo/c/link");
            let deploy = Keeping::new(&[kept]);
            let made = make(
                world,
                "/home",
                &workspace(),
                &tracked,
                &deploy,
                "c",
                None,
                None,
            );
            assert!(made.is_err(), "{kept:?} is kept: {made:?}");
            let written: Vec<&Path> = world
                .files()
                .paths()
                .filter(|path| path.starts_with("/home/cache/builds"))
                .collect();
            assert!(written.is_empty(), "{kept:?} wrote {written:?}");
        });
    }
}

#[test]
fn a_machine_that_did_not_make_a_build_finds_it_in_the_bucket_and_only_whole() {
    sim::check(|world| {
        let tracked = tracked();
        write_tracked(world, &tracked);
        world.files_mut().write("/repo/c/dist/index.html", "page");
        world
            .files_mut()
            .set_executable("/repo/c/dist/index.html", true);
        let bucket = MemoryBucket::default();
        let deploy = Keeping::new(&["c/dist"]);
        let projects = workspace();
        let (build, here) = make(
            world,
            "/home",
            &projects,
            &tracked,
            &deploy,
            "c",
            Some(&bucket),
            None,
        )
        .unwrap();
        assert!(here.is_some());
        let (_, there) = make(
            world,
            "/other",
            &projects,
            &tracked,
            &deploy,
            "c",
            Some(&bucket),
            Some(&build),
        )
        .unwrap();
        let there = there.expect("the bucket holds the build");
        assert_eq!(
            world.files().read(there.join("c/dist/index.html")),
            Some(&b"page"[..])
        );
        assert_eq!(
            world.files().read(there.join("c/index.html")),
            None,
            "the build holds only its kept files: git holds the rest"
        );
        for bytes in bucket.0.lock().unwrap().values_mut() {
            if bytes.as_slice() == b"page" {
                *bytes = b"changed".to_vec();
            }
        }
        let (_, changed) = make(
            world,
            "/third",
            &projects,
            &tracked,
            &deploy,
            "c",
            Some(&bucket),
            Some(&build),
        )
        .unwrap();
        assert_eq!(
            changed, None,
            "a file that is not the build's is never taken"
        );
        let (_, without) = make(
            world,
            "/fourth",
            &projects,
            &tracked,
            &deploy,
            "c",
            None,
            Some(&build),
        )
        .unwrap();
        assert_eq!(without, None, "with no bucket the build is gone");
    });
}

#[test]
fn a_build_that_urepo_did_not_make_is_gone() {
    sim::check(|world| {
        let tracked = tracked();
        write_tracked(world, &tracked);
        world.files_mut().write("/repo/c/dist/index.html", "page");
        let deploy = Keeping::new(&["c/dist"]);
        let projects = workspace();
        let (build, _) = make(
            world, "/home", &projects, &tracked, &deploy, "c", None, None,
        )
        .unwrap();
        for forged in [
            Build {
                project: "a".to_owned(),
                ..build.clone()
            },
            Build {
                commit: commit(CHANGE_C),
                ..build.clone()
            },
            Build {
                keep: vec!["c/dist/../../etc".to_owned()],
                ..build.clone()
            },
            Build {
                image: Some("registry/c@sha256:0".to_owned()),
                ..build.clone()
            },
        ] {
            let (_, files) = make(
                world,
                "/home",
                &projects,
                &tracked,
                &deploy,
                "c",
                None,
                Some(&forged),
            )
            .unwrap();
            assert_eq!(files, None, "{forged:?}");
        }
    });
}

/// `c` deploys with its own commands.
fn commanded(commands: DeployCommands) -> Vec<Project> {
    let mut projects = projects();
    projects[1].deploy = Some(DeployConfig {
        extension: None,
        commands,
        ..DeployConfig::default()
    });
    projects
}

#[test]
fn a_build_that_names_the_environment_is_made_for_each_environment() {
    sim::check(|world| {
        let scripts: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&scripts);
        world.process(move |invocation| {
            seen.lock()
                .unwrap()
                .push(invocation.script().unwrap_or_default().to_owned());
            Some(Behaviour::exit(0))
        });
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let projects = commanded(DeployCommands {
            build: vec!["make {project} {environment}".to_owned()],
            run: vec!["ship {project} {environment} {commit}".to_owned()],
            ..DeployCommands::default()
        });
        for address in ["c@dev", "c@qa"] {
            let deploys = deploy_with(
                world,
                &TestHistory::default(),
                &projects,
                &config(false),
                &extensions,
                &TestTasks::default(),
                address,
                &Options::default(),
            )
            .unwrap();
            assert_eq!(deploys.steps[0].action, Action::Deployed, "{address}");
        }
        assert_eq!(
            *scripts.lock().unwrap(),
            [
                "make c dev",
                &format!("ship c dev {CHANGE_D}"),
                "make c qa",
                &format!("ship c qa {CHANGE_D}"),
            ]
        );
        let held = held.lock().unwrap();
        let digests: Vec<&str> = held
            .deployments
            .iter()
            .rev()
            .take(2)
            .map(|deployment| deployment.build.digest.as_str())
            .collect();
        assert_ne!(digests[0], digests[1]);
    });
}

#[test]
fn the_verify_of_the_file_fails_the_deploy_and_closes_the_next_environment() {
    sim::check(|world| {
        world.process(|invocation| {
            let script = invocation.script().unwrap_or_default();
            Some(if script == "smoke dev" {
                Behaviour::exit(1).stdout("the page is down\n")
            } else {
                Behaviour::exit(0)
            })
        });
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let mut projects = projects();
        projects[1].deploy.as_mut().unwrap().commands.verify =
            vec!["smoke {environment}".to_owned()];
        let tasks = TestTasks::default();
        let run = |world: &mut World, address: &str, options: &Options| {
            deploy_with(
                world,
                &TestHistory::default(),
                &projects,
                &config(false),
                &extensions,
                &tasks,
                address,
                options,
            )
        };
        let failed = run(world, "c@dev", &Options::default()).unwrap();
        let step = &failed.steps[0];
        assert_eq!(step.action, Action::Failed);
        assert_eq!(step.failure.as_deref(), Some("  the page is down"));
        let options = Options {
            commit: Some(commit(CHANGE_D)),
            ..Options::default()
        };
        assert_eq!(
            run(world, "c@qa", &options).unwrap_err().to_string(),
            "c@qa cannot take 7b9d4a5: its verify failed in dev\n  fix: correct c, and merge the fix"
        );
    });
}

/// The `PATH`, `FLY_TOKEN`, and `GITHUB_TOKEN` that a command sees.
type Seen = (Option<String>, Option<String>, Option<String>);

#[test]
fn the_commands_of_the_file_get_only_the_secrets_that_they_name() {
    sim::check(|world| {
        world.set_variable("PATH", "/usr/bin");
        world.set_variable("FLY_TOKEN", "fly");
        world.set_variable("GITHUB_TOKEN", "github");
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let kept = Arc::clone(&seen);
        world.process(move |invocation| {
            kept.lock().unwrap().push((
                invocation.variable("PATH").map(str::to_owned),
                invocation.variable("FLY_TOKEN").map(str::to_owned),
                invocation.variable("GITHUB_TOKEN").map(str::to_owned),
            ));
            Some(Behaviour::exit(0))
        });
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let projects = commanded(DeployCommands {
            run: vec!["fly deploy".to_owned()],
            secrets: vec!["FLY_TOKEN".to_owned()],
            ..DeployCommands::default()
        });
        deploy_with(
            world,
            &TestHistory::default(),
            &projects,
            &config(false),
            &extensions,
            &TestTasks::default(),
            "c@dev",
            &Options::default(),
        )
        .unwrap();
        let seen = seen.lock().unwrap();
        assert!(!seen.is_empty());
        for variables in seen.iter() {
            assert_eq!(
                variables,
                &(Some("/usr/bin".to_owned()), Some("fly".to_owned()), None)
            );
        }
    });
}

#[test]
fn a_run_is_never_stopped_halfway_however_long_it_takes() {
    sim::check(|world| {
        let deploy = TestDeploy {
            seconds: 5 * 60 * 60,
            ..test_deploy(None, None)
        };
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(deploy)],
            forge: Box::new(forge(true, &["a", "c", "d"])),
            services: Box::new(NoServices),
        };
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let deploys = deploy_with(
            world,
            &TestHistory::default(),
            &projects(),
            &config(false),
            &extensions,
            &TestTasks::default(),
            "c@dev",
            &Options::default(),
        )
        .unwrap();
        assert_eq!(deploys.steps[0].action, Action::Deployed);
    });
}

/// A build that this machine kept longer than two weeks goes when it makes
/// another build: the bucket keeps the builds for the other machines.
#[test]
fn an_old_build_on_this_machine_is_trimmed() {
    sim::check(|world| {
        let tracked = tracked();
        write_tracked(world, &tracked);
        world.files_mut().write("/repo/c/dist/index.html", "page");
        let deploy = Keeping::new(&["c/dist"]);
        let projects = workspace();
        let (_, old) = make(
            world, "/home", &projects, &tracked, &deploy, "c", None, None,
        )
        .unwrap();
        let old = old.expect("the build is kept");
        world.advance(Duration::from_secs(15 * 24 * 60 * 60));
        world
            .files_mut()
            .write("/repo/c/dist/index.html", "new page");
        let (_, new) = make(
            world, "/home", &projects, &tracked, &deploy, "c", None, None,
        )
        .unwrap();
        assert!(new.is_some());
        assert!(world.files().read(old.join("c/dist/index.html")).is_none());
    });
}
