# mdtools release: all the steps of the Windows PC in one script.
#
#     powershell -ExecutionPolicy Bypass -File packaging\release.ps1
# Options:
#     -SkipTests   do not run "cargo test" first
#     -AllowDirty  build with uncommitted changes (a test build only)
#     -SignOnly    no builds: only SHA256SUMS and the signature
#
# The steps:
#   1. Windows: the installer and the portable zip (release-windows.ps1).
#      The first run installs Inno Setup 6 with winget.
#   2. Linux: AppImage, .deb, .rpm, .tar.gz in the Docker container
#      (release-linux.ps1). The script starts Docker Desktop if necessary.
#      The first run builds the container image.
#   3. Sign (sign-release.ps1), but only when the macOS and Arch files are
#      in dist\<version>\ too. Else the script tells what to run on the Mac
#      and on Omarchy. After that, run this script again with -SignOnly.
#      The first signature makes the GPG release key (it asks first).
# The script works with Windows PowerShell 5.1.

param([switch]$SkipTests, [switch]$AllowDirty, [switch]$SignOnly)

$ErrorActionPreference = 'Continue'
$Here = $PSScriptRoot
$Root = Split-Path -Parent $PSScriptRoot
$Version = (Select-String -Path (Join-Path $Root 'Cargo.toml') -Pattern '^version = "(.*)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
$Dist = Join-Path $Root "dist\$Version"

function Invoke-Script([string]$Title, [string]$File, [string[]]$ScriptArgs) {
    Write-Host ''
    Write-Host "==================== $Title"
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $Here $File) @ScriptArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host ''
        Write-Host "STOPPED: $Title failed. Read its log in $Dist."
        exit 1
    }
}

if (-not $SignOnly) {
    $opts = @()
    if ($SkipTests) { $opts += '-SkipTests' }
    if ($AllowDirty) { $opts += '-AllowDirty' }
    Invoke-Script 'Windows' 'windows\release-windows.ps1' $opts
    Invoke-Script 'Linux' 'linux\release-linux.ps1' $opts
}

# the files of the other machines
$missing = @()
if (-not (Get-ChildItem $Dist -File -Filter '*macos*' -ErrorAction SilentlyContinue)) {
    $missing += 'Mac:      bash packaging/macos/release-macos.sh'
}
if (-not (Get-ChildItem $Dist -File -Filter '*.pkg.tar.zst' -ErrorAction SilentlyContinue)) {
    $missing += 'Omarchy:  bash packaging/linux/arch/release-arch.sh   (after the Linux step)'
}
if ($missing.Count -gt 0) {
    Write-Host ''
    Write-Host "Windows and Linux files are in $Dist."
    Write-Host 'Not signed yet. Run these on the other machines (in the project folder on the share):'
    $missing | ForEach-Object { Write-Host "    $_" }
    Write-Host 'Then sign here with:'
    Write-Host '    powershell -ExecutionPolicy Bypass -File packaging\release.ps1 -SignOnly'
    exit 0
}

Invoke-Script 'Sign' 'sign-release.ps1' @("-Version", $Version)
Write-Host ''
Write-Host "Release $Version is complete in $Dist."
