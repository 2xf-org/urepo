//! A temporary workspace, the ready workspaces the command's tests use, and
//! a run of `urepo` in one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use super::binary::{self, Run};

/// Listing 2 of the specification: a complete root file.
pub(crate) const LISTING_2: &str =
    include_str!("../../../../../crates/core/tests/fixtures/listing-2.toml");

/// An explicit workspace: no extension, and three projects in project files
/// alone, so that no external program runs. `web` depends on `core` and
/// `docs`, `web:build` waits for `^build`, and `web` pins another `node`
/// than the root.
pub(crate) fn explicit_workspace() -> Workspace {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n\n[tools]\nnode = \"24.18.0\"\n",
    );
    workspace.write(
        "packages/core/urepo.toml",
        "[project]\nname = \"core\"\n\n[task.build]\nrun = \"echo core\"\ndescription = \"Build the core\"\n",
    );
    workspace.write(
        "packages/docs/urepo.toml",
        "[project]\nname = \"docs\"\n\n[task.build]\nrun = \"echo docs\"\n",
    );
    workspace.write(
        "apps/web/urepo.toml",
        "[project]\nname = \"web\"\ndepends = [\"core\", \"docs\"]\n\n[tools]\nnode = \"22.4.0\"\n\n[task.build]\nrun = \"echo web\"\nafter = [\"^build\"]\ndescription = \"Build the site\"\n\n[task.test]\nrun = \"echo test\"\nafter = [\"build\"]\n",
    );
    workspace
}

/// A workspace of three explicit projects whose tasks are real `sh` commands:
/// `lib:build` copies `in.txt` to `out.txt`, `app:build` waits for the
/// build of `lib` and copies its own `in.txt`, and `docs:build` copies
/// another file. Each build also appends a line to `ran.log` of the workspace,
/// so that a test can count how many times a command really ran.
pub(crate) fn running_workspace() -> Workspace {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n");
    for (project, depends, after) in [
        ("lib", "", ""),
        ("app", "depends = [\"lib\"]\n", "after = [\"^build\"]\n"),
        ("docs", "", ""),
    ] {
        workspace.write(
            &format!("{project}/urepo.toml"),
            &format!(
                "[project]\nname = \"{project}\"\n{depends}\n[task.build]\nrun = \"cat in.txt > out.txt && echo {project} >> ../ran.log\"\ninputs = [\"in.txt\"]\noutputs = [\"out.txt\"]\n{after}"
            ),
        );
        workspace.write(&format!("{project}/in.txt"), "one\n");
    }
    workspace
}

/// A Cargo workspace of two crates, `base` and `app`, where `app` depends on
/// `base`; `None` when `cargo` is not on the path, so that the test skips.
pub(crate) fn cargo_workspace() -> Option<Workspace> {
    Command::new("cargo").arg("--version").output().ok()?;
    let workspace = Workspace::new();
    workspace.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/base\", \"crates/app\"]\nresolver = \"2\"\n",
    );
    workspace.write(
        "crates/base/Cargo.toml",
        "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    workspace.write("crates/base/src/lib.rs", "");
    workspace.write(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbase = { path = \"../base\" }\n",
    );
    workspace.write("crates/app/src/lib.rs", "");
    Some(workspace)
}

/// A folder on disk that stands for a workspace, removed when dropped.
pub(crate) struct Workspace {
    folder: TempDir,
}

impl Workspace {
    /// An empty folder.
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::Builder::new()
                .prefix("workspace-")
                .tempdir()
                .expect("a temporary folder"),
        }
    }

    /// A folder with `text` as its root file.
    pub(crate) fn with_root(text: &str) -> Self {
        let workspace = Self::new();
        workspace.write(".urepo/urepo.toml", text);
        workspace
    }

    /// A folder with Listing 2 pinned to this binary's version.
    pub(crate) fn listing_2() -> Self {
        let version = env!("CARGO_PKG_VERSION");
        let mut root = String::with_capacity(LISTING_2.len());
        for line in LISTING_2.lines() {
            if line.starts_with("urepo") {
                root.push_str(&format!("urepo    = \"{version}\"\n"));
            } else {
                root.push_str(line);
                root.push('\n');
            }
        }
        Self::with_root(&root)
    }

    /// Writes the lock file that `urepo config check` accepts for these tools: it
    /// pins the running `urepo` version with a checksum for every platform and
    /// locks each tool at the address the catalog gives.
    pub(crate) fn pin(&self, tools: &[(&str, &str)]) {
        let platforms = [
            "linux-x86_64",
            "linux-aarch64",
            "macos-x86_64",
            "macos-aarch64",
            "windows-x86_64",
            "windows-aarch64",
        ];
        let version = env!("CARGO_PKG_VERSION");
        let hash = format!("sha256:{}", "a".repeat(64));
        let mut text = format!("v = 1\n\n[urepo]\nversion = \"{version}\"\n\n[urepo.checksums]\n");
        for platform in platforms {
            text.push_str(&format!("{platform} = \"{hash}\"\n"));
        }
        let catalog = urepo_core::tool::Catalog::bundled();
        for (tool, version) in tools {
            for platform in platforms {
                let source = catalog.source(
                    &tool.parse().expect("a tool"),
                    &version.parse().expect("a version"),
                    platform.parse::<urepo_sys::Platform>().expect("a platform"),
                );
                if let Ok(source) = source {
                    text.push_str(&format!(
                        "\n[tools.{tool}.\"{version}\".{platform}]\nurl = \"{}\"\nhash = \"{hash}\"\n",
                        source.url
                    ));
                }
            }
        }
        self.write(".urepo/urepo.lock", &text);
    }

    /// The lines of `ran.log`, one for each time a build command ran.
    pub(crate) fn ran(&self) -> Vec<String> {
        fs::read_to_string(self.folder.path().join("ran.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The folder.
    pub(crate) fn path(&self) -> &Path {
        self.folder.path()
    }

    /// Writes `text` to `path` below the folder, creating the folders on the way.
    pub(crate) fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file has a folder")).expect("folders");
        fs::write(&path, text).expect("the file");
        path
    }

    /// Runs `urepo` with `arguments` in the folder.
    pub(crate) fn urepo(&self, arguments: &[&str]) -> Run {
        self.urepo_in(Path::new("."), arguments)
    }

    /// Runs `urepo` with `arguments` in `folder`, relative to the workspace.
    pub(crate) fn urepo_in(&self, folder: &Path, arguments: &[&str]) -> Run {
        self.run(folder, arguments, &[])
    }

    /// Runs `urepo` with `arguments` in the folder and with these variables set.
    pub(crate) fn urepo_with(&self, arguments: &[&str], variables: &[(&str, &str)]) -> Run {
        self.run(Path::new("."), arguments, variables)
    }

    /// `urepo` ready to start with `arguments` in `folder`, relative to the
    /// workspace, with the workspace as its `HOME`.
    pub(crate) fn command(&self, folder: &Path, arguments: &[&str]) -> Command {
        binary::command(
            &self.folder.path().join(folder),
            self.folder.path(),
            arguments,
        )
    }

    fn run(&self, folder: &Path, arguments: &[&str], variables: &[(&str, &str)]) -> Run {
        let mut command = self.command(folder, arguments);
        command.envs(variables.iter().copied());
        Run::of(command)
    }
}
