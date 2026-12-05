//! Reading the archives of tools, checking them, and unpacking them.
//!
//! An archive is a `.tar.gz`, or a `.zip`. It is read whole into memory, and
//! written through [`Sys`], so an unpacked tool is files, executable bits,
//! and symbolic links. An archive that climbs out of its folder, or links
//! outside it, is refused, and nothing of it is left. An address that
//! starts with `file://` is read from the disk.

use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use tar::EntryType;
use urepo_sys::{Created, Found, Method, Put, Request, Sys};
use zip::ZipArchive;

use crate::tool::error::ToolError;

/// The largest buffer that one entry of an archive gets before it is read,
/// so that a damaged header cannot ask for more memory.
const MOST_AT_ONCE: usize = 16 * 1024 * 1024;

/// One tool at one version, for the words of an error.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Named<'a> {
    /// The tool.
    pub(crate) tool: &'a str,
    /// Its version.
    pub(crate) version: &'a str,
}

impl Named<'_> {
    fn download(self, url: &str, reason: impl Into<String>) -> ToolError {
        ToolError::Download {
            tool: self.tool.to_owned(),
            version: self.version.to_owned(),
            url: url.to_owned(),
            reason: reason.into(),
        }
    }

    fn unpack(self, reason: impl Into<String>) -> ToolError {
        ToolError::Unpack {
            tool: self.tool.to_owned(),
            version: self.version.to_owned(),
            reason: reason.into(),
        }
    }
}

/// The SHA-256 checksum of `bytes`, in lower case hexadecimal.
#[must_use]
pub(crate) fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The whole file at `url`, or `None` when it is not there.
///
/// # Errors
///
/// [`ToolError::Download`] when the server answers anything but 200 or 404,
/// or the network fails.
pub(crate) async fn get(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
) -> Result<Option<Vec<u8>>, ToolError> {
    fetch(sys, named, url, Vec::new()).await
}

