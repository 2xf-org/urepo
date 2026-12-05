//! The simulated file tree.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::path::{Component, Path, PathBuf};

use crate::clock::Timestamp;
use crate::error::{Error, Result};
use crate::file::{Created, Entry, Found, Kind, MODE_BITS, Metadata, Put};

/// The files, folders, and links of a simulated world, at absolute paths.
///
/// Tests set it up and inspect it through
/// [`World::files_mut`](crate::sim::World::files_mut) and
/// [`World::files`](crate::sim::World::files), and process handlers read it
/// through [`Invocation`](crate::sim::Invocation). A relative path given to
/// these methods is taken from `/`. Two trees are equal when they hold the
/// same entries with the same contents and times.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    nodes: BTreeMap<PathBuf, Node>,
    /// Whether two names that differ only in case name one entry, as on the
    /// disks of macOS and Windows. The tree then keeps each name in lower
    /// case.
    fold: bool,
    /// The permission bits of each folder that has others than 0o755.
    modes: BTreeMap<PathBuf, u32>,
    /// The wall clock, which stamps every change.
    pub(crate) now: Timestamp,
}

/// One entry in the simulated filesystem with its modification timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    content: Content,
    modified: Timestamp,
}

/// Payload stored at a simulated filesystem path.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    File {
        bytes: Vec<u8>,
        mode: u32,
    },
    Folder,
    Link {
        target: PathBuf,
    },
    /// A FIFO, a socket, or a device.
    Other,
}

/// The permission bits of a new file.
const NEW_FILE: u32 = 0o644;

/// Whether resolving a path follows a link at its last component.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Follow,
    Keep,
}

/// How many links one path may pass through, as on Linux.
const MOST_LINKS: usize = 40;

/// `path` taken from `folder` when it is relative, with `.` and `..` removed.
pub(crate) fn absolute(folder: &Path, path: &Path) -> PathBuf {
    let mut parts: Vec<String> = Vec::new();
    for component in folder.join(path).components() {
        match component {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
        }
    }
    if parts.is_empty() {
        PathBuf::from("/")
    } else {
        PathBuf::from(format!("/{}", parts.join("/")))
    }
}

fn failure(action: &'static str, path: &Path, reason: &str) -> Error {
    Error::File {
        action,
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    }
}

fn not_found(path: &Path) -> Error {
    Error::NotFound {
        path: path.to_path_buf(),
    }
}

