//! Tools in the simulated world: resolution, locking every platform from
//! the vendors' checksum files, installation from the lock, and what a task
//! is given. A service serves small archives built here, the checksum files
//! that list them and Python's release tags, and no test reaches the network.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use urepo_old_core::config::{LockFile, ToolFile};
use urepo_old_core::model::{
    Checksum, DryRun, GithubSettings, Origin, PlatformScope, Project, StoreSettings, ToolName,
    Workspace,
};
use urepo_old_core::tool;
use urepo_old_core::tool::{
    Catalog, InstallOutcome, LockOutcome, Shell, ToolError, ToolInstallView, ToolLockView, Toolbox,
};
use urepo_old_core::{Error, Fault};
use urepo_sys::sim::{Faults, Kill, Outcome, World};
use urepo_sys::{Command, Platform, Response, Sys};

const HOME_TOOLS: &str = "/home/user/.urepo/tools";

/// The release of python-build-standalone the tests' Python versions are in.
const TAG: &str = "20250212";
/// A newer release, which holds none of them.
const NEWER: &str = "20261201";
/// Where the tags of python-build-standalone are listed.
const TAGS: &str =
    "https://api.github.com/repos/astral-sh/python-build-standalone/tags?per_page=100";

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
        skip: Vec::new(),
        roots: Vec::new(),
        runner: None,
        runners: BTreeMap::new(),
        tools: pairs(tools),
        variables: BTreeMap::new(),
        store: StoreSettings::default(),
        github: GithubSettings::default(),
        environments: Vec::new(),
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

/// The release tag a tool's addresses name in these tests.
fn tag_of(tool: &str) -> Option<&'static str> {
    (tool == "python").then_some(TAG)
}

/// The archive of `version` of `tool` for `platform` in `catalog`.
fn address_for(catalog: &Catalog, tool: &str, version: &str, platform: &str) -> String {
    catalog
        .source(
            &name(tool),
            &version.parse().expect("a valid version"),
            tag_of(tool),
            platform.parse().expect("a valid platform"),
        )
        .expect("the catalog has it")
        .url
}

/// The bundled catalog's archive of `version` of `tool` on Linux on x86-64.
fn address(tool: &str, version: &str) -> String {
    address_for(Catalog::bundled(), tool, version, "linux-x86_64")
}

/// The name a checksum file lists an archive by.
fn file_of(url: &str) -> &str {
    url.rsplit('/')
        .next()
        .expect("an address has a last segment")
}

/// A body that is no archive, one for each address, so that each has its
/// own checksum.
fn archive_at(url: &str) -> Vec<u8> {
    format!("archive at {url}").into_bytes()
}

/// What the service serves at the address of an archive: a small Python or
/// uv for Linux on x86-64, and for every other address a body of its own.
fn body(url: &str) -> Vec<u8> {
    let file = file_of(url);
    if file.starts_with("cpython-") && file.contains("x86_64-unknown-linux-gnu") {
        python_archive(file)
    } else if file == "uv-x86_64-unknown-linux-gnu.tar.gz" {
        uv_archive()
    } else {
        archive_at(url)
    }
}