/// The whole file at `url`, asked for with `headers`, or `None` when it is
/// not there. An `https://` address is read from the mirror that
/// [`MIRROR`] names, when the caller sets it, and a `file://` address from
/// the disk.
///
/// # Errors
///
/// [`ToolError::Download`] when the server answers anything but 200 or 404,
/// or the network fails.
pub(crate) async fn fetch(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
    mut headers: Vec<(String, String)>,
) -> Result<Option<Vec<u8>>, ToolError> {
    let url = &mirrored(sys, url);
    if let Some(path) = url.strip_prefix("file://") {
        return match sys.read(Path::new(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(named.download(url, error.to_string())),
        };
    }
    headers.push(("User-Agent".to_owned(), "urepo".to_owned()));
    let request = Request {
        method: Method::Get,
        url: url.clone(),
        headers,
        body: Vec::new(),
    };
    match sys.http(request).await {
        Ok(response) if response.status == 200 => Ok(Some(response.body)),
        Ok(response) if response.status == 404 => Ok(None),
        Ok(response) => {
            Err(named.download(url, format!("the server answered {}", response.status)))
        }
        Err(error) => Err(named.download(url, error.to_string())),
    }
}

/// The variable of the caller's shell that names a mirror: the address that
/// takes the place of `https://` in each address that urepo downloads a tool
/// from, so that `https://nodejs.org/dist/...` is read from
/// `<mirror>/nodejs.org/dist/...`.
pub const MIRROR: &str = "UREPO_TOOLS_URL";

/// `url`, read from the mirror that [`MIRROR`] names when it is set.
fn mirrored(sys: &dyn Sys, url: &str) -> String {
    match (url.strip_prefix("https://"), sys.variable(MIRROR)) {
        (Some(rest), Some(mirror)) if !mirror.is_empty() => {
            format!("{}/{rest}", mirror.trim_end_matches('/'))
        }
        _ => url.to_owned(),
    }
}

/// The whole file at `url`.
///
/// # Errors
///
/// [`ToolError::Download`] when it is not there, or cannot be read.
pub(crate) async fn download(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
) -> Result<Vec<u8>, ToolError> {
    get(sys, named, url)
        .await?
        .ok_or_else(|| named.download(url, "it is not there"))
}

/// Downloads the archive at `url`, checks it against `expected`, and unpacks
/// it into `folder`, through a new private folder beside it that is renamed
/// into place. So a stopped install leaves no tool or a whole one, and of
/// two installs at the same time, one renames first and the other finds the
/// folder there.
///
/// An archive never reads or writes outside the folder that it unpacks
/// into. An entry whose path leaves the folder or passes through a link, a
/// link whose target leaves the folder (step by step, through the other
/// links of the archive too), a hard link, and a device are refused.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match, or cannot be
/// unpacked. Nothing of the archive is left then.
pub(crate) async fn install(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
    expected: &str,
    folder: &Path,
) -> Result<Created, ToolError> {
    let bytes = download(sys, named, url).await?;
    if checksum(&bytes) != expected {
        return Err(ToolError::Mismatch {
            tool: named.tool.to_owned(),
            version: named.version.to_owned(),
            url: url.to_owned(),
        });
    }
    let zip = url.ends_with(".zip");
    urepo_sys::place_folder(sys, folder, |staging| {
        unpack(sys, named, &bytes, zip, staging)
    })
}

/// Unpacks the `.zip` or `.tar.gz` `bytes` into the new, empty folder
/// `into`: folders and files first, then the links, which are checked last.
/// While the files are written, no link is in `into`, so no write can
/// follow one.
fn unpack(
    sys: &dyn Sys,
    named: Named<'_>,
    bytes: &[u8],
    zip: bool,
    into: &Path,
) -> Result<(), ToolError> {
    let mut links = Vec::new();
    if zip {
        unpack_zip(sys, named, bytes, into, &mut links)?;
    } else {
        unpack_tar(sys, named, bytes, into, &mut links)?;
    }
    for (link, target) in &links {
        if target.has_root() || target.as_os_str().is_empty() {
            return Err(outside(named, link, target));
        }
        sys.create_below(into, link, Put::Link { target })
            .map_err(|error| named.unpack(format!("{}: {error}", link.display())))?;
    }
    for (link, target) in &links {
        if !stays(sys, into, link)? {
            return Err(outside(named, link, target));
        }
    }
    Ok(())
}

/// The links of an archive, by their path below the folder, with their
/// targets, to be made after every file.
type Links = Vec<(PathBuf, PathBuf)>;

/// Writes the entries of the `.tar.gz` `bytes` below `into`, and adds its
/// symbolic links to `links`.
fn unpack_tar(
    sys: &dyn Sys,
    named: Named<'_>,
    bytes: &[u8],
    into: &Path,
    links: &mut Links,
) -> Result<(), ToolError> {
    let damaged = |error: std::io::Error| named.unpack(error.to_string());
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let relative = safe(named, &entry.path().map_err(damaged)?)?;
        let kind = entry.header().entry_type();
        if kind == EntryType::XGlobalHeader {
            continue;
        }
        if relative.as_os_str().is_empty() {
            if kind == EntryType::Directory {
                continue;
            }
            return Err(named.unpack("an entry has no name"));
        }
        match kind {
            EntryType::Directory => sys.create_folder(&into.join(&relative))?,
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode().map_err(damaged)? & 0o111 != 0;
                let size = usize::try_from(entry.size()).unwrap_or(MOST_AT_ONCE);
                let mut contents = Vec::with_capacity(size.min(MOST_AT_ONCE));
                entry.read_to_end(&mut contents).map_err(damaged)?;
                write(sys, named, into, &relative, &contents, executable)?;
            }
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(damaged)?
                    .ok_or_else(|| named.unpack(format!("{} links nowhere", relative.display())))?
                    .into_owned();
                links.push((relative, target));
            }
            EntryType::Link => {
                return Err(named.unpack(format!(
                    "{} is a hard link, which urepo never unpacks",
                    relative.display()
                )));
            }
            _ => {
                return Err(named.unpack(format!(
                    "{} is a device, a FIFO, or another entry that is no file, folder, or link",
                    relative.display()
                )));
            }
        }
    }
    Ok(())
}