impl Files {
    /// The contents of the file at `path`, following links, or `None` when
    /// no file is there.
    #[must_use]
    pub fn read(&self, path: impl AsRef<Path>) -> Option<&[u8]> {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Follow);
        match &self.nodes.get(&path)?.content {
            Content::File { bytes, .. } => Some(bytes),
            Content::Folder | Content::Link { .. } | Content::Other => None,
        }
    }

    /// What is at `path`, without following a link there.
    #[must_use]
    pub fn metadata(&self, path: impl AsRef<Path>) -> Option<Metadata> {
        self.inspect(&absolute(Path::new("/"), path.as_ref()))
    }

    /// Makes two names that differ only in case name one entry from now on,
    /// as on the disks of macOS and Windows. Call it before any entry is
    /// made.
    pub fn fold_case(&mut self) {
        self.fold = true;
    }

    /// The target of the symbolic link at `path`, or `None` when no link is
    /// there.
    #[must_use]
    pub fn link_target(&self, path: impl AsRef<Path>) -> Option<&Path> {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Keep);
        match &self.nodes.get(&path)?.content {
            Content::Link { target } => Some(target),
            Content::File { .. } | Content::Folder | Content::Other => None,
        }
    }

    /// The permission bits of the file at `path`, or `None` when no file is
    /// there.
    #[must_use]
    pub fn mode(&self, path: impl AsRef<Path>) -> Option<u32> {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Keep);
        match &self.nodes.get(&path)?.content {
            Content::File { mode, .. } => Some(*mode),
            _ => None,
        }
    }

    /// Whether only its owner can open the folder at `path`.
    #[must_use]
    pub fn is_private(&self, path: impl AsRef<Path>) -> bool {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Keep);
        self.folder_mode(&path) & 0o077 == 0
    }

    /// The permission bits of the folder at `path`, as the tree keeps it.
    fn folder_mode(&self, path: &Path) -> u32 {
        self.modes.get(path).copied().unwrap_or(0o755)
    }

    /// `name` as the tree keeps it.
    fn named(&self, name: &Path) -> PathBuf {
        if self.fold {
            PathBuf::from(name.to_string_lossy().to_lowercase())
        } else {
            name.to_path_buf()
        }
    }

    /// Every path that holds an entry, in order.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.nodes.keys().map(PathBuf::as_path)
    }

    /// Puts a file with `bytes` at `path`, in place of a file there, and
    /// creates its missing folders.
    ///
    /// # Panics
    ///
    /// When a folder of `path` is a file, or `path` is a folder.
    #[track_caller]
    pub fn write(&mut self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let path = absolute(Path::new("/"), path.as_ref());
        self.put(&path, bytes.into())
            .expect("a test writes a file where a file can go");
    }

    /// Sets the permission bits of the file at `path`.
    ///
    /// # Panics
    ///
    /// When no file is at `path`.
    #[track_caller]
    pub fn set_mode(&mut self, path: impl AsRef<Path>, mode: u32) {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Follow);
        match self.nodes.get_mut(&path).map(|node| &mut node.content) {
            Some(Content::File { mode: bits, .. }) => *bits = mode & MODE_BITS,
            Some(Content::Folder) => {
                self.modes.insert(path, mode & MODE_BITS);
            }
            _ => panic!("a test sets the mode of a file or a folder that exists"),
        }
    }

    /// The permission bits of the folder at `path`, or `None` when no
    /// folder is there.
    #[must_use]
    pub fn folder_mode_of(&self, path: impl AsRef<Path>) -> Option<u32> {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Keep);
        (self.kind(&path) == Some(Kind::Folder)).then(|| self.folder_mode(&path))
    }

    /// Makes a FIFO at `path`, and its missing folders.
    ///
    /// # Panics
    ///
    /// When an entry is at `path`, or a folder of it is a file.
    #[track_caller]
    pub fn make_fifo(&mut self, path: impl AsRef<Path>) {
        let path = absolute(Path::new("/"), path.as_ref());
        self.create_parents("create", &path)
            .expect("a test makes a FIFO where one can go");
        assert!(
            self.kind(&path).is_none(),
            "a test makes a FIFO at a free path"
        );
        self.insert(&path, Content::Other);
    }

    /// Sets or clears the executable bit of the file at `path`.
    ///
    /// # Panics
    ///
    /// When no file is at `path`.
    #[track_caller]
    pub fn set_executable(&mut self, path: impl AsRef<Path>, executable: bool) {
        let path = absolute(Path::new("/"), path.as_ref());
        self.change_executable(&path, executable)
            .expect("a test marks a file that exists");
    }

    /// Creates a folder and its missing parents.
    ///
    /// # Panics
    ///
    /// When a file is in the way.
    #[track_caller]
    pub fn create_folder(&mut self, path: impl AsRef<Path>) {
        let path = absolute(Path::new("/"), path.as_ref());
        self.make_folder(&path)
            .expect("a test creates a folder where a folder can go");
    }

    /// Creates a symbolic link at `path` to `target`, and its missing
    /// folders.
    ///
    /// # Panics
    ///
    /// When an entry is at `path`, or a folder of it is a file.
    #[track_caller]
    pub fn link(&mut self, target: impl AsRef<Path>, path: impl AsRef<Path>) {
        let path = self.resolve(&absolute(Path::new("/"), path.as_ref()), Last::Keep);
        self.create_parents("link", &path)
            .expect("a test links where a link can go");
        self.make_link(target.as_ref(), &path)
            .expect("a test links at a free path");
    }

    /// Removes whatever is at `path`, with everything in it.
    pub fn remove(&mut self, path: impl AsRef<Path>) {
        self.delete(&absolute(Path::new("/"), path.as_ref()));
    }

    /// The path that `path` names once every link on the way is followed, and
    /// the link at its end too when `last` says so.
    fn resolve(&self, path: &Path, last: Last) -> PathBuf {
        let mut pending: Vec<PathBuf> = Vec::new();
        push_components(&mut pending, path);
        let mut resolved = PathBuf::from("/");
        let mut hops = 0;
        while let Some(name) = pending.pop() {
            let candidate = absolute(&resolved, &self.named(&name));
            let follow = !pending.is_empty() || last == Last::Follow;
            match self.nodes.get(&candidate) {
                Some(Node {
                    content: Content::Link { target },
                    ..
                }) if follow && hops < MOST_LINKS => {
                    hops += 1;
                    let target = absolute(&resolved, target);
                    push_components(&mut pending, &target);
                    resolved = PathBuf::from("/");
                }
                _ => resolved = candidate,
            }
        }
        resolved
    }

    fn kind(&self, path: &Path) -> Option<Kind> {
        if path.parent().is_none() {
            return Some(Kind::Folder);
        }
        self.nodes.get(path).map(|node| match node.content {
            Content::File { .. } | Content::Other => Kind::File,
            Content::Folder => Kind::Folder,
            Content::Link { .. } => Kind::Link,
        })
    }

    fn inspect(&self, path: &Path) -> Option<Metadata> {
        let path = self.resolve(path, Last::Keep);
        if path.parent().is_none() {
            return Some(Metadata {
                kind: Kind::Folder,
                size: 0,
                executable: false,
                modified: Timestamp::default(),
            });
        }
        let node = self.nodes.get(&path)?;
        let (kind, size, executable) = match &node.content {
            Content::File { bytes, mode } => (
                Kind::File,
                u64::try_from(bytes.len()).expect("a simulated file fits a u64"),
                mode & 0o111 != 0,
            ),
            Content::Other => (Kind::File, 0, false),
            Content::Folder => (Kind::Folder, 0, false),
            Content::Link { .. } => (Kind::Link, 0, false),
        };
        Some(Metadata {
            kind,
            size,
            executable,
            modified: node.modified,
        })
    }

    /// Creates every missing folder above `path`, which must be resolved.
    fn create_parents(&mut self, action: &'static str, path: &Path) -> Result<()> {
        let mut folders: Vec<&Path> = path.ancestors().skip(1).collect();
        folders.reverse();
        for folder in folders {
            match self.kind(folder) {
                Some(Kind::Folder) => {}
                None => {
                    self.insert(folder, Content::Folder);
                }
                Some(Kind::File) => {
                    return Err(failure(action, path, "a folder on its path is a file"));
                }
                Some(Kind::Link) => {
                    return Err(failure(action, path, "a folder on its path is a link"));
                }
            }
        }
        Ok(())
    }

    fn require_parent(&self, path: &Path) -> Result<()> {
        match path.parent().map(|parent| self.kind(parent)) {
            None | Some(Some(Kind::Folder)) => Ok(()),
            Some(_) => Err(not_found(path)),
        }
    }

    fn insert(&mut self, path: &Path, content: Content) {
        let node = Node {
            content,
            modified: self.now,
        };
        self.nodes.insert(path.to_path_buf(), node);
    }

    /// The paths of the entry at `path` and of everything in it.
    fn subtree(&self, path: &Path) -> Vec<PathBuf> {
        self.nodes
            .range::<Path, _>((Bound::Included(path), Bound::Unbounded))
            .map(|(key, _)| key)
            .take_while(|key| key.starts_with(path))
            .cloned()
            .collect()
    }

    fn delete(&mut self, path: &Path) {
        let path = self.resolve(path, Last::Keep);
        for key in self.subtree(&path) {
            self.nodes.remove(&key);
            self.modes.remove(&key);
        }
    }

    pub(crate) fn read_file(&self, path: &Path) -> Result<Vec<u8>> {
        let resolved = self.resolve(path, Last::Follow);
        match self.nodes.get(&resolved).map(|node| &node.content) {
            None => Err(not_found(path)),
            Some(Content::Folder) => Err(failure("read", path, "it is a folder")),
            Some(Content::Link { .. }) => Err(failure("read", path, "too many links")),
            Some(Content::Other) => Err(failure("read", path, "it is not a regular file")),
            Some(Content::File { bytes, .. }) => Ok(bytes.clone()),
        }
    }

    pub(crate) fn write_new(&mut self, path: &Path, bytes: &[u8]) -> Result<Created> {
        let path = self.resolve(path, Last::Keep);
        if self.kind(&path).is_some() {
            return Ok(Created::Existed);
        }
        self.create_parents("write", &path)?;
        let content = Content::File {
            bytes: bytes.to_vec(),
            mode: NEW_FILE,
        };
        self.insert(&path, content);
        Ok(Created::New)
    }

    /// Writes a file in place of any file at `path`, as a process does.
    pub(crate) fn put(&mut self, path: &Path, bytes: Vec<u8>) -> Result<()> {
        let path = self.resolve(path, Last::Follow);
        if self.kind(&path) == Some(Kind::Folder) {
            return Err(failure("write", &path, "it is a folder"));
        }
        self.create_parents("write", &path)?;
        let mode = match self.nodes.get(&path).map(|node| &node.content) {
            Some(Content::File { mode, .. }) => *mode,
            _ => NEW_FILE,
        };
        self.insert(&path, Content::File { bytes, mode });
        Ok(())
    }

    pub(crate) fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        let source = self.resolve(from, Last::Keep);
        let destination = self.resolve(to, Last::Keep);
        let Some(moved) = self.kind(&source) else {
            return Err(not_found(from));
        };
        if source == destination {
            return Ok(());
        }
        if destination.starts_with(&source) {
            return Err(failure("rename", from, "a folder cannot move into itself"));
        }
        self.require_parent(&destination)?;
        match (moved, self.kind(&destination)) {
            (_, None) => {}
            (Kind::Folder, Some(Kind::Folder)) => {
                if self.subtree(&destination).len() > 1 {
                    return Err(failure("rename", to, "the folder is not empty"));
                }
            }
            (Kind::Folder, Some(_)) => return Err(failure("rename", to, "it is not a folder")),
            (_, Some(Kind::Folder)) => return Err(failure("rename", to, "it is a folder")),
            (_, Some(_)) => {}
        }
        self.delete(&destination);
        for key in self.subtree(&source) {
            let node = self
                .nodes
                .remove(&key)
                .expect("the subtree lists present keys");
            let rest = key
                .strip_prefix(&source)
                .expect("the subtree lists keys under its root");
            let moved = absolute(&destination, rest);
            if let Some(mode) = self.modes.remove(&key) {
                self.modes.insert(moved.clone(), mode);
            }
            self.nodes.insert(moved, node);
        }
        Ok(())
    }

    pub(crate) fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        let folder = self.resolve(path, Last::Follow);
        match self.kind(&folder) {
            None => return Err(not_found(path)),
            Some(Kind::Folder) => {}
            Some(_) => return Err(failure("list", path, "it is not a folder")),
        }
        let entries = self
            .nodes
            .range::<Path, _>((Bound::Excluded(folder.as_path()), Bound::Unbounded))
            .take_while(|(key, _)| key.starts_with(&folder))
            .filter(|(key, _)| key.parent() == Some(folder.as_path()))
            .map(|(key, node)| Entry {
                name: key
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                kind: match node.content {
                    Content::File { .. } | Content::Other => Kind::File,
                    Content::Folder => Kind::Folder,
                    Content::Link { .. } => Kind::Link,
                },
            })
            .collect();
        Ok(entries)
    }

    pub(crate) fn make_folder(&mut self, path: &Path) -> Result<()> {
        let path = self.resolve(path, Last::Follow);
        self.create_parents("create", &path)?;
        match self.kind(&path) {
            None => {
                self.insert(&path, Content::Folder);
                Ok(())
            }
            Some(Kind::Folder) => Ok(()),
            Some(_) => Err(failure("create", &path, "a file is in the way")),
        }
    }

    pub(crate) fn copy(&mut self, from: &Path, to: &Path) -> Result<()> {
        let source = self.resolve(from, Last::Follow);
        let (bytes, mode) = match self.nodes.get(&source).map(|node| &node.content) {
            Some(Content::File { bytes, mode }) => (bytes.clone(), *mode),
            Some(_) => return Err(failure("copy", from, "it is not a file")),
            None => return Err(not_found(from)),
        };
        let destination = self.resolve(to, Last::Keep);
        self.require_parent(&destination)?;
        if self.kind(&destination) == Some(Kind::Folder) {
            return Err(failure("copy", to, "it is a folder"));
        }
        self.insert(&destination, Content::File { bytes, mode });
        Ok(())
    }

    pub(crate) fn exists_following(&self, path: &Path) -> bool {
        let resolved = self.resolve(path, Last::Follow);
        resolved.parent().is_none() || self.nodes.contains_key(&resolved)
    }

    pub(crate) fn change_executable(&mut self, path: &Path, executable: bool) -> Result<()> {
        let resolved = self.resolve(path, Last::Follow);
        let now = self.now;
        match self.nodes.get_mut(&resolved) {
            Some(Node {
                content: Content::File { mode, .. },
                modified,
            }) => {
                *mode = if executable {
                    *mode | 0o111
                } else {
                    *mode & !0o111
                };
                *modified = now;
                Ok(())
            }
            Some(_) => Ok(()),
            None => Err(not_found(path)),
        }
    }

    pub(crate) fn read_link(&self, path: &Path) -> Result<PathBuf> {
        let path = self.resolve(path, Last::Keep);
        match self.nodes.get(&path) {
            Some(Node {
                content: Content::Link { target },
                ..
            }) => Ok(target.clone()),
            Some(_) => Err(failure("read_link", &path, "it is not a link")),
            None => Err(Error::NotFound { path }),
        }
    }

    /// Makes a link to `target` at `path` and the folders above it, as a
    /// process does.
    pub(crate) fn made_link(&mut self, target: &Path, path: &Path) -> Result<()> {
        let path = self.resolve(path, Last::Keep);
        self.create_parents("link", &path)?;
        self.make_link(target, &path)
    }

    pub(crate) fn make_link(&mut self, target: &Path, path: &Path) -> Result<()> {
        let path = self.resolve(path, Last::Keep);
        if self.kind(&path).is_some() {
            return Err(failure("link", &path, "an entry is already there"));
        }
        self.require_parent(&path)?;
        let target = target.to_path_buf();
        self.insert(&path, Content::Link { target });
        Ok(())
    }
}

