# ripseek Windows installer
# Usage: irm https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.ps1 | iex

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

if (-not $env:LOCALAPPDATA) {
    throw "LOCALAPPDATA is not set; cannot determine the install directory."
}

$installDir = Join-Path $env:LOCALAPPDATA "ripseek\bin"
$exePath = Join-Path $installDir "ripseek.exe"
$downloadUrl = "https://github.com/vinit-s-shinde/ripseek/releases/latest/download/ripseek.exe"
$tempPath = Join-Path $installDir "ripseek.exe.download"

New-Item -ItemType Directory -Force -Path $installDir | Out-Null

# GitHub requires TLS 1.2 on older Windows PowerShell versions.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
} catch {
    # Newer PowerShell versions negotiate TLS automatically.
}

Write-Host "Downloading ripseek from $downloadUrl ..."
try {
    Invoke-WebRequest -Uri $downloadUrl -OutFile $tempPath -UseBasicParsing
    Move-Item -LiteralPath $tempPath -Destination $exePath -Force
} finally {
    if (Test-Path -LiteralPath $tempPath) {
        Remove-Item -LiteralPath $tempPath -Force -ErrorAction SilentlyContinue
    }
}

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$pathEntries = @()
if ($userPath) {
    $pathEntries = @($userPath -split ";" | Where-Object { $_ })
}

if ($pathEntries -notcontains $installDir) {
    $newPath = (@($pathEntries) + $installDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    Write-Host "Added $installDir to your user PATH. Restart your terminal for it to take effect."
}

# Make the command available in the current session too.
if (($env:Path -split ";") -notcontains $installDir) {
    $env:Path = "$env:Path;$installDir"
}

Write-Host "Installed ripseek to $exePath"
& $exePath --version

# Automatically configure installed AI agents to use ripseek.
# Only touches agent config directories that already exist (never creates new ones).
try {
    & $exePath setup --global --yes | Out-Null
    Write-Host "Configured installed AI agents to use ripseek (run 'ripseek setup --dry-run' to preview)."
} catch {
    Write-Host "Note: ripseek setup did not modify any agent config (no installed agent dirs found)."
}
