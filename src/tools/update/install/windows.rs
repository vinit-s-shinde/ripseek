use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub(super) fn move_file(source: &Path, destination: &Path) -> io::Result<()> {
    let source = wide_path(source);
    let destination = wide_path(destination);
    // SAFETY: both paths are live NUL-terminated UTF-16 buffers for this call.
    // No copy fallback or replacement flag: a concurrent destination is retained.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn system_directory() -> io::Result<PathBuf> {
    let mut buffer = [0_u16; 260];
    // SAFETY: the buffer is writable for the advertised number of UTF-16 units.
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::other(
            "cannot resolve the Windows system directory",
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..length])))
}

pub(super) fn defer_backup_cleanup(backup: &Path, directory: &Path) -> io::Result<()> {
    // Run only after a successful swap. The installed path is never an input to
    // deletion. The helper waits for this process and removes two exact paths.
    const CLEANUP: &str = r#"
$ErrorActionPreference = 'Stop'
try {
    $owner = [System.Diagnostics.Process]::GetProcessById([int]$env:RIPSEEK_UPDATE_PID)
    if (-not $owner.WaitForExit(120000)) { exit 2 }
} catch [System.ArgumentException] {}
[System.IO.File]::Delete($env:RIPSEEK_UPDATE_BACKUP)
[System.IO.Directory]::Delete($env:RIPSEEK_UPDATE_STAGE, $false)
"#;
    let powershell = system_directory()?.join("WindowsPowerShell/v1.0/powershell.exe");
    Command::new(powershell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            CLEANUP,
        ])
        .env("RIPSEEK_UPDATE_PID", std::process::id().to_string())
        .env("RIPSEEK_UPDATE_BACKUP", backup)
        .env("RIPSEEK_UPDATE_STAGE", directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}
