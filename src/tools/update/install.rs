use super::{Asset, Target, RELEASES};
use crate::tools::hash::Sha256;
use semver::Version;
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;

pub(super) fn package_manager(path: &Path) -> Option<&'static str> {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let components: Vec<_> = normalized.split('/').collect();
    let has = |name: &str| components.contains(&name);
    let cargo_home = std::env::var_os("CARGO_HOME").and_then(|path| fs::canonicalize(path).ok());
    let bin_parent = path.parent().and_then(Path::parent);
    if has("scoop")
        || has("scoop-global")
        || bin_parent
            .is_some_and(|p| p.join("current").is_dir() && normalized.contains("/apps/ripseek/"))
    {
        Some("Scoop manages this installation. Run: scoop update ripseek")
    } else if has("cellar") || has("homebrew") || has("linuxbrew") {
        Some("Homebrew manages this installation. Run: brew upgrade ripseek")
    } else if has("winget") || has("windowsapps") || normalized.contains("ripseek.ripseek_") {
        Some("Use WinGet to manage this installation. Run: winget upgrade --id VinitShinde.Ripseek --exact")
    } else if has(".cargo")
        || cargo_home
            .as_ref()
            .is_some_and(|p| path.starts_with(p.join("bin")))
        || bin_parent
            .is_some_and(|p| p.join(".crates.toml").is_file() || p.join(".crates2.json").is_file())
    {
        Some("Cargo manages this installation. Run: cargo install ripseek --force (or cargo binstall ripseek --force)")
    } else if [
        "/usr/bin/",
        "/bin/",
        "/nix/store/",
        "/snap/",
        "/opt/local/",
        "/var/lib/flatpak/",
        "/run/current-system/",
    ]
    .iter()
    .any(|prefix| normalized.starts_with(prefix))
        || has("program files")
        || has("program files (x86)")
        || has("programdata")
    {
        Some("This is a system or managed installation. Update it with its installer or package manager.")
    } else {
        None
    }
}

pub(super) struct Stage<'a> {
    exe: &'a Path,
    directory: PathBuf,
    new_binary: PathBuf,
    original: Metadata,
    owns_new_binary: bool,
}

