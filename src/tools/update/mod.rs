//! Explicit updater for standalone release binaries. Only this CLI command
//! uses the network. The signed manifest binds the version, platform and bytes.

mod install;
mod transport;

use crate::cli::UpdateArgs;
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::PathBuf;

const RELEASES: &str = "https://github.com/vinit-s-shinde/ripseek/releases";
const LATEST: &str = "https://api.github.com/repos/vinit-s-shinde/ripseek/releases/latest";
const MANIFEST: &str = "ripseek-update-v1.json";
const SIGNATURE: &str = "ripseek-update-v1.sig";
const MAX_METADATA: usize = 256 * 1024;
const MAX_BINARY: u64 = 64 * 1024 * 1024;

// Intentionally no default key. Official release jobs provision the trust root
// at build time. Neither the runtime environment nor release metadata can set it.
const RELEASE_KEY: Option<&str> = option_env!("RIPSEEK_UPDATE_PUBLIC_KEY");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Target {
    Windows,
    Mac,
    Linux,
}

impl Target {
    fn current() -> Result<Self, String> {
        if cfg!(all(
            target_os = "windows",
            target_arch = "x86_64",
            target_env = "msvc"
        )) {
            Ok(Self::Windows)
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Ok(Self::Mac)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            Ok(Self::Linux)
        } else {
            Err(format!(
                "no standalone update for this target; see {RELEASES}"
            ))
        }
    }

    fn triple(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::Mac => "aarch64-apple-darwin",
            Self::Linux => "x86_64-unknown-linux-gnu",
        }
    }

    fn asset(self) -> &'static str {
        match self {
            Self::Windows => "ripseek.exe",
            Self::Mac => "ripseek-macos",
            Self::Linux => "ripseek-linux",
        }
    }

    fn installed_name(self) -> &'static str {
        match self {
            Self::Windows => "ripseek.exe",
            _ => "ripseek",
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    tag: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    target: String,
    name: String,
    size: u64,
    sha256: String,
}

fn release_version(bytes: &[u8]) -> Result<Version, String> {
    let release: Release =
        serde_json::from_slice(bytes).map_err(|_| "invalid GitHub release response")?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok());
    match version {
        Some(version)
            if !release.draft
                && !release.prerelease
                && version.pre.is_empty()
                && version.build.is_empty()
                && release.tag_name == format!("v{version}") =>
        {
            Ok(version)
        }
        _ => Err("GitHub did not return a canonical stable release tag".into()),
    }
}

fn decode_hex<const N: usize>(input: &str) -> Option<[u8; N]> {
    if input.len() != N * 2 || !input.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut decoded = [0; N];
    for (i, byte) in decoded.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&input[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(decoded)
}

fn verifying_key(input: Option<&str>) -> Result<VerifyingKey, String> {
    let bytes = input.filter(|key| !key.is_empty()).ok_or_else(|| {
        format!(
        "this build has no embedded update signing key; use your package manager or see {RELEASES}"
    )
    })?;
    let key = decode_hex::<32>(bytes).and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok());
    key.filter(|key| !key.is_weak())
        .ok_or_else(|| "invalid embedded update signing key".into())
}

fn verified_asset(
    bytes: &[u8],
    signature: &[u8],
    key: &VerifyingKey,
    tag: &str,
    target: Target,
) -> Result<Asset, String> {
    let signature =
        Signature::from_slice(signature).map_err(|_| "invalid update manifest signature length")?;
    key.verify_strict(bytes, &signature)
        .map_err(|_| "update manifest signature verification failed")?;
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|_| "invalid signed update manifest")?;
    if manifest.schema != 1 || manifest.tag != tag {
        return Err("signed update manifest has the wrong schema or release tag".into());
    }
    let mut seen = BTreeSet::new();
    let mut selected = None;
    for asset in manifest.assets {
        let platform = [Target::Windows, Target::Mac, Target::Linux]
            .into_iter()
            .find(|platform| platform.triple() == asset.target);
        if !seen.insert(asset.target.clone())
            || platform.map(Target::asset) != Some(asset.name.as_str())
            || !(1..=MAX_BINARY).contains(&asset.size)
            || decode_hex::<32>(&asset.sha256).is_none()
        {
            return Err(
                "signed update manifest contains invalid, oversized or duplicate assets".into(),
            );
        }
        if platform == Some(target) {
            selected = Some(asset);
        }
    }
    selected.ok_or_else(|| {
        format!(
            "{tag} has no signed self-update asset for {}; see {RELEASES}",
            target.triple()
        )
    })
}

fn should_install(current: &Version, latest: &Version, force: bool) -> Result<bool, String> {
    match latest.cmp_precedence(current) {
        std::cmp::Ordering::Less => Err(
            "the official release is older than this build; automatic downgrades are disabled"
                .into(),
        ),
        std::cmp::Ordering::Equal => Ok(force),
        std::cmp::Ordering::Greater => Ok(true),
    }
}

fn current_executable() -> Result<PathBuf, String> {
    std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|err| format!("cannot resolve the running ripseek executable: {err}"))
}

