//! Tools (§6) in the simulated world: resolution, the lock, installation,
//! locking every platform, and what a task is given. A service serves small archives built here, and no
//! test reaches the network.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use urepo_core::config::{Checksum, LockFile, ToolFile};
use urepo_core::model::{
    DryRun, Origin, PlatformScope, Project, StoreSettings, ToolName, Workspace,
};
use urepo_core::tool;
use urepo_core::tool::{
    Catalog, InstallOutcome, LockOutcome, Shell, ToolError, ToolInstallView, ToolLockView, Toolbox,
    UrepoPinOutcome,
};
use urepo_core::{Error, Fault};
use urepo_sys::sim::{Faults, Kill, Outcome, World};
use urepo_sys::{Command, Platform, Response, Sys};

const HOME_TOOLS: &str = "/home/user/.urepo/tools";

/// The hexadecimal digits of a checksum, which name a tool's folder.
fn digits(checksum: &Checksum) -> String {
    let text = checksum.to_string();
    let (_, digits) = text.split_once(':').expect("a checksum has an algorithm");
    digits.to_owned()
}

fn name(text: &str) -> ToolName {
    text.parse().expect("a valid tool")
}

fn platform() -> Platform {
    "linux-x86_64"
        .parse::<Platform>()
        .expect("a valid platform")
}

fn workspace(tools: &[(&str, &str)]) -> Workspace {
    Workspace {
        name: "cloud".parse().expect("a valid name"),
        folder: PathBuf::from("/work"),
        urepo: "0.1.0".parse().expect("a valid version"),
        extensions: Vec::new(),
        roots: Vec::new(),
        tools: pairs(tools),
        variables: BTreeMap::new(),
        store: StoreSettings::default(),
        environments: Vec::new(),
        contracts: BTreeMap::new(),
    }
}

fn project(name: &str, tools: &[(&str, &str)]) -> Project {
    Project {
        name: name.parse().expect("a valid name"),
        folder: PathBuf::from(name),
        origin: Origin::Explicit,
        depends: Vec::new(),
        requires: Vec::new(),
        tools: pairs(tools),
        variables: BTreeMap::new(),
        tasks: BTreeMap::new(),
        images: BTreeMap::new(),
        stack: None,
        releases: BTreeMap::new(),
    }
}

fn pairs<N, V>(tools: &[(&str, &str)]) -> BTreeMap<N, V>
where
    N: std::str::FromStr + Ord,
    V: std::str::FromStr,
    N::Err: std::fmt::Debug,
    V::Err: std::fmt::Debug,
{
    tools
        .iter()
        .map(|(tool, version)| {
            (
                tool.parse().expect("a valid tool"),
                version.parse().expect("a valid version"),
            )
        })
        .collect()
}

/// A `.tar.gz` of a small Python: an executable, a link to it, and a library.
fn python_archive(marker: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut file = |path: &str, mode: u32, contents: &str| {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(mode);
        builder
            .append_data(&mut header, path, contents.as_bytes())
            .expect("an entry in memory");
    };
    file("python/bin/python3.13", 0o755, marker);
    file("python/lib/site.txt", 0o644, "library");
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    builder
        .append_link(&mut link, "python/bin/python3", "python3.13")
        .expect("a link in memory");
    builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream")
}

/// A `.tar.gz` of a small uv.
fn uv_archive() -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(2);
    header.set_mode(0o755);
    builder
        .append_data(&mut header, "uv-x86_64-unknown-linux-gnu/uv", &b"uv"[..])
        .expect("an entry in memory");
    builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream")
}

fn address(tool: &str, version: &str) -> String {
    Catalog::bundled()
        .source(
            &tool.parse().expect("a valid tool"),
            &version.parse().expect("a valid version"),
            platform(),
        )
        .expect("the catalog has it")
        .url
}

type Requests = Arc<Mutex<Vec<String>>>;

/// A world whose network serves `archives` by address, and the addresses it
/// was asked for.
fn world(seed: u64, archives: Vec<(String, Vec<u8>)>) -> (World, Requests) {
    let mut world = World::new(seed);
    let requests = serve(&mut world, archives);
    (world, requests)
}

/// Serves `archives` by address in `world`, and returns the addresses it is
/// asked for.
fn serve(world: &mut World, archives: Vec<(String, Vec<u8>)>) -> Requests {
    let requests = Requests::default();
    let log = Arc::clone(&requests);
    world.serve("https://", move |request: &urepo_sys::Request, _| {
        log.lock().expect("a test's lock").push(request.url.clone());
        match archives.iter().find(|(url, _)| *url == request.url) {
            Some((_, body)) => Response {
                status: 200,
                headers: Vec::new(),
                body: body.clone(),
            },
            None => Response {
                status: 404,
                headers: Vec::new(),
                body: Vec::new(),
            },
        }
    });
    requests
}

fn python_world(seed: u64) -> (World, Requests) {
    world(
        seed,
        vec![(address("python", "3.13.2"), python_archive("python"))],
    )
}

fn count(requests: &Requests) -> usize {
    requests.lock().expect("a test's lock").len()
}

/// Installs `projects` and returns how it ended.
fn install(
    world: &mut World,
    workspace: &Workspace,
    projects: &[&Project],
    dry_run: DryRun,
) -> Result<ToolInstallView, Error> {
    match world
        .run(async |sys| tool::install(sys, workspace, projects, Catalog::bundled(), dry_run).await)
    {
        Outcome::Finished(result) => result,
        Outcome::Killed => panic!("the run was killed"),
    }
}

fn lock(world: &mut World) -> LockFile {
    let text = world
        .files()
        .read("/work/.urepo/urepo.lock")
        .map(|bytes| String::from_utf8(bytes.to_vec()).expect("a text file"))
        .expect("the lock file exists");
    LockFile::parse(&text).expect("a valid lock file")
}

