//! Copying files between the repository and the cache.

use std::path::{Path, PathBuf};

use urepo_sys::{Kind, Sys};

/// The files at or below `path`, as paths from `path`, sorted. A file at
/// `path` itself is the one empty path. Nothing at `path` is no file.
///
/// # Errors
///
/// When a folder cannot be listed.
pub(crate) fn below(sys: &dyn Sys, path: &Path) -> urepo_sys::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    match sys.metadata(path)? {
        None => return Ok(found),
        Some(metadata) if metadata.kind != Kind::Folder => return Ok(vec![PathBuf::new()]),
        Some(_) => {}
    }
    while let Some(folder) = folders.pop() {
        for entry in sys.list(&path.join(&folder))? {
            let relative = folder.join(&entry.name);
            match entry.kind {
                Kind::Folder => folders.push(relative),
                Kind::File | Kind::Link => found.push(relative),
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Copies each of `paths`, files or folders from `from`, to the same path
/// from `to`, and returns the files that it copied, as paths from `from`.
///
/// # Errors
///
/// When a file cannot be listed or copied.
pub(crate) fn copy(
    sys: &dyn Sys,
    from: &Path,
    to: &Path,
    paths: &[String],
) -> urepo_sys::Result<Vec<String>> {
    let mut copied = Vec::new();
    for path in paths {
        for file in below(sys, &from.join(path))? {
            let relative = if file.as_os_str().is_empty() {
                PathBuf::from(path)
            } else {
                Path::new(path).join(file)
            };
            let target = to.join(&relative);
            if let Some(parent) = target.parent() {
                sys.create_folder(parent)?;
            }
            sys.copy(&from.join(&relative), &target)?;
            copied.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn files_and_folders_copy_with_their_paths() {
        let mut world = World::new(1);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world.files_mut().write("/repo/c/dist/assets/app.js", "x");
        world.files_mut().write("/repo/c/package.json", "{}");
        let copied = world
            .run(async |sys| {
                copy(
                    sys,
                    Path::new("/repo"),
                    Path::new("/cache"),
                    &[
                        "c/dist".to_owned(),
                        "c/package.json".to_owned(),
                        "c/gone".to_owned(),
                    ],
                )
                .unwrap()
            })
            .finished()
            .unwrap();
        assert_eq!(
            copied,
            [
                "c/dist/assets/app.js",
                "c/dist/index.html",
                "c/package.json"
            ]
        );
        assert_eq!(
            world.files().read("/cache/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
    }
}
