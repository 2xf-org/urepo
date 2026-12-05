//! The stand-ins of the deploy tools and of `gh`. They belong to track D.

use std::path::Path;

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["wrangler", "railway", "pulumi", "docker", "gh"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[(
    "wrangler deploy",
    "[ERROR] A request to the Cloudflare API (/accounts/acme/workers/scripts/c) failed. Authentication error [code: 10000]",
)];

/// `wrangler deploy` logs the last line of the `index.html` that it sends.
/// `gh api user` prints the login in the file `login`, and `gh auth token`
/// prints a token.
pub(super) fn behaviour(login: &Path) -> String {
    format!(
        r#"if [ "$program $1" = "wrangler deploy" ]; then
  assets=""
  previous=""
  for word in "$@"; do
    [ "$previous" = "--assets" ] && assets="$word"
    previous="$word"
  done
  echo "wrangler sends $(tail -n 1 "$assets/index.html" 2>/dev/null) (in $here)" >> "$log"
fi
if [ "$program $1 $2" = "gh api user" ]; then
  printf '{{"login": "%s"}}\n' "$(cat '{login}')"
fi
if [ "$program $1 $2" = "gh auth token" ]; then
  echo acme-token
fi
"#,
        login = login.display()
    )
}
