//! Where each tool comes from: the eight tools that urepo knows, as the data
//! of `known.toml`, and each `[tool.<name>]` of the file, which adds a tool
//! or replaces a known one of the same name.
//!
//! An address is a template. It can name `{version}`, `{tag}` (the tag that
//! addresses a version of a tool), `{target}` (the name of the platform
//! in the addresses of the publisher), `{format}`, and `{platform}` (such as
//! `linux-x86_64`).

use std::collections::BTreeMap;
use std::path::{Component, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;
use urepo_api::Config;
use urepo_sys::Platform;

use crate::tool::error::ToolError;

/// The known tools, as data.
const KNOWN: &str = include_str!("known.toml");

/// Where one tool comes from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Source {
    /// The address of its archive.
    url: String,
    /// The address of the list of checksums that its publisher writes, in the
    /// form that `sha256sum` writes, when there is one.
    #[serde(default)]
    checksums: Option<String>,
    /// The address of the list of tags whose names address its versions,
    /// when a tag does.
    #[serde(default)]
    tags: Option<String>,
    /// The names of its programs, known before it is installed.
    pub programs: Vec<String>,
    /// Its build for each platform, by the name of the platform. A
    /// `[tool.<name>]` has one for each platform of its `targets`, or for
    /// each platform when it has none.
    #[serde(default)]
    platform: BTreeMap<String, Build>,
    /// Whether the lock holds only the platforms of the machines that
    /// install it: a `[tool.<name>]` with no `targets`.
    #[serde(skip)]
    each_machine: bool,
}

/// How a tool is built for one platform.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Build {
    /// The name of the platform in the addresses of the publisher.
    target: String,
    /// `tar.gz` or `zip`.
    format: String,
    /// The folders of the unpacked archive that go on `PATH`, in order. With
    /// none, the folders that hold a program of the tool go there.
    #[serde(default)]
    bin: Vec<String>,
}

/// The archive of one version of a tool for one platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    /// Its address.
    pub url: String,
    /// The address of the list of checksums that names it, when there is one.
    pub checksums: Option<String>,
    /// The folders of the unpacked archive that go on `PATH`, or `None` when
    /// the folders that hold its programs go there.
    pub bin: Option<Vec<PathBuf>>,
}

/// The names of the known tools, sorted.
#[must_use]
pub fn names() -> Vec<&'static str> {
    known().keys().map(String::as_str).collect()
}

/// The known tools, read once.
fn known() -> &'static BTreeMap<String, Source> {
    static READ: OnceLock<BTreeMap<String, Source>> = OnceLock::new();
    READ.get_or_init(|| {
        toml_edit::de::from_str(KNOWN)
            .unwrap_or_else(|error| panic!("known.toml is read by a test: {error}"))
    })
}

/// Where the tool `name` comes from: its `[tool.<name>]` in `config`, or the
/// known tool.
///
/// # Errors
///
/// [`ToolError::Unknown`] when neither has the name.
pub fn source(config: &Config, name: &str) -> Result<Source, ToolError> {
    if let Some(table) = config.sources.get(name) {
        if let Some(platform) = table
            .targets
            .keys()
            .find(|platform| platform.parse::<Platform>().is_err())
        {
            return Err(ToolError::UnknownPlatform {
                tool: name.to_owned(),
                platform: platform.clone(),
            });
        }
        let format = if table.url.ends_with(".zip") {
            "zip"
        } else {
            "tar.gz"
        };
        let programs = if table.programs.is_empty() {
            vec![name.to_owned()]
        } else {
            table.programs.clone()
        };
        return Ok(Source {
            url: table.url.clone(),
            checksums: None,
            tags: None,
            programs,
            platform: Platform::ALL
                .into_iter()
                .map(|platform| platform.to_string())
                .filter(|platform| table.targets.is_empty() || table.targets.contains_key(platform))
                .map(|platform| {
                    let build = Build {
                        target: table
                            .targets
                            .get(&platform)
                            .cloned()
                            .unwrap_or_else(|| platform.clone()),
                        format: format.to_owned(),
                        bin: Vec::new(),
                    };
                    (platform, build)
                })
                .collect(),
            each_machine: table.targets.is_empty(),
        });
    }
    known()
        .get(name)
        .cloned()
        .ok_or_else(|| ToolError::Unknown {
            tool: name.to_owned(),
        })
}

