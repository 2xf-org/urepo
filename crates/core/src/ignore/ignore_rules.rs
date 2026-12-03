//! Git's ignore rules, read from `.gitignore` files through `Sys`.
//!
//! urepo reads the rules itself rather than asking git, so that the
//! simulator replays a walk exactly. It reads the user's global excludes
//! file, the repository's exclude file and every `.gitignore` on the way
//! down, and supports what git's patterns write: comments, `!` to re-include,
//! a trailing `/` for folders only, a `/` that anchors a pattern to its
//! file's folder, and the globs `*`, `?`, `[...]` and `**`.
//!
//! The global excludes file is the one `core.excludesFile` names in the
//! user's git configuration, `$XDG_CONFIG_HOME/git/config` and then
//! `~/.gitconfig`, which overrides it; without that setting, it is
//! `$XDG_CONFIG_HOME/git/ignore`, or `~/.config/git/ignore` when
//! `XDG_CONFIG_HOME` is unset or empty.
//!
//! The exclude file is `.git/info/exclude` when `.git` is a folder. A linked
//! worktree or a submodule has a `.git` file instead, whose `gitdir:` line
//! names its git folder. A linked worktree's git folder names the folder it
//! shares with the main checkout in `commondir`, and that folder holds
//! `info/exclude`; a submodule's git folder holds it itself. A relative name
//! in either file is taken from that file's folder.
//!
//! Precedence is git's: the last pattern that matches decides, so a line
//! overrides the lines above it, a deeper `.gitignore` overrides a shallower
//! one, `.git/info/exclude` yields to every `.gitignore`, and the global
//! excludes file yields to all of them. Nothing inside
//! an ignored folder can be taken back.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use globset::{GlobBuilder, GlobMatcher};
use urepo_sys::{Kind, Sys};

use crate::ignore::entry_kind::EntryKind;
use crate::ignore::ignore_file_error::IgnoreFileError;

/// The ignore rules that apply in one folder: those of its `.gitignore` and
/// of every folder above it, in the order git applies them.
#[derive(Clone, Debug, Default)]
pub struct IgnoreRules {
    rules: Vec<Rule>,
}

/// One pattern line of an ignore file.
#[derive(Clone, Debug)]
struct Rule {
    /// The folder of the file that states it, relative to the workspace root,
    /// written with `/`, empty for the root.
    base: String,
    /// How the pattern matches a path segment or relative path.
    matcher: Matcher,
    /// Whether the pattern matches the whole path below `base` rather than
    /// the last segment alone.
    anchored: bool,
    /// Whether it matches folders only.
    folders_only: bool,
    /// Whether it re-includes what an earlier rule ignored.
    negated: bool,
}

/// Fast-path matchers for common `.gitignore` shapes, falling back to
/// `globset` only when a pattern uses general glob syntax.
#[derive(Clone, Debug)]
enum Matcher {
    /// An exact literal name or relative path with no glob metacharacters.
    Exact(String),
    /// An unanchored `*<suffix>` pattern whose suffix has no metacharacters
    /// or path separators (such as `*.log` or `*.pyc`).
    Suffix(String),
    /// Any other glob pattern, compiled once with `globset`.
    Glob(GlobMatcher),
}

impl Matcher {
    fn is_match(&self, subject: &str) -> bool {
        match self {
            Self::Exact(literal) => subject == literal,
            Self::Suffix(suffix) => subject.ends_with(suffix.as_str()),
            Self::Glob(glob) => glob.is_match(subject),
        }
    }
}

impl IgnoreRules {
    /// The repository's uncommitted exclude file in a checkout whose `.git`
    /// is a folder, which applies before every `.gitignore`.
    pub const EXCLUDE_FILE: &str = ".git/info/exclude";

    /// The rules of the workspace root: the global excludes file,
    /// `.git/info/exclude`, then the root's `.gitignore`.
    ///
    /// # Errors
    ///
    /// When a file exists and cannot be read.
    pub fn root(sys: &dyn Sys, root: &Path) -> Result<Self, IgnoreFileError> {
        let mut rules = Self::default();
        rules.push_exclude(sys, root)?;
        rules.push_folder(sys, root, "")?;
        Ok(rules)
    }

