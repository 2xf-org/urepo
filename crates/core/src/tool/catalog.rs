//! The catalog that ships with urepo: where each tool's archives are and
//! what is inside them.
//!
//! The catalog is data, `catalog.toml`, compiled into the crate. A tool has an
//! address template over its version and platform, and a platform has the
//! archive format and the folders of the unpacked archive that go on the
//! `PATH`. Python's standalone builds are addressed by a release tag as well
//! as a version, so Python lists the versions it knows with their tags, and
//! asking for another version is [`ToolError::UnknownVersion`]. The other
//! tools accept any version, and the address decides whether it exists.
//!
//! A workspace's catalog is the bundled one with each tool file of
//! `.urepo/tools` added, which replaces a bundled tool of the same name.

use std::collections::BTreeMap;
use std::path::{Component, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;
use urepo_sys::Platform;

use crate::config::ToolFile;
use crate::model::{ArchiveFormat, ToolName, Version};
use crate::tool::tool_error::ToolError;

const BUNDLED: &str = include_str!("catalog.toml");

/// The tools urepo can install.
#[derive(Clone, Debug, Deserialize)]
pub struct Catalog(BTreeMap<String, CatalogTool>);

/// One tool of the catalog.
#[derive(Clone, Debug, Deserialize)]
struct CatalogTool {
    url: String,
    #[serde(default)]
    tags: BTreeMap<String, String>,
    platform: BTreeMap<String, CatalogPlatform>,
}

/// How one tool is built for one platform.
#[derive(Clone, Debug, Deserialize)]
struct CatalogPlatform {
    target: String,
    format: ArchiveFormat,
    bin: Vec<String>,
}

/// Where the archive of one version of a tool is for one platform, and what
/// is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The address of the archive.
    pub url: String,
    /// How the archive is packed.
    pub format: ArchiveFormat,
    /// The folders of the unpacked archive that go on the `PATH`, in order,
    /// relative to the folder the archive is unpacked into.
    pub bin: Vec<PathBuf>,
}

