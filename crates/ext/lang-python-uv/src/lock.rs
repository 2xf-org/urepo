//! The parts of a `uv.lock` that the extension reads, and the locked packages
//! that a project uses.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::pyproject;

/// The lockfile of a workspace.
pub(crate) const LOCKFILE: &str = "uv.lock";

/// The versions of `uv.lock` that the extension reads.
const VERSIONS: [u32; 1] = [1];

/// The kinds of `source` that name a folder of the repository.
const LOCAL: [&str; 3] = ["editable", "virtual", "directory"];

/// A `uv.lock`.
#[derive(Debug, Deserialize)]
pub(crate) struct Lock {
    /// `version`.
    version: u32,
    /// Each `[[package]]`.
    #[serde(default, rename = "package")]
    packages: Vec<Package>,
}

/// One `[[package]]`.
#[derive(Debug, Deserialize)]
struct Package {
    name: String,
    #[serde(default)]
    version: Option<String>,
    /// A table such as `{ registry = "https://pypi.org/simple" }` or
    /// `{ editable = "packages/api" }`.
    #[serde(default)]
    source: BTreeMap<String, String>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    /// `[package.optional-dependencies]`, by extra.
    #[serde(default, rename = "optional-dependencies")]
    optional_dependencies: BTreeMap<String, Vec<Dependency>>,
    /// `[package.dev-dependencies]`, by group.
    #[serde(default, rename = "dev-dependencies")]
    dev_dependencies: BTreeMap<String, Vec<Dependency>>,
    #[serde(default)]
    sdist: Option<Artifact>,
    #[serde(default)]
    wheels: Vec<Artifact>,
}

/// An edge of a package. `version` and `source` are there only when the
/// name alone is not enough.
#[derive(Debug, Deserialize)]
struct Dependency {
    name: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    source: Option<BTreeMap<String, String>>,
}

/// An sdist or a wheel.
#[derive(Debug, Deserialize)]
struct Artifact {
    #[serde(default)]
    hash: Option<String>,
}

impl Lock {
    /// The lock in `text`, or `None` when it is not a `uv.lock` of a version
    /// that the extension reads.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let lock: Self = toml_edit::de::from_str(text).ok()?;
        VERSIONS.contains(&lock.version).then_some(lock)
    }

    /// The locked packages that the project `name` uses: the packages that
    /// its own entry reaches through every kind of edge, and those that each
    /// of `root` reaches, from outside the repository. `root` names what the
    /// root of the workspace requires, such as its group `dev`, which every
    /// member reaches.
    ///
    /// `None` when the lock cannot tell: the project has no entry, or an
    /// edge names no package of the lock.
    pub(crate) fn used(&self, name: &str, root: &[String]) -> Option<Used<'_>> {
        let own: Vec<usize> = self
            .named(name)
            .filter(|index| self.packages[*index].is_local())
            .collect();
        if own.is_empty() {
            return None;
        }
        let mut next = own;
        for name in root {
            let found: Vec<usize> = self.named(name).collect();
            if found.is_empty() {
                return None;
            }
            next.extend(found);
        }
        let mut reached = BTreeSet::new();
        while let Some(index) = next.pop() {
            if !reached.insert(index) {
                continue;
            }
            for dependency in self.packages[index].edges() {
                let found: Vec<usize> = self
                    .named(&dependency.name)
                    .filter(|candidate| dependency.matches(&self.packages[*candidate]))
                    .collect();
                if found.is_empty() {
                    return None;
                }
                next.extend(found);
            }
        }
        Some(Used {
            packages: reached
                .into_iter()
                .map(|index| &self.packages[index])
                .filter(|package| !package.is_local())
                .collect(),
        })
    }

    /// Whether any package of the lock has the name `name`.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.named(name).next().is_some()
    }

    /// The index of each package with the name `name`, as Python compares
    /// names.
    fn named(&self, name: &str) -> impl Iterator<Item = usize> {
        let name = pyproject::normalized(name);
        self.packages
            .iter()
            .enumerate()
            .filter(move |(_, package)| pyproject::normalized(&package.name) == name)
            .map(|(index, _)| index)
    }
}

impl Package {
    fn is_local(&self) -> bool {
        LOCAL.iter().any(|kind| self.source.contains_key(*kind))
    }

    fn edges(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies
            .iter()
            .chain(self.optional_dependencies.values().flatten())
            .chain(self.dev_dependencies.values().flatten())
    }

    /// One line that changes when the package, its version, its source, or
    /// one of its files changes.
    fn line(&self) -> String {
        let source: Vec<String> = self
            .source
            .iter()
            .map(|(kind, place)| format!("{kind}={place}"))
            .collect();
        let hashes: Vec<&str> = self
            .sdist
            .iter()
            .chain(&self.wheels)
            .filter_map(|artifact| artifact.hash.as_deref())
            .collect();
        format!(
            "{} {} {} {}",
            pyproject::normalized(&self.name),
            self.version.as_deref().unwrap_or(""),
            source.join(","),
            hashes.join(",")
        )
    }
}