/// What the vendors publish for `tools` in `catalog`: every platform's
/// archive, every checksum file that lists them, and for Python the tags of
/// its repository, the newest of which holds none of the versions.
fn published(catalog: &Catalog, tools: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut sums: BTreeMap<String, String> = BTreeMap::new();
    for (tool, version) in tools {
        for platform in Platform::ALL {
            let Ok(source) = catalog.source(
                &name(tool),
                &version.parse().expect("a valid version"),
                tag_of(tool),
                platform,
            ) else {
                continue;
            };
            let bytes = body(&source.url);
            if let Some(url) = source.checksums {
                let line = format!("{}  {}\n", Checksum::of(&bytes).hex(), file_of(&source.url));
                sums.entry(url).or_default().push_str(&line);
            }
            files.push((source.url, bytes));
        }
    }
    if tools.iter().any(|(tool, _)| *tool == "python") {
        files.push((
            TAGS.to_owned(),
            format!(r#"[{{"name":"{NEWER}"}},{{"name":"{TAG}"}}]"#).into_bytes(),
        ));
        files.push((
            format!(
                "https://github.com/astral-sh/python-build-standalone/releases/download/{NEWER}/SHA256SUMS"
            ),
            format!(
                "{}  cpython-3.15.0+{NEWER}-x86_64-unknown-linux-gnu-install_only.tar.gz\n",
                "0".repeat(64)
            )
            .into_bytes(),
        ));
    }
    files.extend(sums.into_iter().map(|(url, text)| (url, text.into_bytes())));
    files
}

type Requests = Arc<Mutex<Vec<String>>>;

/// A world whose network serves `files` by address, and the addresses it
/// was asked for.
fn world(seed: u64, files: Vec<(String, Vec<u8>)>) -> (World, Requests) {
    let mut world = World::new(seed);
    let requests = serve(&mut world, files);
    (world, requests)
}

/// Serves `files` by address in `world`, and returns the addresses it is
/// asked for.
fn serve(world: &mut World, files: Vec<(String, Vec<u8>)>) -> Requests {
    let requests = Requests::default();
    let log = Arc::clone(&requests);
    world.serve("https://", move |request: &urepo_sys::Request, _| {
        log.lock().expect("a test's lock").push(request.url.clone());
        match files.iter().find(|(url, _)| *url == request.url) {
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

/// A world that publishes `tools` in the bundled catalog.
fn published_world(seed: u64, tools: &[(&str, &str)]) -> (World, Requests) {
    world(seed, published(Catalog::bundled(), tools))
}

/// A world that publishes `tools` and whose lock file holds them, as
/// `urepo tool lock` wrote it, with the requests of the lock forgotten.
fn locked_world(seed: u64, tools: &[(&str, &str)]) -> (World, Requests) {
    let (mut world, requests) = published_world(seed, tools);
    lock_tools(
        &mut world,
        &workspace(tools),
        &[],
        Catalog::bundled(),
        DryRun::Off,
    )
    .expect("locks");
    requests.lock().expect("a test's lock").clear();
    (world, requests)
}

fn count(requests: &Requests) -> usize {
    requests.lock().expect("a test's lock").len()
}

fn requested(requests: &Requests) -> Vec<String> {
    requests.lock().expect("a test's lock").clone()
}

/// Installs `projects` and returns how it ended.
fn install(
    world: &mut World,
    workspace: &Workspace,
    projects: &[&Project],
    dry_run: DryRun,
) -> Result<ToolInstallView, Error> {
    match world.run(async |sys| tool::install(sys, workspace, projects, dry_run).await) {
        Outcome::Finished(result) => result,
        Outcome::Killed => panic!("the run was killed"),
    }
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

fn lock_text(world: &mut World) -> Option<Vec<u8>> {
    world
        .files()
        .read("/work/.urepo/urepo.lock")
        .map(<[u8]>::to_vec)
}

fn lock(world: &mut World) -> LockFile {
    let text =
        String::from_utf8(lock_text(world).expect("the lock file exists")).expect("a text file");
    LockFile::parse(&text).expect("a valid lock file")
}

/// Each archive of the lock file as `tool version platform`.
fn locked(world: &mut World) -> Vec<String> {
    lock(world)
        .archives
        .iter()
        .map(|archive| format!("{} {} {}", archive.tool, archive.version, archive.platform))
        .collect()
}

/// The toolbox of `workspace` for this platform, from the lock file, as the
/// command loads it.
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

const PLATFORMS: [&str; 6] = [
    "linux-aarch64",
    "linux-x86_64",
    "macos-aarch64",
    "macos-x86_64",
    "windows-aarch64",
    "windows-x86_64",
];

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
    let (mut world, requests) = published_world(19, &[]);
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
fn lock_reads_each_vendors_checksums_and_downloads_no_archive() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let hub = project("hub", &[("node", "24.18.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = published_world(20, &[("uv", "0.6.0"), ("node", "24.18.0")]);
    let view = lock_tools(&mut world, &workspace, &[&hub], catalog, DryRun::Off).expect("locks");
    assert_eq!(view.tools.len(), 12);
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::Locked),
        "{view:?}"
    );
    let asked = requested(&requests);
    assert_eq!(asked.len(), 7, "{asked:?}");
    assert!(asked.contains(&"https://nodejs.org/dist/v24.18.0/SHASUMS256.txt".to_owned()));
    assert!(
        asked
            .iter()
            .all(|url| url.ends_with(".sha256") || url.ends_with("SHASUMS256.txt")),
        "{asked:?}"
    );
    let expected: Vec<String> = ["node 24.18.0", "uv 0.6.0"]
        .iter()
        .flat_map(|tool| PLATFORMS.map(|platform| format!("{tool} {platform}")))
        .collect();
    assert_eq!(locked(&mut world), expected);
    for archive in lock(&mut world).archives {
        assert_eq!(archive.hash, Checksum::of(&body(&archive.url)));
        assert_eq!(archive.tag, None);
    }
    assert!(installed(&mut world).is_empty());
    let json = serde_json::to_value(&view).expect("a serializable view");
    assert_eq!(json["v"], 1);
    assert_eq!(json["tools"][0]["platform"], "linux-aarch64");
    assert_eq!(json["tools"][0]["outcome"], "locked");
    assert!(
        json["tools"][0]["hash"]
            .as_str()
            .is_some_and(|hash| hash.starts_with("sha256:"))
    );
}

#[test]
fn a_tool_without_published_checksums_is_hashed_from_its_archives() {
    let workspace = workspace(&[("pnpm", "10.0.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = published_world(28, &[("pnpm", "10.0.0")]);
    lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert_eq!(count(&requests), 6);
    for archive in lock(&mut world).archives {
        assert_eq!(archive.hash, Checksum::of(&archive_at(&archive.url)));
    }
}

#[test]
fn python_takes_the_newest_tag_that_holds_its_version_and_the_lock_keeps_it() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = published_world(29, &[("python", "3.13.2")]);
    lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let asked = requested(&requests);
    assert_eq!(asked[0], TAGS);
    assert_eq!(asked.len(), 3, "the tags and two checksum files: {asked:?}");
    let recorded = lock(&mut world);
    assert_eq!(recorded.archives.len(), 6);
    for archive in &recorded.archives {
        assert_eq!(archive.tag.as_deref(), Some(TAG));
        assert!(
            archive
                .url
                .contains(&format!("/{TAG}/cpython-3.13.2+{TAG}-"))
        );
        assert_eq!(archive.hash, Checksum::of(&body(&archive.url)));
    }
    let text = String::from_utf8(lock_text(&mut world).expect("a lock")).expect("text");
    assert!(text.contains(&format!("tag = \"{TAG}\"")), "{text}");

    let view = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::AlreadyLocked)
    );
    assert_eq!(count(&requests), 3, "a recorded tag is not searched again");
}

#[test]
fn a_tag_without_a_checksum_file_is_passed_over() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let mut files = published(Catalog::bundled(), &[("python", "3.13.2")]);
    for (url, body) in &mut files {
        if url == TAGS {
            *body = format!(r#"[{{"name":"{NEWER}"}},{{"name":"20260101"}},{{"name":"{TAG}"}}]"#)
                .into_bytes();
        }
    }
    let (mut world, requests) = world(31, files);
    lock_tools(&mut world, &workspace, &[], Catalog::bundled(), DryRun::Off).expect("locks");
    assert!(
        requested(&requests).contains(
            &"https://github.com/astral-sh/python-build-standalone/releases/download/20260101/SHA256SUMS"
                .to_owned()
        ),
        "the tag without a checksum file is read"
    );
    assert!(
        lock(&mut world)
            .archives
            .iter()
            .all(|archive| archive.tag.as_deref() == Some(TAG))
    );
}

#[test]
fn a_python_version_no_tag_holds_is_refused() {
    let workspace = workspace(&[("python", "3.99.0")]);
    let (mut world, _) = published_world(6, &[("python", "3.13.2")]);
    let error = lock_tools(&mut world, &workspace, &[], Catalog::bundled(), DryRun::Off)
        .expect_err("no tag has 3.99.0");
    assert_eq!(
        error.to_string(),
        "no release among the 100 newest tags of astral-sh/python-build-standalone has python \
         3.99.0; set an exact version it publishes"
    );
    assert_eq!(error.exit_status().code(), 2);
    assert!(lock_text(&mut world).is_none());
}

#[test]
fn an_archive_its_checksum_file_does_not_list_is_refused() {
    let workspace = workspace(&[("node", "24.18.0")]);
    let sums = "https://nodejs.org/dist/v24.18.0/SHASUMS256.txt";
    let mut files = published(Catalog::bundled(), &[("node", "24.18.0")]);
    for (url, text) in &mut files {
        if url == sums {
            *text = b"0000  node-v24.18.0-linux-x64.tar.gz\n".to_vec();
        }
    }
    let (mut world, _) = world(30, files);
    let error = lock_tools(&mut world, &workspace, &[], Catalog::bundled(), DryRun::Off)
        .expect_err("the file lists nothing");
    assert!(
        matches!(error, Error::Tool(ToolError::NotListed { .. })),
        "{error:?}"
    );
    assert_eq!(error.exit_status().code(), 2);
}

#[test]
fn the_lock_file_is_written_sorted() {
    let (mut world, _) = locked_world(2, &[("uv", "0.6.0"), ("python", "3.13.2")]);
    let text = String::from_utf8(lock_text(&mut world).expect("the lock file")).expect("text");
    let parsed = LockFile::parse(&text).expect("a valid lock file");
    assert_eq!(text, parsed.to_toml());
    let tools: BTreeSet<&str> = parsed
        .archives
        .iter()
        .map(|archive| archive.tool.as_str())
        .collect();
    assert_eq!(tools, BTreeSet::from(["python", "uv"]));
    assert_eq!(parsed.archives[0].tool.as_str(), "python");
}

#[test]
fn a_second_lock_downloads_nothing_and_changes_nothing() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = locked_world(21, &[("uv", "0.6.0")]);
    let before = lock_text(&mut world);
    let view = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::AlreadyLocked && entry.hash.is_some()),
        "{view:?}"
    );
    assert_eq!(count(&requests), 0);
    assert_eq!(lock_text(&mut world), before);
}

/// A lock file an older `urepo` wrote, with a BLAKE3 checksum this one
/// cannot read, for a tool the workspace no longer pins.
const OLD_LOCK: &str = r#"v = 1

[tools.node."22.4.0".linux-x86_64]
url = "https://nodejs.org/dist/v22.4.0/node-v22.4.0-linux-x64.tar.gz"
hash = "b3:0000000000000000000000000000000000000000000000000000000000000000"
"#;

#[test]
fn a_lock_file_of_an_older_urepo_is_replaced_whole() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let (mut world, _) = published_world(22, &[("uv", "0.6.0")]);
    world.files_mut().write("/work/.urepo/urepo.lock", OLD_LOCK);
    assert!(
        LockFile::parse(OLD_LOCK).is_err(),
        "the old lock is unreadable"
    );
    let view = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off).expect("locks");
    assert!(
        view.tools
            .iter()
            .all(|entry| entry.outcome == LockOutcome::Locked),
        "{view:?}"
    );
    let locked = locked(&mut world);
    assert!(!locked.is_empty());
    assert!(
        locked
            .iter()
            .all(|archive| archive.starts_with("uv 0.6.0 ")),
        "{locked:?}"
    );
}

#[test]
fn a_lock_file_of_an_older_urepo_is_replaced_even_without_pins() {
    let (mut world, _) = published_world(23, &[]);
    world.files_mut().write("/work/.urepo/urepo.lock", OLD_LOCK);
    lock_tools(
        &mut world,
        &workspace(&[]),
        &[],
        Catalog::bundled(),
        DryRun::Off,
    )
    .expect("locks");
    assert!(lock(&mut world).archives.is_empty());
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
fn a_tool_file_with_fewer_platforms_locks_only_those() {
    let workspace = workspace(&[("example-tool", "1.2.0")]);
    let catalog = local_catalog(&[("example-tool", EXAMPLE_TOOL)]);
    let (mut world, requests) = world(22, published(&catalog, &[("example-tool", "1.2.0")]));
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
    let (mut world, requests) = locked_world(23, &[("uv", "0.6.0")]);
    serve(&mut world, published(catalog, &[("uv", "0.7.0")]));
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
    assert_eq!(count(&requests), 0, "a dry run reads no checksum file");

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
fn an_entry_at_another_address_is_read_again_and_replaced() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let (mut world, requests) = published_world(24, &[("uv", "0.6.0")]);
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.uv.\"0.6.0\".linux-x86_64]\nurl = \"https://mirror.test/uv.tar.gz\"\nhash = \"sha256:{}\"\n",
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
fn a_failed_download_exits_4_and_keeps_the_archives_that_were_read() {
    let workspace = workspace(&[("uv", "0.6.0")]);
    let catalog = Catalog::bundled();
    let missing = format!(
        "{}.sha256",
        address_for(catalog, "uv", "0.6.0", "windows-aarch64")
    );
    let files: Vec<(String, Vec<u8>)> = published(catalog, &[("uv", "0.6.0")])
        .into_iter()
        .filter(|(url, _)| *url != missing)
        .collect();
    let (mut world, requests) = world(25, files);
    let error = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off)
        .expect_err("the service has no windows-aarch64 checksum file");
    assert!(
        matches!(error, Error::Tool(ToolError::Download { .. })),
        "{error:?}"
    );
    assert_eq!(error.exit_status().code(), 4);
    assert_eq!(locked(&mut world).len(), 5);
    let again = lock_tools(&mut world, &workspace, &[], catalog, DryRun::Off);
    assert!(again.is_err());
    assert_eq!(count(&requests), 7, "the read files are not fetched again");
}

/// Downloads finish in an order each seed picks, and the lock file is the same.
#[test]
fn every_order_of_the_downloads_writes_the_same_lock() {
    let tools = [("uv", "0.6.0"), ("node", "24.18.0"), ("pnpm", "10.0.0")];
    let workspace = workspace(&tools);
    let catalog = Catalog::bundled();
    let (mut first, _) = published_world(1, &tools);
    lock_tools(&mut first, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let expected = lock(&mut first).to_toml();
    urepo_sys::sim::check(|world| {
        serve(world, published(catalog, &tools));
        lock_tools(world, &workspace, &[], catalog, DryRun::Off).expect("locks");
        assert_eq!(lock(world).to_toml(), expected);
    });
}

#[test]
fn install_unpacks_the_locked_archive_once_and_never_writes_the_lock() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = locked_world(1, &[("python", "3.13.2")]);
    let before = lock_text(&mut world);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools.len(), 1);
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    assert_eq!(requested(&requests), [address("python", "3.13.2")]);
    assert_eq!(lock_text(&mut world), before);
    let hash = Checksum::of(&body(&address("python", "3.13.2")));
    assert_eq!(view.tools[0].hash, hash);
    let folder = format!("{HOME_TOOLS}/python-3.13.2-{}", hash.hex());
    assert_eq!(view.tools[0].folder, Path::new(&folder));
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
}

#[test]
fn install_without_a_lock_entry_says_to_lock_and_downloads_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = published_world(18, &[("python", "3.13.2")]);
    let error = install(&mut world, &workspace, &[&hub], DryRun::Off).expect_err("not locked");
    assert_eq!(
        error.to_string(),
        "python 3.13.2 is not in .urepo/urepo.lock for this platform; run `urepo tool lock`"
    );
    assert_eq!(error.exit_status().code(), 2);
    assert_eq!(count(&requests), 0);
    assert!(lock_text(&mut world).is_none());
}