impl Catalog {
    /// The catalog that ships with this version of urepo, parsed once.
    ///
    /// # Panics
    ///
    /// Never for a released crate: a test parses the bundled file.
    #[must_use]
    pub fn bundled() -> &'static Self {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            toml_edit::de::from_str(BUNDLED).expect("the bundled catalog is valid, a test reads it")
        })
    }

    /// The bundled catalog with each of `local`, the workspace's tool files,
    /// in place of a bundled tool of the same name.
    #[must_use]
    pub fn with_local(local: &[ToolFile]) -> Self {
        let mut catalog = Self::bundled().clone();
        for file in local {
            let platforms = file
                .platforms
                .iter()
                .map(|(platform, build)| {
                    (
                        platform.clone(),
                        CatalogPlatform {
                            target: build.target.clone(),
                            format: build.format,
                            bin: build.bin.clone(),
                        },
                    )
                })
                .collect();
            catalog.0.insert(
                file.name.to_string(),
                CatalogTool {
                    url: file.url.clone(),
                    tags: file.tags.clone(),
                    platform: platforms,
                },
            );
        }
        catalog
    }

    /// The tools the catalog has, sorted.
    #[must_use]
    pub fn tools(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// The archive of `version` of `tool` on `platform`.
    ///
    /// # Errors
    ///
    /// When the catalog has no such tool, does not know a version of a tool
    /// that needs a release tag, or has no archive for the platform.
    pub fn source(
        &self,
        tool: &ToolName,
        version: &Version,
        platform: Platform,
    ) -> Result<Source, ToolError> {
        let entry = self
            .0
            .get(tool.as_str())
            .ok_or_else(|| ToolError::UnknownTool {
                tool: tool.clone(),
                known: self.tools(),
            })?;
        let build = entry.platform.get(&platform.to_string()).ok_or_else(|| {
            ToolError::UnsupportedPlatform {
                tool: tool.clone(),
                version: version.clone(),
                platform: platform.to_string(),
            }
        })?;
        let tag = if entry.tags.is_empty() {
            ""
        } else {
            entry
                .tags
                .get(version.as_str())
                .ok_or_else(|| ToolError::UnknownVersion {
                    tool: tool.clone(),
                    version: version.clone(),
                    known: entry.tags.keys().cloned().collect(),
                })?
        };
        let fill = |template: &str| {
            template
                .replace("{version}", version.as_str())
                .replace("{tag}", tag)
                .replace("{target}", &build.target)
                .replace("{format}", build.format.extension())
        };
        Ok(Source {
            url: fill(&entry.url),
            format: build.format,
            bin: build
                .bin
                .iter()
                .map(|folder| folder_of(&fill(folder)))
                .collect(),
        })
    }

    /// The archive of `version` of `tool` on each platform the tool has one
    /// for, in the order of [`Platform::ALL`].
    ///
    /// # Errors
    ///
    /// When the catalog has no such tool, or does not know a version of a
    /// tool that needs a release tag.
    pub(crate) fn sources(
        &self,
        tool: &ToolName,
        version: &Version,
    ) -> Result<Vec<(Platform, Source)>, ToolError> {
        let mut sources = Vec::new();
        for platform in Platform::ALL {
            match self.source(tool, version, platform) {
                Ok(source) => sources.push((platform, source)),
                Err(ToolError::UnsupportedPlatform { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(sources)
    }
}

/// A relative folder with its `.` components dropped.
fn folder_of(text: &str) -> PathBuf {
    PathBuf::from(text)
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(text: &str) -> ToolName {
        text.parse().expect("a valid tool name")
    }

    fn version(text: &str) -> Version {
        text.parse().expect("a valid version")
    }

    fn platform(text: &str) -> Platform {
        text.parse().expect("a valid platform")
    }

    #[test]
    fn every_tool_has_an_archive_for_every_platform_urepo_runs_on() {
        let catalog = Catalog::bundled();
        assert_eq!(
            catalog.tools(),
            ["bun", "node", "pnpm", "pulumi", "python", "railway", "uv"]
        );
        for platform in Platform::ALL {
            for name in catalog.tools() {
                let version = if name == "python" { "3.13.2" } else { "1.2.3" };
                let source = catalog.source(&tool(&name), &self::version(version), platform);
                assert!(source.is_ok(), "{name} on {platform}: {source:?}");
            }
        }
    }

    #[test]
    fn python_is_addressed_by_its_release_tag() {
        let source = Catalog::bundled()
            .source(
                &tool("python"),
                &version("3.11.14"),
                platform("linux-x86_64"),
            )
            .expect("the catalog knows 3.11.14");
        assert_eq!(
            source.url,
            "https://github.com/astral-sh/python-build-standalone/releases/download/20251010/\
             cpython-3.11.14+20251010-x86_64-unknown-linux-gnu-install_only.tar.gz"
        );
        assert_eq!(source.bin, [PathBuf::from("python/bin")]);
    }

    #[test]
    fn a_python_version_the_catalog_does_not_know_names_the_tool_and_the_versions_it_has() {
        let error = Catalog::bundled()
            .source(
                &tool("python"),
                &version("3.99.0"),
                platform("linux-x86_64"),
            )
            .expect_err("3.99.0 is not in the catalog");
        let message = error.to_string();
        assert!(
            message.starts_with("the catalog has no python 3.99.0; it has "),
            "{message}"
        );
        assert!(
            message.contains("3.13.2") && message.contains("3.9.24"),
            "{message}"
        );
    }

    #[test]
    fn a_tool_the_catalog_does_not_have_names_the_tools_it_has() {
        let error = Catalog::bundled()
            .source(&tool("ruby"), &version("3.4.0"), platform("linux-x86_64"))
            .expect_err("ruby is not in the catalog");
        assert_eq!(
            error.to_string(),
            "the catalog has no tool `ruby`; it has bun, node, pnpm, pulumi, python, railway and uv"
        );
    }

    #[test]
    fn node_uv_bun_and_pnpm_accept_any_version_and_fill_the_address() {
        let catalog = Catalog::bundled();
        let node = catalog
            .source(
                &tool("node"),
                &version("24.18.0"),
                platform("windows-x86_64"),
            )
            .expect("node accepts any version");
        assert_eq!(
            node.url,
            "https://nodejs.org/dist/v24.18.0/node-v24.18.0-win-x64.zip"
        );
        assert_eq!(node.bin, [PathBuf::from("node-v24.18.0-win-x64")]);
        let uv = catalog
            .source(&tool("uv"), &version("0.6.0"), platform("macos-aarch64"))
            .expect("uv accepts any version");
        assert_eq!(
            uv.url,
            "https://github.com/astral-sh/uv/releases/download/0.6.0/uv-aarch64-apple-darwin.tar.gz"
        );
        let bun = catalog
            .source(&tool("bun"), &version("1.4.5"), platform("linux-x86_64"))
            .expect("bun accepts any version");
        assert_eq!(
            bun.url,
            "https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/bun-linux-x64.zip"
        );
        assert_eq!(bun.bin, [PathBuf::from("bun-linux-x64")]);
        let pnpm = catalog
            .source(
                &tool("pnpm"),
                &version("12.25.1"),
                platform("macos-aarch64"),
            )
            .expect("pnpm accepts any version");
        assert_eq!(
            pnpm.url,
            "https://github.com/pnpm/pnpm/releases/download/v12.25.1/pnpm-darwin-arm64.tar.gz"
        );
        assert_eq!(pnpm.bin, [PathBuf::new()]);
    }

    #[test]
    fn a_folder_written_as_a_dot_is_the_root_of_the_archive() {
        let uv = Catalog::bundled()
            .source(&tool("uv"), &version("0.6.0"), platform("windows-x86_64"))
            .expect("uv has a windows archive");
        assert_eq!(uv.bin, [PathBuf::new()]);
    }
}
