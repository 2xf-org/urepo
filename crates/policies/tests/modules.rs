//! Enforces `modules.toml` for `urepo-core`, `urepo-ext`, `urepo-cli`, and `urepo-import`: each folder
//! names only the folders of lower layers, apart from the listed exceptions, which may only shrink.

use urepo_policies::{Crate, Metadata, Modules};

/// The shipped core policy.
fn shipped() -> Modules {
    Modules::parse(include_str!("../../../crates/core/modules.toml"))
}

/// A policy of three folders, `model` < `store` < `run`, with `extra` added to its text.
fn policy(extra: &str) -> Modules {
    Modules::parse(&format!(
        r#"
        root = ["error"]

        [[module]]
        name = "model"
        layer = 0
        responsibility = "Values."
        may_use = []

        [[module]]
        name = "store"
        layer = 1
        responsibility = "Records."
        may_use = ["model"]

        [[module]]
        name = "run"
        layer = 2
        responsibility = "The scheduler."
        may_use = ["store"]
        {extra}
        "#
    ))
}

/// A crate with the three folders, whose `store/record.rs` is `record`.
fn krate(record: &str) -> Crate {
    Crate::from_texts(
        "planted",
        &[
            (
                "lib.rs",
                "mod error;\nmod model;\nmod run;\nmod store;\n\
                 pub use error::Error;\npub use model::Name;\npub use run::{Scheduler, plan};\n\
                 pub use store::Record;\n",
            ),
            (
                "error.rs",
                "use crate::run::Scheduler;\npub struct Error;\n",
            ),
            ("model/mod.rs", "mod name;\npub use name::Name;\n"),
            ("model/name.rs", "pub struct Name;\n"),
            (
                "run/mod.rs",
                "mod plan;\nmod scheduler;\npub use plan::plan;\npub use scheduler::Scheduler;\n",
            ),
            ("run/plan.rs", "pub fn plan() {}\n"),
            (
                "run/scheduler.rs",
                "use crate::store::Record;\npub struct Scheduler(Record);\n",
            ),
            ("store/mod.rs", "mod record;\npub use record::Record;\n"),
            ("store/record.rs", record),
        ],
    )
}

const CLEAN: &str = "use crate::model::Name;\nuse crate::Error;\npub struct Record(Name, Error);\n";

/// Guards the layering over `urepo-core`.
#[test]
fn core_folders_follow_their_layers() {
    let root = Metadata::read().workspace_root;
    let core = Crate::read("urepo_core", &root.join("crates/core/src"));
    let violations = shipped().violations(&core);
    assert!(
        violations.is_empty(),
        "module violations (see crates/core/modules.toml):\n  {}",
        violations.join("\n  ")
    );
}

/// Guards the layering over `urepo-ext`.
#[test]
fn ext_modules_follow_their_layers() {
    let root = Metadata::read().workspace_root;
    let ext = Crate::read("urepo_ext", &root.join("crates/ext/src"));
    let policy = Modules::parse(include_str!("../../../crates/ext/modules.toml"));
    let violations = policy.violations(&ext);
    assert!(
        violations.is_empty(),
        "module violations (see crates/ext/modules.toml):\n  {}",
        violations.join("\n  ")
    );
}