/// The toolbox of `workspace` for this platform, from the lock file as the
/// installation left it, as the command loads it.
fn toolbox(sys: &dyn Sys, workspace: &Workspace) -> Result<Toolbox, Error> {
    let lock = match sys.read(&workspace.folder.join(LockFile::PATH)) {
        Ok(bytes) => LockFile::parse(&String::from_utf8(bytes).expect("a text file"))
            .expect("a valid lock file"),
        Err(_) => LockFile::default(),
    };
    Toolbox::load(sys, workspace, &lock, Catalog::bundled(), sys.platform())
}

/// The paths of installed tools, without the temporary `.partial` folders.
fn installed(world: &mut World) -> BTreeSet<PathBuf> {
    world
        .files()
        .paths()
        .filter(|path| path.starts_with(HOME_TOOLS) && *path != Path::new(HOME_TOOLS))
        .filter(|path| !is_staging(path))
        .map(Path::to_path_buf)
        .collect()
}

fn is_staging(path: &Path) -> bool {
    path.components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .ends_with(urepo_sys::PARTIAL)
    })
}

fn staging(world: &mut World) -> Vec<PathBuf> {
    world
        .files()
        .paths()
        .filter(|path| is_staging(path))
        .map(Path::to_path_buf)
        .collect()
}

#[test]
fn a_project_replaces_a_root_version_and_every_other_keeps_the_root() {
    let workspace = workspace(&[("python", "3.13.2"), ("node", "24.18.0")]);
    let hub = project("hub", &[("python", "3.11.14")]);
    let other = project("other", &[]);
    let resolved = workspace.tools_of(&hub);
    assert_eq!(resolved[&name("python")].as_str(), "3.11.14");
    assert_eq!(resolved[&name("node")].as_str(), "24.18.0");
    assert_eq!(workspace.tools_of(&other), workspace.tools);
}

#[test]
fn the_list_marks_what_differs_from_the_root() {
    let workspace = workspace(&[("python", "3.13.2"), ("node", "24.18.0")]);
    let hub = project("hub", &[("python", "3.11.14"), ("uv", "0.6.0")]);
    let other = project("other", &[]);
    let view = tool::list(&workspace, &[&hub, &other]);
    let differing: Vec<(&str, &str, bool)> = view.projects[0]
        .tools
        .iter()
        .map(|tool| (tool.tool.as_str(), tool.version.as_str(), tool.differs))
        .collect();
    assert_eq!(
        differing,
        [
            ("node", "24.18.0", false),
            ("python", "3.11.14", true),
            ("uv", "0.6.0", true),
        ]
    );
    assert_eq!(
        view.projects[0].tools[1]
            .root
            .as_ref()
            .map(|root| root.as_str()),
        Some("3.13.2")
    );
    assert!(view.projects[0].tools[2].root.is_none());
    assert!(view.projects[1].tools.iter().all(|tool| !tool.differs));
    let json = serde_json::to_value(&view).expect("a serializable view");
    assert_eq!(json["v"], 1);
    assert_eq!(json["empty"], serde_json::Value::Null, "{json}");
}

#[test]
fn a_workspace_without_tools_gives_each_view_its_empty_line() {
    let workspace = workspace(&[]);
    let hub = project("hub", &[]);
    let list = tool::list(&workspace, &[&hub]);
    assert_eq!(list.empty.as_deref(), Some("the workspace names no tools"));
    let (mut world, requests) = python_world(19);
    let install = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(install.empty.as_deref(), Some("no project resolves a tool"));
    assert_eq!(count(&requests), 0);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        tool::shell(sys, &toolbox, &hub, Shell::Posix)
    });
    let shell = outcome.finished().expect("not killed").expect("a view");
    assert!(shell.lines.is_empty());
    assert_eq!(shell.empty.as_deref(), Some("hub has no tools"));
}

#[test]
fn the_first_installation_records_the_archive_and_unpacks_it_once() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(1);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools.len(), 1);
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    let recorded = lock(&mut world);
    assert_eq!(recorded.archives.len(), 1);
    let archive = &recorded.archives[0];
    assert_eq!(archive.url, address("python", "3.13.2"));
    assert_eq!(archive.platform, platform());
    assert_eq!(
        archive.hash.to_string(),
        format!("b3:{}", blake3::hash(&python_archive("python")).to_hex())
    );
    let folder = format!("{HOME_TOOLS}/python-3.13.2-{}", digits(&archive.hash));
    assert_eq!(view.tools[0].folder.as_deref(), Some(Path::new(&folder)));
    let binary = world
        .files()
        .metadata(format!("{folder}/python/bin/python3.13"))
        .expect("the executable is unpacked");
    assert!(binary.executable);
    let library = world
        .files()
        .metadata(format!("{folder}/python/lib/site.txt"))
        .expect("the library is unpacked");
    assert!(!library.executable);
    assert_eq!(
        world
            .files()
            .metadata(format!("{folder}/python/bin/python3"))
            .map(|metadata| metadata.kind),
        Some(urepo_sys::Kind::Link)
    );
    assert_eq!(count(&requests), 1);
}

#[test]
fn the_lock_file_is_written_sorted() {
    let workspace = workspace(&[("uv", "0.6.0"), ("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = world(
        2,
        vec![
            (address("python", "3.13.2"), python_archive("python")),
            (address("uv", "0.6.0"), uv_archive()),
        ],
    );
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let text = String::from_utf8(
        world
            .files()
            .read("/work/.urepo/urepo.lock")
            .expect("the lock file")
            .to_vec(),
    )
    .expect("text");
    let parsed = LockFile::parse(&text).expect("a valid lock file");
    assert_eq!(text, parsed.to_toml());
    let tools: Vec<&str> = parsed
        .archives
        .iter()
        .map(|archive| archive.tool.as_str())
        .collect();
    assert_eq!(tools, ["python", "uv"]);
}

#[test]
fn the_second_installation_verifies_nothing_and_downloads_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(3);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let lock_before = lock(&mut world);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::AlreadyInstalled);
    assert_eq!(count(&requests), 1);
    assert_eq!(lock(&mut world), lock_before);
}

