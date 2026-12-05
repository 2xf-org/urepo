//! Enforces the manifest and lint-attribute rules of `AGENTS.md`:
//! - No package but `urepo-sys` depends on a crate that reaches the world on its own: the
//!   runtime, HTTP, randomness or process crates.
//! - Only the commands (`urepo-cli`, and `urepo-old-cli` of the old design) depend on `anyhow`;
//!   libraries return `thiserror` errors.
//! - The `sim` feature of `urepo-sys` is turned on only in dev-dependencies.
//! - `urepo-api`, `urepo-core`, every extension, and the old libraries carry no `#[allow]` or
//!   `#[expect]` for Clippy's `disallowed_*` seam lints or blanket suppressions, including inside
//!   `cfg_attr`.
//! - A command restricts `#[expect(clippy::disallowed_methods)]` to its stdio modules and carries
//!   no `allow`, `disallowed_types`, `disallowed_macros` or blanket suppressions.

use std::path::PathBuf;

use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, File, Meta, Path, Token};
use urepo_policies::{Dependency, Metadata, Package, Tree};

/// The packages that may reach the world on their own, or that are no part of urepo.
const SEAM_OR_TOOLING: [&str; 2] = ["urepo-sys", "urepo-policies"];

/// The commands, which are applications and may use `anyhow`.
const COMMANDS: [&str; 2] = ["urepo-cli", "urepo-old-cli"];

/// Crates that run a runtime, open connections, draw random numbers or end process groups.
const RUNTIME: [&str; 4] = ["tokio", "reqwest", "getrandom", "rustix"];

/// Source folders that may never exempt themselves from Clippy's seam lints. Every extension
/// is a folder of `crates/ext`.
const UNEXEMPT_SOURCES: [&str; 5] = [
    "crates/api/src",
    "crates/core/src",
    "crates/ext",
    "crates/old-core/src",
    "crates/old-ext/src",
];

/// The source folders of the commands, whose exemptions are limited to [`STDIO_FILES`].
const COMMAND_SOURCES: [&str; 2] = ["crates/cli/src", "crates/old-cli/src"];

/// The only command files that may write standard streams via
/// `#[expect(clippy::disallowed_methods)]`.
const STDIO_FILES: [&str; 4] = [
    "crates/cli/src/lib.rs",
    "crates/old-cli/src/lib.rs",
    "crates/old-cli/src/progress.rs",
    "crates/old-cli/src/stack.rs",
];

/// One seam-lint or blanket-lint exemption found on an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Exemption {
    kind: &'static str,
    lint: String,
}

impl Exemption {
    fn display(&self) -> String {
        format!("#[{}({})]", self.kind, self.lint)
    }

    fn is_stdio_expect(&self) -> bool {
        self.kind == "expect" && self.lint == "clippy::disallowed_methods"
    }
}

/// One line for each forbidden dependency among `packages`.
fn forbidden_dependencies(packages: &[Package]) -> Vec<String> {
    let mut found = Vec::new();
    for package in packages {
        let name = package.name.as_str();
        if !SEAM_OR_TOOLING.contains(&name) {
            for runtime in RUNTIME {
                if package.depends_on(runtime) {
                    found.push(format!("{name} depends on {runtime}"));
                }
            }
        }
        let library = !COMMANDS.contains(&name) && name != "urepo-policies";
        if library && package.depends_on("anyhow") {
            found.push(format!(
                "{} depends on anyhow (libraries use thiserror)",
                package.name
            ));
        }
        for dependency in &package.dependencies {
            let non_dev = dependency.kind.as_deref() != Some("dev");
            if dependency.name == "urepo-sys"
                && non_dev
                && dependency.features.iter().any(|feature| feature == "sim")
            {
                found.push(format!(
                    "{} enables urepo-sys/sim outside dev-dependencies",
                    package.name
                ));
            }
        }
    }
    found
}

fn path_text(path: &Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<String>>()
        .join("::")
}

/// Inspects `meta` (recursing into `cfg_attr`) and pushes any seam-lint or
/// blanket suppression onto `found`.
fn collect_from_meta(meta: &Meta, found: &mut Vec<Exemption>) {
    let Meta::List(list) = meta else {
        return;
    };
    if list.path.is_ident("cfg_attr") {
        let Ok(nested) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return;
        };
        for item in nested.iter().skip(1) {
            collect_from_meta(item, found);
        }
        return;
    }
    let kind = if list.path.is_ident("allow") {
        "allow"
    } else if list.path.is_ident("expect") {
        "expect"
    } else {
        return;
    };
    let Ok(nested) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return;
    };
    for item in nested {
        let lint = path_text(item.path());
        if matches!(
            lint.as_str(),
            "clippy::disallowed_macros"
                | "clippy::disallowed_methods"
                | "clippy::disallowed_types"
                | "clippy::all"
                | "warnings"
        ) {
            found.push(Exemption { kind, lint });
        }
    }
}

/// Collects every seam-lint or blanket-lint exemption across a parsed Rust file.
#[derive(Default)]
struct DisallowedExemptions {
    found: Vec<Exemption>,
}

impl Visit<'_> for DisallowedExemptions {
    fn visit_attribute(&mut self, attribute: &Attribute) {
        collect_from_meta(&attribute.meta, &mut self.found);
        visit::visit_attribute(self, attribute);
    }
}

/// Every seam-lint or blanket suppression found in Rust `text`.
fn disallowed_exemptions(text: &str) -> Vec<Exemption> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut visitor = DisallowedExemptions::default();
    visitor.visit_file(&file);
    visitor.found
}