#[test]
fn the_second_installation_downloads_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = locked_world(3, &[("python", "3.13.2")]);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::AlreadyInstalled);
    assert_eq!(count(&requests), 1);
}

#[test]
fn a_locked_tool_that_is_gone_is_downloaded_again_and_checked_against_the_lock() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = locked_world(4, &[("python", "3.13.2")]);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    world.files_mut().remove(HOME_TOOLS);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    assert_eq!(count(&requests), 2);
}

#[test]
fn a_wrong_checksum_names_the_tool_and_both_checksums_and_installs_nothing() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = published_world(5, &[("python", "3.13.2")]);
    let zeros = format!("sha256:{}", "0".repeat(64));
    let locked = format!(
        "v = 1\n\n[tools.python.\"3.13.2\".linux-x86_64]\nurl = \"{}\"\ntag = \"{TAG}\"\nhash = \"{zeros}\"\n",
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
        panic!("expected a mismatch, got {error:?}");
    };
    assert_eq!(tool.as_str(), "python");
    assert_eq!(expected.to_string(), zeros);
    assert_ne!(actual, expected);
    assert!(
        error
            .to_string()
            .starts_with("python 3.13.2 does not match .urepo/urepo.lock: expected sha256:000"),
        "{error}"
    );
    assert_eq!(error.exit_status().code(), 4);
    assert!(installed(&mut world).is_empty());
    assert!(staging(&mut world).is_empty());
    assert_eq!(lock_text(&mut world), Some(locked.into_bytes()));
}

