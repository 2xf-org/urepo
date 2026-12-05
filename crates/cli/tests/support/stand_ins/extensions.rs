//! The stand-in of a language extension that is a program,
//! `urepo-lang-zig`. A test serves it as a made-up tool, with `serve` of
//! `tools.rs`, and urepo installs it from that archive.
//!
//! It reads one question as JSON. To `find`, it answers that each folder
//! below the root with a `build.zig` is a project, alone in its workspace.
//! To `tasks`, it answers one task, `test`, which runs `sh-task zig-test`.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["urepo-lang-zig"];

/// What the program does beside its log.
pub(super) const BEHAVIOUR: &str = r##"if [ "$program" = "urepo-lang-zig" ]; then
  question="$(cat)"
  case "$question" in
    *'"ask":"find"'*)
      workspaces="" projects="" read="" comma=""
      for file in $(find . -mindepth 2 -name build.zig -not -path './.git/*' | sed 's|^\./||' | sort); do
        folder="${file%/build.zig}"
        workspaces="$workspaces$comma{\"path\":\"$folder\",\"files\":[],\"lockfile\":null,\"stub\":[],\"keep\":[],\"install\":null}"
        projects="$projects$comma{\"path\":\"$folder\",\"workspace\":\"$folder\",\"needs\":[],\"locked\":null}"
        read="$read$comma\"$file\""
        comma=","
      done
      echo "{\"version\":1,\"workspaces\":[$workspaces],\"projects\":[$projects],\"read\":[$read]}"
      ;;
    *'"ask":"tasks"'*)
      echo '{"version":1,"tasks":[{"name":"test","run":["sh-task zig-test"],"after":[],"outputs":[],"from":"zig","tools":[]}]}'
      ;;
  esac
fi
"##;
