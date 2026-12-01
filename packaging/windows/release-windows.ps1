# mdtools release build on Windows: the installer and the portable zip.
#
# Run it from any folder, in a PowerShell window:
#     powershell -ExecutionPolicy Bypass -File packaging\windows\release-windows.ps1
# Options:
#     -SkipTests   do not run "cargo test" first
#     -AllowDirty  build with uncommitted changes (a test build only)
#
# Output, in dist\<version>\:
#     mdtools-<version>-windows-x64-setup.exe     (Inno Setup installer)
#     mdtools-<version>-windows-x64-portable.zip  (with portable.txt)
#     release-windows-<time>.log
#
# Needs: the Rust GNU toolchain (see BUILDING.md), Python 3 (for the
# license list), and Inno Setup 6 (ISCC.exe) for the installer. If Inno
# Setup is missing, the script installs it with winget (first run only).
# The script works with Windows PowerShell 5.1. No signing (see ROADMAP.md).

param([switch]$SkipTests, [switch]$AllowDirty)

$ErrorActionPreference = 'Continue'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $Root
$Toolchain = '+stable-x86_64-pc-windows-gnu'
$Target = 'x86_64-pc-windows-gnu'
$Utf8 = New-Object System.Text.UTF8Encoding $false
$Failed = New-Object System.Collections.Generic.List[string]

foreach ($dir in @("$env:USERPROFILE\.cargo\bin", 'C:\WinLibs\mingw64\bin')) {
    if (Test-Path $dir) { $env:PATH = "$dir;$env:PATH" }
}

# the version of the workspace (one version for all crates)
$meta = (cargo $Toolchain metadata --format-version 1 --no-deps --locked) | ConvertFrom-Json
$Version = ($meta.packages | Where-Object { $_.name -eq 'mdpad' }).version
if (-not $Version) { Write-Host 'ERROR: cannot read the version'; exit 1 }
$Dist = Join-Path $Root "dist\$Version"
New-Item -ItemType Directory -Force $Dist | Out-Null
$Stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$Log = Join-Path $Dist "release-windows-$Stamp.log"

function Write-Log([string]$Text) {
    Write-Host $Text
    [System.IO.File]::AppendAllText($Log, $Text + "`r`n", $Utf8)
}

# Invoke-Step "title" { script }: shows and logs the output; false on failure
function Invoke-Step([string]$Title, [scriptblock]$Block) {
    Write-Log ''
    Write-Log "---- $Title"
    $global:LASTEXITCODE = 0
    $ok = $true
    try {
        & $Block 2>&1 | ForEach-Object { Write-Log "$_" }
    } catch {
        Write-Log "ERROR: $_"
        $ok = $false
    }
    if ($global:LASTEXITCODE -ne 0) { $ok = $false }
    if (-not $ok) {
        Write-Log "---- FAILED: $Title (exit $global:LASTEXITCODE)"
        $Failed.Add($Title)
    }
    return $ok
}

function Stop-Release([string]$Why) {
    Write-Log ''
    Write-Log "STOPPED: $Why"
    Write-Log "Log: $Log"
    exit 1
}

Write-Log "mdtools $Version release build for Windows, $Stamp"
Write-Log "project: $Root"
Write-Log "output:  $Dist"

# ------------------------------------------------------------------ checks
$dirty = (git status --porcelain) -join "`n"
if ($dirty -and -not $AllowDirty) {
    Write-Log $dirty
    Stop-Release 'uncommitted changes. Commit them, or use -AllowDirty for a test build.'
}
[void](Invoke-Step 'commit' { git log -1 --format='%h %ad %s' --date=iso })
[void](Invoke-Step 'toolchain' { rustc $Toolchain --version; cargo $Toolchain --version })
$Python = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $Python) { $Python = (Get-Command py -ErrorAction SilentlyContinue).Source }
if (-not $Python) { Stop-Release 'Python 3 is necessary for the license list.' }
function Find-Iscc {
    @(
        (Get-Command iscc -ErrorAction SilentlyContinue).Source,
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}
$Iscc = Find-Iscc
if (-not $Iscc) {
    # the first run installs Inno Setup 6 (jrsoftware.org, about 5 MB):
    # for this user first (no admin rights), else for all users
    # winget runs directly in the window (not in the log), so that its
    # questions show
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        Write-Log ''
        Write-Log '---- install Inno Setup 6 (winget, for this user)'
        winget install --id JRSoftware.InnoSetup -e --scope user
        $Iscc = Find-Iscc
        if (-not $Iscc) {
            Write-Log '---- install Inno Setup 6 (winget, for all users)'
            winget install --id JRSoftware.InnoSetup -e
            $Iscc = Find-Iscc
        }
        if ($Iscc) { Write-Log "Inno Setup: $Iscc" }
    }
}
if (-not $Iscc) {
    Write-Log 'WARNING: Inno Setup 6 (ISCC.exe) not found: no installer, only the portable zip.'
    Write-Log '         Install it with: winget install JRSoftware.InnoSetup'
}