#[test]
fn a_missing_archive_is_a_download_error_that_names_the_address() {
    let workspace = workspace(&[("node", "24.18.0")]);
    let hub = project("hub", &[]);
    let (mut world, _) = world(7, Vec::new());
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.node.\"24.18.0\".linux-x86_64]\nurl = \"{}\"\nhash = \"sha256:{}\"\n",
            address("node", "24.18.0"),
            "0".repeat(64)
        ),
    );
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
    let (mut world, requests) = locked_world(8, &[("python", "3.13.2")]);
    let view = install(&mut world, &workspace, &[&hub], DryRun::On).expect("plans");
    assert_eq!(view.tools[0].outcome, InstallOutcome::WouldInstall);
    assert_eq!(count(&requests), 0);
    assert!(installed(&mut world).is_empty());
}

#[test]
fn every_tool_of_every_project_is_installed_once() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let old = project("old", &[("python", "3.11.14")]);
    let (mut world, requests) = published_world(9, &[("python", "3.13.2"), ("python", "3.11.14")]);
    lock_tools(
        &mut world,
        &workspace,
        &[&hub, &old],
        Catalog::bundled(),
        DryRun::Off,
    )
    .expect("locks");
    requests.lock().expect("a test's lock").clear();
    let view = install(&mut world, &workspace, &[&hub, &old, &hub], DryRun::Off).expect("installs");
    let versions: Vec<&str> = view
        .tools
        .iter()
        .map(|tool| tool.version.as_str())
        .collect();
    assert_eq!(versions, ["3.11.14", "3.13.2"]);
    assert_eq!(count(&requests), 2);
}

