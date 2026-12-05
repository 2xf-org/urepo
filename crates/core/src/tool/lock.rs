//! `urepo.lock`: the address and the checksum of the archive of each pinned
//! tool, and of the pinned urepo, for each platform. urepo writes it on a
//! laptop when a pin changes, and refuses it in CI when it is behind.

use std::collections::BTreeMap;
use std::path::Path;

use futures::StreamExt as _;
use futures::stream;
use serde::{Deserialize, Serialize};
use urepo_api::{Config, Tool};
use urepo_sys::{Platform, Sys};

use crate::tool::archive::{self, Named};
use crate::tool::error::ToolError;
use crate::tool::known;
use crate::tool::urepo;
use crate::tool::vendor;

/// The name of the lock, beside `urepo.toml`.
pub const LOCK: &str = "urepo.lock";

/// The first lines of the lock.
const HEADER: &str = "# The archives of the pinned tools. urepo install writes this file.\n\n";

/// How many files download at once.
const DOWNLOADS: usize = 4;

/// What a CI job does when the lock is behind.
const FIX_IN_CI: &str = "run urepo install on your machine, and commit urepo.lock";

/// `urepo.lock`, read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    /// Each archive, sorted by tool, version, and platform.
    #[serde(default, rename = "archive")]
    pub archives: Vec<Locked>,
}