impl Dependency {
    fn matches(&self, package: &Package) -> bool {
        self.version
            .as_ref()
            .is_none_or(|version| package.version.as_ref() == Some(version))
            && self
                .source
                .as_ref()
                .is_none_or(|source| &package.source == source)
    }
}

/// The locked packages from outside the repository that a project uses.
pub(crate) struct Used<'a> {
    packages: Vec<&'a Package>,
}

impl Used<'_> {
    /// What stands for the packages: it changes when one of them changes,
    /// comes, or goes.
    pub(crate) fn fingerprint(&self) -> String {
        let lines: BTreeSet<String> = self.packages.iter().map(|package| package.line()).collect();
        let mut hasher = blake3::Hasher::new();
        for line in lines {
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        }
        hasher.finalize().to_hex().to_string()
    }

    /// Whether one of the packages has the name `name`.
    pub(crate) fn has(&self, name: &str) -> bool {
        let name = pyproject::normalized(name);
        self.packages
            .iter()
            .any(|package| pyproject::normalized(&package.name) == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A workspace with the members `api` and `models`, and a root group
    /// `dev` with `pytest`.
    const LOCK: &str = r#"version = 1
revision = 3

[manifest]
members = ["api", "models"]

[[package]]
name = "api"
version = "0.1.0"
source = { editable = "packages/api" }
dependencies = [{ name = "models" }, { name = "httpx" }]

[package.optional-dependencies]
fast = [{ name = "uvloop" }]

[[package]]
name = "models"
version = "0.1.0"
source = { editable = "packages/models" }
dependencies = [{ name = "pydantic" }]

[package.dev-dependencies]
test = [{ name = "hypothesis" }]

[[package]]
name = "httpx"
version = "0.28.1"
source = { registry = "https://pypi.org/simple" }
sdist = { url = "https://x/httpx.tar.gz", hash = "sha256:1" }
wheels = [{ url = "https://x/httpx.whl", hash = "sha256:2" }]

[[package]]
name = "uvloop"
version = "0.21.0"
source = { registry = "https://pypi.org/simple" }
wheels = [{ url = "https://x/uvloop.whl", hash = "sha256:3" }]

[[package]]
name = "pydantic"
version = "2.11.0"
source = { registry = "https://pypi.org/simple" }
wheels = [{ url = "https://x/pydantic.whl", hash = "sha256:4" }]

[[package]]
name = "hypothesis"
version = "6.1.0"
source = { registry = "https://pypi.org/simple" }
wheels = [{ url = "https://x/hypothesis.whl", hash = "sha256:5" }]

[[package]]
name = "pytest"
version = "8.4.0"
source = { registry = "https://pypi.org/simple" }
wheels = [{ url = "https://x/pytest.whl", hash = "sha256:6" }]
"#;

    fn names(lock: &Lock, name: &str, root: &[&str]) -> Option<Vec<String>> {
        let root: Vec<String> = root.iter().map(|name| (*name).to_owned()).collect();
        let used = lock.used(name, &root)?;
        let mut names: Vec<String> = used.packages.iter().map(|p| p.name.clone()).collect();
        names.sort();
        Some(names)
    }

    fn fingerprint(text: &str, name: &str) -> Option<String> {
        Some(
            Lock::parse(text)?
                .used(name, &["pytest".to_owned()])?
                .fingerprint(),
        )
    }

    #[test]
    fn a_project_uses_what_every_kind_of_edge_and_the_root_reach() {
        let lock = Lock::parse(LOCK).unwrap();
        assert_eq!(
            names(&lock, "api", &["pytest"]).unwrap(),
            ["httpx", "hypothesis", "pydantic", "pytest", "uvloop"]
        );
        assert_eq!(
            names(&lock, "models", &[]).unwrap(),
            ["hypothesis", "pydantic"]
        );
    }

    #[test]
    fn a_bump_changes_only_the_projects_that_use_the_package() {
        let bumped = LOCK.replace("sha256:1", "sha256:9");
        assert_ne!(fingerprint(LOCK, "api"), fingerprint(&bumped, "api"));
        assert_eq!(fingerprint(LOCK, "models"), fingerprint(&bumped, "models"));
    }

    #[test]
    fn a_bump_of_a_package_of_the_root_changes_every_member() {
        let bumped = LOCK.replace("8.4.0", "8.4.1");
        assert_ne!(fingerprint(LOCK, "api"), fingerprint(&bumped, "api"));
        assert_ne!(fingerprint(LOCK, "models"), fingerprint(&bumped, "models"));
    }

    #[test]
    fn the_lock_cannot_tell_for_a_missing_entry_or_an_edge_to_nothing() {
        let lock = Lock::parse(LOCK).unwrap();
        assert!(lock.used("web", &[]).is_none(), "no entry");
        assert!(lock.used("httpx", &[]).is_none(), "not a project");
        assert!(lock.used("api", &["ruff".to_owned()]).is_none());
        let broken = Lock::parse(&LOCK.replace("{ name = \"httpx\" }", "{ name = \"gone\" }"));
        assert!(
            broken.unwrap().used("api", &[]).is_none(),
            "edge to nothing"
        );
    }

    #[test]
    fn an_edge_with_a_version_takes_only_that_version() {
        let text = format!(
            "{LOCK}\n[[package]]\nname = \"httpx\"\nversion = \"0.27.0\"\nsource = {{ registry = \"https://pypi.org/simple\" }}\n"
        );
        let lock = Lock::parse(&text).unwrap();
        let both = lock.used("api", &[]).unwrap();
        assert_eq!(
            both.packages.iter().filter(|p| p.name == "httpx").count(),
            2
        );
        let pinned = text.replace(
            "{ name = \"httpx\" }",
            "{ name = \"httpx\", version = \"0.27.0\" }",
        );
        let lock = Lock::parse(&pinned).unwrap();
        let one = lock.used("api", &[]).unwrap();
        let httpx: Vec<_> = one.packages.iter().filter(|p| p.name == "httpx").collect();
        assert_eq!(httpx.len(), 1);
        assert_eq!(httpx[0].version.as_deref(), Some("0.27.0"));
    }

    #[test]
    fn a_lock_of_an_unknown_version_or_form_is_not_read() {
        assert!(Lock::parse(&LOCK.replace("version = 1\n", "version = 2\n")).is_none());
        assert!(Lock::parse("[[package]\n").is_none());
        assert!(Lock::parse("").is_none());
    }

    /// A small random number source from the seed of a world.
    struct Draw(u64);

    impl Draw {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % bound as u64).unwrap()
        }
    }

    /// The lock of `edges`, where package `i` is the member `m{i}` below
    /// `members` and the package `p{i}` from the index above it. `hash` gives
    /// the hash of each package from the index.
    fn written(members: usize, edges: &[Vec<usize>], hash: impl Fn(usize) -> String) -> String {
        let mut text = String::from("version = 1\n");
        for (index, targets) in edges.iter().enumerate() {
            let name = |index: usize| {
                if index < members {
                    format!("m{index}")
                } else {
                    format!("p{index}")
                }
            };
            let source = if index < members {
                format!("{{ editable = \"m{index}\" }}")
            } else {
                "{ registry = \"https://pypi.org/simple\" }".to_owned()
            };
            let dependencies: Vec<String> = targets
                .iter()
                .map(|target| format!("{{ name = \"{}\" }}", name(*target)))
                .collect();
            text.push_str(&format!(
                "\n[[package]]\nname = \"{}\"\nversion = \"1.0\"\nsource = {source}\ndependencies = [{}]\n",
                name(index),
                dependencies.join(", ")
            ));
            if index >= members {
                text.push_str(&format!(
                    "wheels = [{{ url = \"https://x\", hash = \"{}\" }}]\n",
                    hash(index)
                ));
            }
        }
        text
    }

    #[test]
    fn a_fingerprint_changes_exactly_when_the_project_reaches_the_bumped_package() {
        urepo_sys::sim::check(|world| {
            let mut draw = Draw(world.seed().wrapping_mul(2_654_435_761).wrapping_add(1));
            let members = 1 + draw.below(4);
            let count = members + 1 + draw.below(10);
            let edges: Vec<Vec<usize>> = (0..count)
                .map(|_| (0..draw.below(4)).map(|_| draw.below(count)).collect())
                .collect();
            let root: Vec<usize> = (0..draw.below(3))
                .map(|_| members + draw.below(count - members))
                .collect();
            let root_names: Vec<String> = root.iter().map(|index| format!("p{index}")).collect();
            let bumped = members + draw.below(count - members);
            let before = written(members, &edges, |_| "sha256:a".to_owned());
            let after = written(members, &edges, |index| {
                if index == bumped {
                    "sha256:b".to_owned()
                } else {
                    "sha256:a".to_owned()
                }
            });
            let before = Lock::parse(&before).unwrap();
            let after = Lock::parse(&after).unwrap();
            for member in 0..members {
                let mut reached = BTreeSet::new();
                let mut next: Vec<usize> = root.clone();
                next.push(member);
                while let Some(index) = next.pop() {
                    if reached.insert(index) {
                        next.extend(&edges[index]);
                    }
                }
                let name = format!("m{member}");
                let old = before.used(&name, &root_names).unwrap().fingerprint();
                let new = after.used(&name, &root_names).unwrap().fingerprint();
                assert_eq!(
                    old != new,
                    reached.contains(&bumped),
                    "seed {}: m{member} and p{bumped}",
                    world.seed()
                );
            }
        });
    }
}