/// Whether a call below a folder makes the missing folders on its way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Make,
    Keep,
}

impl Files {
    /// The path of `path` below `base`, with each folder on the way checked
    /// without following a link, or `None` when a name on the way is
    /// missing and `way` keeps it so.
    fn below(
        &mut self,
        action: &'static str,
        base: &Path,
        path: &Path,
        way: Way,
    ) -> Result<Option<PathBuf>> {
        let full = base.join(path);
        let mut names = Vec::new();
        for component in path.components() {
            match component {
                Component::Normal(name) => names.push(name.to_owned()),
                _ => return Err(failure(action, &full, "it is not a relative path of names")),
            }
        }
        let Some((last, folders)) = names.split_last() else {
            return Err(failure(action, &full, "it names no file"));
        };
        let mut at = self.resolve(base, Last::Follow);
        for name in folders {
            at.push(self.named(Path::new(name)));
            match self.kind(&at) {
                Some(Kind::Folder) => {}
                Some(Kind::Link) => {
                    return Err(failure(
                        action,
                        &full,
                        "a name on its way is a symbolic link",
                    ));
                }
                Some(Kind::File) => {
                    return Err(failure(action, &full, "a name on its way is a file"));
                }
                None if way == Way::Make => self.insert(&at, Content::Folder),
                None => return Ok(None),
            }
        }
        at.push(self.named(Path::new(last)));
        Ok(Some(at))
    }

