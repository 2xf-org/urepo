//! The made-up tools of the tests, and how a test installs them. The known
//! tools come from a mirror, the folder `archives` beside the repository,
//! that the variable `UREPO_TOOLS_URL` of each command names, so no test
//! downloads a real tool. The mirror holds an archive of each pinned known
//! tool for each platform, at the address that urepo knows, and the lists of
//! checksums beside them. Each program of an archive runs the stand-in
//! program of the same name. A home of a test has `urepo` in
//! `~/.urepo/bin`, and the urepo that the repository pins, which is the
//! built `urepo`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use urepo_api::Config;
use urepo_core::tool::known;
use urepo_sys::Platform;

use crate::support::Repo;

/// The programs.
pub(super) const PROGRAMS: &[&str] = &[];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// What the programs do beside their log.
pub(super) const BEHAVIOUR: &str = "";

/// The tag of each tool that a tag addresses.
const TAG: &str = "20250101";

/// The variable that names the mirror, and its value for `outside`.
pub(crate) fn mirror(outside: &Path) -> (&'static str, String) {
    (
        urepo_core::tool::MIRROR,
        format!("file://{}", outside.join("archives").display()),
    )
}

/// Writes the archives of the pinned known tools into the mirror, prepares
/// the home of `repo`, and writes `urepo.lock` with `urepo install` in a
/// home of its own, so that a task installs its tools on first use. It
/// does nothing for a repository with no `urepo.toml`.
pub(crate) fn prepare(repo: &Repo) {
    if !repo.root().join("urepo.toml").is_file() {
        return;
    }
    publish_pins(repo);
    lock_urepo(repo);
    prepare_home(repo, &repo.outside().join("home"));
    install_in(repo, &repo.outside().join("setup-home"));
}

/// Writes into the mirror the archives of each known tool that
/// `urepo.toml` of `repo` pins, at its pinned version.
pub(crate) fn publish_pins(repo: &Repo) {
    fs::create_dir_all(repo.outside().join("archives")).expect("a folder is made");
    let file = fs::read_to_string(repo.root().join("urepo.toml")).unwrap_or_default();
    for (tool, version) in pins(&file) {
        publish(repo, &tool, &version, None);
    }
    if let Some(version) = pin_of(repo) {
        publish_urepo(repo, &version);
    }
}

/// Writes into the mirror the archive of urepo `version` for this machine,
/// whose program runs the built `urepo`, with the list of checksums that
/// names it.
fn publish_urepo(repo: &Repo, version: &str) {
    let built = Path::new(env!("CARGO_BIN_EXE_urepo"));
    let name = format!("urepo-v{version}-{}", target());
    let program = format!("#!/bin/sh\nexec '{}' \"$@\"\n", built.display());
    let bytes = tar_gz(&[(format!("{name}/urepo"), program.into_bytes(), 0o755)]);
    let folder = repo
        .outside()
        .join("archives/github.com/2xf-org/urepo/releases/download")
        .join(format!("v{version}"));
    write(&folder.join(format!("{name}.tar.gz")), &bytes);
    let sums = format!("{}  {name}.tar.gz\n", checksum(&bytes));
    write(&folder.join("SHA256SUMS"), sums.as_bytes());
}

/// The target of this machine in the names of the archives of urepo.
fn target() -> &'static str {
    match (std::env::consts::ARCH, std::env::consts::OS) {
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("aarch64", _) => "aarch64-unknown-linux-gnu",
        _ => "x86_64-unknown-linux-gnu",
    }
}

/// Each `<tool> = "<version>"` line of `file` whose tool is a known tool.
fn pins(file: &str) -> Vec<(String, String)> {
    let names = known::names();
    file.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let name = name.trim();
            names
                .contains(&name)
                .then(|| (name.to_owned(), value.trim().trim_matches('"').to_owned()))
        })
        .collect()
}

/// The path in the mirror of `outside` of the address `url`.
fn in_mirror(outside: &Path, url: &str) -> PathBuf {
    let rest = url.strip_prefix("https://").expect("a known address");
    outside.join("archives").join(rest)
}

