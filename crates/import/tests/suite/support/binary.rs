//! A run of the built `urepo-import` in a temporary workspace whose home
//! folder is its own.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// A temporary workspace, removed when dropped.
pub(crate) struct Workspace {
    root: TempDir,
    home: TempDir,
}

/// How one run ended.
#[derive(Debug)]
pub(crate) struct Run {
    /// The exit status.
    pub(crate) status: i32,
    /// What it printed on standard output.
    pub(crate) stdout: String,
    /// What it printed on standard error.
    pub(crate) stderr: String,
}

impl Workspace {
    /// A workspace whose root file is `root`.
    pub(crate) fn with_root(root: &str) -> Self {
        let workspace = Self {
            root: TempDir::new().expect("a temporary folder"),
            home: TempDir::new().expect("a temporary home"),
        };
        workspace.write(".urepo/urepo.toml", root);
        workspace
    }

    /// The workspace root.
    pub(crate) fn path(&self) -> &Path {
        self.root.path()
    }

    /// Writes `text` to `relative`, creating its folders.
    pub(crate) fn write(&self, relative: &str, text: &str) {
        let path = self.path().join(relative);
        fs::create_dir_all(path.parent().expect("a file has a folder")).expect("folders");
        fs::write(path, text).expect("the file is written");
    }

    /// The text of `relative`.
    pub(crate) fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path().join(relative)).expect("the file is readable")
    }

    /// Runs `urepo-import` with `arguments` at the workspace root, with no
    /// variable that reaches GitHub or a bucket.
    pub(crate) fn import(&self, arguments: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_urepo-import"));
        for name in [
            "GITHUB_TOKEN",
            "GH_TOKEN",
            "GITHUB_ACTIONS",
            "AWS_ACCESS_KEY_ID",
        ] {
            command.env_remove(name);
        }
        let output = command
            .args(arguments)
            .current_dir(self.path())
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .output()
            .expect("urepo-import runs");
        Run {
            status: output
                .status
                .code()
                .expect("urepo-import ends with a status"),
            stdout: String::from_utf8(output.stdout).expect("text on standard output"),
            stderr: String::from_utf8(output.stderr).expect("text on standard error"),
        }
    }
}
