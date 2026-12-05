//! What publishers write beside their archives: lists of checksums in the
//! form that `sha256sum` writes, and the release tags of a GitHub repository.

use futures::StreamExt as _;
use futures::stream;
use serde::Deserialize;
use urepo_sys::{Method, Request, Sys};

use crate::tool::archive::{self, Named};
use crate::tool::error::ToolError;
use crate::tool::known::Source;

/// How many lists of checksums are read at once while a tag is searched for.
const SEARCHES: usize = 4;

/// The checksum that `text` lists for the file `file`: a line of 64
/// hexadecimal digits, one or two spaces or a space and `*`, and the name.
#[must_use]
pub(crate) fn listed(text: &str, file: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (digits, name) = line.split_once(' ')?;
        let name = name.trim_start_matches([' ', '*']).trim_end();
        (name == file && digits.len() == 64 && digits.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| digits.to_ascii_lowercase())
    })
}

/// The last name of `url`, by which a list of checksums names an archive.
#[must_use]
pub(crate) fn file_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

/// The text at `url`, or `None` when it is not there.
///
/// # Errors
///
/// [`ToolError::Download`] when it cannot be read, or is not text.
pub(crate) async fn text(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
) -> Result<Option<String>, ToolError> {
    let Some(bytes) = archive::get(sys, named, url).await? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| ToolError::Download {
            tool: named.tool.to_owned(),
            version: named.version.to_owned(),
            url: url.to_owned(),
            reason: "it is not UTF-8 text".to_owned(),
        })
}

/// One tag of a GitHub repository, as its API lists it.
#[derive(Deserialize)]
struct Tag {
    name: String,
}

/// The newest release tag of `repository` whose list of checksums names the
/// archive of the version. The hundred newest tags are searched.
///
/// # Errors
///
/// [`ToolError::Download`] when the tags cannot be read, and
/// [`ToolError::NoBuild`] when no tag has the version.
pub(crate) async fn tag(
    sys: &dyn Sys,
    source: &Source,
    repository: &str,
    named: Named<'_>,
) -> Result<String, ToolError> {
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
        tool: named.tool.to_owned(),
        version: named.version.to_owned(),
        url: url.clone(),
        reason,
    };
    let tags: Vec<Tag> = match sys.http(request).await {
        Ok(response) if response.status == 200 => serde_json::from_slice(&response.body)
            .map_err(|error| failed(format!("it is not a list of tags: {error}")))?,
        Ok(response) => return Err(failed(format!("the server answered {}", response.status))),
        Err(error) => return Err(failed(error.to_string())),
    };
    let platform = sys.platform();
    let mut found = stream::iter(tags)
        .map(|tag| async move {
            let Some(archive) = source.archive(named.version, Some(&tag.name), platform) else {
                return Ok(None);
            };
            let Some(checksums) = archive.checksums else {
                return Ok(None);
            };
            let Some(text) = text(sys, named, &checksums).await? else {
                return Ok(None);
            };
            Ok::<_, ToolError>(listed(&text, file_name(&archive.url)).map(|_| tag.name))
        })
        .buffered(SEARCHES);
    while let Some(result) = found.next().await {
        if let Some(tag) = result? {
            return Ok(tag);
        }
    }
    Err(ToolError::NoBuild {
        tool: named.tool.to_owned(),
        version: named.version.to_owned(),
        platform: platform.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_checksums_names_each_archive() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let text =
            format!("{a}  node-v24.18.0-linux-x64.tar.gz\n{b} *uv-x86_64-pc-windows-msvc.zip\n");
        assert_eq!(listed(&text, "node-v24.18.0-linux-x64.tar.gz"), Some(a));
        assert_eq!(
            listed(&text, "uv-x86_64-pc-windows-msvc.zip"),
            Some("b".repeat(64))
        );
        assert_eq!(listed(&text, "linux-x64.tar.gz"), None);
    }

    #[test]
    fn the_file_name_is_the_last_name_of_the_address() {
        assert_eq!(
            file_name("https://nodejs.org/dist/v1/node-v1-linux-x64.tar.gz"),
            "node-v1-linux-x64.tar.gz"
        );
    }
}
