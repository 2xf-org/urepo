//! The stand-in of `gh`, which the deploys call. It belongs to track D.

use std::path::Path;

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["gh"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// `gh api user` prints the login in the file `login`, and `gh auth token`
/// prints a token.
pub(super) fn behaviour(login: &Path) -> String {
    format!(
        r#"if [ "$program $1 $2" = "gh api user" ]; then
  printf '{{"login": "%s"}}\n' "$(cat '{login}')"
fi
if [ "$program $1 $2" = "gh auth token" ]; then
  echo acme-token
fi
"#,
        login = login.display()
    )
}
