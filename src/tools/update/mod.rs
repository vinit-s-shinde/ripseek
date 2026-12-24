//! Explicit updater for standalone GitHub release binaries.
mod install;
pub(crate) mod transport;

use crate::cli::UpdateArgs;
use semver::Version;
use serde::Deserialize;
use std::cmp::Ordering;
use std::path::PathBuf;

const RELEASES: &str = "https://github.com/vinit-s-shinde/ripseek/releases";
const LATEST: &str = "https://api.github.com/repos/vinit-s-shinde/ripseek/releases/latest";
const MAX_BINARY: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Windows,
    WindowsArm,
    Mac,
    Linux,
    LinuxArm,
}

impl Target {
    fn current() -> Result<Self, String> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") if cfg!(target_env = "msvc") => Ok(Self::Windows),
            ("windows", "aarch64") if cfg!(target_env = "msvc") => Ok(Self::WindowsArm),
            ("macos", "aarch64") => Ok(Self::Mac),
            ("linux", "x86_64") if cfg!(target_env = "gnu") => Ok(Self::Linux),
            ("linux", "aarch64") if cfg!(target_env = "gnu") => Ok(Self::LinuxArm),
            _ => Err(format!(
                "no standalone update for this target; see {RELEASES}"
            )),
        }
    }

    fn archive(self) -> &'static str {
        match self {
            Self::Windows => "ripseek-windows-x86_64.zip",
            Self::WindowsArm => "ripseek-aarch64-pc-windows-msvc.zip",
            Self::Mac => "ripseek-aarch64-apple-darwin.tar.gz",
            Self::Linux => "ripseek-x86_64-unknown-linux-gnu.tar.gz",
            Self::LinuxArm => "ripseek-aarch64-unknown-linux-gnu.tar.gz",
        }
    }

    fn installed_name(self) -> &'static str {
        match self {
            Self::Windows | Self::WindowsArm => "ripseek.exe",
            _ => "ripseek",
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

impl Release {
    fn version(&self) -> Result<Version, String> {
        let tag = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        let version = Version::parse(tag).map_err(|_| "invalid GitHub release version")?;
        if self.draft || self.prerelease || !version.pre.is_empty() {
            return Err("GitHub did not return a stable release".into());
        }
        Ok(version)
    }

    fn asset(&self, target: Target) -> Result<&Asset, String> {
        let name = target.archive();
        let asset = self
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .ok_or_else(|| format!("{} has no {name}; see {RELEASES}", self.tag_name))?;
        if !(1..=MAX_BINARY).contains(&asset.size) {
            return Err("GitHub archive size is outside the allowed range".into());
        }
        Ok(asset)
    }
}

fn current_executable() -> Result<PathBuf, String> {
    std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|err| format!("cannot resolve the running ripseek executable: {err}"))
}

pub(crate) fn run(args: UpdateArgs) -> Result<i32, String> {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| "invalid build version")?;
    let transport = transport::Transport::new();
    let release: Release =
        serde_json::from_slice(&transport.metadata(LATEST, 1024 * 1024, false)?)
            .map_err(|err| format!("invalid GitHub release response: {err}"))?;
    let latest = release.version()?;
    let comparison = current.cmp_precedence(&latest);
    println!("Installed: v{current}. Latest GitHub release: v{latest}.");
    match comparison {
        Ordering::Greater => println!("This build is newer than the latest release."),
        Ordering::Equal => println!("Already up to date."),
        Ordering::Less => println!("Update available: v{latest}."),
    }
    if args.check
        || comparison == Ordering::Greater
        || (comparison == Ordering::Equal && !args.force)
    {
        return Ok(0);
    }
    let target = Target::current()?;
    let executable = current_executable()?;
    if let Some(manager) = install::package_manager(&executable) {
        return Err(manager.into());
    }
    let asset = release.asset(target)?;
    let stage = install::Stage::new(&executable, target)?;
    // Both tag and filename are validated before constructing the official URL.
    let tag = release.tag_name.replace('+', "%2B");
    let response = transport.asset(
        &format!("{RELEASES}/download/{tag}/{}", asset.name),
        asset.size,
    )?;
    if asset.digest.is_none() {
        eprintln!("GitHub did not provide a SHA-256 digest for this archive.");
    }
    stage.install(response.into_body().into_reader(), asset, target)?;
    println!("Installed ripseek v{latest}. Restart any running ripseek MCP servers to use it.");
    Ok(0)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_stable_versions_by_semver_precedence() {
        let current = Version::new(1, 2, 3);
        for (tag, expected) in [
            ("v1.2.3", Ordering::Equal),
            ("1.2.3+build", Ordering::Equal),
            ("v1.2.10", Ordering::Less),
            ("1.2.2", Ordering::Greater),
        ] {
            let release = Release {
                tag_name: tag.into(),
                draft: false,
                prerelease: false,
                assets: vec![],
            };
            assert_eq!(
                current.cmp_precedence(&release.version().unwrap()),
                expected
            );
        }
    }

    #[test]
    fn selects_the_exact_archive_and_rejects_missing_targets() {
        for (target, name) in [
            (Target::Windows, "ripseek-windows-x86_64.zip"),
            (Target::WindowsArm, "ripseek-aarch64-pc-windows-msvc.zip"),
            (Target::Mac, "ripseek-aarch64-apple-darwin.tar.gz"),
            (Target::Linux, "ripseek-x86_64-unknown-linux-gnu.tar.gz"),
            (Target::LinuxArm, "ripseek-aarch64-unknown-linux-gnu.tar.gz"),
        ] {
            let mut release = Release {
                tag_name: "v2.0.0".into(),
                draft: false,
                prerelease: false,
                assets: vec![],
            };
            assert!(release.asset(target).is_err());
            release.assets.push(Asset {
                name: name.into(),
                size: 100,
                digest: None,
            });
            assert_eq!(release.asset(target).unwrap().name, name);
        }
    }
}