/// Installing at each step of a complete run, killing the process there, and
/// installing again.
#[test]
fn a_kill_at_every_step_leaves_nothing_or_a_whole_tool_and_the_next_run_finishes_it() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);

    let (mut locking, _) = locked_world(10, &[("python", "3.13.2")]);
    let lock_before = lock_text(&mut locking);
    let fresh = || {
        let (mut world, _) = published_world(10, &[("python", "3.13.2")]);
        world.files_mut().write(
            "/work/.urepo/urepo.lock",
            lock_before.clone().expect("a lock"),
        );
        world
    };
    let mut complete = fresh();
    install(&mut complete, &workspace, &[&hub], DryRun::Off).expect("installs");
    let whole = installed(&mut complete);
    let steps = complete.trace().len();
    assert!(!whole.is_empty() && steps > 10);

    for step in 0..steps {
        let mut world = fresh();
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        let outcome =
            world.run(async |sys| tool::install(sys, &workspace, &[&hub], DryRun::Off).await);
        assert!(
            matches!(outcome, Outcome::Killed),
            "step {step} did not kill"
        );
        let left = installed(&mut world);
        assert!(
            left.is_empty() || left == whole,
            "step {step} left half a tool: {left:?}"
        );
        world.set_faults(Faults::NONE);
        install(&mut world, &workspace, &[&hub], DryRun::Off)
            .unwrap_or_else(|error| panic!("the run after step {step} failed: {error}"));
        assert_eq!(installed(&mut world), whole, "step {step}");
        assert_eq!(lock_text(&mut world), lock_before, "step {step}");
    }
}

