//! The urepo that the key `urepo` of the file pins. An installed urepo of
//! another version downloads the pinned one once into
//! `~/.urepo/versions/<version>`, and runs it in its place.
//!
//! Each version has one archive for each platform,
//! `urepo-v<version>-<target>.tar.gz`, or `.zip` on Windows, with the
//! program in a folder of the same name, and `SHA256SUMS` over the archives.

use std::path::{Path, PathBuf};

use urepo_sys::{OperatingSystem, Platform, Sys};

use crate::tool::archive::{self, Named};
use crate::tool::error::ToolError;
use crate::tool::vendor;

/// Where the versions of urepo are, as data: one folder for each version.
const PUBLISHED: &str = include_str!("urepo-address.txt").trim_ascii();

/// The variable that a urepo sets for the pinned urepo that it starts: the
/// version that it pins. A urepo started with the pin of its repository in
/// it runs, so that the two never start each other.
pub const STARTED_AS: &str = "UREPO_VERSION";

/// The program of the urepo that `pin` names, when this urepo, of the
/// version `running`, must run it in its place. It is downloaded first when
/// this machine does not have it. `None` when `pin` is empty, is `running`,
/// or is the version that the urepo that started this one pinned.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match `SHA256SUMS`, or
/// cannot be unpacked.
pub async fn pinned(
    sys: &dyn Sys,
    home: &Path,
    pin: &str,
    running: &str,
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
    let named = Named {
        tool: "urepo",
        version: pin,
    };
    let base = format!("{PUBLISHED}/v{pin}");
    let sums = format!("{base}/SHA256SUMS");
    let text = vendor::text(sys, named, &sums)
        .await?
        .ok_or_else(|| ToolError::Download {
            tool: "urepo".to_owned(),
            version: pin.to_owned(),
            url: sums.clone(),
            reason: "it is not there".to_owned(),
        })?;
    let file = format!("{}.{}", archive_of.name, archive_of.format);
    let expected = vendor::listed(&text, &file).ok_or_else(|| ToolError::NotPublished {
        tool: "urepo".to_owned(),
        version: pin.to_owned(),
        file: file.clone(),
        url: sums.clone(),
    })?;
    if sys.metadata(&folder)?.is_some() {
        sys.remove(&folder)?;
    }
    sys.create_folder(&home.join("versions"))?;
    archive::install(sys, named, &format!("{base}/{file}"), &expected, &folder).await?;
    Ok(Some(program))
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
    fn the_pinned_urepo_runs_in_place_of_another_version_and_never_of_itself() {
        let mut world = World::new(2);
        let home = Path::new("/home/.urepo");
        let platform = Platform::ALL[0];
        world.set_platform(platform);
        let program = program_of(home, "2.0.0", platform);
        world.files_mut().write(&program, "urepo 2.0.0");
        let ask = |world: &mut World, pin: &'static str| {
            world
                .run(async |sys| pinned(sys, home, pin, "1.0.0").await)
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
}