/// The type bits of a Unix mode, and those of a symbolic link.
const TYPE_BITS: u32 = 0o170_000;
const LINK_BITS: u32 = 0o120_000;

/// Writes the entries of the `.zip` `bytes` below `into`, and adds its
/// symbolic links to `links`.
fn unpack_zip(
    sys: &dyn Sys,
    named: Named<'_>,
    bytes: &[u8],
    into: &Path,
    links: &mut Links,
) -> Result<(), ToolError> {
    let damaged = |error: zip::result::ZipError| named.unpack(error.to_string());
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(damaged)?;
        let name = file.name().map_err(damaged)?.into_owned();
        let relative = safe(named, Path::new(&name))?;
        if relative.as_os_str().is_empty() {
            if file.is_dir() {
                continue;
            }
            return Err(named.unpack("an entry has no name"));
        }
        if file.is_dir() {
            sys.create_folder(&into.join(&relative))?;
            continue;
        }
        let mode = file.unix_mode().unwrap_or(0);
        let size = usize::try_from(file.size()).unwrap_or(MOST_AT_ONCE);
        let mut contents = Vec::with_capacity(size.min(MOST_AT_ONCE));
        file.read_to_end(&mut contents)
            .map_err(|error| named.unpack(error.to_string()))?;
        if mode & TYPE_BITS == LINK_BITS {
            let target = String::from_utf8(contents)
                .map_err(|_| named.unpack(format!("{} links to no name", relative.display())))?;
            links.push((relative, PathBuf::from(target)));
        } else {
            write(sys, named, into, &relative, &contents, mode & 0o111 != 0)?;
        }
    }
    Ok(())
}

/// Writes the file `relative` below `into`, which holds no link yet.
fn write(
    sys: &dyn Sys,
    named: Named<'_>,
    into: &Path,
    relative: &Path,
    contents: &[u8],
    executable: bool,
) -> Result<(), ToolError> {
    let path = into.join(relative);
    if sys.write_new(&path, contents)? == Created::Existed {
        return Err(named.unpack(format!("{} is in it twice", relative.display())));
    }
    if executable {
        sys.set_executable(&path, true)?;
    }
    Ok(())
}

/// `path` without its `.` names, or an error when it is absolute or climbs
/// with `..`.
fn safe(named: Named<'_>, path: &Path) -> Result<PathBuf, ToolError> {
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => safe.push(name),
            Component::CurDir => {}
            _ => return Err(named.unpack(format!("{} leaves its folder", path.display()))),
        }
    }
    Ok(safe)
}

fn outside(named: Named<'_>, link: &Path, target: &Path) -> ToolError {
    named.unpack(format!(
        "{} links to {}, outside its folder",
        link.display(),
        target.display()
    ))
}

/// The most links that one path is resolved through, so that a loop of
/// links ends.
const MOST_LINKS: usize = 40;

