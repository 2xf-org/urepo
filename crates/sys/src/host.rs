//! What a machine is.

use std::fmt::{self, Display};
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Serialize, Serializer};

/// An operating system that urepo runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperatingSystem {
    /// Linux.
    Linux,
    /// macOS.
    Macos,
    /// Windows.
    Windows,
}

impl OperatingSystem {
    /// What separates the folders of a `PATH`: `;` on Windows and `:`
    /// elsewhere.
    #[must_use]
    pub const fn path_separator(self) -> &'static str {
        match self {
            Self::Windows => ";",
            Self::Linux | Self::Macos => ":",
        }
    }

    /// `folders` as one `PATH`, joined by [`path_separator`](Self::path_separator).
    #[must_use]
    pub fn join_paths(self, folders: &[PathBuf]) -> String {
        let folders: Vec<_> = folders
            .iter()
            .map(|folder| {
                let text = folder.to_string_lossy();
                match self {
                    Self::Windows => text.into_owned(),
                    Self::Linux | Self::Macos => text.replace('\\', "/"),
                }
            })
            .collect();
        folders.join(self.path_separator())
    }
}

/// A processor that urepo runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Architecture {
    /// 64-bit x86.
    X86_64,
    /// 64-bit ARM.
    Aarch64,
}

/// The operating system and processor of a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Platform {
    /// The operating system.
    pub operating_system: OperatingSystem,
    /// The processor.
    pub architecture: Architecture,
}

impl Platform {
    /// Every platform urepo runs on.
    pub const ALL: [Self; 6] = [
        Self::of(OperatingSystem::Linux, Architecture::X86_64),
        Self::of(OperatingSystem::Linux, Architecture::Aarch64),
        Self::of(OperatingSystem::Macos, Architecture::X86_64),
        Self::of(OperatingSystem::Macos, Architecture::Aarch64),
        Self::of(OperatingSystem::Windows, Architecture::X86_64),
        Self::of(OperatingSystem::Windows, Architecture::Aarch64),
    ];

    const fn of(operating_system: OperatingSystem, architecture: Architecture) -> Self {
        Self {
            operating_system,
            architecture,
        }
    }

    /// The Rust target that `urepo` is built for on this platform, which names
    /// its release archive, such as `x86_64-unknown-linux-gnu`.
    #[must_use]
    pub const fn rust_target(self) -> &'static str {
        match (self.architecture, self.operating_system) {
            (Architecture::X86_64, OperatingSystem::Linux) => "x86_64-unknown-linux-gnu",
            (Architecture::Aarch64, OperatingSystem::Linux) => "aarch64-unknown-linux-gnu",
            (Architecture::X86_64, OperatingSystem::Macos) => "x86_64-apple-darwin",
            (Architecture::Aarch64, OperatingSystem::Macos) => "aarch64-apple-darwin",
            (Architecture::X86_64, OperatingSystem::Windows) => "x86_64-pc-windows-msvc",
            (Architecture::Aarch64, OperatingSystem::Windows) => "aarch64-pc-windows-msvc",
        }
    }
}

/// Text that names no platform urepo runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownPlatform;

impl Display for UnknownPlatform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("it is one of linux, macos, windows, then `-`, then x86_64 or aarch64")
    }
}

impl std::error::Error for UnknownPlatform {}

/// Reads a platform as [`Display`] writes it, such as `macos-aarch64`.
impl FromStr for Platform {
    type Err = UnknownPlatform;

    fn from_str(text: &str) -> Result<Self, UnknownPlatform> {
        Self::ALL
            .into_iter()
            .find(|platform| platform.to_string() == text)
            .ok_or(UnknownPlatform)
    }
}

/// Writes the platform the way a key names it, such as `linux-x86_64`.
impl Display for Platform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operating_system = match self.operating_system {
            OperatingSystem::Linux => "linux",
            OperatingSystem::Macos => "macos",
            OperatingSystem::Windows => "windows",
        };
        let architecture = match self.architecture {
            Architecture::X86_64 => "x86_64",
            Architecture::Aarch64 => "aarch64",
        };
        write!(formatter, "{operating_system}-{architecture}")
    }
}

/// Writes the platform as [`Display`] does.
impl Serialize for Platform {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_platform_reads_back_what_it_writes() {
        for platform in Platform::ALL {
            assert_eq!(platform.to_string().parse(), Ok(platform));
        }
        assert_eq!("linux-riscv64".parse::<Platform>(), Err(UnknownPlatform));
    }

    #[test]
    fn join_paths_uses_forward_slashes_for_posix_and_preserves_windows_paths() {
        let mixed = [
            PathBuf::from(r"/home/user\.cargo\bin"),
            PathBuf::from("/usr/bin"),
        ];
        assert_eq!(
            OperatingSystem::Linux.join_paths(&mixed),
            "/home/user/.cargo/bin:/usr/bin"
        );
        assert_eq!(
            OperatingSystem::Macos.join_paths(&mixed),
            "/home/user/.cargo/bin:/usr/bin"
        );
        let windows = [
            PathBuf::from(r"C:\tools\bin"),
            PathBuf::from(r"C:\Windows\System32"),
        ];
        assert_eq!(
            OperatingSystem::Windows.join_paths(&windows),
            r"C:\tools\bin;C:\Windows\System32"
        );
    }
}