impl<'a> Stage<'a> {
    pub(super) fn new(exe: &'a Path, target: Target) -> Result<Self, String> {
        if !exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                if cfg!(windows) {
                    name.eq_ignore_ascii_case(target.installed_name())
                } else {
                    name == target.installed_name() || name == target.asset()
                }
            })
        {
            return Err(format!("the running executable does not have a standalone ripseek filename; reinstall from {RELEASES}"));
        }
        let parent = exe.parent().ok_or("cannot resolve the install directory")?;
        let original = fs::symlink_metadata(exe)
            .map_err(|err| format!("cannot inspect the running executable: {err}"))?;
        let directory_info = fs::metadata(parent)
            .map_err(|err| format!("cannot inspect the install directory: {err}"))?;
        validate_install(&original, &directory_info)?;

        let directory = parent.join(".ripseek-update");
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&directory)
        };
        #[cfg(not(unix))]
        let created = fs::create_dir(&directory);
        created.map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                format!("update staging directory already exists at {}; another update may be running or a previous backup may need recovery", directory.display())
            } else {
                format!("cannot stage an update in the install directory: {err}; use the original installer or see {RELEASES}")
            }
        })?;
        Ok(Self {
            exe,
            new_binary: directory.join(target.installed_name()),
            directory,
            original,
            owns_new_binary: false,
        })
    }

    pub(super) fn install(
        mut self,
        input: impl Read,
        asset: &Asset,
        target: Target,
        version: &Version,
    ) -> Result<(), String> {
        let mut options = OpenOptions::new();
        options.create_new(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&self.new_binary)
            .map_err(|err| format!("cannot create the staged executable: {err}"))?;
        self.owns_new_binary = true;
        write_verified(input, &mut file, asset.size, &asset.sha256)?;
        validate_binary_format(&mut file, target)?;
        file.set_permissions(self.original.permissions())
            .map_err(|err| format!("cannot set staged executable permissions: {err}"))?;
        file.sync_all()
            .map_err(|err| format!("cannot flush the staged executable: {err}"))?;
        drop(file);
        #[cfg(windows)]
        let checked_file = windows::open_verified(&self.new_binary);
        #[cfg(not(windows))]
        let checked_file = OpenOptions::new().read(true).open(&self.new_binary);
        let mut checked_file = checked_file.map_err(|err| {
            format!("cannot reopen the staged executable for final verification: {err}")
        })?;
        write_verified(
            (&mut checked_file).take(asset.size + 1),
            io::sink(),
            asset.size,
            &asset.sha256,
        )?;
        platform_verify(&self.new_binary)?;
        self.verify_version(version)?;

        let actual = fs::symlink_metadata(self.exe)
            .map_err(|err| format!("cannot recheck the installed executable: {err}"))?;
        if !same_file(&self.original, &actual)
            || fs::canonicalize(self.exe).ok().as_deref() != Some(self.exe)
        {
            return Err(
                "the installed executable changed during the update; refusing to replace it".into(),
            );
        }
        let parent = self.exe.parent().expect("install directory checked");
        let directory_info = fs::metadata(parent)
            .map_err(|err| format!("cannot recheck the install directory: {err}"))?;
        validate_install(&actual, &directory_info)?;
        let result = self.replace();
        drop(checked_file);
        result
    }

    fn verify_version(&self, version: &Version) -> Result<(), String> {
        // Run only after manifest, digest, format, and OS verification. This
        // catches an incompatible loader or a release built with the wrong version.
        let mut command = Command::new(&self.new_binary);
        command
            .arg("--version")
            .current_dir(&self.directory)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        windows::configure_probe(&mut command)?;
        let mut child = command
            .spawn()
            .map_err(|_| "verified release cannot start on this system; original retained")?;
        let stdout = child
            .stdout
            .take()
            .expect("version probe stdout configured as a pipe");
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let reader = std::thread::Builder::new()
            .name("ripseek-update-version".into())
            .spawn(move || {
                let mut output = Vec::new();
                let result = stdout.take(257).read_to_end(&mut output).map(|_| output);
                let _ = send.send(result);
            });
        if reader.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cannot start the staged version output reader; original retained".into());
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "verified release did not complete its version check; original retained"
                            .into(),
                    );
                }
            }
        }
        let output = receive
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| "timed out reading the staged version; original retained")?
            .map_err(|_| "cannot read the staged version; original retained")?;
        if output.len() > 256
            || String::from_utf8_lossy(&output).trim() != format!("ripseek {version}")
        {
            return Err(
                "staged binary reports the wrong ripseek version; original retained".into(),
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    fn replace(&self) -> Result<(), String> {
        let parent = self.exe.parent().expect("install directory checked");
        let backup = self.directory.join("previous");
        fs::hard_link(self.exe, &backup)
            .map_err(|err| format!("cannot create a recovery link; original retained: {err}"))?;
        if let Err(err) = sync_directory(&self.directory)
            .and_then(|()| sync_directory(parent))
            .and_then(|()| fs::rename(&self.new_binary, self.exe))
        {
            let _ = fs::remove_file(&backup);
            return Err(format!(
                "cannot install the staged executable; original retained: {err}"
            ));
        }
        if let Err(err) = sync_directory(parent).and_then(|()| sync_directory(&self.directory)) {
            return match fs::rename(&backup, self.exe) {
                Ok(()) => {
                    let _ = sync_directory(parent);
                    Err(format!("cannot flush the installation; previous executable restored: {err}"))
                }
                Err(restore_err) => Err(format!("cannot flush the installation ({err}) or restore the previous executable ({restore_err}); backup retained at {}", backup.display())),
            };
        }
        if fs::remove_file(&backup).is_err() {
            eprintln!("Previous executable retained at {}.", backup.display());
        }
        Ok(())
    }

    #[cfg(windows)]
    fn replace(&self) -> Result<(), String> {
        let backup = self.directory.join("previous.exe");
        swap_windows(self.exe, &self.new_binary, &backup, windows::move_file)?;
        if (fs::remove_file(&backup).is_err() || fs::remove_dir(&self.directory).is_err())
            && windows::defer_backup_cleanup(&backup, &self.directory).is_err()
        {
            eprintln!(
                "Update recovery directory retained at {}.",
                self.directory.display()
            );
        }
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    fn replace(&self) -> Result<(), String> {
        Err("this platform does not support a safe executable replacement".into())
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        if self.owns_new_binary {
            let _ = fs::remove_file(&self.new_binary);
        }
        // Never remove a recovery backup here and never delete recursively.
        let _ = fs::remove_dir(&self.directory);
    }
}

fn validate_install(exe: &Metadata, directory: &Metadata) -> Result<(), String> {
    if !exe.is_file() || !directory.is_dir() || exe.permissions().readonly() {
        return Err(
            "installation is not a writable regular executable; use the original installer".into(),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if exe.uid() != directory.uid()
            || exe.nlink() != 1
            || exe.mode() & 0o7022 != 0
            || exe.mode() & 0o111 == 0
            || directory.mode() & 0o022 != 0
            || directory.mode() & 0o200 == 0
        {
            return Err("install path has shared, privileged or non-executable permissions; use the original installer".into());
        }
    }
    Ok(())
}

fn same_file(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (
            before.dev(),
            before.ino(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (after.dev(), after.ino(), after.ctime(), after.ctime_nsec())
        {
            return false;
        }
    }
    after.is_file()
        && before.len() == after.len()
        && before.modified().ok() == after.modified().ok()
        && before.created().ok() == after.created().ok()
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    match File::open(path)?.sync_all() {
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(())
        }
        result => result,
    }
}

#[cfg(any(windows, test))]
fn swap_windows(
    exe: &Path,
    staged: &Path,
    backup: &Path,
    mut move_file: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<(), String> {
    move_file(exe, backup).map_err(|err| format!("cannot move the running executable; original retained (stop other ripseek processes and retry): {err}"))?;
    if let Err(err) = move_file(staged, exe) {
        return match move_file(backup, exe) {
            Ok(()) => Err(format!("cannot install the staged executable; previous executable restored: {err}")),
            Err(restore_err) => Err(format!("cannot install the staged executable ({err}) or restore the previous one ({restore_err}); backup retained at {}", backup.display())),
        };
    }
    Ok(())
}

fn write_verified(
    mut input: impl Read,
    mut out: impl Write,
    size: u64,
    digest: &str,
) -> Result<(), String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0; 32 * 1024];
    let mut count = 0_u64;
    loop {
        let bytes = match input.read(&mut buffer) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => result.map_err(|_| {
                "binary download was interrupted; the installed executable was retained"
            })?,
        };
        if bytes == 0 {
            break;
        }
        count += bytes as u64;
        if count > size {
            return Err("download exceeds its signed binary size".into());
        }
        hasher.update(&buffer[..bytes]);
        out.write_all(&buffer[..bytes])
            .map_err(|err| format!("cannot write the staged executable: {err}"))?;
    }
    if count != size {
        return Err("binary download was incomplete; size differs from the signed manifest".into());
    }
    if !hasher.finalize_hex().eq_ignore_ascii_case(digest) {
        return Err("binary SHA-256 does not match the signed manifest".into());
    }
    Ok(())
}

fn validate_binary_format(file: &mut (impl Read + Seek), target: Target) -> Result<(), String> {
    const WRONG_FORMAT: &str =
        "download is not an executable for the expected operating system and architecture";
    let mut header = [0; 64];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut header))
        .map_err(|_| WRONG_FORMAT)?;
    let valid = match target {
        Target::Linux => {
            header[..7] == *b"\x7fELF\x02\x01\x01"
                && header[18..20] == [62, 0]
                && matches!(&header[16..18], [2, 0] | [3, 0])
        }
        Target::Mac => {
            header[..8] == [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1] && header[12..16] == [2, 0, 0, 0]
        }
        Target::Windows => {
            let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
            if header[..2] != *b"MZ" || offset < 64 || u64::from(offset) > super::MAX_BINARY - 26 {
                return Err(WRONG_FORMAT.into());
            }
            file.seek(SeekFrom::Start(offset.into()))
                .and_then(|_| file.read_exact(&mut header[..26]))
                .map_err(|_| WRONG_FORMAT)?;
            let flags = u16::from_le_bytes([header[22], header[23]]);
            header[..6] == *b"PE\0\0\x64\x86"
                && flags & 0x2002 == 0x0002
                && header[24..26] == [0x0b, 0x02]
        }
    };
    if valid {
        Ok(())
    } else {
        Err(WRONG_FORMAT.into())
    }
}

