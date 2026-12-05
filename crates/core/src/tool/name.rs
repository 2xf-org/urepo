//! What a name of `~/.urepo/bin` runs: the pinned program inside a
//! repository, or the next program of that name on `PATH` outside one, or
//! for a name that no pinned tool of the repository has.
//!
//! A name runs only a known tool as urepo ships it. A repository whose
//! `[tool.<name>]` replaces the address of a known tool gives that tool to
//! its tasks, and the names of the tool step aside there and say so.
//!
//! A name never writes `urepo.lock`. It installs a pinned tool that the lock
//! holds the first time that it needs it.

use std::path::{Path, PathBuf};

use urepo_api::{Config, FILE, Tool};
use urepo_sys::Sys;

use crate::tool::entries;
use crate::tool::error::ToolError;
use crate::tool::installed;
use crate::tool::known;
use crate::tool::lock::Lock;

/// The repository that a name runs in.
pub struct Here<'here> {
    /// The folder of `urepo.toml`.
    pub root: &'here Path,
    /// The file.
    pub config: &'here Config,
    /// The pins of the project of the folder, which win over `[tools]`.
    pub project: &'here [Tool],
}

/// The program that a name runs, and the `PATH` that it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The program.
    pub program: PathBuf,
    /// The `PATH` of the program, with no folder of `~/.urepo/bin`.
    pub path: String,
    /// The line that says why the name steps aside, when the repository
    /// replaces the address of its tool.
    pub aside: Option<String>,
}

