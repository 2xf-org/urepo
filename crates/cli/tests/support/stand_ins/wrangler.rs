//! The stand-in of `wrangler`. It belongs to step D3, part E5.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["wrangler"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[(
    "wrangler deploy",
    "[ERROR] A request to the Cloudflare API (/accounts/acme/workers/scripts/c) failed. Authentication error [code: 10000]",
)];

/// `wrangler deploy` logs the last line of the `index.html` that it sends.
/// With `--dry-run` it sends nothing, and prints what it would send.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program $1" = "wrangler deploy" ]; then
  assets=""
  previous=""
  dry=""
  for word in "$@"; do
    [ "$previous" = "--assets" ] && assets="$word"
    [ "$word" = "--dry-run" ] && dry="yes"
    previous="$word"
  done
  if [ -n "$dry" ]; then
    echo "wrangler would send $(tail -n 1 "$assets/index.html" 2>/dev/null)"
    echo "--dry-run: exiting now."
  else
    echo "wrangler sends $(tail -n 1 "$assets/index.html" 2>/dev/null) (in $here)" >> "$log"
  fi
fi
"#;
