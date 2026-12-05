//! The urepo that the key `urepo` of the file pins. An installed urepo of
//! another version downloads the pinned one once into
//! `~/.urepo/versions/<version>`, and runs it in its place.
//!
//! Each version has one archive for each platform,
//! `urepo-v<version>-<target>.tar.gz`, or `.zip` on Windows, with the
//! program in a folder of the same name, and `SHA256SUMS` over the archives.
//! `urepo.lock` holds the checksum of each archive of the pinned version,
//! from `SHA256SUMS` when the lock is written, and a download is checked
//! against the lock, so a version whose files change later does not run.

use std::path::{Path, PathBuf};

use urepo_sys::{OperatingSystem, Platform, Sys};

use crate::tool::archive::{self, Named};
use crate::tool::error::ToolError;
use crate::tool::lock::Locked;
use crate::tool::vendor;

/// The name of urepo in `urepo.lock`.
pub const TOOL: &str = "urepo";

/// Where the versions of urepo are, as data: one folder for each version.
const PUBLISHED: &str = include_str!("urepo-address.txt").trim_ascii();

/// The variable that a urepo sets for the pinned urepo that it starts: the
/// version that it pins. A urepo started with the pin of its repository in
/// it runs, so that the two never start each other.
pub const STARTED_AS: &str = "UREPO_VERSION";

/// The program of the urepo that `pin` names, when this urepo, of the
/// version `running`, must run it in its place. It is downloaded first when
/// this machine does not have it. `None` when `pin` is empty, is `running`,
/// or is the version that the urepo that started this one pinned. `locked`
/// is the archive of `pin` for this platform that `urepo.lock` holds; the
/// download must match it, and else `SHA256SUMS` of the version.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match the lock or
/// `SHA256SUMS`, or cannot be unpacked.
pub async fn pinned(
    sys: &dyn Sys,
    home: &Path,
    pin: &str,
    running: &str,
    locked: Option<&Locked>,
) -> Result<Option<PathBuf>, ToolError> {
    if pin.is_empty() || pin == running || sys.variable(STARTED_AS).as_deref() == Some(pin) {
        return Ok(None);
    }
    let archive_of = UrepoArchive::of(pin, sys.platform());
    let folder = home.join("versions").join(pin);
    let program = folder.join(&archive_of.name).join(archive_of.program);
    if sys.metadata(&program)?.is_some() {
        return Ok(Some(program));
    }
    let url = archive_url(pin, sys.platform());
    let expected = match locked {
        Some(locked) => locked.sha256.clone(),
        None => listed(sys, pin, &url).await?,
    };
    if sys.metadata(&folder)?.is_some() {
        sys.remove(&folder)?;
    }
    sys.create_folder(&home.join("versions"))?;
    archive::install(sys, named(pin), &url, &expected, &folder).await?;
    Ok(Some(program))
}

/// The archive of urepo `version` for each platform, with the checksum that
/// `SHA256SUMS` of its version lists, for `urepo.lock`.
///
/// # Errors
///
/// When `SHA256SUMS` cannot be downloaded, or lists no archive.
pub(crate) async fn lock(sys: &dyn Sys, version: &str) -> Result<Vec<Locked>, ToolError> {
    let sums = sums_url(version);
    let text = sums_text(sys, version, &sums).await?;
    let locked: Vec<Locked> = Platform::ALL
        .into_iter()
        .filter_map(|platform| {
            let url = archive_url(version, platform);
            Some(Locked {
                tool: TOOL.to_owned(),
                version: version.to_owned(),
                platform: platform.to_string(),
                sha256: vendor::listed(&text, vendor::file_name(&url))?,
                url,
                tag: None,
            })
        })
        .collect();
    if locked.is_empty() {
        return Err(not_published(version, &sums));
    }
    Ok(locked)
}

/// The checksum that `SHA256SUMS` of `version` lists for the archive `url`.
async fn listed(sys: &dyn Sys, version: &str, url: &str) -> Result<String, ToolError> {
    let sums = sums_url(version);
    let text = sums_text(sys, version, &sums).await?;
    let file = vendor::file_name(url);
    vendor::listed(&text, file).ok_or_else(|| not_published(version, &sums))
}

/// The text of `SHA256SUMS` at `sums`. When it is not there, no urepo of
/// `version` is published.
async fn sums_text(sys: &dyn Sys, version: &str, sums: &str) -> Result<String, ToolError> {
    vendor::text(sys, named(version), sums)
        .await?
        .ok_or_else(|| not_published(version, sums))
}