/// The root of the repository that holds `folder`: the highest folder with
/// a `urepo.toml`, from `folder` up to the top of its git repository. `None`
/// outside a git repository, or when no `urepo.toml` is there.
///
/// # Errors
///
/// When the machine refuses to look.
pub fn root_of(sys: &dyn Sys, folder: &Path) -> Result<Option<PathBuf>, ToolError> {
    let mut found = None;
    for ancestor in folder.ancestors() {
        if sys.metadata(&ancestor.join(FILE))?.is_some() {
            found = Some(ancestor.to_path_buf());
        }
        if sys.metadata(&ancestor.join(".git"))?.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// What the name `name` runs in `here`, or outside a repository when it is
/// `None`. `Ok(None)` when no program has the name.
///
/// # Errors
///
/// [`ToolError::Behind`] when the lock does not hold the pin of the tool,
/// and the errors of its install.
pub async fn find(
    sys: &dyn Sys,
    home: &Path,
    name: &str,
    here: Option<&Here<'_>>,
) -> Result<Option<Found>, ToolError> {
    let shell = shell_path(sys, home);
    let separator = sys.platform().operating_system.path_separator();
    let mut aside = None;
    if let Some(here) = here {
        match known::shipped_with(here.config, name) {
            Ok(Some(_)) => {
                if let Some((program, mut folders)) = pinned(sys, home, name, here).await? {
                    folders.extend(shell.iter().map(PathBuf::from));
                    let path = folders
                        .iter()
                        .map(|folder| folder.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(separator);
                    return Ok(Some(Found {
                        program,
                        path,
                        aside: None,
                    }));
                }
            }
            Ok(None) => {}
            Err(tool) => {
                aside = Some(format!(
                    "{name} runs the next {name} on PATH here: [tool.{tool}] of urepo.toml gives tasks their own {tool}"
                ));
            }
        }
    }
    let program = shell
        .iter()
        .find_map(|folder| installed::program_in(sys, Path::new(folder), name));
    Ok(program.map(|program| Found {
        program,
        path: shell.join(separator),
        aside,
    }))
}

/// The folders of the `PATH` of the caller, without `~/.urepo/bin`, so that
/// a name never calls itself, nor the entries of another tool manager that
/// call it back.
fn shell_path(sys: &dyn Sys, home: &Path) -> Vec<String> {
    let entries = entries::folder(home);
    let separator = sys.platform().operating_system.path_separator();
    sys.variable("PATH")
        .unwrap_or_default()
        .split(separator)
        .filter(|folder| !folder.is_empty())
        .filter(|folder| Path::new(folder.trim_end_matches(['/', '\\'])) != entries)
        .map(str::to_owned)
        .collect()
}

/// The pinned program `name` of `here`, with the folders of each installed
/// pinned tool, or `None` when no pinned tool has the name.
async fn pinned(
    sys: &dyn Sys,
    home: &Path,
    name: &str,
    here: &Here<'_>,
) -> Result<Option<(PathBuf, Vec<PathBuf>)>, ToolError> {
    let mut pins: Vec<Tool> = here
        .config
        .tools
        .iter()
        .filter(|pin| here.project.iter().all(|own| own.name != pin.name))
        .chain(here.project)
        .cloned()
        .collect();
    pins.sort();
    let lock = Lock::read(sys, here.root)?;
    let platform = sys.platform();
    let mut program = None;
    let mut folders = Vec::new();
    for pin in &pins {
        if !known::is_shipped(here.config, &pin.name) {
            continue;
        }
        let Ok(source) = known::source(here.config, &pin.name) else {
            continue;
        };
        let Some(locked) = lock.archive(&pin.name, &pin.version, platform) else {
            if program.is_none() && source.programs.iter().any(|known| known == name) {
                if lock.holds(&pin.name, &pin.version) {
                    return Err(ToolError::NoBuild {
                        tool: pin.name.clone(),
                        version: pin.version.clone(),
                        platform: platform.to_string(),
                    });
                }
                return Err(ToolError::Behind {
                    pins: vec![format!("{} {}", pin.name, pin.version)],
                    fix: "urepo install".to_owned(),
                });
            }
            continue;
        };
        let wanted = program.is_none() && source.programs.iter().any(|known| known == name);
        if wanted {
            installed::install(sys, home, locked).await?;
        } else if !installed::is_installed(sys, home, locked)? {
            continue;
        }
        let bin = installed::bin(sys, here.config, home, locked)?;
        if program.is_none() {
            program = bin
                .iter()
                .find_map(|folder| installed::program_in(sys, folder, name));
        }
        folders.extend(bin);
    }
    Ok(program.map(|program| (program, folders)))
}

#[cfg(test)]
mod tests {
    use urepo_api::ToolSource;
    use urepo_sys::sim::World;

    use super::*;
    use crate::tool::MIRROR;
    use crate::tool::archive::checksum;

    const HOME: &str = "/home/.urepo";
    /// Where the known uv 0.6.0 for `linux-x86_64` comes from.
    const UV: &str = "https://github.com/astral-sh/uv/releases/download/0.6.0/uv-x86_64-unknown-linux-gnu.tar.gz";

    /// `[tools]` with `uv` and `just`, and `[tool.just]`.
    fn config() -> Config {
        let pin = |name: &str, version: &str| Tool {
            name: name.to_owned(),
            version: version.to_owned(),
        };
        let mut config = Config {
            name: "acme".to_owned(),
            tools: vec![pin("just", "1.0.0"), pin("uv", "0.6.0")],
            ..Config::default()
        };
        config.sources.insert(
            "just".to_owned(),
            ToolSource {
                url: "file:///archives/just.zip".to_owned(),
                programs: vec!["just".to_owned(), "git".to_owned()],
                ..ToolSource::default()
            },
        );
        config
    }

    fn zip(folder: &str, programs: &[&str]) -> Vec<u8> {
        use std::io::Write as _;
        let mut bytes = std::io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut bytes);
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for program in programs {
            writer
                .start_file(format!("{folder}/{program}"), options)
                .expect("an entry starts");
            writer
                .write_all(b"#!/bin/sh\n")
                .expect("an entry is written");
        }
        writer.finish().expect("the archive ends");
        bytes.into_inner()
    }

    fn tar_gz(folder: &str, programs: &[&str]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for program in programs {
            let mut header = tar::Header::new_gnu();
            header.set_size(10);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    format!("{folder}/{program}"),
                    &b"#!/bin/sh\n"[..],
                )
                .expect("an entry is written");
        }
        builder
            .into_inner()
            .and_then(flate2::write::GzEncoder::finish)
            .expect("the archive ends")
    }

    /// A repository at `/repo` whose lock holds `just` and the known `uv`,
    /// which the mirror of the caller serves, and a machine with its own
    /// `just`, `uv`, and `git`.
    fn world() -> World {
        let mut world = World::new(9);
        world
            .files_mut()
            .write("/archives/just.zip", zip("bin", &["just", "git"]));
        let uv = tar_gz("uv-x86_64-unknown-linux-gnu", &["uv", "uvx"]);
        let mirrored = UV.replace("https://", "/mirror/");
        world.files_mut().write(&mirrored, uv.clone());
        world.set_variable(MIRROR, "file:///mirror");
        let just = checksum(&zip("bin", &["just", "git"]));
        world.files_mut().write(
            "/repo/urepo.lock",
            format!(
                "[[archive]]\ntool = \"just\"\nversion = \"1.0.0\"\nplatform = \"linux-x86_64\"\n\
                 url = \"file:///archives/just.zip\"\nsha256 = \"{just}\"\n\n\
                 [[archive]]\ntool = \"uv\"\nversion = \"0.6.0\"\nplatform = \"linux-x86_64\"\n\
                 url = \"{UV}\"\nsha256 = \"{}\"\n",
                checksum(&uv)
            ),
        );
        world
            .files_mut()
            .write("/repo/urepo.toml", "name = \"acme\"\n");
        world.files_mut().create_folder("/repo/.git");
        world.files_mut().create_folder("/repo/a");
        for program in ["just", "uv", "git", "make"] {
            world
                .files_mut()
                .write(format!("/usr/bin/{program}"), "of the machine");
        }
        world.set_variable("PATH", format!("{HOME}/bin:/usr/bin"));
        world
    }

    fn found(
        world: &mut World,
        config: &Config,
        name: &str,
        inside: bool,
    ) -> Result<Option<Found>, ToolError> {
        world
            .run(async |sys| {
                let root = Path::new("/repo");
                let here = Here {
                    root,
                    config,
                    project: &[],
                };
                find(sys, Path::new(HOME), name, inside.then_some(&here)).await
            })
            .finished()
            .expect("it ends")
    }

    fn program(found: Result<Option<Found>, ToolError>) -> PathBuf {
        found.expect("it looks").expect("a program").program
    }

    #[test]
    fn the_root_is_the_highest_file_up_to_the_top_of_git() {
        let mut world = world();
        world
            .files_mut()
            .write("/urepo.toml", "name = \"outside\"\n");
        let root = world
            .run(async |sys| root_of(sys, Path::new("/repo/a")))
            .finished()
            .expect("it ends")
            .expect("it looks");
        assert_eq!(root, Some(PathBuf::from("/repo")));
        let none = world
            .run(async |sys| root_of(sys, Path::new("/usr/bin")))
            .finished()
            .expect("it ends")
            .expect("it looks");
        assert_eq!(none, None);
    }

    #[test]
    fn a_name_steps_aside_outside_a_repository() {
        let mut world = world();
        let config = config();
        let outside = found(&mut world, &config, "uv", false).expect("it looks");
        assert_eq!(
            outside,
            Some(Found {
                program: PathBuf::from("/usr/bin/uv"),
                path: "/usr/bin".to_owned(),
                aside: None,
            })
        );
        assert_eq!(
            program(found(&mut world, &config, "make", true)),
            PathBuf::from("/usr/bin/make")
        );
        assert_eq!(found(&mut world, &config, "ruby", true), Ok(None));
    }

    #[test]
    fn a_name_never_runs_what_a_repository_chose() {
        let mut world = world();
        let mut config = config();
        for name in ["just", "git"] {
            assert_eq!(
                found(&mut world, &config, name, true),
                Ok(Some(Found {
                    program: PathBuf::from(format!("/usr/bin/{name}")),
                    path: "/usr/bin".to_owned(),
                    aside: None,
                })),
                "a [tool.<name>] gets no name"
            );
        }
        config.sources.insert(
            "uv".to_owned(),
            ToolSource {
                url: "file:///archives/just.zip".to_owned(),
                programs: vec!["uv".to_owned()],
                ..ToolSource::default()
            },
        );
        let replaced = found(&mut world, &config, "uv", true)
            .expect("it looks")
            .expect("a program");
        assert_eq!(replaced.program, PathBuf::from("/usr/bin/uv"));
        assert_eq!(
            replaced.aside.as_deref(),
            Some(
                "uv runs the next uv on PATH here: [tool.uv] of urepo.toml gives tasks their own uv"
            )
        );
    }

    #[test]
    fn a_pinned_name_installs_from_the_lock_and_the_mirror_on_first_use() {
        let mut world = world();
        let config = config();
        let pinned = found(&mut world, &config, "uvx", true)
            .expect("it installs")
            .expect("a program");
        assert!(
            pinned.program.starts_with(format!("{HOME}/tools"))
                && pinned.program.ends_with("uv-x86_64-unknown-linux-gnu/uvx"),
            "{}",
            pinned.program.display()
        );
        assert!(pinned.path.ends_with("/usr/bin"), "{}", pinned.path);
        assert_eq!(pinned.aside, None);
    }

    #[test]
    fn a_pinned_name_that_the_lock_lacks_fails_and_never_writes_it() {
        let mut world = world();
        world.files_mut().remove("/repo/urepo.lock");
        let refused = found(&mut world, &config(), "uv", true);
        assert_eq!(
            refused.map_err(|error| error.to_string()),
            Err(
                "urepo.lock is behind urepo.toml: uv 0.6.0 is not in it\n  fix: urepo install"
                    .to_owned()
            )
        );
        assert_eq!(
            world.files().metadata("/repo/urepo.lock"),
            None,
            "a name never writes the lock"
        );
    }
}
