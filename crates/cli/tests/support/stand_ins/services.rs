//! The stand-in of `docker compose`, which starts and stops local services.
//! It belongs to track S. `docker` is also in the list of track D, which
//! gives the behaviour of its other commands.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["docker"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// `docker compose` reads the services of each `--file`, and the variable
/// of the port of each one. `up` marks the Compose project as running, and
/// `down` marks it as stopped, in a file beside `calls.log`. `config
/// --services` prints each service, `ps` prints each running service with
/// its port as Compose 2.21 does, and `logs` prints a line for each service
/// and follows until urepo is gone.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program $1" = "docker compose" ]; then
  shift
  project=""
  files=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --project-name) project="$2"; shift 2 ;;
      --file) files="$files $2"; shift 2 ;;
      *) break ;;
    esac
  done
  running="$(dirname "$log")/running-$project"
  services() {
    for file in $files; do
      awk '/^  [A-Za-z0-9_.-]+:[ ]*$/ { if (name != "") print name, var; name = $1; sub(/:.*/, "", name); var = "" }
           /\$\{UREPO_PORT_/ { if (var == "") { v = $0; sub(/.*\$\{/, "", v); sub(/\}.*/, "", v); var = v } }
           END { if (name != "") print name, var }' "$file"
    done
  }
  case "$1" in
    up) touch "$running" ;;
    down) rm -f "$running" ;;
    config) services | cut -d ' ' -f 1 ;;
    ps)
      if [ -e "$running" ]; then
        services | while read -r name var; do
          if [ -n "$var" ]; then
            eval "port=\${$var}"
            printf '{"Service":"%s","State":"running","Health":"","ExitCode":0,"Publishers":[{"URL":"0.0.0.0","TargetPort":0,"PublishedPort":%s,"Protocol":"tcp"}]}\n' "$name" "$port"
          else
            printf '{"Service":"%s","State":"running","Health":"","ExitCode":0,"Publishers":null}\n' "$name"
          fi
        done
      fi
      ;;
    logs)
      services | while read -r name var; do
        echo "$name-1  | ready"
      done
      while kill -0 "$PPID" 2>/dev/null; do
        sleep 1
      done
      ;;
  esac
fi
"#;
