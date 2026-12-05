//! The view of `urepo activate`: a hook for a shell's profile that keeps the
//! tools of the project of the current folder first on the shell's path, so
//! that `node`, `python` or `pnpm` typed by hand are the versions tasks use.

use serde::Serialize;

use crate::error::Exits;

/// A shell `urepo activate` writes a hook for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookShell {
    /// `zsh`, through its `precmd` hook.
    Zsh,
    /// `bash`, through `PROMPT_COMMAND`.
    Bash,
    /// `fish`, on each change of `PWD`.
    Fish,
}

/// The hook for one shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolActivateView {
    /// The version of this view, 1.
    pub v: u32,
    /// The shell the hook is for.
    pub shell: HookShell,
    /// The hook, which the shell's profile evaluates.
    pub script: String,
}

/// The hook for `shell`. When the current folder changes, it removes the
/// folders of urepo's tools from `PATH` and puts back those of the project of
/// the new folder with `urepo tool shell`, which installs a locked tool the
/// machine lacks. Outside a workspace it puts back none.
#[must_use]
pub fn activate(shell: HookShell) -> ToolActivateView {
    let script = match shell {
        HookShell::Zsh => ZSH,
        HookShell::Bash => BASH,
        HookShell::Fish => FISH,
    };
    ToolActivateView {
        v: 1,
        shell,
        script: script.to_owned(),
    }
}

const ZSH: &str = r#"_urepo_hook() {
  [[ "$PWD" == "${_urepo_folder-}" ]] && return
  _urepo_folder="$PWD"
  path=(${path:#*/.urepo/tools/*})
  eval "$(command urepo tool shell --shell posix 2>/dev/null)"
}
autoload -Uz add-zsh-hook
add-zsh-hook precmd _urepo_hook"#;

const BASH: &str = r#"_urepo_hook() {
  [ "$PWD" = "${_urepo_folder-}" ] && return
  _urepo_folder="$PWD"
  local kept="" entry
  local IFS=:
  for entry in $PATH; do
    case "$entry" in
      */.urepo/tools/*) ;;
      *) kept="${kept:+$kept:}$entry" ;;
    esac
  done
  IFS=$' \t\n'
  PATH="$kept"
  eval "$(command urepo tool shell --shell posix 2>/dev/null)"
}
case ";${PROMPT_COMMAND-};" in
  *";_urepo_hook;"*) ;;
  *) PROMPT_COMMAND="_urepo_hook${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
esac"#;

const FISH: &str = r"function _urepo_hook --on-variable PWD
    set -l kept
    for entry in $PATH
        string match -q -- '*/.urepo/tools/*' $entry; or set -a kept $entry
    end
    set -gx PATH $kept
    command urepo tool shell --shell fish 2>/dev/null | source
end
_urepo_hook";

impl Exits for ToolActivateView {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every hook drops the folders of urepo's tools before it asks for the
    /// new project's, so moving between projects never stacks two versions.
    #[test]
    fn each_hook_drops_the_old_tools_and_asks_for_the_new_ones() {
        for shell in [HookShell::Zsh, HookShell::Bash, HookShell::Fish] {
            let script = activate(shell).script;
            let dropped = script.find("/.urepo/tools/").expect("drops the old tools");
            let asked = script
                .find("urepo tool shell")
                .expect("asks for the new ones");
            assert!(dropped < asked, "{shell:?}");
        }
    }
}