    pub(crate) fn look_below(&mut self, base: &Path, path: &Path) -> Result<Option<Found>> {
        let Some(at) = self.below("read", base, path, Way::Keep)? else {
            return Ok(None);
        };
        Ok(match self.nodes.get(&at).map(|node| &node.content) {
            None => None,
            Some(Content::File { mode, .. }) => Some(Found::File { mode: *mode }),
            Some(Content::Other) => Some(Found::Other),
            Some(Content::Link { target }) => Some(Found::Link {
                target: target.clone(),
            }),
            Some(Content::Folder) => Some(Found::Folder {
                entries: self.list(&at)?,
                mode: self.folder_mode(&at),
            }),
        })
    }

    /// Sets the permission bits of the folder at `path` below `base`.
    pub(crate) fn set_folder_mode_below(
        &mut self,
        base: &Path,
        path: &Path,
        mode: u32,
    ) -> Result<()> {
        let full = base.join(path);
        let Some(at) = self.below("write", base, path, Way::Keep)? else {
            return Err(not_found(&full));
        };
        if self.kind(&at) != Some(Kind::Folder) {
            return Err(failure("write", &full, "it is not a folder"));
        }
        self.modes.insert(at, mode & MODE_BITS);
        Ok(())
    }

    /// Puts `put` at `path` below `base`. Without `replace`, an entry at
    /// `path` is kept, and the call fails.
    pub(crate) fn put_below(
        &mut self,
        base: &Path,
        path: &Path,
        put: Put<'_>,
        replace: bool,
    ) -> Result<()> {
        let full = base.join(path);
        let at = self
            .below("write", base, path, Way::Make)?
            .ok_or_else(|| failure("write", &full, "a folder on its way cannot be made"))?;
        match self.kind(&at) {
            Some(Kind::Folder) => return Err(failure("write", &full, "it is a folder")),
            Some(_) if !replace => return Err(failure("write", &full, "an entry is there")),
            _ => {}
        }
        let content = match put {
            Put::File { from, mode } => Content::File {
                bytes: self.read_regular("write", from)?,
                mode: mode & MODE_BITS,
            },
            Put::Link { target } => Content::Link {
                target: target.to_path_buf(),
            },
        };
        self.insert(&at, content);
        Ok(())
    }