#[test]
fn a_locked_tool_that_is_gone_is_downloaded_again_and_checked_against_the_lock() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(4);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let lock_before = lock(&mut world);
    world.files_mut().remove(HOME_TOOLS);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    assert_eq!(count(&requests), 2);
    assert_eq!(lock(&mut world), lock_before);
}

#[test]
fn a_wrong_hash_names_the_tool_and_both_hashes_and_installs_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(5);
    let zeros = format!("b3:{}", "0".repeat(64));
    let locked = format!(
        "v = 1\n\n[tools.python.\"3.13.2\".linux-x86_64]\nurl = \"{}\"\nhash = \"{zeros}\"\n",
        address("python", "3.13.2")
    );
    world
        .files_mut()
        .write("/work/.urepo/urepo.lock", locked.clone());
    let error = install(&mut world, &workspace, &[&hub], DryRun::Off)
        .expect_err("the archive is not the locked one");
    let Error::Tool(ToolError::HashMismatch {
        tool,
        expected,
        actual,
        ..
    }) = &error
    else {
        panic!("expected a hash mismatch, got {error:?}");
    };
    assert_eq!(tool.as_str(), "python");
    assert_eq!(expected.to_string(), zeros);
    assert_ne!(actual, expected);
    assert!(
        error
            .to_string()
            .starts_with("python 3.13.2 does not match .urepo/urepo.lock: expected b3:000"),
        "{error}"
    );
    assert_eq!(error.exit_status().code(), 4);
    assert!(installed(&mut world).is_empty());
    assert!(staging(&mut world).is_empty());
    assert_eq!(
        world.files().read("/work/.urepo/urepo.lock"),
        Some(locked.as_bytes())
    );
}

#[test]
fn a_sha256_hash_of_a_tool_archive_is_refused_with_how_to_resolve_it_again() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(18);
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.python.\"3.13.2\".linux-x86_64]\nurl = \"{}\"\nhash = \"sha256:{}\"\n",
            address("python", "3.13.2"),
            "0".repeat(64)
        ),
    );
    let error = install(&mut world, &workspace, &[&hub], DryRun::Off)
        .expect_err("tool archives are hashed with BLAKE3");
    assert!(
        matches!(error, Error::Tool(ToolError::UnsupportedHash { .. })),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("remove that entry from .urepo/urepo.lock"),
        "{error}"
    );
    assert_eq!(error.exit_status().code(), 2);
    assert_eq!(count(&requests), 0);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        Ok::<_, Error>(toolbox.pins(&hub, PlatformScope::Host).err())
    });
    let pins = outcome.finished().expect("not killed").expect("loads");
    assert!(
        matches!(pins, Some(ToolError::UnsupportedHash { .. })),
        "{pins:?}"
    );
}

#[test]
fn a_version_the_catalog_does_not_know_is_refused_before_any_download() {
    let workspace = workspace(&[("python", "3.99.0")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(6);
    let error = install(&mut world, &workspace, &[&hub], DryRun::Off)
        .expect_err("the catalog has no 3.99.0");
    assert!(
        error
            .to_string()
            .starts_with("the catalog has no python 3.99.0; it has "),
        "{error}"
    );
    assert_eq!(error.exit_status().code(), 2);
    assert_eq!(count(&requests), 0);
}

#[test]
fn a_missing_archive_is_a_download_error_that_names_the_address() {
    let workspace = workspace(&[("node", "24.18.0")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(7);
    let error =
        install(&mut world, &workspace, &[&hub], DryRun::Off).expect_err("the service has no node");
    assert_eq!(
        error.to_string(),
        "cannot download node 24.18.0 from \
         https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.gz: the server answered 404"
    );
    assert!(installed(&mut world).is_empty());
}

#[test]
fn a_dry_run_changes_nothing_and_says_what_it_would_do() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = python_world(8);
    let view = install(&mut world, &workspace, &[&hub], DryRun::On).expect("plans");
    assert_eq!(view.tools[0].outcome, InstallOutcome::WouldResolve);
    assert_eq!(view.tools[0].hash, None);
    assert_eq!(count(&requests), 0);
    assert!(world.files().read("/work/.urepo/urepo.lock").is_none());
    assert!(installed(&mut world).is_empty());

    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    world.files_mut().remove(HOME_TOOLS);
    let view = install(&mut world, &workspace, &[&hub], DryRun::On).expect("plans");
    assert_eq!(view.tools[0].outcome, InstallOutcome::WouldInstall);
    assert!(installed(&mut world).is_empty());
    assert_eq!(count(&requests), 1);
}

#[test]
fn every_tool_of_every_project_is_installed_once() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let old = project("old", &[("python", "3.11.14")]);
    let (mut world, requests) = world(
        9,
        vec![
            (address("python", "3.13.2"), python_archive("new")),
            (address("python", "3.11.14"), python_archive("old")),
        ],
    );
    let view = install(&mut world, &workspace, &[&hub, &old, &hub], DryRun::Off).expect("installs");
    let versions: Vec<&str> = view
        .tools
        .iter()
        .map(|tool| tool.version.as_str())
        .collect();
    assert_eq!(versions, ["3.11.14", "3.13.2"]);
    assert_eq!(count(&requests), 2);
    assert_eq!(lock(&mut world).archives.len(), 2);
}

/// Installing at each step of a complete run, killing the process there, and
/// installing again.
#[test]
fn a_kill_at_every_step_leaves_nothing_or_a_whole_tool_and_the_next_run_finishes_it() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);

    let (mut complete, _) = python_world(10);
    install(&mut complete, &workspace, &[&hub], DryRun::Off).expect("installs");
    let whole = installed(&mut complete);
    let whole_lock = lock(&mut complete);
    let steps = complete.trace().len();
    assert!(!whole.is_empty() && steps > 10);

    for step in 0..steps {
        let (mut world, _) = python_world(10);
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        let outcome = world.run(async |sys| {
            tool::install(sys, &workspace, &[&hub], Catalog::bundled(), DryRun::Off).await
        });
        assert!(
            matches!(outcome, Outcome::Killed),
            "step {step} did not kill"
        );

        let left = installed(&mut world);
        assert!(
            left.is_empty() || left == whole,
            "step {step} left half a tool: {left:?}"
        );
        match world.files().read("/work/.urepo/urepo.lock") {
            None => {}
            Some(bytes) => assert_eq!(
                String::from_utf8_lossy(bytes),
                whole_lock.to_toml(),
                "step {step} left a half-written lock file"
            ),
        }

        world.set_faults(Faults::NONE);
        install(&mut world, &workspace, &[&hub], DryRun::Off)
            .unwrap_or_else(|error| panic!("the run after step {step} failed: {error}"));
        assert_eq!(installed(&mut world), whole, "step {step}");
        assert_eq!(lock(&mut world), whole_lock, "step {step}");
    }
}

