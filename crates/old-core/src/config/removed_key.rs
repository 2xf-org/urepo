//! Keys that urepo removed, each with what to do in its place.

/// A key that urepo removed.
pub(crate) struct RemovedKey {
    /// The dotted path of the key, where `*` stands for one segment, such
    /// as the name of an environment.
    path: &'static str,
    /// What to do in its place.
    pub(crate) instead: &'static str,
}

/// The keys removed in 2026.
static REMOVED: [RemovedKey; 7] = [
    RemovedKey {
        path: "workspace.extensions",
        instead: "remove it; an extension acts when its files exist, and `[workspace] skip` stops one",
    },
    RemovedKey {
        path: "environment.*.approvals",
        instead: "remove it; require reviewers in the GitHub environment of the same name",
    },
    RemovedKey {
        path: "environment.*.approvers",
        instead: "remove it; require reviewers in the GitHub environment of the same name",
    },
    RemovedKey {
        path: "task.*.exclusive",
        instead: "set `job` to give the task a CI job of its own",
    },
    RemovedKey {
        path: "task.*.images",
        instead: "remove it; urepo builds no images, so build them in a task or with Compose",
    },
    RemovedKey {
        path: "image",
        instead: "remove the table; urepo builds no images, so build them in a task or with Compose",
    },
    RemovedKey {
        path: "store.images",
        instead: "remove it; urepo pushes no images",
    },
];

/// The removed key at the dotted path `key`, such as
/// `environment.prod.approvals`.
pub(crate) fn find(key: &str) -> Option<&'static RemovedKey> {
    REMOVED.iter().find(|removed| {
        let mut pattern = removed.path.split('.');
        let mut segments = key.split('.');
        loop {
            match (pattern.next(), segments.next()) {
                (None, None) => return true,
                (Some(expected), Some(found)) if expected == "*" || expected == found => {}
                _ => return false,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_matches_one_segment() {
        assert!(find("environment.prod.approvals").is_some());
        assert!(find("environment.approvals").is_none());
        assert!(find("task.build.exclusive").is_some());
        assert!(find("task.build.exclusive.more").is_none());
        assert!(find("image").is_some());
        assert!(find("workspace.name").is_none());
    }
}
