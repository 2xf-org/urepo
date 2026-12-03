//! Runner labels of continuous integration, which `runner` keys name.

/// The runner label of a task or release without a `runner` key.
pub(crate) const DEFAULT: &str = "ubuntu-latest";

/// Whether `label` is a runner label urepo can carry in a job identifier and
/// a GitHub matrix: letters, digits, `-`, `_` and `.`, at least one.
pub(crate) fn is_plain(label: &str) -> bool {
    !label.is_empty()
        && label.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}
