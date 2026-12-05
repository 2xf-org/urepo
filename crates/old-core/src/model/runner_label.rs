//! Runner labels of continuous integration, which `runner` keys name.

use urepo_sys::{Architecture, OperatingSystem, Platform};

/// The runner label of a task or release without a `runner` key.
pub(crate) const DEFAULT: &str = "ubuntu-latest";

/// Whether `label` is a runner label urepo can carry in a GitHub matrix:
/// letters, digits, `-`, `_` and `.`, at least one.
pub(crate) fn is_plain(label: &str) -> bool {
    !label.is_empty()
        && label.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

/// The platform of a runner GitHub hosts, from its label, as
/// [`Task::ci_platform`](crate::model::Task::ci_platform) describes; `None`
/// for any other label, such as a self-hosted runner's.
pub(crate) fn platform(label: &str) -> Option<Platform> {
    let operating_system = if label.starts_with("ubuntu-") {
        OperatingSystem::Linux
    } else if label.starts_with("macos-") {
        OperatingSystem::Macos
    } else if label.starts_with("windows-") {
        OperatingSystem::Windows
    } else {
        return None;
    };
    let arm = label.ends_with("-arm")
        || (operating_system == OperatingSystem::Macos && !label.ends_with("-intel"));
    let architecture = if arm {
        Architecture::Aarch64
    } else {
        Architecture::X86_64
    };
    Some(Platform {
        operating_system,
        architecture,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hosted_label_names_its_platform() {
        for (label, expected) in [
            ("ubuntu-latest", Some("linux-x86_64")),
            ("ubuntu-24.04", Some("linux-x86_64")),
            ("ubuntu-24.04-arm", Some("linux-aarch64")),
            ("macos-latest", Some("macos-aarch64")),
            ("macos-15", Some("macos-aarch64")),
            ("macos-15-intel", Some("macos-x86_64")),
            ("windows-latest", Some("windows-x86_64")),
            ("windows-11-arm", Some("windows-aarch64")),
            ("linux-8cpu", None),
            ("self-hosted", None),
        ] {
            assert_eq!(
                platform(label).map(|found| found.to_string()).as_deref(),
                expected,
                "{label}"
            );
        }
    }
}
