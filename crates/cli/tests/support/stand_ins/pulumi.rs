//! The stand-in of `pulumi`. It belongs to step D3, part E6.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["pulumi"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[(
    "pulumi up",
    "error: update failed: 1 error occurred: cloudflare:index:Record www: authentication error",
)];

/// `pulumi stack select <name> --create` keeps the name of each state of
/// the program in `pulumi-<folder>` beside the log, and `pulumi stack ls
/// --json` lists them. `pulumi preview` prints one change of a record.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program" = "pulumi" ]; then
  states="$(dirname "$log")/pulumi-$here"
  case "$1 $2" in
    "stack select")
      if ! grep -qx "$3" "$states" 2>/dev/null; then
        if [ "$4" != "--create" ]; then
          echo "error: no stack named '$3' found"
          exit 1
        fi
        echo "$3" >> "$states"
        echo "Created stack '$3'"
      fi
      ;;
    "stack ls")
      printf '['
      separator=''
      if [ -e "$states" ]; then
        while read -r name; do
          printf '%s{"name": "%s"}' "$separator" "$name"
          separator=', '
        done < "$states"
      fi
      echo ']'
      ;;
  esac
  if [ "$1" = "preview" ]; then
    printf 'Previewing update (%s)\n\n     Type                      Name   Plan\n ~   cloudflare:index:Record   www    update\n\nResources:\n    ~ 1 to update\n    2 unchanged\n' "$3"
  fi
fi
"#;
