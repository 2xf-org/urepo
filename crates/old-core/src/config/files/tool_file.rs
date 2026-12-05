//! A local tool: one TOML file in `.urepo/tools`, which defines a tool the
//! built-in catalog lacks, or replaces the catalog's entry of the same name,
//! such as to download it from a mirror.
//!
//! The file holds one tool in the catalog's form, and its name is the file's
//! name without `.toml`:
//!
//! ```toml
//! url       = "https://example.com/releases/v{version}/example-tool-v{version}-{target}.{format}"
//! checksums = "https://example.com/releases/v{version}/SHA256SUMS"
//!
//! [platform.linux-x86_64]
//! target = "x86_64-unknown-linux-gnu"
//! format = "tar.gz"
//! bin    = ["example-tool-v{version}-{target}"]
//! ```
//!
//! `url`, `checksums` and each folder of `bin` may hold `{version}`, `{tag}`,
//! `{target}` and `{format}`. `checksums` is the vendor's checksum file in the
//! form `sha256sum` writes; without it, `urepo tool lock` downloads and hashes
//! each archive. `tags` names a GitHub repository, such as `owner/name`, whose
//! release tags address the tool, and needs `checksums` to find the tag that
//! holds a version.

use std::collections::BTreeMap;

use serde::Serialize;
use urepo_sys::Platform;

use crate::config::problem::Problem;
use crate::config::reader::{Reader, Section};
use crate::model::{ArchiveFormat, NameError, ToolName};

/// The keys of a tool file.
const TOP_KEYS: [&str; 4] = ["url", "checksums", "tags", "platform"];
/// The keys of each `[platform.N]`.
const PLATFORM_KEYS: [&str; 3] = ["target", "format", "bin"];

/// The file `.urepo/tools/<name>.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolFile {
    /// The tool, the file's name.
    pub name: ToolName,
    /// `url`: the address template of an archive.
    pub url: String,
    /// `checksums`: the address template of the vendor's checksum file.
    pub checksums: Option<String>,
    /// `tags`: the GitHub repository whose release tags address the tool.
    pub tags: Option<String>,
    /// Each `[platform.N]`, by the platform as [`Platform`] prints it.
    pub platforms: BTreeMap<String, ToolPlatform>,
}

/// `[platform.N]`: how the tool is built for one platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolPlatform {
    /// `target`: the platform's name in the vendor's addresses.
    pub target: String,
    /// `format`: how the archive is packed.
    #[serde(serialize_with = "serialize_format")]
    pub format: ArchiveFormat,
    /// `bin`: the folders of the unpacked archive that go on the `PATH`, in
    /// order.
    pub bin: Vec<String>,
}

/// Writes a format as the file does.
fn serialize_format<S: serde::Serializer>(
    format: &ArchiveFormat,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(format.extension())
}

impl ToolFile {
    /// The folder of tool files, relative to the workspace root.
    pub const FOLDER: &'static str = ".urepo/tools";

    /// Reads the file of the tool `name`.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any.
    pub fn parse(source: &str, name: ToolName) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &TOP_KEYS);
        let url = reader.string(&top, "url");
        let url = reader.require(&top, "url", url);
        let checksums = reader.string(&top, "checksums");
        let tags = reader.string(&top, "tags");
        if tags.is_some() && checksums.is_none() {
            reader.invalid(
                &top,
                "tags",
                "a tool addressed by tags names its `checksums` file, which shows the tag of each version",
            );
        }
        let platforms = reader.section(&top, "platform");
        let platforms = reader.require(&top, "platform", platforms);
        let platforms = platforms.map(|section| read_platforms(&mut reader, &section));
        if platforms.as_ref().is_some_and(BTreeMap::is_empty) {
            reader.invalid(
                &top,
                "platform",
                "a tool has an archive for at least one platform",
            );
        }
        reader.finish(url.zip(platforms).map(|(url, platforms)| Self {
            name,
            url,
            checksums,
            tags,
            platforms,
        }))
    }
}

/// Reads each `[platform.N]`.
fn read_platforms(
    reader: &mut Reader<'_>,
    section: &Section<'_>,
) -> BTreeMap<String, ToolPlatform> {
    let mut platforms = BTreeMap::new();
    for (key, table) in reader.children(section) {
        let platform = match key.parse::<Platform>() {
            Ok(platform) => Some(platform),
            Err(error) => {
                reader.invalid(
                    section,
                    key,
                    NameError::new(key, "platform", error.to_string()).to_string(),
                );
                None
            }
        };
        reader.known_keys(&table, &PLATFORM_KEYS);
        let target = reader.string(&table, "target");
        let target = reader.require(&table, "target", target);
        let format: Option<ArchiveFormat> = reader.parsed(&table, "format");
        let format = reader.require(&table, "format", format);
        let bin = reader.strings(&table, "bin");
        let bin = reader.require(&table, "bin", bin);
        if let (Some(platform), Some(target), Some(format), Some(bin)) =
            (platform, target, format, bin)
        {
            platforms.insert(
                platform.to_string(),
                ToolPlatform {
                    target,
                    format,
                    bin,
                },
            );
        }
    }
    platforms
}
