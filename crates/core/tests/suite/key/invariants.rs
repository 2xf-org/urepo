//! The keys' invariant of Table 9, over many seeds: equal declared inputs
//! give equal keys on every platform class, with the tools the lock pins in
//! play, and a change to an input file changes the key.
//!
//! `UREPO_SEEDS=1000000 cargo test --release -p urepo-core --test suite key::invariants`
//! runs the acceptance of W4.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use urepo_core::config::{Checksum, LockFile, LockedArchive};
use urepo_core::key::{InputFiles, Key, KeyDocument, KeyPlatform};
use urepo_core::model::{
    Hash, Origin, Pattern, PlatformScope, Project, StoreSettings, Supplier, Workspace,
};
use urepo_core::tool::{Catalog, Toolbox};
use urepo_sys::sim::{self, World};
use urepo_sys::{Architecture, OperatingSystem, Platform, Sys};

/// Paths a seed draws its files from: the project `app`, its nested project
/// `app/plugin`, its dependency `lib`, and an unrelated project `other`.
const PATHS: [&str; 10] = [
    "app/main.py",
    "app/src/util.py",
    "app/src/deep/data.json",
    "app/docs/guide.md",
    "app/build.log",
    "app/plugin/plugin.py",
    "lib/lib.py",
    "lib/src/core.py",
    "other/other.py",
    "README.md",
];

/// A file the root `.gitignore` ignores.
const IGNORED: &str = "app/build.log";

/// Files no input of `app` holds: ignored, nested, unrelated, or outside.
const OUTSIDE: [&str; 4] = [
    IGNORED,
    "app/plugin/plugin.py",
    "other/other.py",
    "README.md",
];

/// A small number the seed chooses, from `0` to `count - 1`.
fn choose(seed: u64, salt: u64, count: u64) -> u64 {
    let mixed =
        (seed ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 32) % count
}

/// The files of a seed's workspace, each with contents and an executable
/// bit.
fn files_of(seed: u64) -> Vec<(&'static str, String, bool)> {
    PATHS
        .iter()
        .enumerate()
        .filter(|(index, _)| *index == 0 || choose(seed, *index as u64, 4) != 0)
        .map(|(index, path)| {
            let salt = 100 + index as u64;
            let text = format!("{path} {}", choose(seed, salt, 3));
            (*path, text, choose(seed, salt + 50, 5) == 0)
        })
        .collect()
}

/// Writes `files` in the given order.
fn write(world: &mut World, files: &[(&str, String, bool)]) {
    world.files_mut().write("/work/.gitignore", "*.log\n");
    for (path, text, executable) in files {
        let path = Path::new("/work").join(path);
        world.files_mut().write(&path, text.as_str());
        world.files_mut().set_executable(&path, *executable);
    }
}

/// The tools a seed's workspace pins, each tool and version, with a lock
/// that has a different archive for each platform, listed in an order the
/// seed chooses. Some seeds pin none.
fn lock_of(seed: u64, reversed: bool) -> (BTreeMap<String, String>, LockFile) {
    let candidates = [("python", "3.13.2"), ("uv", "0.6.0"), ("node", "24.18.0")];
    let pinned: Vec<(&str, &str)> = candidates
        .into_iter()
        .enumerate()
        .filter(|(index, _)| choose(seed, 200 + *index as u64, 2) == 0)
        .map(|(_, pin)| pin)
        .collect();
    let mut archives = Vec::new();
    for (tool, version) in &pinned {
        for (number, platform) in Platform::ALL.into_iter().enumerate() {
            let digit = choose(seed, 300 + number as u64 + tool.len() as u64, 16);
            let hash: Hash = format!("b3:{}", format!("{digit:x}").repeat(64))
                .parse()
                .expect("a valid hash");
            archives.push(LockedArchive {
                tool: tool.parse().expect("a valid name"),
                version: version.parse().expect("a valid version"),
                platform,
                url: format!("https://example.test/{tool}-{platform}"),
                hash: Checksum::Blake3(hash),
            });
        }
    }
    if reversed {
        archives.reverse();
    }
    let tools = pinned
        .into_iter()
        .map(|(tool, version)| (tool.to_owned(), version.to_owned()))
        .collect();
    let lock = LockFile {
        urepo: None,
        archives,
    };
    (tools, lock)
}

