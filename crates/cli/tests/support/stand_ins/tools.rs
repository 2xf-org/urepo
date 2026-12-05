//! The made-up tools of the tests, and how a test installs them. Each tool
//! is a `.zip` in the folder `archives` beside the repository, which a
//! `[tool.<name>]` of `urepo.toml` names, so no test downloads a real tool.
//! Each program of an archive runs the stand-in program of the same name.
//! A home of a test has `urepo` in `~/.urepo/bin`, and the urepo that the
//! repository pins, which is the built `urepo`.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::support::Repo;

/// The programs.
pub(super) const PROGRAMS: &[&str] = &[];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// What the programs do beside their log.
pub(super) const BEHAVIOUR: &str = "";

/// The tools that urepo knows, with the names of their programs.
const TOOLS: [(&str, &[&str]); 8] = [
    ("bun", &["bun", "bunx"]),
    ("cargo-nextest", &["cargo-nextest"]),
    ("node", &["node", "npm", "npx", "corepack"]),
    ("pnpm", &["pnpm"]),
    ("pulumi", &["pulumi"]),
    ("python", &["python", "python3", "pip", "pip3"]),
    ("railway", &["railway"]),
    ("uv", &["uv", "uvx"]),
];

/// Writes the archives of the tools, names them in `urepo.toml`, prepares
/// the home of `repo`, and writes `urepo.lock` with `urepo install` in a
/// home of its own, so that a task installs its tools on first use. It
/// does nothing for a repository with no `urepo.toml`.
pub(crate) fn prepare(repo: &Repo) {
    if !repo.root().join("urepo.toml").is_file() {
        return;
    }
    let tables: String = TOOLS
        .iter()
        .map(|(tool, programs)| serve(repo, tool, programs))
        .collect();
    repo.append("urepo.toml", &tables);
    prepare_home(repo, &repo.outside().join("home"));
    install_in(repo, &repo.outside().join("setup-home"));
}

/// Writes the archive of the made-up tool `tool` beside `repo`, with
/// `programs`, each of which runs the stand-in of its name, and returns the
/// `[tool.<name>]` table that names it.
pub(crate) fn serve(repo: &Repo, tool: &str, programs: &[&str]) -> String {
    let archives = repo.outside().join("archives");
    fs::create_dir_all(&archives).expect("a folder is made");
    let path = archives.join(format!("{tool}.zip"));
    fs::write(&path, archive(&repo.outside().join("bin"), programs))
        .expect("an archive is written");
    let names: Vec<String> = programs.iter().map(|name| format!("\"{name}\"")).collect();
    format!(
        "\n[tool.{tool}]\nurl      = \"file://{}\"\nprograms = [{}]\n",
        path.display(),
        names.join(", ")
    )
}

/// Writes a new archive of the made-up tool `tool` of [`TOOLS`] at its
/// address: the same programs, and one more file, so the archive has
/// another checksum at the same version.
pub(crate) fn rebuild(repo: &Repo, tool: &str) {
    let (_, programs) = TOOLS
        .iter()
        .find(|(name, _)| *name == tool)
        .expect("a made-up tool");
    let bytes = archive(&repo.outside().join("bin"), programs);
    let path = repo.outside().join("archives").join(format!("{tool}.zip"));
    let mut writer = zip::ZipWriter::new_append(std::io::Cursor::new(bytes)).expect("a zip opens");
    writer
        .start_file("NOTES", zip::write::SimpleFileOptions::default())
        .expect("an entry starts");
    writer.write_all(b"rebuilt\n").expect("an entry is written");
    let bytes = writer.finish().expect("the archive ends").into_inner();
    fs::write(path, bytes).expect("an archive is written");
}

/// A `.zip` with `bin/<program>` for each of `programs`, which runs the
/// stand-in of that name in `stand_ins`.
fn archive(stand_ins: &Path, programs: &[&str]) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut bytes);
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for program in programs {
        writer
            .start_file(format!("bin/{program}"), options)
            .expect("an entry starts");
        let script = format!(
            "#!/bin/sh\nexec '{}' \"$@\"\n",
            stand_ins.join(program).display()
        );
        writer
            .write_all(script.as_bytes())
            .expect("an entry is written");
    }
    writer.finish().expect("the archive ends");
    bytes.into_inner()
}

/// Gives `home` the folder `~/.urepo/bin` with `urepo`, and the urepo that
/// `urepo.toml` of `repo` pins, both as the built `urepo`.
pub(crate) fn prepare_home(repo: &Repo, home: &Path) {
    let built = Path::new(env!("CARGO_BIN_EXE_urepo"));
    let bin = home.join(".urepo/bin");
    fs::create_dir_all(&bin).expect("a folder is made");
    link(built, &bin.join("urepo"));
    let file = fs::read_to_string(repo.root().join("urepo.toml")).unwrap_or_default();
    let pin = file
        .lines()
        .find_map(|line| line.strip_prefix("urepo"))
        .and_then(|rest| rest.trim_start().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"').to_owned());
    if let Some(pin) = pin {
        let program = pinned_program(home, &pin);
        fs::create_dir_all(program.parent().expect("a program is in a folder"))
            .expect("a folder is made");
        link(built, &program);
    }
}

/// Where urepo keeps the pinned urepo `version` in `home`.
fn pinned_program(home: &Path, version: &str) -> PathBuf {
    let target = match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("aarch64", _) => "aarch64-unknown-linux-gnu",
        _ => "x86_64-unknown-linux-gnu",
    };
    home.join(".urepo/versions")
        .join(version)
        .join(format!("urepo-v{version}-{target}"))
        .join("urepo")
}

/// Makes `link` a symbolic link to `target`, in place of one there.
fn link(target: &Path, link: &Path) {
    let _ = fs::remove_file(link);
    std::os::unix::fs::symlink(target, link).expect("a link is made");
}

/// `urepo install` in `home`, which must pass.
pub(crate) fn install_in(repo: &Repo, home: &Path) {
    prepare_home(repo, home);
    let home = home.display().to_string();
    let run = repo.urepo_with(&["install"], &[("HOME", &home)]);
    assert_eq!(run.status, 0, "{}", run.both());
}

/// Runs the entry `name` of `~/.urepo/bin` of the home `home` of `repo` in
/// `folder`, with `arguments`, and returns its exit status and what it
/// printed. The stand-ins come after the entries on `PATH`.
pub(crate) fn entry(
    repo: &Repo,
    home: &Path,
    folder: &Path,
    name: &str,
    arguments: &[String],
) -> (i32, String) {
    let bin = home.join(".urepo/bin");
    let output = Command::new(bin.join(name))
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .env(
            "PATH",
            format!(
                "{}:{}:/usr/bin:/bin",
                bin.display(),
                repo.outside().join("bin").display()
            ),
        )
        .env("HOME", home)
        .output()
        .expect("the entry starts");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code().unwrap_or(-1), printed)
}
