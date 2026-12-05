//! Copying the files of a build out of the repository, and the rule that
//! keeps each link of an output inside it.

use std::path::{Path, PathBuf};

use urepo_api::path::{inside, join};
use urepo_sys::{Found, Kind, Sys};

/// The files at or below `path`, as paths from `path`, sorted. A file at
/// `path` itself is the one empty path. Nothing at `path` is no file. No
/// link below `path` is followed.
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
        // Each folder below `path` is opened name by name, so a deep tree never makes a path too long for the system.
        let entries = if folder.as_os_str().is_empty() {
            sys.list(path)?
        } else {
            match sys.look_below(path, &folder)? {
                Some(Found::Folder { entries, .. }) => entries,
                _ => Vec::new(),
            }
        };
        for entry in entries {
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
/// When a path is not a path of names inside `from`, when a name on its way
/// is a link, when a file cannot be listed or copied, and when a link
/// below one of `paths` points out of it, as [`leaving_link`] says.
pub(crate) fn copy(
    sys: &dyn Sys,
    from: &Path,
    to: &Path,
    paths: &[String],
) -> urepo_sys::Result<Vec<String>> {
    let mut copied = Vec::new();
    for path in paths {
        let names = path.split('/').all(|name| !matches!(name, "" | "." | ".."));
        if !names || path.contains('\\') {
            return Err(urepo_sys::Error::File {
                action: "copy",
                path: from.join(path),
                reason: "it is not a path of names inside the repository".to_owned(),
            });
        }
        // A link on the way to the path is refused here, and never followed.
        sys.look_below(from, Path::new(path))?;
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

/// The first symbolic link at or below `path`, a path from `base`, whose
/// target is not in `path`, as the link and its target. A target that is
/// absolute, or that leaves `path` through `..`, is not in it. No link on
/// the way to a file is followed.
///
/// # Errors
///
/// When a folder cannot be listed or a link cannot be read, and when a
/// FIFO, a socket, or a device is at or below `path`, with the fix.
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
        let target = match sys.look_below(base, Path::new(&relative))? {
            Some(Found::Link { target }) => target,
            Some(Found::Other) => {
                return Err(urepo_sys::Error::File {
                    action: "keep",
                    path: full,
                    reason: format!(
                        "it is a FIFO, a socket, or a device, which urepo never opens\n  fix: make the task write only files, folders, and links in {path}"
                    ),
                });
            }
            _ => continue,
        };
        let target = target.to_string_lossy().replace('\\', "/");
        let is_link = |at: &str| {
            matches!(
                sys.look_below(base, Path::new(at)),
                Ok(Some(Found::Link { .. })) | Err(_)
            )
        };
        if !link_stays(path, &relative, &target, is_link) {
            return Ok(Some((relative, target)));
        }
    }
    Ok(None)
}

/// Whether the link at `path` with `target` stays in the output `output`
/// that holds it. Its target is followed name by name from the folder of
/// the link: each step stays in `output`, passes through no name for which
/// `is_link` is true, and the target is not the link itself or a folder
/// that holds it. An absolute target never stays.
#[must_use]
pub(crate) fn link_stays(
    output: &str,
    path: &str,
    target: &str,
    is_link: impl Fn(&str) -> bool,
) -> bool {
    if target.is_empty() || target.starts_with(['/', '\\']) || target.get(1..2) == Some(":") {
        return false;
    }
    let mut at: Vec<&str> = path.split('/').collect();
    at.pop();
    for name in target.split(['/', '\\']) {
        match name {
            "" | "." => continue,
            ".." => {
                at.pop();
            }
            name => at.push(name),
        }
        let here = at.join("/");
        if at.is_empty() || !inside(&here, output) {
            return false;
        }
        if name != ".." && is_link(&here) {
            return false;
        }
    }
    !inside(path, &at.join("/"))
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

    #[test]
    fn a_link_is_copied_as_a_link_and_one_that_leaves_is_refused() {
        let mut world = World::new(1);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world
            .files_mut()
            .link("index.html", "/repo/c/dist/home.html");
        world.files_mut().write("/repo/d/secret", "mine");
        world.files_mut().link("../../d/secret", "/repo/c/out/leak");
        let (kept, leaving) = world
            .run(async |sys| {
                let kept = copy(
                    sys,
                    Path::new("/repo"),
                    Path::new("/cache"),
                    &["c/dist".to_owned()],
                );
                let leaving = copy(
                    sys,
                    Path::new("/repo"),
                    Path::new("/cache"),
                    &["c/out".to_owned()],
                );
                (kept, leaving)
            })
            .finished()
            .unwrap();
        assert_eq!(kept.unwrap(), ["c/dist/home.html", "c/dist/index.html"]);
        assert_eq!(
            world.files().link_target("/cache/c/dist/home.html"),
            Some(Path::new("index.html"))
        );
        assert!(leaving.unwrap_err().to_string().contains("../../d/secret"));
        assert_eq!(world.files().read("/cache/c/out/leak"), None);
    }

    #[test]
    fn a_fifo_is_refused_with_the_fix_and_never_opened() {
        let mut world = World::new(1);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world.files_mut().make_fifo("/repo/c/dist/pipe");
        let (leaving, copied) = world
            .run(async |sys| {
                (
                    leaving_link(sys, Path::new("/repo"), "c/dist"),
                    copy(
                        sys,
                        Path::new("/repo"),
                        Path::new("/cache"),
                        &["c/dist".to_owned()],
                    ),
                )
            })
            .finished()
            .unwrap();
        for error in [leaving.unwrap_err(), copied.unwrap_err()] {
            let error = error.to_string();
            assert!(error.contains("FIFO") && error.contains("fix:"), "{error}");
        }
        assert_eq!(world.files().read("/cache/c/dist/index.html"), None);
    }

    #[test]
    fn a_path_that_leaves_or_passes_a_link_is_never_copied() {
        let mut world = World::new(1);
        world.files_mut().write("/secret/key", "mine");
        world.files_mut().write("/repo/c/dist/a", "x");
        world.files_mut().link("/secret", "/repo/c/out");
        let refused = world
            .run(async |sys| {
                ["c/dist/../../../secret", "/secret", "c/out/key", "c//dist"].map(|path| {
                    copy(
                        sys,
                        Path::new("/repo"),
                        Path::new("/cache"),
                        &[path.to_owned()],
                    )
                    .is_err()
                })
            })
            .finished()
            .unwrap();
        assert_eq!(refused, [true; 4]);
        assert!(
            world
                .files()
                .paths()
                .all(|path| !path.starts_with("/cache"))
        );
    }
}
