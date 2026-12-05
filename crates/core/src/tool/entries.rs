//! The folder `~/.urepo/bin`: `urepo`, and one entry for each program name
//! of each tool, which starts `urepo` by that name. On Unix an entry is a
//! symbolic link to `urepo`, so it follows an upgrade. On Windows it is a
//! hard link of `urepo.exe`, made again each time.

use std::path::{Path, PathBuf};

use urepo_sys::{OperatingSystem, Sys};

use crate::tool::error::ToolError;

/// The folder of the entries, below `home`, `~/.urepo`.
#[must_use]
pub fn folder(home: &Path) -> PathBuf {
    home.join("bin")
}

/// Makes an entry for each of `names` that has none. It does nothing when
/// `urepo` is not in the folder, as on a machine where urepo was not
/// installed by its installer. It never changes a file that is no entry.
///
/// # Errors
///
/// When the machine refuses a call.
pub fn refresh(sys: &dyn Sys, home: &Path, names: &[String]) -> Result<(), ToolError> {
    let bin = folder(home);
    let windows = sys.platform().operating_system == OperatingSystem::Windows;
    let urepo = bin.join(if windows { "urepo.exe" } else { "urepo" });
    if sys.metadata(&urepo)?.is_none() {
        return Ok(());
    }
    for name in names {
        if name == "urepo" || name.contains(['/', '\\']) {
            continue;
        }
        if windows {
            renew(sys, &urepo, &bin.join(format!("{name}.exe")))?;
        } else if sys.metadata(&bin.join(name))?.is_none() {
            sys.link(Path::new("urepo"), &bin.join(name))?;
        }
    }
    Ok(())
}

/// Puts a hard link of `urepo` at `path`. A running program cannot be
/// replaced on Windows, but it can be renamed, so the old entry moves aside
/// first.
fn renew(sys: &dyn Sys, urepo: &Path, path: &Path) -> Result<(), ToolError> {
    let new = path.with_extension("exe.new");
    let old = path.with_extension("exe.old");
    let _ = sys.remove(&new);
    sys.hard_link(urepo, &new)?;
    let _ = sys.remove(&old);
    if sys.metadata(path)?.is_some() {
        sys.rename(path, &old)?;
    }
    sys.rename(&new, path)?;
    let _ = sys.remove(&old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use urepo_sys::Kind;
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn each_name_links_to_urepo_and_a_file_that_is_no_entry_stays() {
        let mut world = World::new(5);
        world.files_mut().write("/home/.urepo/bin/urepo", "urepo");
        world.files_mut().write("/home/.urepo/bin/python", "mine");
        let names = ["node".to_owned(), "python".to_owned(), "urepo".to_owned()];
        world
            .run(async |sys| refresh(sys, Path::new("/home/.urepo"), &names))
            .finished()
            .expect("it ends")
            .expect("it refreshes");
        let files = world.files();
        assert_eq!(
            files.link_target("/home/.urepo/bin/node"),
            Some(Path::new("urepo"))
        );
        assert_eq!(files.read("/home/.urepo/bin/python"), Some(&b"mine"[..]));
        assert_eq!(
            files
                .metadata("/home/.urepo/bin/urepo")
                .map(|metadata| metadata.kind),
            Some(Kind::File)
        );
    }

    #[test]
    fn without_urepo_in_the_folder_nothing_is_made() {
        let mut world = World::new(5);
        world
            .run(async |sys| refresh(sys, Path::new("/home/.urepo"), &["node".to_owned()]))
            .finished()
            .expect("it ends")
            .expect("it refreshes");
        assert_eq!(world.files().metadata("/home/.urepo/bin/node"), None);
    }
}