/// The archive of one version of a tool for one platform.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Locked {
    /// The tool, such as `node`.
    pub tool: String,
    /// Its version.
    pub version: String,
    /// The platform, such as `linux-x86_64`.
    pub platform: String,
    /// The address of the archive.
    pub url: String,
    /// The SHA-256 checksum of the archive, in hexadecimal.
    pub sha256: String,
    /// The tag of a tool that a tag addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl Lock {
    /// The lock of the repository at `root`, or an empty one when it has
    /// none.
    ///
    /// # Errors
    ///
    /// [`ToolError::Unreadable`] when it is not a lock.
    pub fn read(sys: &dyn Sys, root: &Path) -> Result<Self, ToolError> {
        let bytes = match sys.read(&root.join(LOCK)) {
            Ok(bytes) => bytes,
            Err(urepo_sys::Error::NotFound { .. }) => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let text = String::from_utf8(bytes).map_err(|_| ToolError::Unreadable {
            reason: "it is not UTF-8 text".to_owned(),
        })?;
        toml_edit::de::from_str(&text).map_err(|error| ToolError::Unreadable {
            reason: error.message().to_owned(),
        })
    }

    /// The archive of `version` of `tool` for `platform`.
    #[must_use]
    pub fn archive(&self, tool: &str, version: &str, platform: Platform) -> Option<&Locked> {
        let platform = platform.to_string();
        self.archives.iter().find(|locked| {
            locked.tool == tool && locked.version == version && locked.platform == platform
        })
    }

    /// Whether the lock has `version` of `tool`, for any platform.
    #[must_use]
    pub fn holds(&self, tool: &str, version: &str) -> bool {
        self.archives
            .iter()
            .any(|locked| locked.tool == tool && locked.version == version)
    }

    /// Each pin of `config` that the lock does not have for `platform`, as
    /// `node 24.19.0`, with the pinned urepo, or as `just 1.0.0 for
    /// linux-x86_64` for a tool that the lock holds only for the platforms
    /// of the machines that installed it.
    #[must_use]
    pub fn behind(&self, config: &Config, platform: Platform) -> Vec<String> {
        locked_pins(config)
            .into_iter()
            .filter_map(|(name, version)| {
                let each_machine =
                    known::source(config, &name).is_ok_and(|source| source.each_machine());
                if !self.holds(&name, &version) {
                    Some(format!("{name} {version}"))
                } else if each_machine && self.archive(&name, &version, platform).is_none() {
                    Some(format!("{name} {version} for {platform}"))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Each `[tool.<name>]` of `config` whose address names no platform,
    /// while the lock holds it for more than one platform, with those
    /// platforms: one archive then runs on each of them.
    #[must_use]
    pub fn one_archive_for_many(&self, config: &Config) -> Vec<(String, Vec<String>)> {
        config
            .sources
            .keys()
            .filter(|name| known::source(config, name).is_ok_and(|source| !source.by_platform()))
            .filter_map(|name| {
                let mut platforms: Vec<String> = self
                    .archives
                    .iter()
                    .filter(|locked| &locked.tool == name)
                    .map(|locked| locked.platform.clone())
                    .collect();
                platforms.sort();
                platforms.dedup();
                (platforms.len() > 1).then(|| (name.clone(), platforms))
            })
            .collect()
    }

    fn write(&self, sys: &dyn Sys, root: &Path) -> Result<(), ToolError> {
        let body =
            toml_edit::ser::to_string_pretty(self).map_err(|error| ToolError::Unreadable {
                reason: error.to_string(),
            })?;
        urepo_sys::replace(sys, &root.join(LOCK), format!("{HEADER}{body}").as_bytes())?;
        Ok(())
    }
}

/// Each pin of `config` that is a tool with an archive: `[tools]`, and the
/// `tools` of each project, sorted by name and version, one time each. A pin
/// that is no known tool and has no `[tool.<name>]` has no archive here.
#[must_use]
pub fn pins(config: &Config) -> Vec<Tool> {
    let mut pins: Vec<Tool> = config
        .tools
        .iter()
        .chain(config.projects.values().flat_map(|project| &project.tools))
        .filter(|pin| known::has(config, &pin.name))
        .cloned()
        .collect();
    pins.sort();
    pins.dedup();
    pins
}

/// Each pin that the lock holds, as its name and version: the tools of
/// [`pins`], and urepo when the file pins it.
fn locked_pins(config: &Config) -> Vec<(String, String)> {
    let mut locked: Vec<(String, String)> = pins(config)
        .into_iter()
        .map(|pin| (pin.name, pin.version))
        .collect();
    if !config.urepo.is_empty() {
        locked.push((urepo::TOOL.to_owned(), config.urepo.clone()));
    }
    locked
}

/// The lock of the repository at `root`, made to hold each pin of `config`
/// and the pinned urepo, and nothing else, and whether it was written. In CI it is never written.
///
/// # Errors
///
/// [`ToolError::Behind`] in CI when a pin is not in the lock, and the errors
/// of the downloads that lock a new pin on a laptop.
pub async fn update(
    sys: &dyn Sys,
    root: &Path,
    config: &Config,
    ci: bool,
) -> Result<(Lock, bool), ToolError> {
    let platform = sys.platform();
    if ci {
        let lock = Lock::read(sys, root)?;
        let behind = lock.behind(config, platform);
        if !behind.is_empty() {
            let fix = if behind.iter().any(|pin| pin.contains(" for ")) {
                format!(
                    "run urepo install on a machine of {platform}, and commit urepo.lock, or give the tool targets in its [tool.<name>]"
                )
            } else {
                FIX_IN_CI.to_owned()
            };
            return Err(ToolError::Behind { pins: behind, fix });
        }
        return Ok((lock, false));
    }
    let (old, readable) = match Lock::read(sys, root) {
        Ok(lock) => (lock, true),
        Err(ToolError::Unreadable { .. }) => (Lock::default(), false),
        Err(error) => return Err(error),
    };
    let wanted = locked_pins(config);
    let mut archives: Vec<Locked> = old
        .archives
        .iter()
        .filter(|locked| {
            wanted
                .iter()
                .any(|(name, version)| *name == locked.tool && *version == locked.version)
        })
        .cloned()
        .collect();
    let mut changed = !readable || archives.len() != old.archives.len();
    for pin in &pins(config) {
        let source = known::source(config, &pin.name)?;
        let wanted: &[Platform] = if source.each_machine() {
            if old.archive(&pin.name, &pin.version, platform).is_some() {
                continue;
            }
            &[platform]
        } else {
            if old.holds(&pin.name, &pin.version) {
                continue;
            }
            &Platform::ALL
        };
        archives.extend(lock_pin(sys, &source, pin, wanted).await?);
        changed = true;
    }
    if !config.urepo.is_empty() && !old.holds(urepo::TOOL, &config.urepo) {
        archives.extend(urepo::lock(sys, &config.urepo).await?);
        changed = true;
    }
    archives.sort();
    let lock = Lock { archives };
    if changed {
        lock.write(sys, root)?;
    }
    Ok((lock, changed))
}

/// The archive of `pin`, from `source`, for each of `platforms` that has a
/// build of it.
async fn lock_pin(
    sys: &dyn Sys,
    source: &known::Source,
    pin: &Tool,
    platforms: &[Platform],
) -> Result<Vec<Locked>, ToolError> {
    let named = Named {
        tool: &pin.name,
        version: &pin.version,
    };
    let tag = match source.tags() {
        Some(tags) => Some(vendor::tag(sys, source, tags, named).await?),
        None => None,
    };
    let archives: Vec<(Platform, known::Archive)> = platforms
        .iter()
        .copied()
        .filter_map(|platform| {
            Some((
                platform,
                source.archive(&pin.version, tag.as_deref(), platform)?,
            ))
        })
        .collect();
    let mut urls: Vec<String> = archives
        .iter()
        .map(|(_, archive)| {
            archive
                .checksums
                .clone()
                .unwrap_or_else(|| archive.url.clone())
        })
        .collect();
    urls.sort_unstable();
    urls.dedup();
    let read: BTreeMap<String, Option<Vec<u8>>> = stream::iter(urls)
        .map(|url: String| async move {
            let bytes = archive::get(sys, named, &url).await?;
            Ok::<_, ToolError>((url, bytes))
        })
        .buffered(DOWNLOADS)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<_, _>>()?;
    let mut locked = Vec::new();
    for (platform, archive) in &archives {
        let sha256 = match &archive.checksums {
            Some(url) => {
                let text = read
                    .get(url.as_str())
                    .and_then(Option::as_ref)
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .unwrap_or_default();
                let file = vendor::file_name(&archive.url);
                vendor::listed(text, file).ok_or_else(|| ToolError::NotPublished {
                    tool: pin.name.clone(),
                    version: pin.version.clone(),
                    file: file.to_owned(),
                    url: url.clone(),
                })?
            }
            None => match read.get(archive.url.as_str()).and_then(Option::as_ref) {
                Some(bytes) => archive::checksum(bytes),
                None if source.by_platform() => continue,
                None => {
                    return Err(ToolError::Download {
                        tool: pin.name.clone(),
                        version: pin.version.clone(),
                        url: archive.url.clone(),
                        reason: "it is not there".to_owned(),
                    });
                }
            },
        };
        locked.push(Locked {
            tool: pin.name.clone(),
            version: pin.version.clone(),
            platform: platform.to_string(),
            url: archive.url.clone(),
            sha256,
            tag: tag.clone(),
        });
    }
    if locked.is_empty() {
        return Err(ToolError::NoBuild {
            tool: pin.name.clone(),
            version: pin.version.clone(),
            platform: sys.platform().to_string(),
        });
    }
    Ok(locked)
}

#[cfg(test)]
mod tests {
    use urepo_api::ToolSource;
    use urepo_sys::sim::{World, check};

    use super::*;

    const ROOT: &str = "/repo";

    fn config(version: &str) -> Config {
        let mut config = Config {
            tools: vec![Tool {
                name: "just".to_owned(),
                version: version.to_owned(),
            }],
            ..Config::default()
        };
        config.sources.insert(
            "just".to_owned(),
            ToolSource {
                url: "file:///archives/just-{version}.zip".to_owned(),
                programs: Vec::new(),
                ..ToolSource::default()
            },
        );
        config
    }

    fn update_in(world: &mut World, config: &Config, ci: bool) -> Result<(Lock, bool), ToolError> {
        world
            .run(async |sys| update(sys, Path::new(ROOT), config, ci).await)
            .finished()
            .expect("the update ends")
    }

    #[test]
    fn a_new_pin_updates_the_lock_on_a_laptop_and_fails_in_ci() {
        check(|world| {
            world.files_mut().write("/archives/just-1.0.0.zip", "one");
            world.files_mut().write("/archives/just-1.1.0.zip", "two");
            world.files_mut().create_folder(ROOT);
            let (lock, written) = update_in(world, &config("1.0.0"), false).expect("it locks");
            assert!(written);
            assert_eq!(lock.archives.len(), 1, "a laptop locks its own platform");
            assert_eq!(lock.archives[0].sha256, archive::checksum(b"one"));
            let (_, written) = update_in(world, &config("1.0.0"), false).expect("it is there");
            assert!(!written, "a lock that holds each pin is not written");
            let refused = update_in(world, &config("1.1.0"), true);
            assert_eq!(
                refused.map(|_| ()).map_err(|error| error.to_string()),
                Err("urepo.lock is behind urepo.toml: just 1.1.0 is not in it\n  fix: run urepo install on your machine, and commit urepo.lock".to_owned())
            );
            let (lock, written) = update_in(world, &config("1.1.0"), false).expect("it locks");
            assert!(written);
            assert!(lock.holds("just", "1.1.0"));
            assert!(
                !lock.holds("just", "1.0.0"),
                "a pin that is gone leaves the lock"
            );
        });
    }

    /// `SHA256SUMS` of urepo 2.0.0, as its release publishes it, with
    /// `sums` for each archive.
    fn publish_urepo(world: &mut World, sums: &str) {
        let text: String = Platform::ALL
            .into_iter()
            .map(|platform| {
                let url = urepo::archive_url("2.0.0", platform);
                format!("{sums}  {}\n", vendor::file_name(&url))
            })
            .collect();
        let sums_url = "https://github.com/2xf-org/urepo/releases/download/v2.0.0/SHA256SUMS";
        world.serve(sums_url, move |request: &urepo_sys::Request, _| {
            assert_eq!(request.url, sums_url);
            urepo_sys::Response {
                status: 200,
                headers: Vec::new(),
                body: text.clone().into_bytes(),
            }
        });
    }

    #[test]
    fn the_lock_holds_the_checksums_of_the_pinned_urepo_and_ci_refuses_one_without_them() {
        let mut world = World::new(1);
        world.files_mut().write("/archives/just-1.0.0.zip", "one");
        world.files_mut().create_folder(ROOT);
        publish_urepo(&mut world, &"a".repeat(64));
        let config = Config {
            urepo: "2.0.0".to_owned(),
            ..config("1.0.0")
        };
        let refused = update_in(&mut world, &config, true);
        assert_eq!(
            refused.map(|_| ()).map_err(|error| error.to_string()),
            Err("urepo.lock is behind urepo.toml: just 1.0.0 and urepo 2.0.0 are not in it\n  fix: run urepo install on your machine, and commit urepo.lock".to_owned())
        );
        let (lock, written) = update_in(&mut world, &config, false).expect("it locks");
        assert!(written);
        for platform in Platform::ALL {
            let locked = lock
                .archive(urepo::TOOL, "2.0.0", platform)
                .expect("each platform is locked");
            assert_eq!(locked.sha256, "a".repeat(64));
            assert_eq!(locked.url, urepo::archive_url("2.0.0", platform));
        }
        publish_urepo(&mut world, &"b".repeat(64));
        let (again, written) = update_in(&mut world, &config, false).expect("it is there");
        assert!(
            !written,
            "a release that changes later does not change the lock"
        );
        assert_eq!(again, lock);
        let (lock, _) = update_in(
            &mut world,
            &Config {
                urepo: String::new(),
                ..config
            },
            false,
        )
        .expect("it locks");
        assert!(
            !lock.holds(urepo::TOOL, "2.0.0"),
            "a pin that is gone leaves the lock"
        );
    }

    /// A table whose address names `{target}` locks the archive of each
    /// machine that installs it, and CI fails for a platform that no
    /// machine locked. `targets` locks each platform that it lists, by the
    /// tool's own name of the platform.
    #[test]
    fn a_table_locks_the_platform_of_each_machine_or_each_of_its_targets() {
        let mut world = World::new(1);
        world.files_mut().create_folder(ROOT);
        for platform in Platform::ALL {
            world.files_mut().write(
                format!("/archives/just-{platform}.zip"),
                platform.to_string(),
            );
        }
        world.files_mut().write("/archives/just-mac.zip", "mac");
        world.files_mut().write("/archives/just-linux.zip", "linux");
        let mut config = config("1.0.0");
        let table = config.sources.get_mut("just").expect("the table");
        table.url = "file:///archives/just-{target}.zip".to_owned();
        let linux: Platform = "linux-x86_64".parse().expect("a platform");
        let mac: Platform = "macos-aarch64".parse().expect("a platform");
        world.set_platform(mac);
        let (lock, _) = update_in(&mut world, &config, false).expect("it locks");
        assert_eq!(lock.archives.len(), 1);
        assert_eq!(lock.archives[0].platform, "macos-aarch64");
        assert_eq!(lock.archives[0].sha256, archive::checksum(b"macos-aarch64"));
        world.set_platform(linux);
        let refused = update_in(&mut world, &config, true).map_err(|error| error.to_string());
        assert_eq!(
            refused.map(|_| ()),
            Err("urepo.lock is behind urepo.toml: just 1.0.0 for linux-x86_64 is not in it\n  fix: run urepo install on a machine of linux-x86_64, and commit urepo.lock, or give the tool targets in its [tool.<name>]".to_owned())
        );
        let (lock, _) = update_in(&mut world, &config, false).expect("a linux laptop adds its own");
        let platforms: Vec<&str> = lock
            .archives
            .iter()
            .map(|locked| locked.platform.as_str())
            .collect();
        assert_eq!(platforms, ["linux-x86_64", "macos-aarch64"]);
        assert_eq!(lock.archives[0].sha256, archive::checksum(b"linux-x86_64"));
        assert!(
            lock.one_archive_for_many(&config).is_empty(),
            "each platform has its archive"
        );

        world.files_mut().remove("/repo/urepo.lock");
        let table = config.sources.get_mut("just").expect("the table");
        table.targets = [("macos-aarch64", "mac"), ("linux-x86_64", "linux")]
            .map(|(platform, target)| (platform.to_owned(), target.to_owned()))
            .into();
        let (lock, _) = update_in(&mut world, &config, false).expect("it locks each target");
        let locked: Vec<(&str, &str)> = lock
            .archives
            .iter()
            .map(|locked| (locked.platform.as_str(), locked.url.as_str()))
            .collect();
        assert_eq!(
            locked,
            [
                ("linux-x86_64", "file:///archives/just-linux.zip"),
                ("macos-aarch64", "file:///archives/just-mac.zip")
            ]
        );
        world.set_platform(mac);
        assert!(
            update_in(&mut world, &config, true).is_ok(),
            "CI of each target reads the lock"
        );
    }

    /// A table whose address names no platform is one archive for every
    /// platform, and the lock says so once two platforms hold it.
    #[test]
    fn one_archive_for_two_platforms_is_named() {
        let mut world = World::new(1);
        world.files_mut().create_folder(ROOT);
        world.files_mut().write("/archives/just-1.0.0.zip", "one");
        let config = config("1.0.0");
        update_in(&mut world, &config, false).expect("it locks");
        world.set_platform("macos-aarch64".parse().expect("a platform"));
        let (lock, _) = update_in(&mut world, &config, false).expect("it locks");
        assert_eq!(
            lock.one_archive_for_many(&config),
            [(
                "just".to_owned(),
                vec!["linux-x86_64".to_owned(), "macos-aarch64".to_owned()]
            )]
        );
    }

    #[test]
    fn a_lock_is_read_back_as_it_was_written() {
        let mut world = World::new(1);
        world.files_mut().write("/archives/just-1.0.0.zip", "one");
        world.files_mut().create_folder(ROOT);
        let (lock, _) = update_in(&mut world, &config("1.0.0"), false).expect("it locks");
        let read = world
            .run(async |sys| Lock::read(sys, Path::new(ROOT)))
            .finished()
            .expect("it ends")
            .expect("it reads");
        assert_eq!(read, lock);
    }
}