    /// The rules that apply inside `folder`, a folder below the workspace
    /// root written with `/`: the root's, and those of every `.gitignore` on
    /// the way down to `folder`, `folder`'s own included.
    ///
    /// # Errors
    ///
    /// When a file exists and cannot be read.
    pub fn above(sys: &dyn Sys, root: &Path, folder: &str) -> Result<Self, IgnoreFileError> {
        let mut rules = Self::root(sys, root)?;
        let mut current = String::new();
        for part in folder
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
        {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(part);
            rules.push_folder(sys, root, &current)?;
        }
        Ok(rules)
    }

    /// Adds the user's global excludes file and then the repository's
    /// exclude file, each when it exists, returning the path the repository's
    /// was read from: [`Self::EXCLUDE_FILE`] when `.git` is a folder, and the
    /// absolute path of the shared exclude file when `.git` is a file.
    ///
    /// # Errors
    ///
    /// When the git configuration, `.git`, the files it points through, or
    /// an exclude file exist and cannot be read.
    pub fn push_exclude(
        &mut self,
        sys: &dyn Sys,
        root: &Path,
    ) -> Result<Option<String>, IgnoreFileError> {
        if let Some(global) = global_excludes(sys)? {
            self.add_file(sys, &global, "")?;
        }
        let Some((path, name)) = exclude_file(sys, root)? else {
            return Ok(None);
        };
        if self.add_file(sys, &path, "")? {
            Ok(Some(name))
        } else {
            Ok(None)
        }
    }

    /// Adds `<folder>/.gitignore` (or `.gitignore` for the root) when it
    /// exists, returning its workspace-relative path when read.
    ///
    /// # Errors
    ///
    /// When the file exists and cannot be read.
    pub fn push_folder(
        &mut self,
        sys: &dyn Sys,
        root: &Path,
        folder: &str,
    ) -> Result<Option<String>, IgnoreFileError> {
        let base = if folder == "." { "" } else { folder };
        let relative = if base.is_empty() {
            ".gitignore".to_owned()
        } else {
            format!("{base}/.gitignore")
        };
        if self.add_file(sys, &root.join(&relative), base)? {
            Ok(Some(relative))
        } else {
            Ok(None)
        }
    }

    /// The current number of loaded rules, to pass to [`Self::truncate`] when
    /// leaving a folder during a depth-first walk.
    #[must_use]
    pub const fn mark(&self) -> usize {
        self.rules.len()
    }

    /// Drops every rule added after `mark`.
    pub fn truncate(&mut self, mark: usize) {
        self.rules.truncate(mark);
    }

    /// Adds the rules of `text`, an ignore file in `base`, after these.
    fn add_text(&mut self, text: &str, base: &str) {
        self.rules
            .extend(text.lines().filter_map(|line| Rule::parse(line, base)));
    }

    /// Whether git ignores `path`, relative to the workspace root and written
    /// with `/`: it is ignored itself, or a folder above it is.
    #[must_use]
    pub fn ignores(&self, path: &str, kind: EntryKind) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        path.match_indices('/')
            .any(|(end, _)| self.decides(&path[..end], EntryKind::Folder))
            || self.decides(path, kind)
    }

    /// Whether the loaded rules ignore `path` itself, without re-checking its
    /// ancestor folders.
    ///
    /// Top-down walks that never enter an ignored folder use this to avoid
    /// repeating ancestor checks for every file inside a deep directory tree.
    #[must_use]
    pub fn ignores_entry(&self, path: &str, kind: EntryKind) -> bool {
        self.decides(path, kind)
    }

    /// Whether the last rule that matches `path` ignores it, regardless of
    /// the folders above it.
    fn decides(&self, path: &str, kind: EntryKind) -> bool {
        for rule in self.rules.iter().rev() {
            if rule.matches(path, kind) {
                return !rule.negated;
            }
        }
        false
    }

    fn add_file(
        &mut self,
        sys: &dyn Sys,
        path: &Path,
        base: &str,
    ) -> Result<bool, IgnoreFileError> {
        let Some(text) = read_text(sys, path)? else {
            return Ok(false);
        };
        self.add_text(&text, base);
        Ok(true)
    }
}