/// Whether `name` is a tool with an archive: a `[tool.<name>]` of
/// `config`, or a known tool.
#[must_use]
pub fn has(config: &Config, name: &str) -> bool {
    config.sources.contains_key(name) || known().contains_key(name)
}

/// Every program name of the known tools, sorted, one time each. These are
/// the only names of `~/.urepo/bin`.
#[must_use]
pub fn program_names() -> Vec<String> {
    let mut names: Vec<String> = known()
        .values()
        .flat_map(|source| source.programs.iter().cloned())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The known tool, as urepo ships it, that has the program `program`, and
/// that no `[tool.<name>]` of `config` replaces. `Err` with the name of the
/// known tool when `config` replaces it, and `Ok(None)` when no known tool
/// has the program.
///
/// # Errors
///
/// The name of the known tool that has `program` when `config` replaces
/// its address.
pub fn shipped_with(config: &Config, program: &str) -> Result<Option<&'static str>, String> {
    let Some((name, _)) = known()
        .iter()
        .find(|(_, source)| source.programs.iter().any(|known| known == program))
    else {
        return Ok(None);
    };
    if config.sources.contains_key(name) {
        return Err(name.clone());
    }
    Ok(Some(name.as_str()))
}

/// Whether `name` is a known tool that no `[tool.<name>]` of `config`
/// replaces, so that the names of `~/.urepo/bin` may run it.
#[must_use]
pub fn is_shipped(config: &Config, name: &str) -> bool {
    known().contains_key(name) && !config.sources.contains_key(name)
}

impl Source {
    /// The address of the list of tags whose names address the versions.
    #[must_use]
    pub fn tags(&self) -> Option<&str> {
        self.tags.as_deref()
    }

    /// Whether the lock holds only the platform of each machine that
    /// installs the tool, and not each platform that it has a build for.
    #[must_use]
    pub fn each_machine(&self) -> bool {
        self.each_machine
    }

    /// Whether the address names the platform, so that each platform has
    /// its own archive.
    #[must_use]
    pub fn by_platform(&self) -> bool {
        self.url.contains("{target}") || self.url.contains("{platform}")
    }