/// Writes an archive of `version` of the known tool `tool` for each
/// platform into the mirror, with `extra` as one more file when it is
/// given, and the lists of checksums and of tags that name them.
fn publish(repo: &Repo, tool: &str, version: &str, extra: Option<&str>) {
    let outside = repo.outside();
    let source = known::source(&Config::default(), tool).expect("a known tool");
    let tag = source.tags().map(|tags| {
        let list = format!("[{{\"name\": \"{TAG}\"}}]");
        write(&in_mirror(outside, tags), list.as_bytes());
        TAG
    });
    let mut lists: BTreeMap<PathBuf, String> = BTreeMap::new();
    for platform in Platform::ALL {
        let Some(archive) = source.archive(version, tag, platform) else {
            continue;
        };
        let folder = archive
            .bin
            .as_ref()
            .and_then(|bin| bin.first().cloned())
            .unwrap_or_else(|| PathBuf::from("bin"));
        let bytes = made(
            &outside.join("bin"),
            &folder,
            &source.programs,
            archive.url.ends_with(".zip"),
            extra,
        );
        let sum = checksum(&bytes);
        write(&in_mirror(outside, &archive.url), &bytes);
        if let Some(list) = &archive.checksums {
            let name = archive.url.rsplit('/').next().expect("a file name");
            lists
                .entry(in_mirror(outside, list))
                .or_default()
                .push_str(&format!("{sum}  {name}\n"));
        }
    }
    for (path, text) in lists {
        write(&path, text.as_bytes());
    }
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("a file is in a folder")).expect("a folder is made");
    fs::write(path, bytes).expect("a file is written");
}

/// The SHA-256 checksum of `bytes`, from `shasum`, as the lists write it.
fn checksum(bytes: &[u8]) -> String {
    let mut child = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("shasum starts");
    child
        .stdin
        .take()
        .expect("an input")
        .write_all(bytes)
        .expect("the bytes are written");
    let output = child.wait_with_output().expect("shasum ends");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .expect("a checksum")
        .to_owned()
}

/// Writes `urepo.lock` with the archives of the urepo that `urepo.toml`
/// pins, as a lock that was written from its release holds them, so no
/// test downloads `SHA256SUMS` of a real release. The home of a test has
/// that urepo already, so no test downloads its archive either.
fn lock_urepo(repo: &Repo) {
    let Some(pin) = pin_of(repo) else {
        return;
    };
    let platforms = [
        ("linux-x86_64", "x86_64-unknown-linux-gnu", "tar.gz"),
        ("linux-aarch64", "aarch64-unknown-linux-gnu", "tar.gz"),
        ("macos-x86_64", "x86_64-apple-darwin", "tar.gz"),
        ("macos-aarch64", "aarch64-apple-darwin", "tar.gz"),
        ("windows-x86_64", "x86_64-pc-windows-msvc", "zip"),
        ("windows-aarch64", "x86_64-pc-windows-msvc", "zip"),
    ];
    let entries: String = platforms
        .iter()
        .map(|(platform, target, format)| {
            format!(
                "[[archive]]\ntool = \"urepo\"\nversion = \"{pin}\"\nplatform = \"{platform}\"\nurl = \"https://github.com/2xf-org/urepo/releases/download/v{pin}/urepo-v{pin}-{target}.{format}\"\nsha256 = \"{}\"\n\n",
                "0".repeat(64)
            )
        })
        .collect();
    fs::write(repo.root().join("urepo.lock"), entries).expect("the lock is written");
}