/// The error of a pin of urepo `version` that `sums` does not list, whose
/// fix names the version that runs now.
fn not_published(version: &str, sums: &str) -> ToolError {
    ToolError::UrepoNotPublished {
        version: version.to_owned(),
        url: sums.to_owned(),
        running: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn named(version: &str) -> Named<'_> {
    Named {
        tool: TOOL,
        version,
    }
}

/// The address of `SHA256SUMS` of `version`.
fn sums_url(version: &str) -> String {
    format!("{PUBLISHED}/v{version}/SHA256SUMS")
}

/// The address of the archive of urepo `version` for `platform`.
#[must_use]
pub fn archive_url(version: &str, platform: Platform) -> String {
    let archive_of = UrepoArchive::of(version, platform);
    format!(
        "{PUBLISHED}/v{version}/{}.{}",
        archive_of.name, archive_of.format
    )
}

/// The archive of one version of urepo for one platform.
struct UrepoArchive {
    /// `urepo-v<version>-<target>`: the name of the archive and its folder.
    name: String,
    /// `tar.gz`, or `zip` on Windows.
    format: &'static str,
    /// The name of the program.
    program: &'static str,
}

impl UrepoArchive {
    fn of(version: &str, platform: Platform) -> Self {
        let windows = platform.operating_system == OperatingSystem::Windows;
        let target = if windows {
            "x86_64-pc-windows-msvc"
        } else {
            platform.rust_target()
        };
        Self {
            name: format!("urepo-v{version}-{target}"),
            format: if windows { "zip" } else { "tar.gz" },
            program: if windows { "urepo.exe" } else { "urepo" },
        }
    }
}

/// The program of the pinned urepo `version` below `home`, where
/// [`pinned`] puts it.
#[must_use]
pub fn program_of(home: &Path, version: &str, platform: Platform) -> PathBuf {
    let archive_of = UrepoArchive::of(version, platform);
    home.join("versions")
        .join(version)
        .join(archive_of.name)
        .join(archive_of.program)
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn windows_takes_the_zip_and_the_exe() {
        let windows = UrepoArchive::of("0.1.0", "windows-aarch64".parse().expect("a platform"));
        assert_eq!(windows.name, "urepo-v0.1.0-x86_64-pc-windows-msvc");
        assert_eq!((windows.format, windows.program), ("zip", "urepo.exe"));
        let linux = UrepoArchive::of("0.1.0", "linux-aarch64".parse().expect("a platform"));
        assert_eq!(linux.name, "urepo-v0.1.0-aarch64-unknown-linux-gnu");
    }

    #[test]
    fn the_pinned_urepo_must_match_the_lock_even_when_its_published_sums_agree() {
        let mut world = World::new(3);
        let home = Path::new("/home/.urepo");
        let platform = Platform::ALL[0];
        world.set_platform(platform);
        let url = archive_url("2.0.0", platform);
        let changed = b"a changed archive".to_vec();
        let sums = format!(
            "{}  {}\n",
            archive::checksum(&changed),
            vendor::file_name(&url)
        );
        let published = format!("{PUBLISHED}/v2.0.0/");
        world.serve(published, move |request: &urepo_sys::Request, _| {
            let body = if request.url.ends_with("SHA256SUMS") {
                sums.clone().into_bytes()
            } else {
                changed.clone()
            };
            urepo_sys::Response {
                status: 200,
                headers: Vec::new(),
                body,
            }
        });
        let locked = Locked {
            tool: TOOL.to_owned(),
            version: "2.0.0".to_owned(),
            platform: platform.to_string(),
            url: url.clone(),
            sha256: archive::checksum(b"the archive when it was locked"),
            tag: None,
        };
        let refused = world
            .run(async |sys| pinned(sys, home, "2.0.0", "1.0.0", Some(&locked)).await)
            .finished()
            .expect("it ends");
        assert_eq!(
            refused,
            Err(ToolError::Mismatch {
                tool: TOOL.to_owned(),
                version: "2.0.0".to_owned(),
                url,
            })
        );
        assert_eq!(
            world.files_mut().metadata(home.join("versions/2.0.0")),
            None,
            "nothing of the archive is unpacked"
        );
    }

    #[test]
    fn the_pinned_urepo_runs_in_place_of_another_version_and_never_of_itself() {
        let mut world = World::new(2);
        let home = Path::new("/home/.urepo");
        let platform = Platform::ALL[0];
        world.set_platform(platform);
        let program = program_of(home, "2.0.0", platform);
        world.files_mut().write(&program, "urepo 2.0.0");
        let ask = |world: &mut World, pin: &'static str| {
            world
                .run(async |sys| pinned(sys, home, pin, "1.0.0", None).await)
                .finished()
                .expect("it ends")
                .expect("it answers")
        };
        assert_eq!(ask(&mut world, "2.0.0"), Some(program));
        assert_eq!(ask(&mut world, "1.0.0"), None);
        assert_eq!(ask(&mut world, ""), None);
        world.set_variable(STARTED_AS, "2.0.0");
        assert_eq!(
            ask(&mut world, "2.0.0"),
            None,
            "the pinned urepo never starts itself"
        );
    }

    /// A pin that is not published fails with a fix that works, and the
    /// mirror of the caller answers in place of the network.
    #[test]
    fn a_pin_that_is_not_published_names_the_version_that_runs() {
        let mut world = World::new(2);
        world.set_variable(crate::tool::MIRROR, "file:///mirror");
        world.files_mut().create_folder("/mirror");
        let error = world
            .run(async |sys| pinned(sys, Path::new("/home/.urepo"), "9.9.9", "1.0.0", None).await)
            .finished()
            .expect("it ends")
            .expect_err("9.9.9 is not there")
            .to_string();
        let running = env!("CARGO_PKG_VERSION");
        assert!(
            error.starts_with("urepo 9.9.9 is not published for this machine: ")
                && error.contains("/v9.9.9/SHA256SUMS does not list it")
                && error.ends_with(&format!("fix: pin a published version in the key urepo of urepo.toml, such as urepo = \"{running}\", the version that runs now")),
            "{error}"
        );
    }
}