/// The workspace `/work` with `tools` in its root file, and its project
/// `app`.
fn workspace(tools: &BTreeMap<String, String>) -> (Workspace, Project) {
    let tools: BTreeMap<_, _> = tools
        .iter()
        .map(|(tool, version)| {
            (
                tool.parse().expect("a valid name"),
                version.parse().expect("a valid version"),
            )
        })
        .collect();
    let workspace = Workspace {
        name: "keys".parse().expect("a valid name"),
        folder: PathBuf::from("/work"),
        urepo: "0.1.0".parse().expect("a valid version"),
        extensions: Vec::new(),
        roots: Vec::new(),
        tools,
        variables: BTreeMap::new(),
        store: StoreSettings::default(),
        environments: Vec::new(),
        contracts: BTreeMap::new(),
    };
    let project = Project {
        name: "app".parse().expect("a valid name"),
        folder: PathBuf::from("app"),
        origin: Origin::Explicit,
        depends: Vec::new(),
        requires: Vec::new(),
        tools: BTreeMap::new(),
        variables: BTreeMap::new(),
        tasks: BTreeMap::new(),
        images: BTreeMap::new(),
        stack: None,
        releases: BTreeMap::new(),
    };
    (workspace, project)
}

/// The key of `app:test` with `platform = "any"`, the tools the lock of
/// `seed` pins, and patterns the seed chooses among ones that select the same
/// files.
fn key(world: &mut World, seed: u64, patterns: &[&str], reversed: bool) -> Key {
    let (tools, lock) = lock_of(seed, reversed);
    let (workspace, project) = workspace(&tools);
    let patterns: Vec<Pattern> = patterns
        .iter()
        .map(|text| text.parse().expect("the test writes a valid value"))
        .collect();
    world
        .run(async |sys: &dyn Sys| {
            let toolbox = Toolbox::load(sys, &workspace, &lock, Catalog::bundled(), sys.platform())
                .expect("the machine has a home folder");
            let projects: Vec<PathBuf> = ["app", "app/plugin", "lib", "other"]
                .iter()
                .map(PathBuf::from)
                .collect();
            let inputs = InputFiles {
                workspace: Path::new("/work"),
                project: Path::new("app"),
                dependencies: &[PathBuf::from("lib")],
                projects: &projects,
                patterns: &patterns,
                outputs: &[],
                files: &[],
                values: &BTreeMap::new(),
            };
            KeyDocument {
                v: KeyDocument::VERSION,
                task: "app:test".parse().expect("the test writes a valid value"),
                ext: Supplier::Explicit,
                run: vec!["pytest".to_owned()],
                env: BTreeMap::new(),
                pass: BTreeMap::new(),
                secrets: BTreeSet::new(),
                tools: toolbox
                    .pins(&project, PlatformScope::Any)
                    .expect("the lock pins every tool"),
                platform: KeyPlatform::of(PlatformScope::Any, sys.platform()),
                inputs: inputs.hash(sys).expect("the fault-free world allows it"),
                after: BTreeMap::new(),
                images: BTreeMap::new(),
            }
            .key()
        })
        .finished()
        .expect("the run is not killed")
}

/// Pattern lists that select the same files of `app` and `lib`.
const SAME: [&[&str]; 3] = [
    &[".", "^"],
    &["^", "**"],
    &["main.py", "src", "docs/**", "^"],
];

#[test]
fn equal_declared_inputs_give_equal_keys_on_every_platform_class() {
    sim::check(|world| {
        let seed = world.seed();
        let files = files_of(seed);
        write(world, &files);
        let mut other = World::new(seed.wrapping_add(1));
        other.set_platform(Platform {
            operating_system: OperatingSystem::Macos,
            architecture: Architecture::Aarch64,
        });
        other.advance(Duration::from_secs(choose(seed, 1, 100_000)));
        let mut reversed = files.clone();
        reversed.reverse();
        write(&mut other, &reversed);
        let patterns = SAME[usize::try_from(choose(seed, 2, 3)).unwrap()];
        let others = SAME[usize::try_from(choose(seed, 3, 3)).unwrap()];
        assert_eq!(
            key(world, seed, patterns, /* reversed */ false),
            key(&mut other, seed, others, /* reversed */ true)
        );
    });
}

#[test]
fn a_change_to_an_input_file_changes_the_key_and_no_other_file_does() {
    sim::check(|world| {
        let seed = world.seed();
        let files = files_of(seed);
        write(world, &files);
        let before = key(world, seed, &[".", "^"], /* reversed */ false);
        let (path, text, executable) =
            &files[usize::try_from(choose(seed, 4, files.len() as u64)).unwrap()];
        let absolute = Path::new("/work").join(path);
        if choose(seed, 5, 2) == 0 {
            world.files_mut().set_executable(&absolute, !executable);
        } else {
            world.files_mut().write(&absolute, format!("{text} edited"));
        }
        let after = key(world, seed, &[".", "^"], /* reversed */ false);
        if OUTSIDE.contains(path) {
            assert_eq!(before, after, "{path} is not an input of app");
        } else {
            assert_ne!(before, after, "{path} is an input of app");
        }
    });
}