/// Violations in a command's sources for one file's relative path and source text.
fn command_exemption_violations(relative: &str, text: &str) -> Vec<String> {
    let allowed_stdio = STDIO_FILES.contains(&relative);
    disallowed_exemptions(text)
        .into_iter()
        .filter(|exemption| !(allowed_stdio && exemption.is_stdio_expect()))
        .map(|exemption| format!("{relative}: {}", exemption.display()))
        .collect()
}

/// Guards the manifest seam, error-library, and `sim`-feature rules over the real workspace.
#[test]
fn workspace_manifests_follow_the_seam_and_error_rules() {
    let violations = forbidden_dependencies(&Metadata::read().packages);
    assert!(
        violations.is_empty(),
        "forbidden manifest dependencies:\n  {}",
        violations.join("\n  ")
    );
}

/// Guards that the libraries never bypass Clippy's seam lints.
#[test]
fn libraries_carry_no_disallowed_seam_exemptions() {
    let root = Metadata::read().workspace_root;
    let mut violations = Vec::new();
    for folder in UNEXEMPT_SOURCES {
        for path in Tree::files(&root.join(folder), "rs", &[]) {
            let relative = path.strip_prefix(&root).unwrap_or(&path);
            for exemption in disallowed_exemptions(&Tree::read(&path)) {
                violations.push(format!("{}: {}", relative.display(), exemption.display()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "seam lint exemptions in pure crates:\n  {}",
        violations.join("\n  ")
    );
}

/// Guards that the commands restrict seam exemptions to
/// `#[expect(clippy::disallowed_methods)]` in their listed stdio files.
#[test]
fn commands_restrict_seam_exemptions_to_stdio_files() {
    let root = Metadata::read().workspace_root;
    let mut violations = Vec::new();
    for folder in COMMAND_SOURCES {
        for path in Tree::files(&root.join(folder), "rs", &[]) {
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            violations.extend(command_exemption_violations(&relative, &Tree::read(&path)));
        }
    }
    assert!(
        violations.is_empty(),
        "disallowed seam exemptions in a command:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn forbidden_dependencies_and_non_dev_sim_are_rejected() {
    let package = |name: &str, dependency: &str, kind: Option<&str>, features: &[&str]| Package {
        name: name.to_owned(),
        manifest_path: PathBuf::from("/workspace").join(name).join("Cargo.toml"),
        dependencies: vec![Dependency {
            name: dependency.to_owned(),
            kind: kind.map(str::to_owned),
            features: features
                .iter()
                .map(|feature| (*feature).to_owned())
                .collect(),
        }],
    };
    let packages = [
        package("urepo-core", "tokio", None, &[]),
        package("urepo-deploy-wrangler", "reqwest", Some("dev"), &[]),
        package("urepo-cli", "tokio", None, &[]),
        package("urepo-core", "anyhow", None, &[]),
        package("urepo-cli", "urepo-sys", None, &["sim"]),
        package("urepo-sys", "tokio", None, &[]),
        package("urepo-cli", "anyhow", None, &[]),
        package("urepo-core", "urepo-sys", Some("dev"), &["sim"]),
    ];
    assert_eq!(
        forbidden_dependencies(&packages),
        [
            "urepo-core depends on tokio",
            "urepo-deploy-wrangler depends on reqwest",
            "urepo-cli depends on tokio",
            "urepo-core depends on anyhow (libraries use thiserror)",
            "urepo-cli enables urepo-sys/sim outside dev-dependencies",
        ]
    );
}

#[test]
fn disallowed_seam_exemptions_are_found_including_cfg_attr_and_blanket_allows() {
    let planted = "\
        #![allow(clippy::disallowed_types, reason = \"bad\")]\n\
        // #[allow(clippy::disallowed_macros)]\n\
        #[expect(clippy::disallowed_methods, reason = \"bad\")]\n\
        fn f() {}\n\
        #[cfg_attr(unix, allow(clippy::disallowed_macros))]\n\
        #[cfg_attr(all(), cfg_attr(unix, allow(warnings)))]\n\
        #[allow(clippy::all)]\n\
        fn g() {}\n\
        #[expect(clippy::too_many_arguments, reason = \"unrelated\")]\n\
        fn h() {}\n";
    let found: Vec<String> = disallowed_exemptions(planted)
        .into_iter()
        .map(|exemption| exemption.display())
        .collect();
    assert_eq!(
        found,
        [
            "#[allow(clippy::disallowed_types)]",
            "#[expect(clippy::disallowed_methods)]",
            "#[allow(clippy::disallowed_macros)]",
            "#[allow(warnings)]",
            "#[allow(clippy::all)]",
        ]
    );
}

#[test]
fn command_exemption_rule_allows_only_stdio_expects_in_listed_files() {
    let ok = "#[expect(clippy::disallowed_methods, reason = \"stdio\")]\nfn f() {}\n";
    assert!(command_exemption_violations("crates/cli/src/lib.rs", ok).is_empty());
    assert_eq!(
        command_exemption_violations("crates/cli/src/task.rs", ok),
        ["crates/cli/src/task.rs: #[expect(clippy::disallowed_methods)]"]
    );
    let bad = "#[allow(clippy::disallowed_types)]\nfn f() {}\n";
    assert_eq!(
        command_exemption_violations("crates/cli/src/lib.rs", bad),
        ["crates/cli/src/lib.rs: #[allow(clippy::disallowed_types)]"]
    );
}