#[test]
fn two_installations_polled_together_leave_one_tool() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    urepo_sys::sim::check(|world| {
        let requests = Requests::default();
        let log = Arc::clone(&requests);
        let archive = python_archive("python");
        let url = address("python", "3.13.2");
        world.serve("https://", move |request: &urepo_sys::Request, _| {
            log.lock().expect("a test's lock").push(request.url.clone());
            Response {
                status: if request.url == url { 200 } else { 404 },
                headers: Vec::new(),
                body: archive.clone(),
            }
        });
        let outcome = world.run(async |sys| {
            let projects = [&hub];
            let first = tool::install(sys, &workspace, &projects, Catalog::bundled(), DryRun::Off);
            let second = tool::install(sys, &workspace, &projects, Catalog::bundled(), DryRun::Off);
            futures::future::join(first, second).await
        });
        let (first, second) = outcome.finished().expect("not killed");
        first.expect("the first installs");
        second.expect("the second installs");
        let folders: BTreeSet<PathBuf> = world
            .files()
            .paths()
            .filter(|path| path.parent() == Some(Path::new(HOME_TOOLS)))
            .map(Path::to_path_buf)
            .collect();
        assert_eq!(folders.len(), 1, "{folders:?}");
        assert!(staging(world).is_empty());
        assert_eq!(lock(world).archives.len(), 1);
    });
}

#[test]
fn a_staging_folder_nobody_wrote_to_for_an_hour_is_removed_and_a_fresh_one_stays() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(11);
    let dead = urepo_sys::partial(&Path::new(HOME_TOOLS).join("python-dead"), 1);
    let live = urepo_sys::partial(&Path::new(HOME_TOOLS).join("python-live"), 2);
    world
        .files_mut()
        .write(dead.join("python/bin/python"), "half");
    world.advance(std::time::Duration::from_secs(2 * 3600));
    world.files_mut().write(live.join("python"), "busy");
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let left: Vec<PathBuf> = staging(&mut world);
    assert!(left.iter().all(|path| path.starts_with(&live)), "{left:?}");
    assert!(!left.is_empty());
}

#[test]
fn a_project_not_yet_installed_has_no_path_and_no_key() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(12);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        let pins = toolbox.pins(&hub, PlatformScope::Host).err();
        let path = toolbox.search_path(sys, &hub).err();
        Ok::<_, Error>((pins, path))
    });
    let (pins, path) = outcome.finished().expect("not killed").expect("loads");
    assert!(matches!(pins, Some(ToolError::NotLocked { .. })));
    assert!(matches!(path, Some(ToolError::NotLocked { .. })));

    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    world.files_mut().remove(HOME_TOOLS);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        Ok::<_, Error>(toolbox.search_path(sys, &hub).err())
    });
    let error = outcome.finished().expect("not killed").expect("loads");
    assert!(
        matches!(error, Some(ToolError::NotInstalled { .. })),
        "{error:?}"
    );
}

#[test]
fn the_path_and_the_key_hold_each_tool_in_order_with_its_archive() {
    let workspace = workspace(&[("uv", "0.6.0"), ("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = world(
        13,
        vec![
            (address("python", "3.13.2"), python_archive("python")),
            (address("uv", "0.6.0"), uv_archive()),
        ],
    );
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let recorded = lock(&mut world);
    let hash = |tool: &str| {
        recorded
            .archives
            .iter()
            .find(|archive| archive.tool.as_str() == tool)
            .expect("locked")
            .hash
            .clone()
    };
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        Ok::<_, Error>((
            toolbox.search_path(sys, &hub)?,
            toolbox.pins(&hub, PlatformScope::Host)?,
        ))
    });
    let (path, pins) = outcome.finished().expect("not killed").expect("resolves");
    assert_eq!(
        path,
        [
            PathBuf::from(format!(
                "{HOME_TOOLS}/python-3.13.2-{}/python/bin",
                digits(&hash("python"))
            )),
            PathBuf::from(format!(
                "{HOME_TOOLS}/uv-0.6.0-{}/uv-x86_64-unknown-linux-gnu",
                digits(&hash("uv"))
            )),
        ]
    );
    let keyed: Vec<String> = pins
        .iter()
        .map(|(tool, pin)| format!("{tool}={pin}"))
        .collect();
    assert_eq!(
        keyed,
        [
            format!("python=3.13.2+{}", hash("python")),
            format!("uv=0.6.0+{}", hash("uv")),
        ]
    );
    let json = serde_json::to_value(&pins).expect("serializable");
    assert_eq!(json["uv"], format!("0.6.0+{}", hash("uv")));
}

#[test]
fn shell_prints_the_line_that_puts_the_tools_first() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(14);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let hash = digits(&lock(&mut world).archives[0].hash);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        tool::shell(sys, &toolbox, &hub, Shell::Posix)
    });
    let view = outcome.finished().expect("not killed").expect("a view");
    assert_eq!(
        view.lines,
        [format!(
            "export PATH='{HOME_TOOLS}/python-3.13.2-{hash}/python/bin':\"$PATH\""
        )]
    );
    assert_eq!(view.tools[&name("python")].as_str(), "3.13.2");
    assert!(view.empty.is_none());
}