pub(crate) fn run(args: UpdateArgs) -> Result<i32, String> {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| "invalid build version")?;
    let target = if args.check {
        None
    } else {
        Some(Target::current()?)
    };
    let executable = current_executable()?;
    let manager = install::package_manager(&executable);
    if let Some(manager) = manager.filter(|_| !args.check) {
        return Err(manager.into());
    }
    let transport = transport::Transport::new();
    let latest = release_version(&transport.metadata(LATEST, MAX_METADATA, false)?)?;
    println!("Installed: v{current} · Latest GitHub release: v{latest}");
    if args.check {
        if let Some(manager) = manager {
            println!("{manager}");
        } else {
            println!(
                "Release metadata only. Installation verifies the signed manifest and binary."
            );
        }
        return Ok(0);
    }
    if !should_install(&current, &latest, args.force)? {
        println!("Already up to date. Use ripseek update --force to reinstall a verified standalone binary.");
        return Ok(0);
    }
    let target = target.expect("install target checked before network access");
    let key = verifying_key(RELEASE_KEY)?;
    let tag = format!("v{latest}");
    let base = format!("{RELEASES}/download/{tag}");
    let manifest = transport.metadata(&format!("{base}/{MANIFEST}"), MAX_METADATA, true)?;
    let signature = transport.metadata(&format!("{base}/{SIGNATURE}"), 64, true)?;
    let asset = verified_asset(&manifest, &signature, &key, &tag, target)?;
    let stage = install::Stage::new(&executable, target)?;
    let response = transport.asset(&format!("{base}/{}", target.asset()), asset.size)?;
    stage.install(
        response.into_body().into_reader().take(asset.size + 1),
        &asset,
        target,
        &latest,
    )?;
    println!("Installed ripseek {tag}. Restart any running ripseek MCP servers to use it.");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn fixture() -> (SigningKey, Vec<u8>) {
        let key = SigningKey::from_bytes(&[19; 32]);
        let manifest = serde_json::json!({"schema": 1, "tag": "v1.2.3", "assets": [{
            "target": Target::Linux.triple(), "name": Target::Linux.asset(), "size": 64,
            "sha256": "9a".repeat(32)
        }]});
        (key, serde_json::to_vec(&manifest).unwrap())
    }

    #[test]
    fn signature_binds_release_target_and_manifest_bytes() {
        let (key, mut manifest) = fixture();
        let signature = key.sign(&manifest).to_bytes();
        let public = key.verifying_key();
        let asset =
            verified_asset(&manifest, &signature, &public, "v1.2.3", Target::Linux).unwrap();
        assert_eq!(asset.name, "ripseek-linux");
        for (tag, target) in [("v1.2.4", Target::Linux), ("v1.2.3", Target::Mac)] {
            assert!(verified_asset(&manifest, &signature, &public, tag, target).is_err());
        }
        let other_key = SigningKey::from_bytes(&[35; 32]).verifying_key();
        assert!(
            verified_asset(&manifest, &signature, &other_key, "v1.2.3", Target::Linux).is_err()
        );
        assert!(verified_asset(
            &manifest,
            &signature[..63],
            &public,
            "v1.2.3",
            Target::Linux
        )
        .is_err());
        manifest.push(b'\n');
        assert!(verified_asset(&manifest, &signature, &public, "v1.2.3", Target::Linux).is_err());
    }

    #[test]
    fn valid_signature_cannot_authorize_an_ambiguous_or_unexpected_asset() {
        let (key, manifest) = fixture();
        let valid: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        for change in [
            serde_json::json!({"name": "../ripseek"}),
            serde_json::json!({"size": MAX_BINARY + 1}),
            serde_json::json!({"sha256": "wrong"}),
            serde_json::json!({"target": "linux-aarch64"}),
        ] {
            let mut body = valid.clone();
            body["assets"][0]
                .as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            let bytes = serde_json::to_vec(&body).unwrap();
            assert!(verified_asset(
                &bytes,
                &key.sign(&bytes).to_bytes(),
                &key.verifying_key(),
                "v1.2.3",
                Target::Linux
            )
            .is_err());
        }
        let mut body = valid;
        let assets = body["assets"].as_array_mut().unwrap();
        assets.push(assets[0].clone());
        let bytes = serde_json::to_vec(&body).unwrap();
        assert!(verified_asset(
            &bytes,
            &key.sign(&bytes).to_bytes(),
            &key.verifying_key(),
            "v1.2.3",
            Target::Linux
        )
        .is_err());
    }

    #[test]
    fn force_reinstalls_same_version_but_cannot_downgrade() {
        let current = Version::new(1, 2, 3);
        assert!(!should_install(&current, &current, false).unwrap());
        assert!(should_install(&current, &current, true).unwrap());
        assert!(should_install(&current, &Version::new(1, 2, 4), false).unwrap());
        assert!(should_install(&current, &Version::new(1, 2, 2), true).is_err());
        assert!(verifying_key(None).is_err());
        assert!(verifying_key(Some("not a key")).is_err());
    }

    #[test]
    fn release_metadata_requires_safe_stable_tag() {
        for tag in ["v../other", "1.2.3", "v1.2.3-beta", "v01.2.3", "v1.2.3+1"] {
            let json = serde_json::json!({"tag_name": tag, "draft": false, "prerelease": false});
            assert!(
                release_version(&serde_json::to_vec(&json).unwrap()).is_err(),
                "{tag}"
            );
        }
        assert_eq!(
            release_version(br#"{"tag_name":"v1.2.3","draft":false,"prerelease":false}"#).unwrap(),
            Version::new(1, 2, 3)
        );
    }

    #[test]
    fn cli_requires_an_explicit_update_and_conflicts_checks_with_reinstall() {
        use clap::Parser;
        for (flags, check, force) in [
            (&[][..], false, false),
            (&["--check"][..], true, false),
            (&["--force"][..], false, true),
        ] {
            let args = ["ripseek", "update"]
                .into_iter()
                .chain(flags.iter().copied());
            let cli = crate::Cli::try_parse_from(args).unwrap();
            assert!(
                matches!(cli.command, Some(crate::Commands::Update(args)) if args.check == check && args.force == force)
            );
        }
        assert!(crate::Cli::try_parse_from(["ripseek", "update", "--check", "--force"]).is_err());
        assert!(crate::Cli::try_parse_from(["ripseek", "--", "update"])
            .unwrap()
            .command
            .is_none());
    }
}
