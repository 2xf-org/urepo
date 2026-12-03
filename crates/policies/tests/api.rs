//! The public items of each library crate, and who names those of `urepo-core`, as lists
//! committed in `crates/policies/api/`. A change to an interface fails here until the list is
//! rewritten with `UREPO_BLESS=1`, so each new, changed or removed public item is a line in
//! review.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use urepo_policies::{Api, Committed, Crate, Metadata, Tree, Usage};

/// The library crates whose public items are one list: their name in Rust, their folder, and
/// the file of their list.
const LIBRARIES: [(&str, &str, &str); 3] = [
    ("urepo_sys", "crates/sys", "urepo-sys.txt"),
    ("urepo_ext", "crates/ext", "urepo-ext.txt"),
    ("urepo_import", "crates/import", "urepo-import.txt"),
];

/// The folder of the lists of `urepo-core`: one per public module, and `lib.txt` for the root,
/// so that a module's owner changes only that module's list.
const CORE: &str = "urepo-core";

fn root() -> PathBuf {
    Metadata::read().workspace_root
}

fn lists() -> PathBuf {
    root().join("crates/policies/api")
}

/// The names that the Rust files under each of `folders` take from `krate`.
fn names_in(root: &Path, folders: &[&str], krate: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for folder in folders {
        for path in Tree::files(&root.join(folder), "rs", &[]) {
            names.extend(Usage::names_in(&Tree::read(&path), krate));
        }
    }
    names
}

/// The text of each list of `api`: the lines of each public module, without the module, in the
/// file of that module, and the lines of everything else in `lib.txt`.
fn lists_by_module(api: &Api) -> BTreeMap<String, String> {
    let modules: BTreeSet<&str> = api
        .items
        .iter()
        .filter(|item| {
            item.lines
                .first()
                .is_some_and(|line| line.starts_with("mod "))
        })
        .map(|item| item.module.as_str())
        .collect();
    let mut lists: BTreeMap<String, String> = BTreeMap::new();
    for item in &api.items {
        let module = if modules.contains(item.module.as_str()) {
            item.module.clone()
        } else {
            "lib".to_owned()
        };
        let text = lists.entry(format!("{module}.txt")).or_default();
        for line in &item.lines {
            text.push_str(line);
            text.push('\n');
        }
    }
    lists
}