#[test]
fn run_starts_the_program_in_its_folder_with_the_callers_variables_and_the_tools_first() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = python_world(15);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let hash = digits(&lock(&mut world).archives[0].hash);
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("HOME", "/home/user");
    world.set_variable("EDITOR", "vi");
    world.set_current_folder("/work");
    let started: Arc<Mutex<Option<Command>>> = Arc::default();
    let seen = Arc::clone(&started);
    world.process(move |invocation| {
        (invocation.command.program == "python3").then(|| {
            *seen.lock().expect("a test's lock") = Some(invocation.command.clone());
            urepo_sys::sim::Behaviour::exit(3)
        })
    });
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        toolbox
            .run(
                sys,
                &hub,
                Path::new("/work/hub"),
                "python3",
                &["-V".to_owned()],
            )
            .await
    });
    let exit = outcome.finished().expect("not killed").expect("runs");
    assert_eq!(exit.status, Some(3));
    let command = started
        .lock()
        .expect("a test's lock")
        .clone()
        .expect("the program started");
    assert_eq!(command.arguments, ["-V"]);
    assert_eq!(command.folder, Path::new("/work/hub"));
    assert_eq!(command.input, urepo_sys::Input::Inherited);
    assert_eq!(command.output, urepo_sys::Output::Inherited);
    assert_eq!(
        command.variables["PATH"],
        format!("{HOME_TOOLS}/python-3.13.2-{hash}/python/bin:/usr/bin")
    );
    let names: Vec<&str> = command.variables.keys().map(String::as_str).collect();
    assert_eq!(names, ["EDITOR", "HOME", "PATH"]);
    assert_eq!(command.variables["EDITOR"], "vi");
}

#[test]
fn an_archive_that_climbs_out_of_its_folder_installs_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let mut bytes = Vec::new();
    {
        let mut encoder = GzEncoder::new(&mut bytes, Compression::fast());
        let mut header = [0_u8; 512];
        header[..13].copy_from_slice(b"../escape.txt");
        header[100..108].copy_from_slice(b"0000644\0");
        header[124..136].copy_from_slice(b"00000000002\0");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[148..156].fill(b' ');
        let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        encoder.write_all(&header).expect("in memory");
        let mut body = [0_u8; 512];
        body[..2].copy_from_slice(b"hi");
        encoder.write_all(&body).expect("in memory");
        encoder.write_all(&[0_u8; 1024]).expect("in memory");
        encoder.finish().expect("in memory");
    }
    let (mut world, _) = world(16, vec![(address("python", "3.13.2"), bytes)]);
    let error =
        install(&mut world, &workspace, &[&hub], DryRun::Off).expect_err("the archive is unsafe");
    assert!(
        matches!(error, Error::Tool(ToolError::Unpack { .. })),
        "{error:?}"
    );
    assert!(installed(&mut world).is_empty());
    assert!(staging(&mut world).is_empty());
}

#[test]
fn a_zip_archive_unpacks_like_a_tar() {
    let workspace = workspace(&[("node", "24.18.0")]);
    let hub = project("hub", &[]);
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .system(zip::System::Unix)
            .unix_permissions(0o755);
        zip.start_file("node-v24.18.0-linux-x64/bin/node", options)
            .expect("a file entry");
        zip.write_all(b"node").expect("in memory");
        zip.finish().expect("a finished zip");
    }
    // The catalog serves Linux's node as a tar, so this serves the zip at a
    // locked address to prove the format comes from the address.
    let url = "https://mirror.test/node.zip";
    let hash = blake3::hash(&bytes).to_hex().to_string();
    let (mut world, _) = world(17, vec![(url.to_owned(), bytes)]);
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.node.\"24.18.0\".linux-x86_64]\nurl = \"{url}\"\nhash = \"b3:{hash}\"\n"
        ),
    );
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    let binary = world
        .files()
        .metadata(format!(
            "{HOME_TOOLS}/node-24.18.0-{hash}/node-v24.18.0-linux-x64/bin/node"
        ))
        .expect("unpacked");
    assert!(binary.executable);
}

/// What the release workflow writes for urepo 0.1.0: `sha256sum` over the
/// archive of each target.
fn sha256sums() -> Vec<u8> {
    format!(
        "{}  urepo-v0.1.0-x86_64-unknown-linux-gnu.tar.gz\n\
         {}  urepo-v0.1.0-aarch64-apple-darwin.tar.gz\n\
         {}  urepo-v0.1.0-x86_64-pc-windows-msvc.zip\n",
        "1".repeat(64),
        "2".repeat(64),
        "3".repeat(64)
    )
    .into_bytes()
}

const SUMS: &str = "https://github.com/2xf-org/urepo/releases/download/v0.1.0/SHA256SUMS";

/// A world that serves `sums` at `url`, with the `urepo` script at the root.
fn script_world(url: &str, sums: Vec<u8>) -> (World, Requests) {
    let (mut world, requests) = world(1, vec![(url.to_owned(), sums)]);
    world.files_mut().write("/work/urepo", b"#!/bin/sh\n");
    (world, requests)
}

#[test]
fn install_pins_urepo_for_every_platform_its_release_lists() {
    let (mut world, requests) = script_world(SUMS, sha256sums());
    let view = install(&mut world, &workspace(&[]), &[], DryRun::Off).unwrap();
    let pin = view.urepo.expect("the script reads a pin");
    assert_eq!(pin.outcome, UrepoPinOutcome::Recorded);
    assert_eq!(
        pin.platforms,
        ["linux-x86_64", "macos-aarch64", "windows-x86_64"]
    );
    assert_eq!(*requests.lock().unwrap(), [SUMS]);
    let locked = lock(&mut world).urepo.expect("urepo is pinned");
    assert_eq!(locked.version.as_str(), "0.1.0");
    let linux = locked
        .checksums
        .iter()
        .find(|entry| entry.platform == platform())
        .expect("a checksum for linux");
    assert_eq!(
        linux.checksum.to_string(),
        format!("sha256:{}", "1".repeat(64))
    );
    let again = install(&mut world, &workspace(&[]), &[], DryRun::Off).unwrap();
    assert_eq!(
        again.urepo.unwrap().outcome,
        UrepoPinOutcome::AlreadyRecorded
    );
    assert_eq!(count(&requests), 1, "a pinned urepo is not fetched again");
}