/// The exclude file of the checkout at `root` and the name it is reported
/// by, or `None` when `root` has no `.git` or its `.git` file names no git
/// folder.
fn exclude_file(sys: &dyn Sys, root: &Path) -> Result<Option<(PathBuf, String)>, IgnoreFileError> {
    let dot_git = root.join(".git");
    let kind = sys
        .metadata(&dot_git)
        .map_err(|source| IgnoreFileError {
            path: dot_git.clone(),
            source,
        })?
        .map(|metadata| metadata.kind);
    match kind {
        None => return Ok(None),
        Some(Kind::Folder | Kind::Link) => {
            let name = IgnoreRules::EXCLUDE_FILE.to_owned();
            return Ok(Some((root.join(&name), name)));
        }
        Some(Kind::File) => {}
    }
    let Some(git_dir) = read_text(sys, &dot_git)?
        .as_deref()
        .and_then(|text| text.trim().strip_prefix("gitdir:"))
        .map(|named| root.join(named.trim()))
    else {
        return Ok(None);
    };
    let shared = match read_text(sys, &git_dir.join("commondir"))? {
        Some(named) => git_dir.join(named.trim()),
        None => git_dir,
    };
    let path = without_dots(&shared.join("info").join("exclude"));
    let name = path.to_string_lossy().into_owned();
    Ok(Some((path, name)))
}

/// The user's global excludes file: the one `core.excludesFile` names, or
/// git's default, or `None` when the machine names no home folder.
fn global_excludes(sys: &dyn Sys) -> Result<Option<PathBuf>, IgnoreFileError> {
    let Ok(home) = sys.home_folder() else {
        return Ok(None);
    };
    let config = sys
        .variable("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from)
        .join("git");
    let mut named = None;
    for file in [config.join("config"), home.join(".gitconfig")] {
        if let Some(text) = read_text(sys, &file)?
            && let Some(value) = excludes_file_setting(&text)
        {
            named = Some(value);
        }
    }
    Ok(Some(match named {
        Some(value) => match value.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(value),
        },
        None => config.join("ignore"),
    }))
}

/// The last `excludesFile` of the `[core]` section of a git configuration
/// file, whose section and key names git reads in any case.
fn excludes_file_setting(text: &str) -> Option<String> {
    let mut in_core = false;
    let mut found = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(section) = line.strip_prefix('[') {
            let name = section.split([']', ' ', '"']).next().unwrap_or_default();
            in_core = name.eq_ignore_ascii_case("core");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if in_core && key.trim().eq_ignore_ascii_case("excludesfile") {
            let value = value.trim();
            let value = match value.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or_default(),
                None => value.split(['#', ';']).next().unwrap_or_default().trim(),
            };
            found = Some(value.to_owned()).filter(|value| !value.is_empty());
        }
    }
    found
}