    /// The bytes and the permission bits of the regular file at `path`
    /// below `base`, or `None` when nothing is there.
    pub(crate) fn file_below(
        &mut self,
        base: &Path,
        path: &Path,
    ) -> Result<Option<(Vec<u8>, u32)>> {
        let full = base.join(path);
        let Some(at) = self.below("read", base, path, Way::Keep)? else {
            return Ok(None);
        };
        match self.nodes.get(&at).map(|node| &node.content) {
            None => Ok(None),
            Some(Content::File { bytes, mode }) => Ok(Some((bytes.clone(), *mode))),
            Some(Content::Link { .. }) => Err(failure("read", &full, "it is a symbolic link")),
            Some(_) => Err(failure("read", &full, "it is not a regular file")),
        }
    }

    /// Creates the new file `path` with `bytes`, which only its owner can
    /// read, and its missing folders.
    pub(crate) fn create_owned(&mut self, path: &Path, bytes: Vec<u8>) -> Result<()> {
        let path = self.resolve(path, Last::Keep);
        if self.kind(&path).is_some() {
            return Err(failure("write", &path, "an entry is there"));
        }
        self.create_parents("write", &path)?;
        self.insert(&path, Content::File { bytes, mode: 0o600 });
        Ok(())
    }

    /// Makes the folder `path` and its parents, and only its owner can
    /// open it.
    pub(crate) fn real_path(&self, path: &Path) -> Result<PathBuf> {
        let resolved = self.resolve(path, Last::Follow);
        if self.kind(&resolved).is_none() {
            return Err(not_found(path));
        }
        Ok(resolved)
    }

