//! Copying files between the repository and the cache.

use std::path::{Path, PathBuf};

use urepo_api::path::{inside, join, resolve};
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
/// from `to`, and returns the files that it copied, as paths from `from`. A
/// symbolic link is copied as a link with the same target, and is never
/// followed.
///
/// # Errors
///
/// When a file cannot be listed or copied, and when a link below one of
/// `paths` points out of it, as [`leaving_link`] says.
pub(crate) fn copy(
    sys: &dyn Sys,
    from: &Path,
    to: &Path,
    paths: &[String],
) -> urepo_sys::Result<Vec<String>> {
    let mut copied = Vec::new();
    for path in paths {
        if let Some((link, target)) = leaving_link(sys, from, path)? {
            return Err(urepo_sys::Error::File {
                action: "copy",
                path: from.join(link),
                reason: format!("it is a link to {target}, which is not in {path}"),
            });
        }
        for file in below(sys, &from.join(path))? {
            let relative = if file.as_os_str().is_empty() {
                PathBuf::from(path)
            } else {
                Path::new(path).join(file)
            };
            let source = from.join(&relative);
            let target = to.join(&relative);
            if let Some(parent) = target.parent() {
                sys.create_folder(parent)?;
            }
            if is_link(sys, &source)? {
                sys.remove(&target)?;
                sys.link(&sys.read_link(&source)?, &target)?;
            } else {
                sys.copy(&source, &target)?;
            }
            copied.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(copied)
}

/// Whether a symbolic link is at `path`.
fn is_link(sys: &dyn Sys, path: &Path) -> urepo_sys::Result<bool> {
    Ok(sys
        .metadata(path)?
        .is_some_and(|metadata| metadata.kind == Kind::Link))
}

/// The first name on the way from `base` to `path`, a path from `base`,
/// that is a symbolic link, as a path from `base`, or `None` when no name
/// is. The walk ends at the first name that is not there, or that is a file.
///
/// # Errors
///
/// When a name cannot be inspected.
pub(crate) fn link_on_the_way(
    sys: &dyn Sys,
    base: &Path,
    path: &str,
) -> urepo_sys::Result<Option<String>> {
    let mut walked = String::from(".");
    let mut at = base.to_path_buf();
    for name in path
        .split(['/', '\\'])
        .filter(|name| !name.is_empty() && *name != ".")
    {
        at.push(name);
        walked = join(&walked, name);
        match sys.metadata(&at)? {
            Some(metadata) if metadata.kind == Kind::Link => return Ok(Some(walked)),
            Some(metadata) if metadata.kind == Kind::Folder => {}
            Some(_) | None => return Ok(None),
        }
    }
    Ok(None)
}

/// The first symbolic link at or below `path`, a path from `base`, whose
/// target is not in `path`, as the link and its target. A target that is
/// absolute, or that leaves `path` through `..`, is not in it.
///
/// # Errors
///
/// When a folder cannot be listed or a link cannot be read.
pub(crate) fn leaving_link(
    sys: &dyn Sys,
    base: &Path,
    path: &str,
) -> urepo_sys::Result<Option<(String, String)>> {
    for file in below(sys, &base.join(path))? {
        let relative = if file.as_os_str().is_empty() {
            path.to_owned()
        } else {
            join(path, &file.to_string_lossy().replace('\\', "/"))
        };
        let full = base.join(&relative);
        if !is_link(sys, &full)? {
            continue;
        }
        let target = sys.read_link(&full)?.to_string_lossy().replace('\\', "/");
        let folder = relative.rsplit_once('/').map_or(".", |(folder, _)| folder);
        let stays = resolve(folder, &target).is_some_and(|resolved| inside(&resolved, path));
        if !stays {
            return Ok(Some((relative, target)));
        }
    }
    Ok(None)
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