/// The text of the file at `path`, or `None` when nothing is there.
fn read_text(sys: &dyn Sys, path: &Path) -> Result<Option<String>, IgnoreFileError> {
    match sys.read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
        Err(source) => Err(IgnoreFileError {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// `path` with each `..` taking away the name before it, and without `.`.
fn without_dots(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    clean
}

impl Rule {
    /// The rule of one line, or `None` for a blank line, a comment, or a
    /// malformed glob (dropped, as git does).
    fn parse(line: &str, base: &str) -> Option<Self> {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (negated, line) = match line.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (
                false,
                if line.starts_with("\\#") || line.starts_with("\\!") {
                    &line[1..]
                } else {
                    line
                },
            ),
        };
        let (folders_only, line) = match line.strip_suffix('/') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let anchored = line.contains('/');
        let line = line.strip_prefix('/').unwrap_or(line);
        if line.is_empty() {
            return None;
        }
        let matcher = compile_matcher(line, anchored)?;
        Some(Self {
            base: base.to_owned(),
            matcher,
            anchored,
            folders_only,
            negated,
        })
    }

    fn matches(&self, path: &str, kind: EntryKind) -> bool {
        if self.folders_only && kind != EntryKind::Folder {
            return false;
        }
        let below = if self.base.is_empty() {
            Some(path)
        } else {
            path.strip_prefix(self.base.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
        };
        let Some(below) = below else {
            return false;
        };
        let subject = if self.anchored {
            below
        } else {
            below.rsplit('/').next().unwrap_or(below)
        };
        self.matcher.is_match(subject)
    }
}

/// Compiles one normalized ignore pattern into its fastest equivalent matcher.
fn compile_matcher(pattern: &str, anchored: bool) -> Option<Matcher> {
    if !pattern.contains(['*', '?', '[', ']', '\\']) {
        return Some(Matcher::Exact(pattern.to_owned()));
    }
    if !anchored
        && let Some(suffix) = pattern.strip_prefix('*')
        && !suffix.is_empty()
        && !suffix.contains(['*', '?', '[', ']', '\\', '/'])
    {
        return Some(Matcher::Suffix(suffix.to_owned()));
    }
    let escaped = escape_braces(pattern);
    let glob = GlobBuilder::new(&escaped)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .ok()?;
    Some(Matcher::Glob(glob.compile_matcher()))
}

/// Escapes unescaped `{` and `}` so `globset` matches them literally as git's
/// `wildmatch` does rather than treating them as brace alternation.
fn escape_braces(pattern: &str) -> Cow<'_, str> {
    if !pattern.contains(['{', '}']) {
        return Cow::Borrowed(pattern);
    }
    let mut escaped = String::with_capacity(pattern.len() + 4);
    let mut backslash = false;
    for character in pattern.chars() {
        if backslash {
            escaped.push(character);
            backslash = false;
        } else if character == '\\' {
            escaped.push(character);
            backslash = true;
        } else if matches!(character, '{' | '}') {
            escaped.push('\\');
            escaped.push(character);
        } else {
            escaped.push(character);
        }
    }
    Cow::Owned(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_excludes_file_setting_is_read_from_the_core_section_in_any_case() {
        let text = "[user]\n\texcludesfile = /not/this\n[Core]\n\tExcludesFile = ~/.gitignore_global # mine\n";
        assert_eq!(
            excludes_file_setting(text).as_deref(),
            Some("~/.gitignore_global")
        );
        assert_eq!(
            excludes_file_setting("[core]\nexcludesFile = \"/a b/ignore\"\n").as_deref(),
            Some("/a b/ignore")
        );
        assert_eq!(excludes_file_setting("[core]\nautocrlf = true\n"), None);
    }

    fn rules(text: &str) -> IgnoreRules {
        let mut rules = IgnoreRules::default();
        rules.add_text(text, "");
        rules
    }

    #[test]
    fn a_name_without_a_slash_matches_at_any_depth() {
        let rules = rules("node_modules\n*.log\n");
        assert!(rules.ignores("node_modules", EntryKind::Folder));
        assert!(rules.ignores("apps/portal/node_modules", EntryKind::Folder));
        assert!(rules.ignores("a/b/debug.log", EntryKind::File));
        assert!(!rules.ignores("a/b/debug.txt", EntryKind::File));
    }

    #[test]
    fn a_slash_anchors_a_pattern_to_its_folder() {
        let rules = rules("/target\nbuild/out\n");
        assert!(rules.ignores("target", EntryKind::Folder));
        assert!(!rules.ignores("packages/core/target", EntryKind::Folder));
        assert!(rules.ignores("build/out", EntryKind::File));
        assert!(!rules.ignores("x/build/out", EntryKind::File));
    }

    #[test]
    fn a_trailing_slash_matches_folders_only() {
        let rules = rules("cache/\n");
        assert!(rules.ignores("a/cache", EntryKind::Folder));
        assert!(!rules.ignores("a/cache", EntryKind::File));
    }

    #[test]
    fn a_later_negation_re_includes() {
        let rules = rules("*.toml\n!urepo.toml\n");
        assert!(rules.ignores("a/Cargo.toml", EntryKind::File));
        assert!(!rules.ignores("a/urepo.toml", EntryKind::File));
    }

    #[test]
    fn two_stars_cross_folders_and_classes_match_one_character() {
        let rules = rules("docs/**/*.pdf\nlog[0-9]\n**/.urepo/local/\n");
        assert!(rules.ignores("docs/paper.pdf", EntryKind::File));
        assert!(rules.ignores("docs/a/b/paper.pdf", EntryKind::File));
        assert!(rules.ignores("x/log7", EntryKind::File));
        assert!(!rules.ignores("x/logs", EntryKind::File));
        assert!(rules.ignores(".urepo/local", EntryKind::Folder));
        assert!(rules.ignores("hub/backend/.urepo/local", EntryKind::Folder));
        assert!(!rules.ignores("hub/backend/.urepo/local", EntryKind::File));
    }

    #[test]
    fn escaped_hash_and_bang_match_literally() {
        let rules = rules("\\#notes\n\\!important\n");
        assert!(rules.ignores("#notes", EntryKind::File));
        assert!(rules.ignores("!important", EntryKind::File));
    }

    #[test]
    fn a_nested_file_applies_below_its_folder_only() {
        let mut rules = IgnoreRules::default();
        rules.add_text("/generated\n", "apps/portal");
        assert!(rules.ignores("apps/portal/generated", EntryKind::Folder));
        assert!(!rules.ignores("generated", EntryKind::Folder));
        assert!(!rules.ignores("apps/portal/src/generated", EntryKind::Folder));
    }

    #[test]
    fn within_one_file_the_last_matching_pattern_wins() {
        let rules = rules("*.log\n!keep.log\n*.log\n!other.log\n");
        assert!(rules.ignores("keep.log", EntryKind::File));
        assert!(!rules.ignores("other.log", EntryKind::File));
    }

    #[test]
    fn a_deeper_file_overrides_a_shallower_one() {
        let mut rules = rules("*.log\n!notes.txt\n");
        rules.add_text("!keep.log\nnotes.txt\n", "apps");
        assert!(!rules.ignores("apps/keep.log", EntryKind::File));
        assert!(rules.ignores("keep.log", EntryKind::File));
        assert!(rules.ignores("apps/notes.txt", EntryKind::File));
        assert!(!rules.ignores("notes.txt", EntryKind::File));
    }

    #[test]
    fn a_file_inside_an_ignored_folder_cannot_be_re_included() {
        let mut rules = rules("build/\n!build/keep.txt\n");
        rules.add_text("!keep.txt\n", "build");
        assert!(rules.ignores("build", EntryKind::Folder));
        assert!(rules.ignores("build/keep.txt", EntryKind::File));
        assert!(rules.ignores("build/deep/keep.txt", EntryKind::File));
    }

    #[test]
    fn what_is_inside_a_folder_can_be_re_included_when_the_folder_is_not_ignored() {
        let rules = rules("build/**\n!build/keep.txt\n");
        assert!(!rules.ignores("build", EntryKind::Folder));
        assert!(rules.ignores("build/other.txt", EntryKind::File));
        assert!(!rules.ignores("build/keep.txt", EntryKind::File));
    }

    #[test]
    fn the_exclude_file_yields_to_every_gitignore() {
        let mut world = urepo_sys::sim::World::new(0);
        world
            .files_mut()
            .write("/work/.git/info/exclude", "*.tmp\n!local.env\n");
        world
            .files_mut()
            .write("/work/.gitignore", "!keep.tmp\n*.env\n");
        world
            .files_mut()
            .write("/work/apps/.gitignore", "!apps.env\n");
        let rules = world
            .run(async |sys| IgnoreRules::above(sys, Path::new("/work"), "apps"))
            .finished()
            .expect("the run is not killed")
            .expect("the files are readable");
        assert!(rules.ignores("a.tmp", EntryKind::File));
        assert!(!rules.ignores("keep.tmp", EntryKind::File));
        assert!(rules.ignores("local.env", EntryKind::File));
        assert!(!rules.ignores("apps/apps.env", EntryKind::File));
    }

    /// The exclude file `push_exclude` reads in a world of `files`, as the
    /// path its reported name names, and whether `a.tmp` is ignored after it.
    fn excluded_in(files: &[(&str, &str)]) -> (Option<PathBuf>, bool) {
        let mut world = urepo_sys::sim::World::new(0);
        for &(path, text) in files {
            world.files_mut().write(path, text);
        }
        let mut rules = IgnoreRules::default();
        let name = world
            .run(async |sys| rules.push_exclude(sys, Path::new("/work/linked")))
            .finished()
            .expect("the run is not killed")
            .expect("the files are readable");
        (
            name.map(PathBuf::from),
            rules.ignores("a.tmp", EntryKind::File),
        )
    }

    #[test]
    fn a_linked_worktree_reads_the_exclude_file_it_shares() {
        let found = excluded_in(&[
            (
                "/work/linked/.git",
                "gitdir: /work/main/.git/worktrees/linked\n",
            ),
            ("/work/main/.git/worktrees/linked/commondir", "../..\n"),
            ("/work/main/.git/info/exclude", "*.tmp\n"),
        ]);
        assert_eq!(
            found,
            (Some(PathBuf::from("/work/main/.git/info/exclude")), true)
        );
    }

    #[test]
    fn a_submodule_reads_the_exclude_file_of_its_own_git_folder() {
        let found = excluded_in(&[
            ("/work/linked/.git", "gitdir: ../.git/modules/linked\n"),
            ("/work/.git/modules/linked/info/exclude", "*.tmp\n"),
        ]);
        assert_eq!(
            found,
            (
                Some(PathBuf::from("/work/.git/modules/linked/info/exclude")),
                true
            )
        );
    }

    #[test]
    fn a_checkout_without_an_exclude_file_has_no_exclude_rules() {
        let missing = excluded_in(&[("/work/linked/src/a.rs", "")]);
        assert_eq!(missing, (None, false));
        let no_gitdir = excluded_in(&[("/work/linked/.git", "not a pointer\n")]);
        assert_eq!(no_gitdir, (None, false));
        let no_file = excluded_in(&[("/work/linked/.git", "gitdir: /work/gone\n")]);
        assert_eq!(no_file, (None, false));
    }

    #[test]
    fn mark_and_truncate_unwind_nested_rules() {
        let mut rules = rules("*.log\n");
        let mark = rules.mark();
        rules.add_text("!keep.log\n", "apps");
        assert!(!rules.ignores("apps/keep.log", EntryKind::File));
        rules.truncate(mark);
        assert!(rules.ignores("apps/keep.log", EntryKind::File));
    }

    #[test]
    fn braces_are_matched_literally_as_git_does() {
        let rules = rules("{a,b}.tmp\nopen{.log\nclose}.log\n");
        assert!(rules.ignores("{a,b}.tmp", EntryKind::File));
        assert!(!rules.ignores("a.tmp", EntryKind::File));
        assert!(!rules.ignores("b.tmp", EntryKind::File));
        assert!(rules.ignores("open{.log", EntryKind::File));
        assert!(rules.ignores("close}.log", EntryKind::File));
    }

    #[test]
    fn ignores_entry_checks_the_path_itself_without_ancestor_rechecks() {
        let rules = rules("target/\n*.log\n!keep.log\n");
        assert!(rules.ignores_entry("a/target", EntryKind::Folder));
        assert!(!rules.ignores_entry("a/target/keep.log", EntryKind::File));
        assert!(rules.ignores("a/target/keep.log", EntryKind::File));
        assert!(rules.ignores_entry("a/debug.log", EntryKind::File));
        assert!(!rules.ignores_entry("a/keep.log", EntryKind::File));
    }
}