    /// The archive of `version` for `platform`, from the `tag` of a tool
    /// that a tag addresses, or `None` when it has no build there.
    #[must_use]
    pub fn archive(&self, version: &str, tag: Option<&str>, platform: Platform) -> Option<Archive> {
        let name = platform.to_string();
        let build = self.platform.get(&name)?;
        let fill = |template: &str| {
            template
                .replace("{version}", version)
                .replace("{tag}", tag.unwrap_or_default())
                .replace("{target}", &build.target)
                .replace("{format}", &build.format)
                .replace("{platform}", &name)
        };
        Some(Archive {
            url: fill(&self.url),
            checksums: self.checksums.as_deref().map(fill),
            bin: (!build.bin.is_empty()).then(|| {
                build
                    .bin
                    .iter()
                    .map(|folder| {
                        PathBuf::from(fill(folder))
                            .components()
                            .filter(|component| !matches!(component, Component::CurDir))
                            .collect()
                    })
                    .collect()
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use urepo_api::ToolSource;

    use super::*;

    fn platform(text: &str) -> Platform {
        text.parse().expect("a platform")
    }

    #[test]
    fn each_known_tool_has_a_build_for_each_platform_and_its_programs() {
        assert_eq!(
            names(),
            [
                "bun",
                "cargo-nextest",
                "node",
                "pnpm",
                "pulumi",
                "python",
                "railway",
                "uv"
            ]
        );
        let config = Config::default();
        for name in names() {
            let source = source(&config, name).expect("a known tool");
            assert!(!source.programs.is_empty(), "{name}");
            for platform in Platform::ALL {
                assert!(
                    source.archive("1.2.3", Some("1"), platform).is_some(),
                    "{name} on {platform}"
                );
            }
        }
    }

    #[test]
    fn each_tool_fills_its_address() {
        let config = Config::default();
        let node = source(&config, "node")
            .expect("node")
            .archive("24.18.0", None, platform("windows-x86_64"))
            .expect("a build");
        assert_eq!(
            node.url,
            "https://nodejs.org/dist/v24.18.0/node-v24.18.0-win-x64.zip"
        );
        assert_eq!(
            node.checksums.as_deref(),
            Some("https://nodejs.org/dist/v24.18.0/SHASUMS256.txt")
        );
        assert_eq!(node.bin, Some(vec![PathBuf::from("node-v24.18.0-win-x64")]));
        let python = source(&config, "python").expect("python");
        assert_eq!(
            python.tags(),
            Some(
                "https://api.github.com/repos/astral-sh/python-build-standalone/tags?per_page=100"
            )
        );
        let archive = python
            .archive("3.11.14", Some("20251010"), platform("linux-x86_64"))
            .expect("a build");
        assert_eq!(
            archive.url,
            "https://github.com/astral-sh/python-build-standalone/releases/download/20251010/\
             cpython-3.11.14+20251010-x86_64-unknown-linux-gnu-install_only.tar.gz"
        );
        let uv = source(&config, "uv")
            .expect("uv")
            .archive("0.6.0", None, platform("windows-x86_64"))
            .expect("a build");
        assert_eq!(uv.bin, Some(vec![PathBuf::new()]));
    }

    #[test]
    fn a_tool_table_adds_a_tool_or_replaces_a_known_one() {
        let mut config = Config::default();
        config.sources.insert(
            "node".to_owned(),
            ToolSource {
                url: "file:///archives/node-{version}-{platform}.zip".to_owned(),
                programs: vec!["node".to_owned(), "npm".to_owned()],
                ..ToolSource::default()
            },
        );
        config.sources.insert(
            "just".to_owned(),
            ToolSource {
                url: "https://example.com/just.tar.gz".to_owned(),
                programs: Vec::new(),
                ..ToolSource::default()
            },
        );
        let node = source(&config, "node").expect("the table");
        let archive = node
            .archive("24.18.0", None, platform("macos-aarch64"))
            .expect("a build");
        assert_eq!(
            archive.url,
            "file:///archives/node-24.18.0-macos-aarch64.zip"
        );
        assert_eq!(archive.bin, None);
        assert!(node.by_platform());
        let just = source(&config, "just").expect("the table");
        assert_eq!(just.programs, ["just"]);
        assert!(!just.by_platform());
        assert!(!program_names().contains(&"just".to_owned()));
        assert_eq!(shipped_with(&config, "npm"), Err("node".to_owned()));
        assert_eq!(shipped_with(&config, "uvx"), Ok(Some("uv")));
        assert_eq!(shipped_with(&config, "just"), Ok(None));
        assert!(!is_shipped(&config, "node") && is_shipped(&config, "uv"));
        let mut odd = config.clone();
        if let Some(table) = odd.sources.get_mut("just") {
            table
                .targets
                .insert("linux-arm64".to_owned(), "x".to_owned());
        }
        assert_eq!(
            source(&odd, "just").map(|_| ()),
            Err(ToolError::UnknownPlatform {
                tool: "just".to_owned(),
                platform: "linux-arm64".to_owned()
            })
        );
        assert_eq!(
            source(&Config::default(), "ruby").map(|_| ()),
            Err(ToolError::Unknown {
                tool: "ruby".to_owned()
            })
        );
    }
}