#[test]
fn a_mirror_named_by_urepo_releases_replaces_the_address() {
    let mirror = "https://mirror.test/urepo/v0.1.0/SHA256SUMS";
    let (mut world, requests) = script_world(mirror, sha256sums());
    world.set_variable("UREPO_RELEASES", "https://mirror.test/urepo");
    install(&mut world, &workspace(&[]), &[], DryRun::Off).unwrap();
    assert_eq!(*requests.lock().unwrap(), [mirror]);
}

#[test]
fn a_version_without_a_release_is_an_error_that_leaves_the_lock_alone() {
    let (mut world, _) = script_world("https://elsewhere.test/SHA256SUMS", Vec::new());
    world
        .files_mut()
        .write("/work/.urepo/urepo.lock", b"v = 1\n");
    let error = install(&mut world, &workspace(&[]), &[], DryRun::Off).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "urepo 0.1.0 has no release: {SUMS} is not there; set `urepo` in .urepo/urepo.toml to a released version"
        )
    );
    assert_eq!(error.exit_status().code(), 2);
    assert_eq!(lock(&mut world), LockFile::default());
}

#[test]
fn without_the_script_install_leaves_urepo_unpinned_and_asks_nothing() {
    let (mut world, requests) = world(1, vec![(SUMS.to_owned(), sha256sums())]);
    let view = install(&mut world, &workspace(&[]), &[], DryRun::Off).unwrap();
    assert_eq!(view.urepo, None);
    assert_eq!(count(&requests), 0);
}

/// A tool the catalog lacks, as `.urepo/tools/example-tool.toml` defines it.
const EXAMPLE_TOOL: &str = r#"url = "https://example.com/releases/download/v{version}/example-tool-v{version}-{target}.{format}"

[platform.linux-x86_64]
target = "x86_64-unknown-linux-gnu"
format = "tar.gz"
bin    = ["example-tool-v{version}-{target}"]

[platform.windows-x86_64]
target = "x86_64-pc-windows-msvc"
format = "zip"
bin    = ["example-tool-v{version}-{target}"]
"#;

fn local_catalog(files: &[(&str, &str)]) -> Catalog {
    let tools: Vec<ToolFile> = files
        .iter()
        .map(|(tool, source)| ToolFile::parse(source, name(tool)).expect("a valid tool file"))
        .collect();
    Catalog::with_local(&tools)
}

#[test]
fn a_local_tool_installs_and_locks_like_a_catalog_tool() {
    let workspace = workspace(&[("example-tool", "1.2.0")]);
    let hub = project("hub", &[]);
    let catalog = local_catalog(&[("example-tool", EXAMPLE_TOOL)]);
    let url = "https://example.com/releases/download/v1.2.0/\
               example-tool-v1.2.0-x86_64-unknown-linux-gnu.tar.gz";
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_mode(0o755);
    builder
        .append_data(
            &mut header,
            "example-tool-v1.2.0-x86_64-unknown-linux-gnu/example-tool",
            &b"tool"[..],
        )
        .expect("an entry in memory");
    let archive = builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream");
    let (mut world, requests) = world(15, vec![(url.to_owned(), archive)]);
    let view = world
        .run(async |sys| tool::install(sys, &workspace, &[&hub], &catalog, DryRun::Off).await)
        .finished()
        .expect("not killed")
        .expect("installs");
    assert!(
        view.tools
            .iter()
            .all(|tool| tool.outcome == InstallOutcome::Installed),
        "{view:?}"
    );
    assert!(
        requests
            .lock()
            .expect("a test's lock")
            .contains(&url.to_owned())
    );
    let recorded = lock(&mut world);
    assert_eq!(recorded.archives.len(), 1);
    assert_eq!(recorded.archives[0].tool.as_str(), "example-tool");
    assert_eq!(recorded.archives[0].url, url);
    let hash = digits(&recorded.archives[0].hash);
    let path = world
        .run(async |sys| {
            let toolbox = Toolbox::load(sys, &workspace, &recorded, &catalog, sys.platform())?;
            Ok::<_, Error>(toolbox.search_path(sys, &hub)?)
        })
        .finished()
        .expect("not killed")
        .expect("installed");
    assert_eq!(
        path,
        [PathBuf::from(format!(
            "{HOME_TOOLS}/example-tool-1.2.0-{hash}/example-tool-v1.2.0-x86_64-unknown-linux-gnu"
        ))]
    );
}

#[test]
fn a_local_tool_replaces_the_catalogs_tool_of_its_name() {
    let mirror = "url = \"https://mirror.example.com/uv/{version}/uv-{target}.{format}\"\n\n\
                  [platform.linux-x86_64]\ntarget = \"x86_64-unknown-linux-gnu\"\n\
                  format = \"tar.gz\"\nbin = [\"uv-{target}\"]\n";
    let catalog = local_catalog(&[("uv", mirror)]);
    let source = catalog
        .source(
            &name("uv"),
            &"0.6.0".parse().expect("a version"),
            platform(),
        )
        .expect("the local file defines it");
    assert_eq!(
        source.url,
        "https://mirror.example.com/uv/0.6.0/uv-x86_64-unknown-linux-gnu.tar.gz"
    );
    assert_eq!(source.bin, [PathBuf::from("uv-x86_64-unknown-linux-gnu")]);
    let error = catalog
        .source(
            &name("uv"),
            &"0.6.0".parse().expect("a version"),
            "macos-aarch64".parse().expect("a platform"),
        )
        .expect_err("the local file has no macOS archive");
    assert!(
        matches!(error, ToolError::UnsupportedPlatform { .. }),
        "{error}"
    );
    assert!(catalog.tools().contains(&"python".to_owned()));
}