# ------------------------------------------------------------------ build
if (-not $SkipTests) {
    if (-not (Invoke-Step 'cargo test' { cargo $Toolchain test -j 2 --locked --workspace })) {
        Stop-Release 'the tests failed.'
    }
}
if (-not (Invoke-Step 'cargo build mdperfect (release)' {
            cargo $Toolchain build -j 2 --locked --release -p mdperfect })) {
    Stop-Release 'the mdperfect build failed.'
}
$PadOut = New-Object System.Collections.Generic.List[string]
if (-not (Invoke-Step 'cargo build mdpad (release-gui)' {
            cargo $Toolchain build -j 2 --locked --profile release-gui -p mdpad 2>&1 |
                ForEach-Object { $PadOut.Add("$_"); $_ } })) {
    Stop-Release 'the mdpad build failed.'
}
# build.rs only warns when the icon is not embedded: a release needs it
if (($PadOut -join "`n") -match 'icon not embedded') {
    Stop-Release 'the mdpad icon is not in mdpad.exe (no resource compiler).'
}
$PadExe = Join-Path $Root 'target\release-gui\mdpad.exe'
$PerfectExe = Join-Path $Root 'target\release\mdperfect.exe'
foreach ($exe in @($PadExe, $PerfectExe)) {
    if (-not (Test-Path $exe)) { Stop-Release "missing $exe" }
    Write-Log ('{0}: {1:N0} bytes' -f $exe, (Get-Item $exe).Length)
}

# ------------------------------------------------------------------ stage
$Stage = Join-Path $Dist "stage-windows\mdtools-$Version"
if (Test-Path (Split-Path $Stage)) { Remove-Item -Recurse -Force (Split-Path $Stage) -Confirm:$false }
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item $PadExe, $PerfectExe $Stage
Copy-Item (Join-Path $Root 'LICENSE') (Join-Path $Stage 'LICENSE.txt')
Copy-Item (Join-Path $Root 'CHANGELOG.md') $Stage
$Licenses = Join-Path $Stage 'THIRD-PARTY-LICENSES.txt'
if (-not (Invoke-Step 'license list' {
            & $Python -I (Join-Path $Root 'packaging\licenses.py') --target $Target `
                --out $Licenses --cargo "cargo $Toolchain" })) {
    Stop-Release 'the license list failed.'
}

# ------------------------------------------------------------------ portable zip
$Portable = Join-Path $Dist "mdtools-$Version-windows-x64-portable.zip"
$PortStage = Join-Path $Dist "stage-windows\portable\mdtools-$Version"
New-Item -ItemType Directory -Force $PortStage | Out-Null
Copy-Item (Join-Path $Stage '*') $PortStage
Copy-Item (Join-Path $Root 'packaging\windows\portable.txt') $PortStage
if (Test-Path $Portable) { Remove-Item -Force $Portable -Confirm:$false }
[void](Invoke-Step 'portable zip' {
        # tar.exe (bsdtar, in Windows 10 and 11) writes "/" in the names;
        # Compress-Archive of PowerShell 5.1 writes "\", which some unzip
        # programs reject
        & "$env:SystemRoot\System32\tar.exe" -a -c -f $Portable -C (Split-Path $PortStage) "mdtools-$Version"
        Get-Item $Portable | ForEach-Object { '{0}: {1:N0} bytes' -f $_.Name, $_.Length }
    })

# ------------------------------------------------------------------ installer
if ($Iscc) {
    [void](Invoke-Step 'installer (Inno Setup)' {
            & $Iscc /Q "/DAppVersion=$Version" "/DStageDir=$Stage" "/DOutDir=$Dist" `
                "/DIconFile=$(Join-Path $Root 'crates\mdpad\assets\mdpad.ico')" `
                (Join-Path $Root 'packaging\windows\mdtools.iss')
            Get-Item (Join-Path $Dist "mdtools-$Version-windows-x64-setup.exe") |
                ForEach-Object { '{0}: {1:N0} bytes' -f $_.Name, $_.Length }
        })
} else {
    $Failed.Add('installer (Inno Setup not installed)')
}

# ------------------------------------------------------------------ summary
Write-Log ''
Write-Log '==== Files in the output folder'
Get-ChildItem $Dist -File | Where-Object { $_.Name -notlike 'release-*.log' } |
    ForEach-Object { Write-Log ('{0,-48} {1,12:N0}' -f $_.Name, $_.Length) }
Write-Log ''
if ($Failed.Count -gt 0) {
    Write-Log ("NOT COMPLETE: {0}" -f ($Failed -join '; '))
    Write-Log "Log: $Log"
    exit 1
}
Write-Log 'Done. Next: copy the macOS and Linux files to this folder, then run'
Write-Log '    powershell -ExecutionPolicy Bypass -File packaging\sign-release.ps1'
Write-Log "Log: $Log"
