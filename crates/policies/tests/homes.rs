//! Enforces `crates/policies/homes.toml`: each mechanism is written only in its home and in the
//! places listed today, and the list only shrinks.

use urepo_policies::{Crate, Homes, Metadata};

/// The crates the policy searches, by folder.
const CRATES: [(&str, &str); 4] = [
    ("crates/sys", "urepo_sys"),
    ("crates/core", "urepo_core"),
    ("crates/ext", "urepo_ext"),
    ("crates/cli", "urepo_cli"),
];

/// Guards the homes over the real crates.
#[test]
fn each_mechanism_stays_in_its_home_and_its_listed_places() {
    let root = Metadata::read().workspace_root;
    let crates: Vec<(&str, Crate)> = CRATES
        .into_iter()
        .map(|(folder, name)| (folder, Crate::read(name, &root.join(folder).join("src"))))
        .collect();
    let violations = Homes::parse(include_str!("../homes.toml")).violations(&crates);
    assert!(
        violations.is_empty(),
        "mechanisms outside their homes (see crates/policies/homes.toml):\n  {}",
        violations.join("\n  ")
    );
}

/// A policy of one mechanism found by `find`, with the `extra` lines added to it.
fn policy(find: &str, extra: &str) -> Homes {
    Homes::parse(&format!(
        "[[mechanism]]\nname = \"planted\"\nfind = {find}\ncrates = [\"crates/core\"]\n{extra}"
    ))
}

/// The crate `crates/core` with `store.rs` holding `store`, and a test module.
fn core(store: &str) -> Vec<(&'static str, Crate)> {
    let tests =
        "use std::path::Path;\nfn planted() { let _ = (\"sh\", \"UREPO_STORE_REMOTE\"); }\n";
    vec![(
        "crates/core",
        Crate::from_texts(
            "planted",
            &[
                ("lib.rs", "mod store;\n#[cfg(test)]\nmod tests;\n"),
                ("store.rs", store),
                ("tests.rs", tests),
            ],
        ),
    )]
}

#[test]
fn a_new_place_is_rejected_and_a_home_is_not() {
    let store = "pub fn f(sys: &dyn Sys) { let _ = sys.rename(a, b); Sys::rename(sys, a, b); }\n";
    assert_eq!(
        policy("{ call = \"rename\" }", "").violations(&core(store)),
        ["planted: crates/core/src/store.rs writes `rename` 2 times, and homes.toml allows 0"]
    );
    let home = "home = [\"crates/core/src/store.rs\"]\n";
    assert!(
        policy("{ call = \"rename\" }", home)
            .violations(&core(store))
            .is_empty()
    );
}

#[test]
fn a_listed_place_may_keep_its_count_but_not_grow() {
    let listed = "site = [{ file = \"crates/core/src/store.rs\", text = \"sh\", count = 1 }]\n";
    let once = "pub fn f() -> Command { Command { program: \"sh\".to_owned() } }\n";
    assert!(
        policy("{ literal = \"sh\" }", listed)
            .violations(&core(once))
            .is_empty()
    );
    let twice = "pub fn f() { let _ = (\"sh\", format!(\"{}\", \"sh\")); }\n";
    assert_eq!(
        policy("{ literal = \"sh\" }", listed).violations(&core(twice)),
        ["planted: crates/core/src/store.rs writes `sh` 2 times, and homes.toml allows 1"]
    );
}

#[test]
fn a_listed_place_that_is_gone_is_rejected() {
    let listed = "site = [{ file = \"crates/core/src/store.rs\", text = \"sh\", count = 1 }]\n";
    assert_eq!(
        policy("{ literal = \"sh\" }", listed).violations(&core("pub fn f() {}\n")),
        [
            "planted: crates/core/src/store.rs writes `sh` 0 times, and homes.toml still lists 1: lower it"
        ]
    );
}

#[test]
fn a_path_is_found_as_a_literal_and_as_joined_segments() {
    let store = "\
        const TREES: &str = \".urepo/local/trees\";\n\
        fn keys(root: &Path) -> PathBuf { root.join(\".urepo\").join(\"local\") }\n\
        fn digest(image: &str) -> String { format!(\".urepo/local/image-{image}.digest\") }\n\
        fn home(root: &Path) -> PathBuf { root.join(\".urepo\").join(\"store\") }\n\
        fn local() -> &'static str { \"local\" }\n";
    assert_eq!(
        policy("{ path = \".urepo/local\" }", "").violations(&core(store)),
        [
            "planted: crates/core/src/store.rs writes `.urepo/local` 3 times, and homes.toml allows 0"
        ]
    );
}

#[test]
fn variable_names_are_literals_of_capitals_with_a_prefix() {
    let store = "\
        fn f(sys: &dyn Sys) { let _ = (sys.variable(\"GITHUB_ACTIONS\"), \"UREPO_PORT_\"); }\n\
        fn g() -> &'static str { \"UREPO_STORE_REMOTE is not set\" }\n\
        /// Reads `AWS_REGION`.\n\
        fn h() -> &'static str { \"HOME\" }\n";
    let mut violations =
        policy("{ variable = [\"UREPO_\", \"GITHUB_\", \"AWS_\"] }", "").violations(&core(store));
    violations.sort();
    assert_eq!(
        violations,
        [
            "planted: crates/core/src/store.rs writes `GITHUB_ACTIONS` 1 times, and homes.toml allows 0",
            "planted: crates/core/src/store.rs writes `UREPO_PORT_` 1 times, and homes.toml allows 0",
        ]
    );
}

#[test]
fn test_code_is_not_searched() {
    let store = "#[cfg(test)]\nmod tests { fn f() { let _ = \"sh\"; } }\n";
    assert!(
        policy("{ literal = \"sh\" }", "")
            .violations(&core(store))
            .is_empty()
    );
}

#[test]
fn a_missing_home_or_unknown_crate_is_rejected() {
    let homes = Homes::parse(
        r#"
        [[mechanism]]
        name = "planted"
        find = { literal = "sh" }
        crates = ["crates/core", "crates/missing"]
        home = ["crates/core/src/gone.rs"]
        "#,
    );
    assert_eq!(
        homes.violations(&core("pub fn f() {}\n")),
        [
            "planted: homes.toml covers unknown crate `crates/missing`",
            "planted: home `crates/core/src/gone.rs` in homes.toml does not exist: remove it",
        ]
    );
}