    pub(crate) fn make_new_folder(&mut self, path: &Path) -> Result<Created> {
        if self.kind(&self.resolve(path, Last::Keep)).is_some() {
            return Ok(Created::Existed);
        }
        self.make_private_folder(path)?;
        Ok(Created::New)
    }

    pub(crate) fn make_private_folder(&mut self, path: &Path) -> Result<()> {
        let existed = self.kind(&self.resolve(path, Last::Keep)).is_some();
        self.make_folder(path)?;
        if !existed {
            let path = self.resolve(path, Last::Follow);
            self.modes.insert(path, 0o700);
        }
        Ok(())
    }

    /// The bytes of the regular file at `path`, following links.
    fn read_regular(&self, action: &'static str, path: &Path) -> Result<Vec<u8>> {
        let resolved = self.resolve(path, Last::Follow);
        match self.nodes.get(&resolved).map(|node| &node.content) {
            Some(Content::File { bytes, .. }) => Ok(bytes.clone()),
            None => Err(not_found(path)),
            Some(_) => Err(failure(action, path, "it is not a regular file")),
        }
    }

    pub(crate) fn remove_below(&mut self, base: &Path, path: &Path) -> Result<()> {
        let full = base.join(path);
        let Some(at) = self.below("remove", base, path, Way::Keep)? else {
            return Ok(());
        };
        match self.kind(&at) {
            None => Ok(()),
            Some(Kind::Folder) if self.subtree(&at).len() > 1 => {
                Err(failure("remove", &full, "it is a folder that is not empty"))
            }
            Some(_) => {
                self.nodes.remove(&at);
                self.modes.remove(&at);
                Ok(())
            }
        }
    }
}

