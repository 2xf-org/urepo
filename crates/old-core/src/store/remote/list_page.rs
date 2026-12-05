//! One page of an S3 listing (`ListObjectsV2`), read from its XML.

use std::time::Duration;

use urepo_sys::Timestamp;

use crate::store::objects::ObjectEntry;

/// What a page of a listing holds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ListPage {
    /// The objects of the page, keyed as the bucket keys them.
    pub(crate) entries: Vec<ObjectEntry>,
    /// The token that asks for the next page, when there is one.
    pub(crate) next: Option<String>,
}

impl ListPage {
    /// Reads a page, or `None` when the body is not a listing.
    pub(crate) fn parse(body: &str) -> Option<Self> {
        if !body.contains("<ListBucketResult") {
            return None;
        }
        let mut entries = Vec::new();
        let mut rest = body;
        while let Some((_, after)) = rest.split_once("<Contents>") {
            let (contents, tail) = after.split_once("</Contents>")?;
            let modified = element(contents, "LastModified")
                .and_then(|text| text.parse().ok())
                .unwrap_or_else(|| Timestamp::from_unix(Duration::ZERO));
            entries.push(ObjectEntry {
                name: unescape(element(contents, "Key")?),
                size: element(contents, "Size")?.parse().ok()?,
                modified,
            });
            rest = tail;
        }
        let truncated = element(body, "IsTruncated") == Some("true");
        let next = if truncated {
            Some(unescape(element(body, "NextContinuationToken")?))
        } else {
            None
        };
        Some(Self { entries, next })
    }
}

/// The text between `<name>` and `</name>`, the first time they appear.
fn element<'text>(text: &'text str, name: &str) -> Option<&'text str> {
    let (_, after) = text.split_once(&format!("<{name}>"))?;
    let (inside, _) = after.split_once(&format!("</{name}>"))?;
    Some(inside)
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_lists_keys_sizes_and_times_and_the_next_token() {
        let body = "<?xml version=\"1.0\"?><ListBucketResult><IsTruncated>true</IsTruncated>\
            <Contents><Key>a/1</Key><LastModified>2026-12-01T14:02:11.000Z</LastModified><Size>5</Size></Contents>\
            <Contents><Key>a/&amp;2</Key><LastModified>2026-12-01T14:02:11.000Z</LastModified><Size>7</Size></Contents>\
            <NextContinuationToken>a/&amp;2</NextContinuationToken></ListBucketResult>";
        let page = ListPage::parse(body).unwrap();
        let names: Vec<&str> = page
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["a/1", "a/&2"]);
        assert_eq!(page.entries[1].size, 7);
        assert_eq!(page.entries[0].modified.to_string(), "2026-12-01T14:02:11Z");
        assert_eq!(page.next.as_deref(), Some("a/&2"));
    }

    #[test]
    fn a_last_page_has_no_token_and_an_error_is_not_a_page() {
        let last = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
        assert_eq!(
            ListPage::parse(last),
            Some(ListPage {
                entries: Vec::new(),
                next: None
            })
        );
        assert_eq!(
            ListPage::parse("<Error><Code>AccessDenied</Code></Error>"),
            None
        );
    }
}
