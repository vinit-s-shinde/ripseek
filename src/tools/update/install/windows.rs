use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use windows_sys::Win32::Security::WinTrust::{
    WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
    WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4,
    WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, FILE_SHARE_DELETE, FILE_SHARE_READ, MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub(super) fn open_verified(path: &Path) -> io::Result<File> {
    // Prevent independent writers while the verified image is inspected and moved.
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
}

pub(super) fn verify_authenticode(path: &Path) -> Result<(), String> {
    let path = wide_path(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: the NUL-terminated path, file info, policy and trust data remain
    // live through the verification call and its paired state close.
    let status = unsafe {
        let status = WinVerifyTrust(
            null_mut(),
            &mut policy,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(
            null_mut(),
            &mut policy,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
        status
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!(
            "Windows Authenticode verification failed (0x{:08x})",
            status as u32
        ))
    }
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

pub(super) fn configure_probe(command: &mut Command) -> Result<(), String> {
    let system =
        system_directory().map_err(|_| "cannot find Windows for the staged version check")?;
    let root = system
        .parent()
        .ok_or("cannot find the Windows system root")?;
    command
        .env("SystemRoot", root)
        .creation_flags(CREATE_NO_WINDOW);
    Ok(())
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
