//! Enforces `crates/policies/layers.toml` over every dependency kind of every workspace package,
//! and shows by planted violations that the check rejects what it should.

use std::path::{Path, PathBuf};

use urepo_policies::{Dependency, Layers, Metadata, Package};

/// The shipped policy.
fn shipped() -> Layers {
    Layers::parse(include_str!("../layers.toml"))
}

/// A package of the workspace at `root` in `folder`, with normal dependencies on `uses` and a
/// dev-dependency on each of `dev_uses`.
fn package(root: &Path, folder: &str, name: &str, uses: &[&str], dev_uses: &[&str]) -> Package {
    let dependency = |name: &&str, kind: Option<&str>| Dependency {
        name: (*name).to_owned(),
        kind: kind.map(str::to_owned),
        features: Vec::new(),
    };
    let mut dependencies: Vec<Dependency> =
        uses.iter().map(|name| dependency(name, None)).collect();
    dependencies.extend(dev_uses.iter().map(|name| dependency(name, Some("dev"))));
    Package {
        name: name.to_owned(),
        manifest_path: root.join(folder).join("Cargo.toml"),
        dependencies,
    }
}

fn root() -> PathBuf {
    PathBuf::from("/workspace")
}

/// Guards `layers.toml` over the real workspace.
#[test]
fn every_crate_depends_only_on_the_groups_its_group_may_use() {
    let metadata = Metadata::read();
    let violations = shipped().violations(&metadata.workspace_root, &metadata.packages);
    assert!(
        violations.is_empty(),
        "layer violations:\n  {}",
        violations.join("\n  ")
    );
}

/// The shipped policy lets each crate use the crates below it.
#[test]
fn the_shipped_layers_allow_the_intended_dependencies() {
    let root = root();
    let packages = [
        package(&root, "crates/sys", "urepo-sys", &[], &[]),
        package(&root, "crates/api", "urepo-api", &["urepo-sys"], &[]),
        package(
            &root,
            "crates/core",
            "urepo-core",
            &["urepo-sys", "urepo-api"],
            &[],
        ),
        package(
            &root,
            "crates/ext/lang-python-uv",
            "urepo-lang-python-uv",
            &["urepo-sys", "urepo-api"],
            &[],
        ),
        package(
            &root,
            "crates/cli",
            "urepo-cli",
            &[
                "urepo-sys",
                "urepo-api",
                "urepo-core",
                "urepo-lang-python-uv",
            ],
            &[],
        ),
        package(
            &root,
            "crates/old-core",
            "urepo-old-core",
            &["urepo-sys"],
            &[],
        ),
        package(
            &root,
            "crates/old-ext",
            "urepo-old-ext",
            &["urepo-sys", "urepo-old-core"],
            &[],
        ),
        package(
            &root,
            "crates/old-cli",
            "urepo-old-cli",
            &["urepo-sys", "urepo-old-core", "urepo-old-ext"],
            &[],
        ),
        package(&root, "crates/policies", "urepo-policies", &[], &[]),
    ];
    assert_eq!(shipped().violations(&root, &packages), Vec::<String>::new());
}

#[test]
fn a_core_that_depends_on_an_extension_is_rejected() {
    let root = root();
    let packages = [
        package(
            &root,
            "crates/core",
            "urepo-core",
            &["urepo-forge-github"],
            &[],
        ),
        package(
            &root,
            "crates/ext/forge-github",
            "urepo-forge-github",
            &[],
            &[],
        ),
    ];
    let violations = shipped().violations(&root, &packages);
    assert_eq!(
        violations,
        ["urepo-core (core) depends on urepo-forge-github (extensions)"]
    );
}

#[test]
fn an_extension_that_depends_on_the_core_is_rejected() {
    let root = root();
    let packages = [
        package(
            &root,
            "crates/ext/deploy-wrangler",
            "urepo-deploy-wrangler",
            &["urepo-core"],
            &[],
        ),
        package(&root, "crates/core", "urepo-core", &[], &[]),
    ];
    assert_eq!(
        shipped().violations(&root, &packages),
        ["urepo-deploy-wrangler (extensions) depends on urepo-core (core)"]
    );
}

#[test]
fn an_extension_that_depends_on_another_extension_is_rejected() {
    let root = root();
    let packages = [
        package(
            &root,
            "crates/ext/deploy-wrangler",
            "urepo-deploy-wrangler",
            &["urepo-lang-js-npm"],
            &[],
        ),
        package(
            &root,
            "crates/ext/lang-js-npm",
            "urepo-lang-js-npm",
            &[],
            &[],
        ),
    ];
    assert_eq!(shipped().violations(&root, &packages).len(), 1);
}

#[test]
fn a_new_package_that_depends_on_an_old_one_is_rejected() {
    let root = root();
    let packages = [
        package(&root, "crates/core", "urepo-core", &["urepo-old-core"], &[]),
        package(&root, "crates/old-core", "urepo-old-core", &[], &[]),
    ];
    assert_eq!(shipped().violations(&root, &packages).len(), 1);
}

#[test]
fn a_sys_that_depends_on_core_is_rejected() {
    let root = root();
    let packages = [
        package(&root, "crates/sys", "urepo-sys", &["urepo-core"], &[]),
        package(&root, "crates/core", "urepo-core", &[], &[]),
    ];
    assert_eq!(shipped().violations(&root, &packages).len(), 1);
}

/// A dev-dependency is a dependency: a test of `core` may not use an extension either.
#[test]
fn a_dev_dependency_upward_is_rejected() {
    let root = root();
    let packages = [
        package(
            &root,
            "crates/core",
            "urepo-core",
            &[],
            &["urepo-lang-js-npm"],
        ),
        package(
            &root,
            "crates/ext/lang-js-npm",
            "urepo-lang-js-npm",
            &[],
            &[],
        ),
    ];
    assert_eq!(shipped().violations(&root, &packages).len(), 1);
}

#[test]
fn a_dependency_of_the_policies_on_a_crate_of_the_product_is_rejected() {
    let root = root();
    let packages = [
        package(
            &root,
            "crates/policies",
            "urepo-policies",
            &["urepo-sys"],
            &[],
        ),
        package(&root, "crates/sys", "urepo-sys", &[], &[]),
    ];
    assert_eq!(shipped().violations(&root, &packages).len(), 1);
}

#[test]
fn a_package_outside_every_group_is_rejected() {
    let root = root();
    let packages = [package(&root, "extras/stray", "urepo-stray", &[], &[])];
    let violations = shipped().violations(&root, &packages);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].starts_with("urepo-stray"), "{violations:?}");
    assert!(violations[0].ends_with("is in no group"), "{violations:?}");
}

#[test]
fn a_group_that_may_use_an_unknown_group_is_rejected() {
    let layers = Layers::parse(
        r#"
        [[group]]
        name = "core"
        paths = ["crates/core"]
        may_use = ["missing"]
        "#,
    );
    let violations = layers.violations(&root(), &[]);
    assert_eq!(violations, ["group 'core' may use unknown group 'missing'"]);
}

/// A package depends on anything outside the workspace as it likes.
#[test]
fn a_dependency_outside_the_workspace_is_not_the_policys_business() {
    let root = root();
    let packages = [package(&root, "crates/core", "urepo-core", &["serde"], &[])];
    assert!(shipped().violations(&root, &packages).is_empty());
}