/// Whether the link at `link` below `root` leads to a place below `root`,
/// resolved name by name on the disk as the system resolves it: each name
/// that is a link is replaced by its target, read from its own place. A
/// loop, or a name that cannot be looked at, counts as leaving.
fn stays(sys: &dyn Sys, root: &Path, link: &Path) -> Result<bool, ToolError> {
    let mut at: Vec<std::ffi::OsString> = Vec::new();
    let mut rest: std::collections::VecDeque<std::ffi::OsString> = link
        .components()
        .map(|component| component.as_os_str().to_owned())
        .collect();
    let mut followed = 0;
    while let Some(name) = rest.pop_front() {
        match Path::new(&name).components().next() {
            Some(Component::CurDir) => continue,
            Some(Component::ParentDir) => {
                if at.pop().is_none() {
                    return Ok(false);
                }
                continue;
            }
            Some(Component::Normal(_)) => {}
            _ => return Ok(false),
        }
        at.push(name);
        let here: PathBuf = at.iter().collect();
        match sys.look_below(root, &here) {
            Ok(Some(Found::Link { target })) => {
                followed += 1;
                if followed > MOST_LINKS || target.has_root() {
                    return Ok(false);
                }
                at.pop();
                for component in target.components().rev() {
                    rest.push_front(component.as_os_str().to_owned());
                }
            }
            Ok(_) => {}
            Err(_) => return Ok(false),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use urepo_sys::Kind;
    use urepo_sys::sim::World;

    use super::*;

    const NAMED: Named<'static> = Named {
        tool: "node",
        version: "24.18.0",
    };
    const TOOLS: &str = "/home/.urepo/tools";
    const FOLDER: &str = "/home/.urepo/tools/node";

    /// One entry of a test archive: its path, its type flag, its link
    /// target, and its contents.
    struct Raw<'a> {
        path: &'a str,
        flag: u8,
        target: &'a str,
        contents: &'a [u8],
    }

    fn file<'a>(path: &'a str, contents: &'a [u8]) -> Raw<'a> {
        Raw {
            path,
            flag: b'0',
            target: "",
            contents,
        }
    }

    fn link<'a>(path: &'a str, target: &'a str) -> Raw<'a> {
        Raw {
            path,
            flag: b'2',
            target,
            contents: b"",
        }
    }

    /// A `.tar.gz` of `entries`, written header by header, so that a test
    /// can hold any name that a hostile archive holds.
    fn tar_gz(entries: &[Raw<'_>]) -> Vec<u8> {
        let mut tar = Vec::new();
        for entry in entries {
            let mut header = [0_u8; 512];
            let put = |header: &mut [u8; 512], at: usize, field: &[u8]| {
                header[at..at + field.len()].copy_from_slice(field);
            };
            put(
                &mut header,
                0,
                &entry.path.as_bytes()[..entry.path.len().min(100)],
            );
            put(&mut header, 100, b"0000755\0");
            put(&mut header, 108, b"0000000\0");
            put(&mut header, 116, b"0000000\0");
            put(
                &mut header,
                124,
                format!("{:011o}\0", entry.contents.len()).as_bytes(),
            );
            put(&mut header, 136, b"00000000000\0");
            header[156] = entry.flag;
            put(
                &mut header,
                157,
                &entry.target.as_bytes()[..entry.target.len().min(100)],
            );
            put(&mut header, 257, b"ustar\0");
            put(&mut header, 263, b"00");
            header[148..156].fill(b' ');
            let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
            put(&mut header, 148, format!("{sum:06o}\0 ").as_bytes());
            tar.extend_from_slice(&header);
            tar.extend_from_slice(entry.contents);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.resize(tar.len() + 1024, 0);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar).expect("it compresses");
        gz.finish().expect("it compresses")
    }

    fn install_into(world: &mut World, archive: Vec<u8>, url: &str) -> Result<Created, ToolError> {
        let path = url.strip_prefix("file://").expect("a file address");
        world.files_mut().write(path, archive.clone());
        world.files_mut().create_folder(TOOLS);
        let sum = checksum(&archive);
        world
            .run(async |sys| install(sys, NAMED, url, &sum, Path::new(FOLDER)).await)
            .finished()
            .expect("it ends")
    }

    fn reason(result: Result<Created, ToolError>) -> String {
        match result {
            Err(ToolError::Unpack { reason, .. }) => reason,
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn a_tool_with_links_inside_its_folder_installs() {
        let mut world = World::new(1);
        let archive = tar_gz(&[
            file("lib/npm-cli.js", b"cli"),
            link("bin/npm", "../lib/npm-cli.js"),
            link("bin/lib", "../lib"),
            link("bin/self", "."),
        ]);
        let made = install_into(&mut world, archive, "file:///a/node.tar.gz");
        assert_eq!(made, Ok(Created::New));
        let files = world.files();
        assert_eq!(files.read(format!("{FOLDER}/bin/npm")), Some(&b"cli"[..]));
        assert!(files.is_private(FOLDER), "unpacked into a private folder");
    }

    #[test]
    fn a_chain_of_links_never_leaves_the_folder() {
        let mut world = World::new(2);
        world.files_mut().write("/victim/secret.txt", "secret");
        let deep = "a/a/a/a/a/a/a/a/u8";
        let archive = tar_gz(&[
            link("a", "."),
            link(deep, "../../../../../../../.."),
            file("a/a/a/a/a/a/a/a/u8/victim/planted.txt", b"planted"),
        ]);
        reason(install_into(&mut world, archive, "file:///a/node.tar.gz"));
        assert_eq!(world.files().metadata("/victim/planted.txt"), None);
        let mut world = World::new(3);
        let archive = tar_gz(&[
            link("up", "x/../.."),
            link("x", "."),
            file("bin/node", b"n"),
        ]);
        let refused = reason(install_into(&mut world, archive, "file:///a/node.tar.gz"));
        assert!(refused.contains("outside its folder"), "{refused}");
        assert_eq!(world.files().metadata(FOLDER), None, "nothing is left");
        assert!(
            world
                .files()
                .paths()
                .all(|path| !path.starts_with(TOOLS) || path == Path::new(TOOLS)),
            "no staging folder is left"
        );
    }

    #[test]
    fn hard_links_devices_and_paths_through_links_are_refused() {
        let hard = Raw {
            path: "bin/stolen",
            flag: b'1',
            target: "bin/node",
            contents: b"",
        };
        let fifo = Raw {
            path: "bin/pipe",
            flag: b'6',
            target: "",
            contents: b"",
        };
        for archive in [
            tar_gz(&[file("bin/node", b"n"), hard]),
            tar_gz(&[fifo]),
            tar_gz(&[link("bin", "lib"), link("bin/node", "x")]),
            tar_gz(&[file("../x", b"x")]),
            tar_gz(&[file("/x", b"x")]),
            tar_gz(&[link("x", "/etc/passwd")]),
        ] {
            let mut world = World::new(4);
            reason(install_into(&mut world, archive, "file:///a/node.tar.gz"));
            assert_eq!(world.files().metadata(FOLDER), None);
        }
    }

    #[test]
    fn a_zip_link_unpacks_as_a_link() {
        let mut bytes = Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut bytes);
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        writer
            .start_file("lib/real", options)
            .expect("an entry starts");
        writer.write_all(b"#!/bin/sh\n").expect("it writes");
        writer
            .add_symlink("bin/node", "../lib/real", options)
            .expect("a link");
        writer.finish().expect("the archive ends");
        let mut world = World::new(5);
        let made = install_into(&mut world, bytes.into_inner(), "file:///a/node.zip");
        assert_eq!(made, Ok(Created::New));
        assert_eq!(
            world.files().link_target(format!("{FOLDER}/bin/node")),
            Some(Path::new("../lib/real"))
        );
    }

    #[test]
    fn a_path_that_climbs_is_refused() {
        assert!(safe(NAMED, Path::new("a/../../b")).is_err());
        assert!(safe(NAMED, Path::new("/b")).is_err());
        assert_eq!(
            safe(NAMED, Path::new("./a/b")).expect("a plain path"),
            PathBuf::from("a/b")
        );
    }

    #[test]
    fn the_checksum_is_sha256() {
        assert_eq!(
            checksum(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Where the absolute `path` leads in `world`, resolved name by name as
    /// the system resolves it, or `None` through a loop.
    fn resolve(world: &mut World, path: &Path) -> Option<PathBuf> {
        let mut at = PathBuf::from("/");
        let mut rest: std::collections::VecDeque<PathBuf> = path
            .components()
            .skip(1)
            .map(|component| PathBuf::from(component.as_os_str()))
            .collect();
        let mut followed = 0;
        while let Some(name) = rest.pop_front() {
            match name.to_str() {
                Some(".") => continue,
                Some("..") => {
                    at.pop();
                    continue;
                }
                _ => {}
            }
            let next = at.join(&name);
            let Some(target) = world.files().link_target(&next).map(Path::to_path_buf) else {
                at = next;
                continue;
            };
            followed += 1;
            if followed > MOST_LINKS + 1 {
                return None;
            }
            if target.has_root() {
                at = PathBuf::from("/");
            }
            for component in target.components().rev() {
                if component != Component::RootDir {
                    rest.push_front(PathBuf::from(component.as_os_str()));
                }
            }
        }
        Some(at)
    }

    /// A random archive of folders, files, links, hard links, and FIFOs
    /// whose names hold `..`, absolute paths, duplicates, case twins, and
    /// odd names.
    fn random_archive(seed: u64) -> Vec<u8> {
        const NAMES: [&str; 10] = ["a", "A", "b", "..", ".", "bin", "x y", "\u{e9}", "u", "a"];
        const TARGETS: [&str; 12] = [
            ".", "..", "a", "A", "b", "bin", "/outside", "../..", "a/..", "u/../..", "x y", "/",
        ];
        let mut state = seed;
        let mut next = move |below: usize| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = state;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            usize::try_from((mixed ^ (mixed >> 31)) % below as u64).expect("small")
        };
        let mut paths = Vec::new();
        let mut targets = Vec::new();
        let mut flags = Vec::new();
        for _ in 0..1 + next(8) {
            let depth = 1 + next(4);
            let mut path: Vec<&str> = (0..depth).map(|_| NAMES[next(NAMES.len())]).collect();
            if next(10) == 0 {
                path.insert(0, "");
            }
            paths.push(path.join("/"));
            let parts: Vec<&str> = (0..1 + next(3))
                .map(|_| TARGETS[next(TARGETS.len())])
                .collect();
            targets.push(parts.join("/"));
            flags.push([b'0', b'2', b'2', b'2', b'5', b'1', b'6'][next(7)]);
        }
        let entries: Vec<Raw<'_>> = paths
            .iter()
            .zip(&targets)
            .zip(&flags)
            .map(|((path, target), &flag)| Raw {
                path,
                flag,
                target,
                contents: if flag == b'0' { b"bytes" } else { b"" },
            })
            .collect();
        tar_gz(&entries)
    }

    #[test]
    fn no_archive_touches_a_path_outside_its_folder() {
        let mut installed = 0;
        for seed in 0..2000 {
            let mut world = World::new(seed);
            if seed % 2 == 1 {
                world.files_mut().fold_case();
            }
            world.files_mut().write("/outside/secret", "secret");
            world.files_mut().write("/home/.urepo/kept", "kept");
            let before: Vec<(PathBuf, Option<Vec<u8>>)> = snapshot(&mut world);
            let result = install_into(&mut world, random_archive(seed), "file:///a/node.tar.gz");
            let after = snapshot(&mut world);
            let outside = |list: &[(PathBuf, Option<Vec<u8>>)]| -> Vec<(PathBuf, Option<Vec<u8>>)> {
                list.iter()
                    .filter(|(path, _)| !path.starts_with(TOOLS) && !path.starts_with("/a"))
                    .cloned()
                    .collect()
            };
            assert_eq!(outside(&before), outside(&after), "seed {seed}: {result:?}");
            let left: Vec<PathBuf> = after
                .iter()
                .map(|(path, _)| path.clone())
                .filter(|path| path.starts_with(TOOLS) && path != Path::new(TOOLS))
                .collect();
            match result {
                Ok(_) => {
                    installed += 1;
                    for path in &left {
                        if world.files().metadata(path).map(|found| found.kind) == Some(Kind::Link)
                        {
                            let to = resolve(&mut world, path);
                            assert!(
                                to.as_ref().is_some_and(|to| to.starts_with(FOLDER)),
                                "seed {seed}: {} leads to {to:?}",
                                path.display()
                            );
                        }
                    }
                }
                Err(_) => assert!(left.is_empty(), "seed {seed}: left {left:?}"),
            }
        }
        assert!(installed > 100, "only {installed} archives installed");
    }

    fn snapshot(world: &mut World) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let paths: Vec<PathBuf> = world.files().paths().map(Path::to_path_buf).collect();
        paths
            .into_iter()
            .map(|path| {
                let bytes = world.files().read(&path).map(<[u8]>::to_vec);
                (path, bytes)
            })
            .collect()
    }
}