#[cfg(windows)]
fn platform_verify(path: &Path) -> Result<(), String> {
    windows::verify_authenticode(path)
}

#[cfg(target_os = "macos")]
fn platform_verify(path: &Path) -> Result<(), String> {
    let signature = std::process::Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--strict",
            "--check-notarization",
            "-R",
            "=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and notarized",
        ])
        .arg(path)
        .env_clear()
        .output()
        .map_err(|_| "cannot run macOS Developer ID signature verification")?;
    if signature.status.success() {
        Ok(())
    } else {
        Err(
            "macOS did not verify the Developer ID signature and notarization; reinstall using the official package"
                .into(),
        )
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform_verify(_: &Path) -> Result<(), String> {
    // Linux uses the required detached manifest signature and binary digest.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8]) -> String {
        let mut sha = Sha256::new();
        sha.update(bytes);
        sha.finalize_hex()
    }

    fn linux_header() -> [u8; 64] {
        let mut bytes = [0; 64];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16] = 3;
        bytes[18] = 62;
        bytes
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("ripseek");
        fs::write(&path, b"previous executable").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        (dir, path)
    }

    #[test]
    fn interrupted_bad_digest_wrong_arch_and_disk_failure_fail_before_replacement() {
        struct DeviceError(io::ErrorKind);
        impl Read for DeviceError {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
        }
        impl Write for DeviceError {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (dir, path) = fixture();
        let mut body = linux_header();
        let expected = Asset {
            target: Target::Linux.triple().into(),
            name: Target::Linux.asset().into(),
            size: 64,
            sha256: hash(&body),
        };
        assert!(Stage::new(&path, Target::Linux)
            .unwrap()
            .install(
                (&body[..16]).chain(DeviceError(io::ErrorKind::ConnectionReset)),
                &expected,
                Target::Linux,
                &Version::new(1, 2, 3)
            )
            .unwrap_err()
            .contains("interrupted"));
        body[18] = 183;
        assert!(Stage::new(&path, Target::Linux)
            .unwrap()
            .install(&body[..], &expected, Target::Linux, &Version::new(1, 2, 3))
            .unwrap_err()
            .contains("SHA-256"));
        let signed_wrong_arch = Asset {
            sha256: hash(&body),
            ..expected
        };
        assert!(Stage::new(&path, Target::Linux)
            .unwrap()
            .install(
                &body[..],
                &signed_wrong_arch,
                Target::Linux,
                &Version::new(1, 2, 3)
            )
            .unwrap_err()
            .contains("architecture"));
        assert!(write_verified(
            &body[..],
            DeviceError(io::ErrorKind::StorageFull),
            64,
            &hash(&body)
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
        assert!(!dir.path().join(".ripseek-update").exists());
    }

    #[test]
    fn destination_locks_and_unwritable_install_keep_the_original() {
        let (dir, path) = fixture();
        let lock = Stage::new(&path, Target::Linux).unwrap();
        assert!(Stage::new(&path, Target::Linux).is_err());
        drop(lock);
        let original_permissions = fs::metadata(&path).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        assert!(Stage::new(&path, Target::Linux).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
        assert!(!dir.path().join(".ripseek-update").exists());
        fs::set_permissions(&path, original_permissions).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_install_directory_is_left_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, path) = fixture();
        let original_permissions = fs::metadata(dir.path()).unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let staged = Stage::new(&path, Target::Linux);
        fs::set_permissions(dir.path(), original_permissions).unwrap();
        assert!(staged.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
        assert!(!dir.path().join(".ripseek-update").exists());
    }

    #[cfg(unix)]
    #[test]
    fn version_probe_rejects_an_unexpected_version() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, path) = fixture();
        let mut stage = Stage::new(&path, Target::Linux).unwrap();
        fs::write(&stage.new_binary, b"#!/bin/sh\nprintf 'ripseek 1.2.4\\n'\n").unwrap();
        stage.owns_new_binary = true;
        fs::set_permissions(&stage.new_binary, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(stage
            .verify_version(&Version::new(1, 2, 3))
            .unwrap_err()
            .contains("wrong ripseek version"));
        stage.verify_version(&Version::new(1, 2, 4)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
    }

    #[cfg(unix)]
    #[test]
    fn unix_commits_by_rename_and_keeps_the_previous_open_file_readable() {
        let (dir, path) = fixture();
        let mut original = File::open(&path).unwrap();
        let mut stage = Stage::new(&path, Target::Linux).unwrap();
        fs::write(&stage.new_binary, b"new executable").unwrap();
        stage.owns_new_binary = true;
        stage.replace().unwrap();
        drop(stage);
        let mut previous = Vec::new();
        original.read_to_end(&mut previous).unwrap();
        assert_eq!(previous, b"previous executable");
        assert_eq!(fs::read(path).unwrap(), b"new executable");
        assert!(!dir.path().join(".ripseek-update").exists());
    }

    #[test]
    fn windows_swap_restores_original_or_retains_backup_when_rollback_is_blocked() {
        for restore_is_blocked in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let exe = dir.path().join("ripseek.exe");
            let backup = dir.path().join("previous.exe");
            let staged = dir.path().join("staged.exe");
            fs::write(&exe, b"original").unwrap();
            fs::write(&staged, b"replacement").unwrap();
            let outcome = swap_windows(&exe, &staged, &backup, |from, to| {
                if from == staged || (from == backup && restore_is_blocked) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                fs::rename(from, to)
            });
            assert!(outcome.is_err());
            if restore_is_blocked {
                assert!(!exe.exists());
                assert_eq!(fs::read(backup).unwrap(), b"original");
            } else {
                assert_eq!(fs::read(exe).unwrap(), b"original");
                assert!(!backup.exists());
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_locked_file_cannot_be_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let (dir, path) = fixture();
        let staged = dir.path().join("staged.exe");
        let backup = dir.path().join("previous.exe");
        fs::write(&staged, b"replacement").unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(swap_windows(&path, &staged, &backup, windows::move_file).is_err());
        drop(locked);
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
        assert!(!backup.exists());
        let verified = windows::open_verified(&staged).unwrap();
        assert!(OpenOptions::new().write(true).open(&staged).is_err());
        swap_windows(&path, &staged, &backup, windows::move_file).unwrap();
        drop(verified);
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        assert_eq!(fs::read(&backup).unwrap(), b"previous executable");
    }

    #[test]
    fn recognized_package_locations_keep_their_manager() {
        for (path, command) in [
            ("/opt/homebrew/Cellar/ripseek/1.2.3/bin/ripseek", "brew upgrade"),
            ("C:/Users/user/scoop/apps/ripseek/current/ripseek.exe", "scoop update"),
            ("C:/Users/user/AppData/Local/Microsoft/WinGet/Packages/VinitShinde.ripseek/ripseek.exe", "winget upgrade"),
            ("/home/user/.cargo/bin/ripseek", "cargo install"),
        ] {
            assert!(package_manager(Path::new(path)).unwrap().contains(command));
        }
        assert!(package_manager(Path::new("/usr/bin/ripseek")).is_some());
        assert!(package_manager(Path::new("/home/user/.local/bin/ripseek")).is_none());
    }
}