/// The address of `tool`'s archive for `platform` in `catalog`.
fn address_for(catalog: &Catalog, tool: &str, version: &str, platform: &str) -> String {
    catalog
        .source(
            &name(tool),
            &version.parse().expect("a valid version"),
            platform.parse().expect("a valid platform"),
        )
        .expect("the catalog has it")
        .url
}

/// The body each test serves for an address: the address itself, so that each
/// archive has its own hash.
fn archive_at(url: &str) -> Vec<u8> {
    format!("archive at {url}").into_bytes()
}

/// An archive at the address of every platform of each of `tools` in
/// `catalog`.
fn lock_archives(catalog: &Catalog, tools: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let mut archives = Vec::new();
    for (tool, version) in tools {
        for platform in Platform::ALL {
            if let Ok(source) = catalog.source(
                &name(tool),
                &version.parse().expect("a valid version"),
                platform,
            ) {
                let body = archive_at(&source.url);
                archives.push((source.url, body));
            }
        }
    }
    archives
}

/// A world that serves [`lock_archives`].
fn lock_world(seed: u64, catalog: &Catalog, tools: &[(&str, &str)]) -> (World, Requests) {
    world(seed, lock_archives(catalog, tools))
}

/// Locks `projects` with `catalog` and returns how it ended.
fn lock_tools(
    world: &mut World,
    workspace: &Workspace,
    projects: &[&Project],
    catalog: &Catalog,
    dry_run: DryRun,
) -> Result<ToolLockView, Error> {
    world
        .run(async |sys| tool::lock(sys, workspace, projects, catalog, dry_run).await)
        .finished()
        .expect("not killed")
}

/// Each archive of the lock file as `tool version platform`.
fn locked(world: &mut World) -> Vec<String> {
    lock(world)
        .archives
        .iter()
        .map(|archive| format!("{} {} {}", archive.tool, archive.version, archive.platform))
        .collect()
}

const PLATFORMS: [&str; 6] = [
    "linux-aarch64",
    "linux-x86_64",
    "macos-aarch64",
    "macos-x86_64",
    "windows-aarch64",
    "windows-x86_64",
];

#[test]
fn lock_records_the_archive_of_every_platform_and_installs_nothing() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let hub = project("hub", &[("node", "24.18.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = lock_world(20, catalog, &[("uv", "0.6.0"), ("node", "24.18.0")]);
    let view = lock_tools(&mut world, &workspace, &[&hub], catalog, DryRun::Off).expect("locks");
    assert_eq!(view.tools.len(), 12);
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::Locked),
        "{view:?}"
    );
    assert_eq!(count(&requests), 12);
    let expected: Vec<String> = ["node 24.18.0", "uv 0.6.0"]
        .iter()
        .flat_map(|tool| PLATFORMS.map(|platform| format!("{tool} {platform}")))
        .collect();
    assert_eq!(locked(&mut world), expected);
    for archive in lock(&mut world).archives {
        assert_eq!(
            archive.hash.to_string(),
            format!("b3:{}", blake3::hash(&archive_at(&archive.url)).to_hex())
        );
    }
    assert!(installed(&mut world).is_empty());
    let json = serde_json::to_value(&view).expect("a serializable view");
    assert_eq!(json["v"], 1);
    assert_eq!(json["tools"][0]["platform"], "linux-aarch64");
    assert_eq!(json["tools"][0]["outcome"], "locked");
}

#[test]
fn a_second_lock_downloads_nothing_and_changes_nothing() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = lock_world(21, catalog, &[("uv", "0.6.0")]);
    lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let before = world
        .files()
        .read("/work/.urepo/urepo.lock")
        .expect("the lock file")
        .to_vec();
    let downloads = count(&requests);
    let view = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::AlreadyLocked && entry.hash.is_some()),
        "{view:?}"
    );
    assert_eq!(count(&requests), downloads);
    assert_eq!(
        world.files().read("/work/.urepo/urepo.lock"),
        Some(before.as_slice())
    );
}

#[test]
fn a_tool_file_with_fewer_platforms_locks_only_those() {
    let workspace = workspace(&[("example-tool", "1.2.0")]);
    let catalog = local_catalog(&[("example-tool", EXAMPLE_TOOL)]);
    let (mut world, requests) = lock_world(22, &catalog, &[("example-tool", "1.2.0")]);
    let view = lock_tools(&mut world, &workspace, &[], &catalog, DryRun::Off).expect("locks");
    let platforms: Vec<&str> = view
        .tools
        .iter()
        .map(|entry| entry.platform.as_str())
        .collect();
    assert_eq!(platforms, ["linux-x86_64", "windows-x86_64"]);
    assert_eq!(count(&requests), 2);
    assert_eq!(
        locked(&mut world),
        [
            "example-tool 1.2.0 linux-x86_64",
            "example-tool 1.2.0 windows-x86_64"
        ]
    );
}

