param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Proof
)

$ErrorActionPreference = 'Stop'
if (-not $env:UPDATE_WINDOWS_PFX -or -not $env:UPDATE_WINDOWS_PASSWORD) {
    throw 'Configure the Windows Authenticode PKCS#12 and password first.'
}

$sdk = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
$signTool = Get-Item -Path "$sdk\*\x64\signtool.exe" | Sort-Object -Property { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (-not $signTool) { throw 'Windows SDK SignTool is unavailable.' }

$pfx = Join-Path $env:RUNNER_TEMP ('ripseek-sign-' + [guid]::NewGuid() + '.pfx')
$installed = @()
try {
    [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:UPDATE_WINDOWS_PFX))
    $password = ConvertTo-SecureString -String $env:UPDATE_WINDOWS_PASSWORD -AsPlainText -Force
    $installed = @(Import-PfxCertificate -FilePath $pfx -CertStoreLocation Cert:\CurrentUser\My -Password $password | Where-Object HasPrivateKey)
    if ($installed.Count -ne 1) { throw 'A single Authenticode signing certificate is required.' }
    & $signTool.FullName sign /sha1 $installed[0].Thumbprint /fd SHA256 /td SHA256 /tr 'http://timestamp.digicert.com' $Binary
    if ($LASTEXITCODE -ne 0) { throw 'Authenticode signing failed.' }
    & $signTool.FullName verify /pa /all /tw $Binary
    if ($LASTEXITCODE -ne 0 -or (Get-AuthenticodeSignature -LiteralPath $Binary).Status -ne 'Valid') {
        throw 'Windows did not verify the signed binary and its timestamp.'
    }
    (Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash.ToLowerInvariant() | Set-Content -LiteralPath $Proof -Encoding ascii
} finally {
    foreach ($certificate in $installed) {
        Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($certificate.Thumbprint)" -DeleteKey -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $pfx -ErrorAction SilentlyContinue
}
