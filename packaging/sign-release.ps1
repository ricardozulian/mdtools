# Writes SHA256SUMS for all the release files in dist\<version>\ and signs
# it with the release GPG key (SHA256SUMS.asc). Run it on the Windows PC
# after the files of all three systems are in that folder.
#
#     powershell -ExecutionPolicy Bypass -File packaging\sign-release.ps1
# Options:
#     -Version 0.2.0               another version folder (default: the workspace version)
#     -Key releases@humans.idadox.ai  the GPG key to sign with
#     -NoSign                      write SHA256SUMS only
#
# A user checks a download with:
#     gpg --verify SHA256SUMS.asc SHA256SUMS
#     sha256sum --ignore-missing -c SHA256SUMS
# The script works with Windows PowerShell 5.1.

param([string]$Version, [string]$Key = 'releases@humans.idadox.ai', [switch]$NoSign)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
foreach ($dir in @("$env:USERPROFILE\.cargo\bin")) {
    if (Test-Path $dir) { $env:PATH = "$dir;$env:PATH" }
}
if (-not $Version) {
    $meta = (cargo +stable-x86_64-pc-windows-gnu metadata --format-version 1 --no-deps --locked) | ConvertFrom-Json
    $Version = ($meta.packages | Where-Object { $_.name -eq 'mdpad' }).version
}
$Dist = Join-Path $Root "dist\$Version"
if (-not (Test-Path $Dist)) { throw "no folder $Dist" }

# the release files: no logs, no stage folders, no old sums
$files = @(Get-ChildItem $Dist -File | Where-Object {
        $_.Name -notlike 'release-*.log' -and
        $_.Name -notlike 'SHA256SUMS*' -and
        $_.Name -ne 'mdtools-release-key.asc'
    } | Sort-Object Name)
if ($files.Count -eq 0) { throw "no release files in $Dist" }

# the format of sha256sum: "<hash>  <name>", LF line ends
$lines = foreach ($f in $files) {
    $h = (Get-FileHash -Algorithm SHA256 $f.FullName).Hash.ToLower()
    "$h  $($f.Name)"
}
$Sums = Join-Path $Dist 'SHA256SUMS'
[System.IO.File]::WriteAllText($Sums, (($lines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding $false))
Write-Host "SHA256SUMS: $($files.Count) files"
$lines | ForEach-Object { Write-Host "  $_" }

# which platforms are there (a reminder, not a stop)
$expected = @{
    'windows' = @('*windows*')
    'macos'   = @('*macos*')
    'linux'   = @('*linux*', '*.deb', '*.rpm')
    'arch'    = @('*.pkg.tar.zst')
}
foreach ($p in $expected.Keys) {
    $patterns = $expected[$p]
    if (-not ($files | Where-Object { $n = $_.Name; $patterns | Where-Object { $n -like $_ } })) {
        Write-Host "NOTE: no $p files in $Dist"
    }
}

if ($NoSign) { exit 0 }

$Gpg = (Get-Command gpg -ErrorAction SilentlyContinue).Source
if (-not $Gpg) {
    $Gpg = @("$env:ProgramFiles\Git\usr\bin\gpg.exe", 'D:\Program Files\Git\usr\bin\gpg.exe') |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Gpg) { throw 'gpg not found (it comes with Git for Windows)' }

# the release key: make it one time, before the first signed release
$ErrorActionPreference = 'Continue'
& $Gpg --list-secret-keys $Key *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host ''
    Write-Host "There is no GPG release key for $Key on this PC."
    $answer = Read-Host 'Make it now? gpg asks for a passphrase in a window (y/n)'
    if ($answer -notmatch '^[yYsS]') {
        Write-Host 'Not signed. SHA256SUMS is written. Run this script again to sign.'
        exit 1
    }
    & $Gpg --quick-gen-key "mdtools releases <$Key>" ed25519 sign 5y
    if ($LASTEXITCODE -ne 0) { Write-Host 'ERROR: gpg could not make the key'; exit 1 }
    $backup = Join-Path $env:USERPROFILE 'mdtools-release-key-SECRET.asc'
    & $Gpg --armor --export-secret-keys --output $backup $Key
    Write-Host ''
    Write-Host 'The key is made. A backup copy of the SECRET key is in:'
    Write-Host "    $backup"
    Write-Host 'Move this file to a safe place that is not this PC (a USB stick),'
    Write-Host 'then delete it here. It is protected by the passphrase only.'
    Write-Host ''
}

$Asc = "$Sums.asc"
if (Test-Path $Asc) { Remove-Item -Force $Asc -Confirm:$false }
$ErrorActionPreference = 'Continue'
& $Gpg --armor --detach-sign --local-user $Key --output $Asc $Sums
if ($LASTEXITCODE -ne 0) { Write-Host "ERROR: gpg could not sign with the key $Key"; exit 1 }
& $Gpg --verify $Asc $Sums
if ($LASTEXITCODE -ne 0) { Write-Host 'ERROR: the signature does not verify'; exit 1 }
& $Gpg --armor --export $Key | Out-File -Encoding ascii (Join-Path $Dist 'mdtools-release-key.asc')
Write-Host ''
Write-Host "Signed: $Asc"
Write-Host "Public key: $(Join-Path $Dist 'mdtools-release-key.asc') (put it on idadox.ai)"