/// Guards each library's interface.
#[test]
fn each_library_lists_its_public_items() {
    let root = root();
    let mut differences = Vec::new();
    for (name, folder, file) in LIBRARIES {
        let api = Api::of(&Crate::read(name, &root.join(folder).join("src")));
        if let Err(difference) =
            Committed::check(&lists().join(file), &api.text(), Committed::blessing())
        {
            differences.push(difference);
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// Guards each public module of `urepo-core`, one list each. A list whose module is gone is a
/// difference too, and blessing deletes it.
#[test]
fn each_module_of_the_core_lists_its_public_items() {
    let root = root();
    let folder = lists().join(CORE);
    let api = Api::of(&Crate::read("urepo_core", &root.join("crates/core/src")));
    let expected = lists_by_module(&api);
    let mut differences = Vec::new();
    for (file, text) in &expected {
        if let Err(difference) = Committed::check(&folder.join(file), text, Committed::blessing()) {
            differences.push(difference);
        }
    }
    for path in Tree::files(&folder, "txt", &[]) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if expected.contains_key(&name) {
            continue;
        }
        if Committed::blessing() {
            Committed::remove(&path);
        } else {
            differences.push(format!(
                "{} lists a module the core no longer has: remove it with UREPO_BLESS=1",
                path.display()
            ));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// Lists who names each exported name of `urepo-core`, `urepo-ext` and `urepo-sys`: the
/// names nothing or only tests name are candidates to stop exporting.
#[test]
fn each_librarys_names_and_their_users_are_listed() {
    let root = root();
    let mut differences = Vec::new();
    let core_crate = Crate::read("urepo_core", &root.join("crates/core/src"));
    let ext_crate = Crate::read("urepo_ext", &root.join("crates/ext/src"));
    let cli_crate = Crate::read("urepo_cli", &root.join("crates/cli/src"));
    let cli_main = Tree::read(&root.join("crates/cli/src/main.rs"));
    let import_crate = Crate::read("urepo_import", &root.join("crates/import/src"));

    let core_api = Api::of(&core_crate);
    let (core_ext, core_ext_tests) = Usage::names_in_crate(&ext_crate, "urepo_core");
    let (mut core_cli, core_cli_tests) = Usage::names_in_crate(&cli_crate, "urepo_core");
    let (core_main, core_main_tests) = Usage::names_in_split(&cli_main, "urepo_core");
    core_cli.extend(core_main);
    let (core_import, core_import_tests) = Usage::names_in_crate(&import_crate, "urepo_core");
    let mut core_tests = names_in(
        &root,
        &[
            "crates/core/tests",
            "crates/ext/tests",
            "crates/cli/tests",
            "crates/import/tests",
        ],
        "urepo_core",
    );
    core_tests.extend(core_ext_tests);
    core_tests.extend(core_cli_tests);
    core_tests.extend(core_main_tests);
    core_tests.extend(core_import_tests);
    let core_usage = Usage::of(
        &core_api,
        &[
            ("ext", &core_ext),
            ("cli", &core_cli),
            ("import", &core_import),
        ],
        &core_tests,
    );
    if let Err(difference) = Committed::check(
        &lists().join("urepo-core-usage.txt"),
        &core_usage.text(),
        Committed::blessing(),
    ) {
        differences.push(difference);
    }

    let ext_api = Api::of(&ext_crate);
    let (mut ext_cli, ext_cli_tests) = Usage::names_in_crate(&cli_crate, "urepo_ext");
    let (ext_main, ext_main_tests) = Usage::names_in_split(&cli_main, "urepo_ext");
    ext_cli.extend(ext_main);
    let (ext_import, ext_import_tests) = Usage::names_in_crate(&import_crate, "urepo_ext");
    let mut ext_tests = names_in(
        &root,
        &[
            "crates/ext/tests",
            "crates/cli/tests",
            "crates/import/tests",
        ],
        "urepo_ext",
    );
    ext_tests.extend(ext_cli_tests);
    ext_tests.extend(ext_main_tests);
    ext_tests.extend(ext_import_tests);
    let ext_usage = Usage::of(
        &ext_api,
        &[("cli", &ext_cli), ("import", &ext_import)],
        &ext_tests,
    );
    if let Err(difference) = Committed::check(
        &lists().join("urepo-ext-usage.txt"),
        &ext_usage.text(),
        Committed::blessing(),
    ) {
        differences.push(difference);
    }

    let sys_api = Api::of(&Crate::read("urepo_sys", &root.join("crates/sys/src")));
    let (sys_core, sys_core_tests) = Usage::names_in_crate(&core_crate, "urepo_sys");
    let (sys_ext, sys_ext_tests) = Usage::names_in_crate(&ext_crate, "urepo_sys");
    let (mut sys_cli, sys_cli_tests) = Usage::names_in_crate(&cli_crate, "urepo_sys");
    let (sys_main, sys_main_tests) = Usage::names_in_split(&cli_main, "urepo_sys");
    sys_cli.extend(sys_main);
    let (mut sys_import, sys_import_tests) = Usage::names_in_crate(&import_crate, "urepo_sys");
    let import_main = Tree::read(&root.join("crates/import/src/main.rs"));
    let (sys_import_main, sys_import_main_tests) = Usage::names_in_split(&import_main, "urepo_sys");
    sys_import.extend(sys_import_main);
    let mut sys_tests = names_in(
        &root,
        &[
            "crates/sys/tests",
            "crates/core/tests",
            "crates/ext/tests",
            "crates/cli/tests",
            "crates/import/tests",
        ],
        "urepo_sys",
    );
    sys_tests.extend(sys_core_tests);
    sys_tests.extend(sys_ext_tests);
    sys_tests.extend(sys_cli_tests);
    sys_tests.extend(sys_main_tests);
    sys_tests.extend(sys_import_tests);
    sys_tests.extend(sys_import_main_tests);
    let sys_usage = Usage::of(
        &sys_api,
        &[
            ("core", &sys_core),
            ("ext", &sys_ext),
            ("cli", &sys_cli),
            ("import", &sys_import),
        ],
        &sys_tests,
    );
    if let Err(difference) = Committed::check(
        &lists().join("urepo-sys-usage.txt"),
        &sys_usage.text(),
        Committed::blessing(),
    ) {
        differences.push(difference);
    }

    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// Public `*View` structs that are embedded items rather than top-level command views.
const SUB_VIEWS: [&str; 1] = ["urepo_core::config::ProblemView"];

/// One line for each command view in `api` that breaks the view contract of `AGENTS.md`:
/// serializable, first field `v: u32`, and implementing `Exits`.
fn view_contract_violations(api: &Api) -> Vec<String> {
    let mut violations = Vec::new();
    for item in &api.items {
        if SUB_VIEWS.contains(&item.path.as_str()) {
            continue;
        }
        let Some(header) = item.lines.first() else {
            continue;
        };
        if !header.starts_with("struct ") || !item.path.ends_with("View") {
            continue;
        }
        if !header.contains("Serialize") {
            violations.push(format!("{}: missing Serialize derive", item.path));
        }
        let expected_v = format!("field {}.v: u32", item.path);
        if item.lines.get(1).map(String::as_str) != Some(expected_v.as_str()) {
            violations.push(format!("{}: first field must be `pub v: u32`", item.path));
        }
        let expected_exits = format!("impl Exits for {}", item.path);
        if !item.lines.iter().any(|line| line == &expected_exits) {
            violations.push(format!("{}: missing `impl Exits`", item.path));
        }
    }
    violations
}

/// Guards the view contract over every command view of `urepo-core` and `urepo-import`.
#[test]
fn every_command_view_is_serializable_with_v_first_and_implements_exits() {
    let root = root();
    let mut violations = Vec::new();
    for (name, folder) in [
        ("urepo_core", "crates/core/src"),
        ("urepo_import", "crates/import/src"),
    ] {
        let api = Api::of(&Crate::read(name, &root.join(folder)));
        violations.extend(view_contract_violations(&api));
    }
    assert!(
        violations.is_empty(),
        "command view contract violations:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn a_command_view_without_serialize_v_or_exits_is_rejected() {
    let api = Api::of(&Crate::from_texts(
        "planted",
        &[
            ("lib.rs", "pub mod run;\n"),
            (
                "run/mod.rs",
                "pub trait Exits {}\n\
                 #[derive(Serialize)]\n\
                 pub struct GoodView { pub v: u32, pub ok: bool }\n\
                 impl Exits for GoodView {}\n\
                 pub struct BadView { pub ok: bool }\n",
            ),
        ],
    ));
    assert_eq!(
        view_contract_violations(&api),
        [
            "planted::run::BadView: missing Serialize derive",
            "planted::run::BadView: first field must be `pub v: u32`",
            "planted::run::BadView: missing `impl Exits`",
        ]
    );
}

/// A crate of one folder, `store`, whose `record.rs` is `record`.
fn planted(record: &str) -> Api {
    Api::of(&Crate::from_texts(
        "planted",
        &[
            (
                "lib.rs",
                "mod store;\npub use store::{Record, State, open};\n",
            ),
            (
                "store/mod.rs",
                "mod record;\npub use record::{Record, State, open};\n",
            ),
            ("store/record.rs", record),
        ],
    ))
}

const RECORD: &str = r#"
use serde::Serialize;

/// A record.
#[derive(Debug, Serialize)]
pub struct Record {
    pub v: u32,
    #[serde(rename = "dry_run")]
    pub dry: bool,
    hidden: u8,
}

impl Record {
    pub fn new(v: u32) -> Self { Self { v, dry: false, hidden: 0 } }
    pub(crate) fn private(&self) {}
}

impl Default for Record {
    fn default() -> Self { Self::new(1) }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State { Fresh, Stale { since: u64 }, Gone(String) }

pub async fn open(path: &Path, mode: State) -> Result<Record, Error> { todo!() }

pub(crate) fn internal() {}
"#;

#[test]
fn a_public_item_shows_with_its_fields_variants_methods_and_serde_attributes() {
    let text = planted(RECORD).text();
    assert_eq!(
        text,
        "[store] struct planted::Record (private fields) #[derive(Debug, Serialize)]\n\
         [store] field planted::Record.v: u32\n\
         [store] field planted::Record.dry: bool #[serde(rename = \"dry_run\")]\n\
         [store] fn planted::Record::new(v: u32) -> Self\n\
         [store] impl Default for planted::Record\n\
         [store] enum planted::State #[derive(Serialize)] #[serde(rename_all = \"snake_case\")]\n\
         [store] variant planted::State::Fresh\n\
         [store] variant planted::State::Stale { since: u64 }\n\
         [store] variant planted::State::Gone(String)\n\
         [store] async fn planted::open(path: &Path, mode: State) -> Result<Record, Error>\n"
    );
}

#[test]
fn a_changed_signature_or_field_changes_the_list() {
    let before = planted(RECORD).text();
    for changed in [
        RECORD.replace("pub v: u32", "pub v: u64"),
        RECORD.replace("rename = \"dry_run\"", "rename = \"dry-run\""),
        RECORD.replace("mode: State", "mode: &State"),
        RECORD.replace("Stale { since: u64 }", "Stale"),
        RECORD.replace("pub(crate) fn private", "pub fn private"),
    ] {
        assert_ne!(planted(&changed).text(), before, "{changed}");
    }
}

#[test]
fn a_difference_from_the_committed_list_is_reported_and_blessing_writes_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("list.txt");
    let error = Committed::check(&path, "a\nb\n", false).unwrap_err();
    assert!(error.contains("first at line 1"), "{error}");
    Committed::check(&path, "a\nb\n", true).unwrap();
    Committed::check(&path, "a\nb\n", false).unwrap();
    let error = Committed::check(&path, "a\nc\n", false).unwrap_err();
    assert!(error.contains("first at line 2"), "{error}");
    assert!(error.contains("UREPO_BLESS=1"), "{error}");
}

#[test]
fn usage_sorts_each_name_by_its_users() {
    let api = planted(RECORD);
    let names = |list: &[&str]| -> BTreeSet<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    };
    let ext = names(&["Record"]);
    let cli = names(&["Record", "open"]);
    let tests = names(&["State"]);
    let usage = Usage::of(&api, &[("ext", &ext), ("cli", &cli)], &tests);
    assert_eq!(
        usage.text(),
        "store Record: ext cli\nstore State: tests\nstore open: cli\n# 3 names: cli 1, ext cli 1, tests 1\n"
    );
}

#[test]
fn names_are_found_in_imports_paths_and_macros() {
    let text = "\
        use urepo_core::{Graph, store::Disk};\n\
        use urepo_core::release;\n\
        use other::Thing;\n\
        fn f() { let _ = urepo_core::open(); println!(\"{}\", urepo_core::State::Fresh); }\n\
        fn g() { release::plan(); }\n\
        mod tests { use urepo_core::ci; fn h() { ci::jobs(); } }\n\
        // urepo_core::Comment\n";
    let found: Vec<String> = Usage::names_in(text, "urepo_core").into_iter().collect();
    assert_eq!(
        found,
        [
            "Graph",
            "State",
            "ci",
            "ci::jobs",
            "open",
            "release",
            "release::plan",
            "store",
            "store::Disk"
        ]
    );
}

/// A name in a public module is listed as `module::Name`, and the module itself is not a row.
#[test]
fn usage_lists_the_names_of_public_modules() {
    let api = Api::of(&Crate::from_texts(
        "planted",
        &[
            ("lib.rs", "pub mod store;\npub use store::Error;\n"),
            (
                "store/mod.rs",
                "mod record;\npub use record::{Error, Record, open};\n",
            ),
            (
                "store/record.rs",
                "pub struct Record;\npub struct Error;\npub fn open() {}\n",
            ),
        ],
    ));
    let names = |list: &[&str]| -> BTreeSet<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    };
    let ext = names(&["store::Record"]);
    let cli = names(&["Error", "store::open"]);
    let tests = names(&[]);
    let usage = Usage::of(&api, &[("ext", &ext), ("cli", &cli)], &tests);
    assert_eq!(
        usage.text(),
        "store Error: cli\nstore store::Error: nothing\nstore store::Record: ext\nstore store::open: cli\n\
         # 4 names: cli 2, ext 1, nothing 1\n"
    );
}

#[test]
fn cfg_test_and_test_only_files_count_under_tests() {
    let krate = Crate::from_texts(
        "consumer",
        &[
            (
                "lib.rs",
                "use urepo_core::Graph;\n\
                 #[cfg(test)]\n\
                 mod fixture;\n\
                 #[cfg(test)]\n\
                 mod tests {\n\
                     use urepo_core::store::Disk;\n\
                     fn check(_: Disk) {}\n\
                 }\n\
                 pub fn prod(_: Graph) {}\n",
            ),
            (
                "fixture.rs",
                "use urepo_core::release::ReleaseStatusRow;\n\
                 pub fn row(_: ReleaseStatusRow) {}\n",
            ),
        ],
    );
    let (prod, tests) = Usage::names_in_crate(&krate, "urepo_core");
    assert!(prod.contains("Graph"));
    assert!(!prod.contains("store::Disk"));
    assert!(!prod.contains("release::ReleaseStatusRow"));
    assert!(tests.contains("store::Disk"));
    assert!(tests.contains("release::ReleaseStatusRow"));
}