#[test]
fn two_installations_polled_together_leave_one_tool() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut locking, _) = locked_world(31, &[("python", "3.13.2")]);
    let text = lock_text(&mut locking).expect("a lock");
    urepo_sys::sim::check(|world| {
        serve(
            world,
            published(Catalog::bundled(), &[("python", "3.13.2")]),
        );
        world
            .files_mut()
            .write("/work/.urepo/urepo.lock", text.clone());
        let outcome = world.run(async |sys| {
            let projects = [&hub];
            let first = tool::install(sys, &workspace, &projects, DryRun::Off);
            let second = tool::install(sys, &workspace, &projects, DryRun::Off);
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
    });
}

/// Tasks that run together share one toolbox and each ask it for the same
/// missing tool: its archive is downloaded once, not once per task.
#[test]
fn tasks_installing_one_tool_together_download_it_once() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, requests) = locked_world(32, &[("python", "3.13.2")]);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        let installs = (0..20).map(|_| toolbox.install(sys, &hub));
        for installed in futures::future::join_all(installs).await {
            installed?;
        }
        Ok::<_, Error>(())
    });
    outcome.finished().expect("not killed").expect("installs");
    assert_eq!(count(&requests), 1, "{:?}", requested(&requests));
    let folders = world
        .files()
        .paths()
        .filter(|path| path.parent() == Some(Path::new(HOME_TOOLS)))
        .count();
    assert_eq!(folders, 1);
}

#[test]
fn a_staging_folder_nobody_wrote_to_for_an_hour_is_removed_and_a_fresh_one_stays() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = locked_world(11, &[("python", "3.13.2")]);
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
fn a_tool_not_locked_has_no_key_and_a_locked_one_is_installed_on_demand() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = published_world(12, &[("python", "3.13.2")]);
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        let pins = toolbox.pins(&hub, PlatformScope::Host).err();
        let path = toolbox.search_path(sys, &hub).err();
        Ok::<_, Error>((pins, path))
    });
    let (pins, path) = outcome.finished().expect("not killed").expect("loads");
    assert!(matches!(pins, Some(ToolError::NotLocked { .. })));
    assert!(matches!(path, Some(ToolError::NotLocked { .. })));

    lock_tools(&mut world, &workspace, &[], Catalog::bundled(), DryRun::Off).expect("locks");
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        let before = toolbox.search_path(sys, &hub).err();
        toolbox.install(sys, &hub).await?;
        Ok::<_, Error>((before, toolbox.search_path(sys, &hub)?))
    });
    let (before, after) = outcome.finished().expect("not killed").expect("installs");
    assert!(
        matches!(before, Some(ToolError::NotInstalled { .. })),
        "{before:?}"
    );
    assert_eq!(after.len(), 1);
    assert!(!installed(&mut world).is_empty());
}