/// The version of urepo that `urepo.toml` of `repo` pins.
fn pin_of(repo: &Repo) -> Option<String> {
    let file = fs::read_to_string(repo.root().join("urepo.toml")).unwrap_or_default();
    file.lines()
        .find_map(|line| line.strip_prefix("urepo"))
        .and_then(|rest| rest.trim_start().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"').to_owned())
}

/// Writes the archive of a tool `[tool.<tool>]` beside `repo`, with
/// `programs`, each of which runs the stand-in of its name, and returns the
/// `[tool.<name>]` table that names it.
pub(crate) fn serve(repo: &Repo, tool: &str, programs: &[&str]) -> String {
    let archives = repo.outside().join("tables");
    let path = archives.join(format!("{tool}.zip"));
    let programs: Vec<String> = programs.iter().map(|&name| name.to_owned()).collect();
    write(
        &path,
        &made(
            &repo.outside().join("bin"),
            Path::new("bin"),
            &programs,
            true,
            None,
        ),
    );
    let names: Vec<String> = programs.iter().map(|name| format!("\"{name}\"")).collect();
    format!(
        "\n[tool.{tool}]\nurl      = \"file://{}\"\nprograms = [{}]\n",
        path.display(),
        names.join(", ")
    )
}

/// Writes a new archive of the pinned known tool `tool` into the mirror:
/// the same programs, and one more file, so the archive has another
/// checksum at the same version.
pub(crate) fn rebuild(repo: &Repo, tool: &str) {
    let file = fs::read_to_string(repo.root().join("urepo.toml")).unwrap_or_default();
    let (_, version) = pins(&file)
        .into_iter()
        .find(|(name, _)| name == tool)
        .expect("a pinned known tool");
    publish(repo, tool, &version, Some("rebuilt\n"));
}

/// An archive with `<folder>/<program>` for each of `programs`, which runs
/// the stand-in of that name in `stand_ins`, and the file `NOTES` with
/// `extra` when it is given.
fn made(
    stand_ins: &Path,
    folder: &Path,
    programs: &[String],
    zip: bool,
    extra: Option<&str>,
) -> Vec<u8> {
    let mut files: Vec<(String, Vec<u8>, u32)> = programs
        .iter()
        .map(|program| {
            let script = format!(
                "#!/bin/sh\nexec '{}' \"$@\"\n",
                stand_ins.join(program).display()
            );
            (
                folder.join(program).to_string_lossy().into_owned(),
                script.into_bytes(),
                0o755,
            )
        })
        .collect();
    if let Some(extra) = extra {
        files.push(("NOTES".to_owned(), extra.as_bytes().to_vec(), 0o644));
    }
    if zip {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut bytes);
        for (path, contents, mode) in &files {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            writer
                .start_file(path.as_str(), options)
                .expect("an entry starts");
            writer.write_all(contents).expect("an entry is written");
        }
        writer.finish().expect("the archive ends");
        return bytes.into_inner();
    }
    tar_gz(&files)
}

/// A `.tar.gz` of `files`, each a path, its bytes, and its mode.
fn tar_gz(files: &[(String, Vec<u8>, u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, contents, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(*mode);
        header.set_mtime(0);
        header.set_cksum();
        builder
            .append_data(&mut header, path, contents.as_slice())
            .expect("an entry is written");
    }
    builder
        .into_inner()
        .and_then(flate2::write::GzEncoder::finish)
        .expect("the archive ends")
}

/// Gives `home` the folder `~/.urepo/bin` with `urepo`, and the urepo that
/// `urepo.toml` of `repo` pins, both as the built `urepo`.
pub(crate) fn prepare_home(repo: &Repo, home: &Path) {
    let built = Path::new(env!("CARGO_BIN_EXE_urepo"));
    let bin = home.join(".urepo/bin");
    fs::create_dir_all(&bin).expect("a folder is made");
    link(built, &bin.join("urepo"));
    if let Some(pin) = pin_of(repo) {
        let program = pinned_program(home, &pin);
        fs::create_dir_all(program.parent().expect("a program is in a folder"))
            .expect("a folder is made");
        link(built, &program);
    }
}

/// Where urepo keeps the pinned urepo `version` in `home`.
fn pinned_program(home: &Path, version: &str) -> PathBuf {
    let target = target();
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
    let (variable, value) = mirror(repo.outside());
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
        .env(variable, value)
        .output()
        .expect("the entry starts");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code().unwrap_or(-1), printed)
}
