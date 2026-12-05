//! What vendors publish beside their archives: checksum files in the form
//! `sha256sum` writes, and the release tags of a GitHub repository.

use futures::StreamExt as _;
use futures::stream;
use serde::Deserialize;
use urepo_sys::{Method, Request, Sys};

use crate::model::{Checksum, ToolName, Version};
use crate::tool::archive;
use crate::tool::catalog::Catalog;
use crate::tool::tool_error::ToolError;

/// How many checksum files are read at once while a tag is searched for.
const SEARCHES: usize = 4;

/// The checksum `text` lists for the file `file`: a line of 64 hexadecimal
/// digits, one or two spaces or a space and `*`, and the file's name.
#[must_use]
pub(crate) fn listed(text: &str, file: &str) -> Option<Checksum> {
    text.lines().find_map(|line| {
        let (digits, name) = line.split_once(' ')?;
        let name = name.trim_start_matches([' ', '*']).trim_end();
        if name == file {
            Checksum::from_hex(digits)
        } else {
            None
        }
    })
}

/// The last segment of `url`, the name a checksum file lists an archive by.
#[must_use]
pub(crate) fn file_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

/// The text at `url`, a checksum file of `tool` `version`.
///
/// # Errors
///
/// [`ToolError::Download`] when it cannot be downloaded or is not text.
pub(crate) async fn text(
    sys: &dyn Sys,
    tool: &ToolName,
    version: &Version,
    url: &str,
) -> Result<String, ToolError> {
    let bytes = archive::download(sys, tool, version, url).await?;
    utf8(tool, version, url, bytes)
}

/// `bytes`, read from `url`, as text.
fn utf8(
    tool: &ToolName,
    version: &Version,
    url: &str,
    bytes: Vec<u8>,
) -> Result<String, ToolError> {
    String::from_utf8(bytes).map_err(|_| ToolError::Download {
        tool: tool.clone(),
        version: version.clone(),
        url: url.to_owned(),
        reason: "it is not UTF-8 text".to_owned(),
    })
}

/// One tag of a GitHub repository, as its tags API lists it.
#[derive(Deserialize)]
struct Tag {
    name: String,
}

/// A release tag that holds a version of a tool.
pub(crate) struct Found {
    /// The tag.
    pub(crate) tag: String,
    /// The address of the tag's checksum file.
    pub(crate) checksums: String,
    /// The text of the checksum file, which lists every platform's archive.
    pub(crate) text: String,
}

/// The newest release tag of `repository` whose checksum file lists the
/// archive of `version` of `tool`. The hundred newest tags are searched,
/// newest first, and a tag without a checksum file is passed over.
///
/// # Errors
///
/// [`ToolError::Download`] when the tags or a checksum file cannot be read,
/// and [`ToolError::NoTag`] when no tag lists the version.
pub(crate) async fn tag(
    sys: &dyn Sys,
    catalog: &Catalog,
    repository: &str,
    tool: &ToolName,
    version: &Version,
) -> Result<Found, ToolError> {
    let url = format!("https://api.github.com/repos/{repository}/tags?per_page=100");
    let request = Request {
        method: Method::Get,
        url: url.clone(),
        headers: vec![
            (
                "Accept".to_owned(),
                "application/vnd.github+json".to_owned(),
            ),
            ("User-Agent".to_owned(), "urepo".to_owned()),
        ],
        body: Vec::new(),
    };
    let failed = |reason: String| ToolError::Download {
        tool: tool.clone(),
        version: version.clone(),
        url: url.clone(),
        reason,
    };
    let tags: Vec<Tag> = match sys.http(request).await {
        Ok(response) if response.status == 200 => serde_json::from_slice(&response.body)
            .map_err(|error| failed(format!("it is not a list of tags: {error}")))?,
        Ok(response) => return Err(failed(format!("the server answered {}", response.status))),
        Err(urepo_sys::Error::Network { reason, .. }) => return Err(failed(reason)),
        Err(error) => return Err(error.into()),
    };
    let mut found = stream::iter(tags)
        .map(|tag| async move {
            let (_, source) = catalog
                .sources(tool, version, Some(&tag.name))?
                .into_iter()
                .next()
                .ok_or_else(|| ToolError::NoTag {
                    tool: tool.clone(),
                    version: version.clone(),
                    repository: repository.to_owned(),
                })?;
            let Some(checksums) = source.checksums else {
                return Ok::<_, ToolError>(None);
            };
            let Some(bytes) =
                archive::download_if_published(sys, tool, version, &checksums).await?
            else {
                return Ok(None);
            };
            let text = utf8(tool, version, &checksums, bytes)?;
            Ok(listed(&text, file_name(&source.url)).map(|_| Found {
                tag: tag.name,
                checksums,
                text,
            }))
        })
        .buffered(SEARCHES);
    while let Some(result) = found.next().await {
        if let Some(found) = result? {
            return Ok(found);
        }
    }
    Err(ToolError::NoTag {
        tool: tool.clone(),
        version: version.clone(),
        repository: repository.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_file_lists_each_archive_by_name() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let text =
            format!("{a}  node-v24.18.0-linux-x64.tar.gz\n{b} *uv-x86_64-pc-windows-msvc.zip\n");
        assert_eq!(
            listed(&text, "node-v24.18.0-linux-x64.tar.gz").map(|found| found.to_string()),
            Some(format!("sha256:{a}"))
        );
        assert_eq!(
            listed(&text, "uv-x86_64-pc-windows-msvc.zip").map(|found| found.to_string()),
            Some(format!("sha256:{}", "b".repeat(64)))
        );
        assert_eq!(listed(&text, "linux-x64.tar.gz"), None);
    }

    #[test]
    fn the_file_name_is_the_last_segment_of_the_address() {
        assert_eq!(
            file_name("https://nodejs.org/dist/v1/node-v1-linux-x64.tar.gz"),
            "node-v1-linux-x64.tar.gz"
        );
    }
}