#[test]
fn a_changed_pin_replaces_its_entries_and_a_dry_run_says_so_first() {
    let catalog = Catalog::bundled();
    let (mut world, _) = lock_world(23, catalog, &[("uv", "0.6.0"), ("uv", "0.7.0")]);
    lock_tools(
        &mut world,
        &workspace(&[("uv", "0.6.0")]),
        &[],
        catalog,
        DryRun::Off,
    )
    .expect("locks");
    let before = lock(&mut world);
    let changed = workspace(&[("uv", "0.7.0")]);

    let plan = lock_tools(&mut world, &changed, &[], catalog, DryRun::On).expect("plans");
    assert_eq!(plan.tools.len(), 12);
    for entry in &plan.tools {
        let expected = match entry.version.as_str() {
            "0.6.0" => LockOutcome::WouldDrop,
            _ => LockOutcome::WouldLock,
        };
        assert_eq!(entry.outcome, expected, "{entry:?}");
    }
    assert_eq!(lock(&mut world), before);

    let view = lock_tools(&mut world, &changed, &[], catalog, DryRun::Off).expect("locks");
    assert_eq!(
        view.tools
            .iter()
            .filter(|entry| entry.outcome == LockOutcome::Dropped)
            .count(),
        6
    );
    let expected: Vec<String> = PLATFORMS
        .iter()
        .map(|platform| format!("uv 0.7.0 {platform}"))
        .collect();
    assert_eq!(locked(&mut world), expected);
}

#[test]
fn an_entry_at_another_address_is_downloaded_again_and_replaced() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = lock_world(24, catalog, &[("uv", "0.6.0")]);
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.uv.\"0.6.0\".linux-x86_64]\nurl = \"https://mirror.test/uv.tar.gz\"\nhash = \"b3:{}\"\n",
            "0".repeat(64)
        ),
    );
    lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert_eq!(count(&requests), 6);
    let linux = lock(&mut world)
        .archives
        .into_iter()
        .find(|archive| archive.platform == platform())
        .expect("linux is locked");
    assert_eq!(linux.url, address("uv", "0.6.0"));
}

#[test]
fn a_failed_download_exits_4_and_keeps_the_archives_that_were_hashed() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let missing = address_for(catalog, "uv", "0.6.0", "windows-aarch64");
    let archives: Vec<(String, Vec<u8>)> = PLATFORMS
        .iter()
        .map(|platform| address_for(catalog, "uv", "0.6.0", platform))
        .filter(|url| *url != missing)
        .map(|url| {
            let body = archive_at(&url);
            (url, body)
        })
        .collect();
    let (mut world, requests) = world(25, archives);
    let error = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off)
        .expect_err("the service has no windows-aarch64 archive");
    assert!(
        matches!(error, Error::Tool(ToolError::Download { .. })),
        "{error:?}"
    );
    assert_eq!(error.exit_status().code(), 4);
    assert_eq!(locked(&mut world).len(), 5);
    let again = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off);
    assert!(again.is_err());
    assert_eq!(
        count(&requests),
        7,
        "the hashed archives are not fetched again"
    );
}

#[test]
fn lock_pins_urepo_like_install() {
    let (mut world, requests) = script_world(SUMS, sha256sums());
    let view = lock_tools(
        &mut world,
        &workspace(&[]),
        &[],
        Catalog::bundled(),
        DryRun::Off,
    )
    .expect("locks");
    let pin = view.urepo.expect("the script reads a pin");
    assert_eq!(pin.outcome, UrepoPinOutcome::Recorded);
    assert_eq!(view.empty.as_deref(), Some("the workspace names no tools"));
    assert_eq!(*requests.lock().unwrap(), [SUMS]);
    assert!(lock(&mut world).urepo.is_some());
}

/// Installs on macOS from a lock that `urepo tool lock` wrote on Linux.
#[test]
fn install_on_another_platform_checks_the_hash_lock_recorded() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let hub = project("hub", &[]);
    let catalog = Catalog::bundled();
    let macos = address_for(catalog, "uv", "0.6.0", "macos-aarch64");
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(2);
    header.set_mode(0o755);
    builder
        .append_data(&mut header, "uv-aarch64-apple-darwin/uv", &b"uv"[..])
        .expect("an entry in memory");
    let archive = builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream");
    let mut archives = lock_archives(catalog, &[("uv", "0.6.0")]);
    for (url, body) in &mut archives {
        if *url == macos {
            body.clone_from(&archive);
        }
    }
    let (mut linux, _) = world(26, archives);
    lock_tools(&mut linux, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let text = linux
        .files()
        .read("/work/.urepo/urepo.lock")
        .expect("the lock file")
        .to_vec();

    let (mut world, _) = world(26, vec![(macos.clone(), archive.clone())]);
    world.set_platform("macos-aarch64".parse().expect("a platform"));
    world
        .files_mut()
        .write("/work/.urepo/urepo.lock", text.clone());
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    assert_eq!(
        view.tools[0].hash.map(|hash| hash.to_string()),
        Some(format!("b3:{}", blake3::hash(&archive).to_hex()))
    );
    assert_eq!(
        world.files().read("/work/.urepo/urepo.lock"),
        Some(text.as_slice())
    );

    let (mut tampered, _) = self::world(27, vec![(macos, b"another archive".to_vec())]);
    tampered.set_platform("macos-aarch64".parse().expect("a platform"));
    tampered
        .files_mut()
        .write("/work/.urepo/urepo.lock", text.clone());
    let error = install(&mut tampered, &workspace, &[&hub], DryRun::Off)
        .expect_err("the archive is not the locked one");
    assert!(
        matches!(error, Error::Tool(ToolError::HashMismatch { .. })),
        "{error:?}"
    );
    assert!(installed(&mut tampered).is_empty());
    assert_eq!(
        tampered.files().read("/work/.urepo/urepo.lock"),
        Some(text.as_slice())
    );
}

/// Downloads finish in an order each seed picks, and the lock file is the same.
#[test]
fn every_order_of_the_downloads_writes_the_same_lock() {
    let workspace = workspace(&[("uv", "0.6.0"), ("node", "24.18.0")]);
    let catalog = Catalog::bundled();
    let tools = [("uv", "0.6.0"), ("node", "24.18.0")];
    let (mut first, _) = lock_world(1, catalog, &tools);
    lock_tools(&mut first, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let expected = lock(&mut first).to_toml();
    urepo_sys::sim::check(|world| {
        serve(world, lock_archives(catalog, &tools));
        lock_tools(world, &workspace, &[], catalog, DryRun::Off).expect("locks");
        assert_eq!(lock(world).to_toml(), expected);
    });
}