/// Pushes the names of `path` onto `pending` so that the first pops first.
fn push_components(pending: &mut Vec<PathBuf>, path: &Path) {
    let names: Vec<PathBuf> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(PathBuf::from(name)),
            _ => None,
        })
        .collect();
    pending.extend(names.into_iter().rev());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_path_is_taken_from_the_folder() {
        let folder = Path::new("/work/a");
        assert_eq!(
            absolute(folder, Path::new("b/../c")),
            Path::new("/work/a/c")
        );
        assert_eq!(absolute(folder, Path::new("/x/./y")), Path::new("/x/y"));
    }

    #[test]
    fn a_link_to_a_folder_reaches_its_files() {
        let mut files = Files::default();
        files.write("/real/a", "1");
        files.link("../real", "/work/linked");
        assert_eq!(files.read("/work/linked/a"), Some(&b"1"[..]));
        assert_eq!(
            files.metadata("/work/linked").map(|it| it.kind),
            Some(Kind::Link)
        );
    }

    #[test]
    fn a_folder_lists_only_its_own_children_by_name() {
        let mut files = Files::default();
        files.write("/a/z", "");
        files.write("/a/b/c", "");
        files.write("/a b", "");
        let names: Vec<String> = files
            .list(Path::new("/a"))
            .expect("the folder exists")
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["b", "z"]);
    }

    #[test]
    fn renaming_a_folder_moves_everything_in_it() {
        let mut files = Files::default();
        files.write("/a/b/c", "1");
        files
            .rename(Path::new("/a"), Path::new("/d"))
            .expect("the folder moves");
        assert_eq!(files.read("/d/b/c"), Some(&b"1"[..]));
        assert!(files.metadata("/a").is_none());
    }

    #[test]
    fn a_folded_tree_names_one_entry_in_any_case() {
        let mut files = Files::default();
        files.fold_case();
        files.write("/repo/src/app.js", "1");
        files.write("/repo/Src/gen.txt", "2");
        assert_eq!(files.read("/repo/SRC/app.js"), Some(&b"1"[..]));
        assert_eq!(files.read("/repo/src/GEN.txt"), Some(&b"2"[..]));
        assert_eq!(files.paths().count(), 4);
    }

    #[test]
    fn a_link_loop_ends() {
        let mut files = Files::default();
        files.link("/b", "/a");
        files.link("/a", "/b");
        assert!(files.read_file(Path::new("/a")).is_err());
    }
}