#[test]
fn the_path_and_the_key_hold_each_tool_in_order_with_its_archive() {
    let workspace = workspace(&[("uv", "0.6.0"), ("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = locked_world(13, &[("uv", "0.6.0"), ("python", "3.13.2")]);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let hash = |tool: &str, version: &str| Checksum::of(&body(&address(tool, version)));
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
                hash("python", "3.13.2").hex()
            )),
            PathBuf::from(format!(
                "{HOME_TOOLS}/uv-0.6.0-{}/uv-x86_64-unknown-linux-gnu",
                hash("uv", "0.6.0").hex()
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
            format!("python=3.13.2+{}", hash("python", "3.13.2")),
            format!("uv=0.6.0+{}", hash("uv", "0.6.0")),
        ]
    );
    let json = serde_json::to_value(&pins).expect("serializable");
    assert_eq!(json["uv"], format!("0.6.0+{}", hash("uv", "0.6.0")));
}

#[test]
fn shell_prints_the_line_that_puts_the_tools_first() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = locked_world(14, &[("python", "3.13.2")]);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let hash = Checksum::of(&body(&address("python", "3.13.2")));
    let outcome = world.run(async |sys| {
        let toolbox = toolbox(sys, &workspace)?;
        tool::shell(sys, &toolbox, &hub, Shell::Posix)
    });
    let view = outcome.finished().expect("not killed").expect("a view");
    assert_eq!(
        view.lines,
        [format!(
            "export PATH='{HOME_TOOLS}/python-3.13.2-{}/python/bin':\"$PATH\"",
            hash.hex()
        )]
    );
    assert_eq!(view.tools[&name("python")].as_str(), "3.13.2");
    assert!(view.empty.is_none());
}

#[test]
fn run_starts_the_program_in_its_folder_with_the_callers_variables_and_the_tools_first() {
    let workspace = workspace(&[("python", "3.13.2")]);
    let hub = project("hub", &[]);
    let (mut world, _) = locked_world(15, &[("python", "3.13.2")]);
    install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    let hash = Checksum::of(&body(&address("python", "3.13.2")));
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
        format!(
            "{HOME_TOOLS}/python-3.13.2-{}/python/bin:/usr/bin",
            hash.hex()
        )
    );
    let names: Vec<&str> = command.variables.keys().map(String::as_str).collect();
    assert_eq!(names, ["EDITOR", "HOME", "PATH"]);
    assert_eq!(command.variables["EDITOR"], "vi");
}

/// A world that serves `bytes` at `url`, with a lock that records them for
/// `tool` 1.0.0 on Linux on x86-64.
fn world_with_archive(seed: u64, tool: &str, url: &str, bytes: Vec<u8>) -> World {
    let hash = Checksum::of(&bytes);
    let (mut world, _) = world(seed, vec![(url.to_owned(), bytes)]);
    world.files_mut().write(
        "/work/.urepo/urepo.lock",
        format!(
            "v = 1\n\n[tools.{tool}.\"1.0.0\".linux-x86_64]\nurl = \"{url}\"\nhash = \"{hash}\"\n"
        ),
    );
    world
}

#[test]
fn an_archive_that_climbs_out_of_its_folder_installs_nothing() {
    let workspace = workspace(&[("uv", "1.0.0")]);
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
    let mut world = world_with_archive(16, "uv", "https://mirror.test/uv.tar.gz", bytes);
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
    let workspace = workspace(&[("node", "1.0.0")]);
    let hub = project("hub", &[]);
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .system(zip::System::Unix)
            .unix_permissions(0o755);
        zip.start_file("node-v1.0.0-linux-x64/bin/node", options)
            .expect("a file entry");
        zip.write_all(b"node").expect("in memory");
        zip.finish().expect("a finished zip");
    }
    // The catalog serves Linux's node as a tar, so this serves the zip at a
    // locked address to prove the format comes from the address.
    let hash = Checksum::of(&bytes);
    let mut world = world_with_archive(17, "node", "https://mirror.test/node.zip", bytes);
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    let binary = world
        .files()
        .metadata(format!(
            "{HOME_TOOLS}/node-1.0.0-{}/node-v1.0.0-linux-x64/bin/node",
            hash.hex()
        ))
        .expect("unpacked");
    assert!(binary.executable);
}

