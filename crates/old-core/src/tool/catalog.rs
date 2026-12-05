//! The catalog that ships with urepo: where each tool's archives are and
//! what is inside them.
//!
//! The catalog is data, `catalog.toml`, compiled into the crate. A tool has an
//! address template over its version and platform, the address of the
//! checksum file its vendor publishes when there is one, and for each
//! platform the archive format and the folders of the unpacked archive that
//! go on the `PATH`. A tool addressed by a release tag as well as a version,
//! such as Python's standalone builds, names the GitHub repository whose tags
//! `urepo tool lock` searches for the version.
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
    checksums: Option<String>,
    tags: Option<String>,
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
    /// The address of the vendor's checksum file that lists the archive, in
    /// the form `sha256sum` writes, when the vendor publishes one.
    pub checksums: Option<String>,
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
                    checksums: file.checksums.clone(),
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

    /// The GitHub repository, such as `astral-sh/python-build-standalone`,
    /// whose release tags address `tool`, when its addresses name a tag.
    #[must_use]
    pub fn tags(&self, tool: &ToolName) -> Option<&str> {
        self.0.get(tool.as_str())?.tags.as_deref()
    }

    /// The archive of `version` of `tool` on `platform`, from the release
    /// `tag` for a tool addressed by one.
    ///
    /// # Errors
    ///
    /// When the catalog has no such tool or no archive for the platform.
    pub fn source(
        &self,
        tool: &ToolName,
        version: &Version,
        tag: Option<&str>,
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
        let tag = tag.unwrap_or_default();
        let fill = |template: &str| {
            template
                .replace("{version}", version.as_str())
                .replace("{tag}", tag)
                .replace("{target}", &build.target)
                .replace("{format}", build.format.extension())
        };
        Ok(Source {
            url: fill(&entry.url),
            checksums: entry.checksums.as_deref().map(&fill),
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
    /// When the catalog has no such tool.
    pub(crate) fn sources(
        &self,
        tool: &ToolName,
        version: &Version,
        tag: Option<&str>,
    ) -> Result<Vec<(Platform, Source)>, ToolError> {
        let mut sources = Vec::new();
        for platform in Platform::ALL {
            match self.source(tool, version, tag, platform) {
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
                let source = catalog.source(&tool(&name), &version("1.2.3"), Some("1"), platform);
                assert!(source.is_ok(), "{name} on {platform}: {source:?}");
            }
        }
    }

    /// A tool addressed by a tag has a checksum file to find the tag in.
    #[test]
    fn a_tool_with_tags_names_its_checksums() {
        let catalog = Catalog::bundled();
        for name in catalog.tools() {
            let entry = &catalog.0[&name];
            assert!(
                entry.tags.is_none() || entry.checksums.is_some(),
                "{name} has tags and no checksums"
            );
        }
    }

    #[test]
    fn python_is_addressed_by_its_release_tag() {
        let catalog = Catalog::bundled();
        assert_eq!(
            catalog.tags(&tool("python")),
            Some("astral-sh/python-build-standalone")
        );
        let source = catalog
            .source(
                &tool("python"),
                &version("3.11.14"),
                Some("20251010"),
                platform("linux-x86_64"),
            )
            .expect("the catalog has python");
        assert_eq!(
            source.url,
            "https://github.com/astral-sh/python-build-standalone/releases/download/20251010/\
             cpython-3.11.14+20251010-x86_64-unknown-linux-gnu-install_only.tar.gz"
        );
        assert_eq!(
            source.checksums.as_deref(),
            Some(
                "https://github.com/astral-sh/python-build-standalone/releases/download/20251010/SHA256SUMS"
            )
        );
        assert_eq!(source.bin, [PathBuf::from("python/bin")]);
    }

    #[test]
    fn a_tool_the_catalog_does_not_have_names_the_tools_it_has() {
        let error = Catalog::bundled()
            .source(
                &tool("ruby"),
                &version("3.4.0"),
                None,
                platform("linux-x86_64"),
            )
            .expect_err("ruby is not in the catalog");
        assert_eq!(
            error.to_string(),
            "the catalog has no tool `ruby`; it has bun, node, pnpm, pulumi, python, railway and uv"
        );
    }

    #[test]
    fn each_tool_fills_its_address_and_its_vendors_checksum_file() {
        let catalog = Catalog::bundled();
        let source = |name: &str, number: &str, on: &str| {
            catalog
                .source(&tool(name), &version(number), None, platform(on))
                .expect("the catalog has the tool")
        };
        let node = source("node", "24.18.0", "windows-x86_64");
        assert_eq!(
            node.url,
            "https://nodejs.org/dist/v24.18.0/node-v24.18.0-win-x64.zip"
        );
        assert_eq!(
            node.checksums.as_deref(),
            Some("https://nodejs.org/dist/v24.18.0/SHASUMS256.txt")
        );
        assert_eq!(node.bin, [PathBuf::from("node-v24.18.0-win-x64")]);
        let uv = source("uv", "0.6.0", "macos-aarch64");
        assert_eq!(
            uv.url,
            "https://github.com/astral-sh/uv/releases/download/0.6.0/uv-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(uv.checksums, Some(format!("{}.sha256", uv.url)));
        let bun = source("bun", "1.4.5", "linux-x86_64");
        assert_eq!(
            bun.url,
            "https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/bun-linux-x64.zip"
        );
        assert_eq!(
            bun.checksums.as_deref(),
            Some("https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/SHASUMS256.txt")
        );
        assert_eq!(bun.bin, [PathBuf::from("bun-linux-x64")]);
        let pulumi = source("pulumi", "3.200.0", "linux-aarch64");
        assert_eq!(
            pulumi.checksums.as_deref(),
            Some("https://get.pulumi.com/releases/sdk/pulumi-3.200.0-checksums.txt")
        );
        let pnpm = source("pnpm", "12.25.1", "macos-aarch64");
        assert_eq!(
            pnpm.url,
            "https://github.com/pnpm/pnpm/releases/download/v12.25.1/pnpm-darwin-arm64.tar.gz"
        );
        assert_eq!(pnpm.checksums, None);
        assert_eq!(pnpm.bin, [PathBuf::new()]);
        assert_eq!(source("railway", "4.0.0", "linux-x86_64").checksums, None);
    }

    #[test]
    fn a_folder_written_as_a_dot_is_the_root_of_the_archive() {
        let uv = Catalog::bundled()
            .source(
                &tool("uv"),
                &version("0.6.0"),
                None,
                platform("windows-x86_64"),
            )
            .expect("uv has a windows archive");
        assert_eq!(uv.bin, [PathBuf::new()]);
    }
}
