use super::{Asset, Target, RELEASES};
use crate::tools::hash::Sha256;
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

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
                    name == target.installed_name()
                        || matches!(name, "ripseek-linux" | "ripseek-macos")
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
    ) -> Result<(), String> {
        let archive_path = self.directory.join("download");
        let mut archive = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&archive_path)
            .map_err(|err| format!("cannot stage archive: {err}"))?;
        let extracted = (|| {
            write_verified(input, &mut archive, asset.size, asset.digest.as_deref())?;
            archive.rewind().map_err(|err| err.to_string())?;
            let mut binary = OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&self.new_binary)
                .map_err(|err| format!("cannot stage executable: {err}"))?;
            self.owns_new_binary = true;
            extract(archive, &mut binary, target)
                .map_err(|err| format!("cannot extract release binary: {err}"))?;
            validate_binary_format(&mut binary, target)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                binary
                    .set_permissions(fs::Permissions::from_mode(0o755))
                    .map_err(|err| format!("cannot set executable permissions: {err}"))?;
            }
            binary
                .sync_all()
                .map_err(|err| format!("cannot flush executable: {err}"))
        })();
        let cleanup = fs::remove_file(archive_path);
        extracted?;
        cleanup.map_err(|err| format!("cannot remove staging archive: {err}"))?;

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
        self.replace()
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
    digest: Option<&str>,
) -> Result<(), String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0; 32 * 1024];
    let mut count = 0_u64;
    loop {
        let bytes = match input.read(&mut buffer) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => result.map_err(|_| {
                "archive download was interrupted; the installed executable was retained"
            })?,
        };
        if bytes == 0 {
            break;
        }
        count += bytes as u64;
        if count > size {
            return Err("download exceeds its reported archive size".into());
        }
        hasher.update(&buffer[..bytes]);
        out.write_all(&buffer[..bytes])
            .map_err(|err| format!("cannot write the staged executable: {err}"))?;
    }
    if count != size {
        return Err(
            "archive download was incomplete; size differs from GitHub release metadata".into(),
        );
    }
    if digest.is_some_and(|digest| {
        !digest
            .strip_prefix("sha256:")
            .is_some_and(|hex| hasher.finalize_hex().eq_ignore_ascii_case(hex))
    }) {
        return Err("archive SHA-256 does not match GitHub release metadata".into());
    }
    Ok(())
}

fn extract(archive: impl Read + Seek, out: &mut impl Write, target: Target) -> io::Result<()> {
    fn copy_binary(input: impl Read, out: &mut impl Write) -> io::Result<()> {
        let size = io::copy(&mut input.take(super::MAX_BINARY + 1), out)?;
        if !(1..=super::MAX_BINARY).contains(&size) {
            return Err(io::Error::other("invalid extracted binary size"));
        }
        Ok(())
    }

    let name = target.installed_name();
    if name.ends_with(".exe") {
        let mut zip = zip::ZipArchive::new(archive)?;
        let entry = zip.by_name(name)?;
        if !entry.is_file() || entry.is_symlink() {
            return Err(io::Error::other("archive entry is not a regular file"));
        }
        return copy_binary(entry, out);
    }

    // Release packaging puts the executable at the root. Never unpack paths.
    let decoder = flate2::read::GzDecoder::new(archive).take(super::MAX_BINARY + 1024 * 1024);
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries()? {
        let entry = entry?;
        if entry.path()?.as_ref() == Path::new(name) {
            if !entry.header().entry_type().is_file() {
                return Err(io::Error::other("archive entry is not a regular file"));
            }
            return copy_binary(entry, out);
        }
    }
    Err(io::Error::other("archive does not contain ripseek"))
}