#[test]
fn a_local_tool_locks_and_installs_like_a_catalog_tool() {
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
    let mut files = published(&catalog, &[("example-tool", "1.2.0")]);
    for (address, body) in &mut files {
        if address == url {
            body.clone_from(&archive);
        }
    }
    let (mut world, _) = world(15, files);
    lock_tools(&mut world, &workspace, &[], &catalog, DryRun::Off).expect("locks");
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert!(
        view.tools
            .iter()
            .all(|tool| tool.outcome == InstallOutcome::Installed),
        "{view:?}"
    );
    let recorded = lock(&mut world);
    let linux = recorded
        .archives
        .iter()
        .find(|locked| locked.platform == platform())
        .expect("linux is locked");
    assert_eq!(linux.url, url);
    assert_eq!(linux.hash, Checksum::of(&archive));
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
            "{HOME_TOOLS}/example-tool-1.2.0-{}/example-tool-v1.2.0-x86_64-unknown-linux-gnu",
            linux.hash.hex()
        ))]
    );
}

#[test]
fn a_local_tool_replaces_the_catalogs_tool_of_its_name() {
    let mirror = "url = \"https://mirror.example.com/uv/{version}/uv-{target}.{format}\"\n\
                  checksums = \"https://mirror.example.com/uv/{version}/SHA256SUMS\"\n\n\
                  [platform.linux-x86_64]\ntarget = \"x86_64-unknown-linux-gnu\"\n\
                  format = \"tar.gz\"\nbin = [\"uv-{target}\"]\n";
    let catalog = local_catalog(&[("uv", mirror)]);
    let source = catalog
        .source(
            &name("uv"),
            &"0.6.0".parse().expect("a version"),
            None,
            platform(),
        )
        .expect("the local file defines it");
    assert_eq!(
        source.url,
        "https://mirror.example.com/uv/0.6.0/uv-x86_64-unknown-linux-gnu.tar.gz"
    );
    assert_eq!(
        source.checksums.as_deref(),
        Some("https://mirror.example.com/uv/0.6.0/SHA256SUMS")
    );
    assert_eq!(source.bin, [PathBuf::from("uv-x86_64-unknown-linux-gnu")]);
    let error = catalog
        .source(
            &name("uv"),
            &"0.6.0".parse().expect("a version"),
            None,
            "macos-aarch64".parse().expect("a platform"),
        )
        .expect_err("the local file has no macOS archive");
    assert!(
        matches!(error, ToolError::UnsupportedPlatform { .. }),
        "{error}"
    );
    assert!(catalog.tools().contains(&"python".to_owned()));
}

#[test]
fn a_tool_file_with_tags_and_no_checksums_is_refused() {
    let source = "url = \"https://example.com/{tag}/tool-{version}.tar.gz\"\ntags = \"owner/tool\"\n\n\
                  [platform.linux-x86_64]\ntarget = \"x\"\nformat = \"tar.gz\"\nbin = [\".\"]\n";
    let problems = ToolFile::parse(source, name("tool")).expect_err("tags need checksums");
    assert!(
        problems[0]
            .to_string()
            .contains("names its `checksums` file"),
        "{problems:?}"
    );
}

/// Installs on macOS from a lock that `urepo tool lock` wrote on Linux.
#[test]
fn install_on_another_platform_checks_the_checksum_lock_recorded() {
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
    let mut files = published(catalog, &[("uv", "0.6.0")]);
    for (url, body) in &mut files {
        if *url == macos {
            body.clone_from(&archive);
        } else if *url == format!("{macos}.sha256") {
            *body = format!(
                "{} *uv-aarch64-apple-darwin.tar.gz\n",
                Checksum::of(&archive).hex()
            )
            .into_bytes();
        }
    }
    let (mut linux, _) = world(26, files);
    lock_tools(&mut linux, &workspace, &[], catalog, DryRun::Off).expect("locks");
    let text = lock_text(&mut linux).expect("the lock file");

    let (mut world, _) = world(26, vec![(macos.clone(), archive.clone())]);
    world.set_platform("macos-aarch64".parse().expect("a platform"));
    world
        .files_mut()
        .write("/work/.urepo/urepo.lock", text.clone());
    let view = install(&mut world, &workspace, &[&hub], DryRun::Off).expect("installs");
    assert_eq!(view.tools[0].outcome, InstallOutcome::Installed);
    assert_eq!(view.tools[0].hash, Checksum::of(&archive));
    assert_eq!(lock_text(&mut world), Some(text.clone()));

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
    assert_eq!(lock_text(&mut tampered), Some(text));
}