/// Guards the layering over `urepo-cli`.
#[test]
fn cli_modules_follow_their_layers() {
    let root = Metadata::read().workspace_root;
    let cli = Crate::read("urepo_cli", &root.join("crates/cli/src"));
    let policy = Modules::parse(include_str!("../../../crates/cli/modules.toml"));
    let violations = policy.violations(&cli);
    assert!(
        violations.is_empty(),
        "module violations (see crates/cli/modules.toml):\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn import_modules_follow_their_layers() {
    let root = Metadata::read().workspace_root;
    let import = Crate::read("urepo_import", &root.join("crates/import/src"));
    let policy = Modules::parse(include_str!("../../../crates/import/modules.toml"));
    let violations = policy.violations(&import);
    assert!(
        violations.is_empty(),
        "module violations (see crates/import/modules.toml):\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn downward_edges_and_the_root_are_allowed() {
    assert_eq!(policy("").violations(&krate(CLEAN)), Vec::<String>::new());
}

#[test]
fn an_upward_import_is_rejected() {
    let record = "use crate::model::Name;\nuse crate::run::Scheduler;\npub struct Record(Name);\n";
    assert_eq!(
        policy("").violations(&krate(record)),
        ["store -> run: `Scheduler` in store/record.rs"]
    );
}

/// Each way a path can be written reaches the same folder: a qualified path in code, a path
/// through the root's re-exports, `super`, an imported module, a group with `self`, a rename, a
/// glob, and a path inside a macro.
#[test]
fn every_spelling_of_a_path_is_resolved() {
    let record = "\
        use crate::run::{self as running};\n\
        use super::super::Scheduler as S;\n\
        use crate::run::*;\n\
        pub fn a() { crate::run::plan(); }\n\
        pub fn b() { running::plan(); }\n\
        pub fn c(_: S) {}\n\
        pub fn d() -> String { format!(\"{:?}\", crate::Scheduler::default()) }\n\
        pub struct Record;\n";
    let edges: Vec<(String, String)> = policy("")
        .edges(&krate(record))
        .into_iter()
        .filter(|edge| edge.file == "store/record.rs")
        .map(|edge| (edge.to, edge.item))
        .collect();
    let expected = [("run", "*"), ("run", "Scheduler"), ("run", "plan")];
    assert_eq!(
        edges,
        expected.map(|(to, item)| (to.to_owned(), item.to_owned()))
    );
}

/// A path through a folder's private sub-modules, or written from the crate's own name, names
/// the folder; the edge's item is the rest of the path.
#[test]
fn a_path_through_sub_modules_or_the_crate_name_is_resolved() {
    let record = "\
        use crate::run::queue::Plan;\n\
        pub fn a() { planted::run::plan(); }\n\
        pub struct Record(Plan);\n";
    let edges: Vec<(String, String)> = policy("")
        .edges(&krate(record))
        .into_iter()
        .filter(|edge| edge.file == "store/record.rs")
        .map(|edge| (edge.to, edge.item))
        .collect();
    let expected = [("run", "plan"), ("run", "queue::Plan")];
    assert_eq!(
        edges,
        expected.map(|(to, item)| (to.to_owned(), item.to_owned()))
    );
}

#[test]
fn comments_strings_and_doc_links_are_not_edges() {
    let record = "\
        //! Unlike [`crate::run::Scheduler`], this names nothing above it.\n\
        // crate::run::plan() would be wrong here.\n\
        use crate::model::Name;\n\
        pub const TEXT: &str = \"crate::run::plan\";\n\
        pub struct Record(Name);\n";
    assert_eq!(policy("").violations(&krate(record)), Vec::<String>::new());
}

#[test]
fn a_listed_exception_allows_its_edge() {
    let record = "use crate::model::Name;\nuse crate::run::Scheduler;\npub struct Record(Name);\n";
    let exception = r#"
        [[exception]]
        from = "store"
        to = "run"
        item = "Scheduler"
        reason = "Planted."
    "#;
    assert_eq!(
        policy(exception).violations(&krate(record)),
        Vec::<String>::new()
    );
}

#[test]
fn an_exception_that_no_longer_occurs_is_rejected() {
    let exception = r#"
        [[exception]]
        from = "store"
        to = "run"
        item = "Scheduler"
        reason = "Planted."
    "#;
    assert_eq!(
        policy(exception).violations(&krate(CLEAN)),
        ["exception store -> run `Scheduler` no longer occurs: remove it"]
    );
}

#[test]
fn an_exception_for_an_allowed_edge_is_rejected() {
    let exception = r#"
        [[exception]]
        from = "run"
        to = "store"
        item = "Record"
        reason = "Planted."
    "#;
    assert_eq!(
        policy(exception).violations(&krate(CLEAN)),
        ["exception run -> store `Record` is an edge the layers allow: remove it"]
    );
}

#[test]
fn a_folder_without_an_entry_is_rejected() {
    let planted = Crate::from_texts(
        "planted",
        &[
            ("lib.rs", "mod model;\nmod run;\nmod store;\nmod stray;\n"),
            ("model/mod.rs", "pub struct Name;\n"),
            (
                "run/mod.rs",
                "use crate::store::Record;\npub struct S(Record);\n",
            ),
            (
                "store/mod.rs",
                "use crate::model::Name;\npub struct Record(Name);\n",
            ),
            ("stray/mod.rs", ""),
        ],
    );
    assert_eq!(
        policy("").violations(&planted),
        ["folder 'stray' has no entry in modules.toml"]
    );
}

#[test]
fn an_unused_may_use_entry_and_a_missing_module_are_rejected() {
    let planted = Crate::from_texts(
        "planted",
        &[
            ("lib.rs", "mod model;\nmod store;\n"),
            ("model/mod.rs", "pub struct Name;\n"),
            ("store/mod.rs", "pub struct Record;\n"),
        ],
    );
    assert_eq!(
        policy("").violations(&planted),
        [
            "module 'run' in modules.toml does not exist in the crate: remove it",
            "module 'store' may use 'model' without naming it: remove it",
            "module 'run' may use 'store' without naming it: remove it",
        ]
    );
}

#[test]
fn may_use_names_only_known_folders_of_lower_layers() {
    let modules = Modules::parse(
        r#"
        root = []

        [[module]]
        name = "model"
        layer = 0
        responsibility = "Values."
        may_use = ["store", "missing"]

        [[module]]
        name = "store"
        layer = 0
        responsibility = "Records."
        may_use = []
        "#,
    );
    let planted = Crate::from_texts(
        "planted",
        &[
            ("lib.rs", "mod model;\nmod store;\n"),
            ("model/mod.rs", ""),
            ("store/mod.rs", ""),
        ],
    );
    assert_eq!(
        modules.violations(&planted),
        [
            "module 'model' (layer 0) may use 'store' (layer 0), which is not below it",
            "module 'model' may use unknown module 'missing'",
        ]
    );
}

/// Every exception of every shipped `modules.toml` names an edge between two known folders.
#[test]
fn shipped_exceptions_name_known_folders() {
    let files = [
        ("core", include_str!("../../../crates/core/modules.toml")),
        ("ext", include_str!("../../../crates/ext/modules.toml")),
        ("cli", include_str!("../../../crates/cli/modules.toml")),
        (
            "import",
            include_str!("../../../crates/import/modules.toml"),
        ),
    ];
    for (label, text) in files {
        let modules = Modules::parse(text);
        for exception in &modules.exception {
            for folder in [&exception.from, &exception.to] {
                assert!(
                    modules.module.iter().any(|module| &module.name == folder),
                    "{label}: {folder} is not a module"
                );
            }
            assert!(!exception.reason.is_empty(), "{label}: empty reason");
        }
    }
}