fn validate_binary_format(file: &mut (impl Read + Seek), target: Target) -> Result<(), String> {
    const WRONG_FORMAT: &str =
        "download is not an executable for the expected operating system and architecture";
    let mut header = [0; 64];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut header))
        .map_err(|_| WRONG_FORMAT)?;
    let valid = match target {
        Target::Linux | Target::LinuxArm => {
            header[..7] == *b"\x7fELF\x02\x01\x01"
                && header[18..20] == [if target == Target::Linux { 62 } else { 183 }, 0]
                && matches!(&header[16..18], [2, 0] | [3, 0])
        }
        Target::Mac => {
            header[..8] == [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1] && header[12..16] == [2, 0, 0, 0]
        }
        Target::Windows | Target::WindowsArm => {
            let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
            if header[..2] != *b"MZ" || offset < 64 || u64::from(offset) > super::MAX_BINARY - 26 {
                return Err(WRONG_FORMAT.into());
            }
            file.seek(SeekFrom::Start(offset.into()))
                .and_then(|_| file.read_exact(&mut header[..26]))
                .map_err(|_| WRONG_FORMAT)?;
            let flags = u16::from_le_bytes([header[22], header[23]]);
            header[..4] == *b"PE\0\0"
                && header[4..6]
                    == if target == Target::Windows {
                        [0x64, 0x86]
                    } else {
                        [0x64, 0xaa]
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_archive_digest_and_exact_length() {
        let bytes = b"abc";
        let digest = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let mut output = Vec::new();
        write_verified(&bytes[..], &mut output, 3, Some(digest)).unwrap();
        assert_eq!(output, bytes);
        assert!(write_verified(&b"abd"[..], io::sink(), 3, Some(digest)).is_err());
        assert!(write_verified(&bytes[..], io::sink(), 4, None).is_err());
        assert!(write_verified(&bytes[..], io::sink(), 2, None).is_err());
        write_verified(&bytes[..], io::sink(), 3, None).unwrap();
    }

    #[test]
    fn extracts_only_the_release_executable_from_both_formats() {
        let bytes = b"binary payload";
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        zip.start_file("ripseek.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
        let mut output = Vec::new();
        extract(zip.finish().unwrap(), &mut output, Target::Windows).unwrap();
        assert_eq!(output, bytes);

        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut tar = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(bytes.len() as u64);
        tar.append_data(&mut header, "ripseek", &bytes[..]).unwrap();
        let gzip = tar.into_inner().unwrap().finish().unwrap();
        output.clear();
        extract(io::Cursor::new(gzip), &mut output, Target::Linux).unwrap();
        assert_eq!(output, bytes);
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
    fn staged_update_rejects_a_bad_digest_then_replaces_the_binary() {
        let (dir, path) = fixture();
        let mut binary = vec![0; 90];
        let (target, path, archive) = if cfg!(windows) {
            let exe = path.with_extension("exe");
            fs::rename(path, &exe).unwrap();
            binary[..2].copy_from_slice(b"MZ");
            binary[60] = 64;
            binary[64..70].copy_from_slice(b"PE\0\0\x64\x86");
            binary[86] = 2;
            binary[88..90].copy_from_slice(&[0x0b, 0x02]);
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            zip.start_file("ripseek.exe", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&binary).unwrap();
            (Target::Windows, exe, zip.finish().unwrap().into_inner())
        } else {
            binary[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
            binary[16] = 3;
            binary[18] = 62;
            let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            let mut tar = tar::Builder::new(encoder);
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o755);
            header.set_size(binary.len() as u64);
            tar.append_data(&mut header, "ripseek", &binary[..])
                .unwrap();
            (
                Target::Linux,
                path,
                tar.into_inner().unwrap().finish().unwrap(),
            )
        };
        let mut asset = Asset {
            name: target.archive().into(),
            size: archive.len() as u64,
            digest: Some(format!("sha256:{}", "0".repeat(64))),
        };
        let result = Stage::new(&path, target)
            .unwrap()
            .install(&archive[..], &asset, target);
        assert!(result.unwrap_err().contains("SHA-256"));
        assert_eq!(fs::read(&path).unwrap(), b"previous executable");
        let mut hash = Sha256::new();
        hash.update(&archive);
        asset.digest = Some(format!("sha256:{}", hash.finalize_hex()));
        Stage::new(&path, target)
            .unwrap()
            .install(&archive[..], &asset, target)
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), binary);
        assert!(!dir.path().join(".ripseek-update").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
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
        swap_windows(&path, &staged, &backup, windows::move_file).unwrap();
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
