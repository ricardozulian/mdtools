# Runs the Linux release build in the Docker build container (Ubuntu 22.04)
# from Windows (Docker Desktop with Linux containers).
#
#     powershell -ExecutionPolicy Bypass -File packaging\linux\release-linux.ps1
# Options:
#     -SkipTests    do not run "cargo test" first
#     -AllowDirty   build with uncommitted changes (a test build only)
#     -Rebuild      build the image again (new Rust, new AppImage tools)
#
# The first run builds the image mdtools-build:22.04 (downloads). The
# volumes mdtools-cargo (crates) and mdtools-target (build output) keep
# the downloads and the builds for the next runs.
# The script works with Windows PowerShell 5.1.

param([switch]$SkipTests, [switch]$AllowDirty, [switch]$Rebuild)

$ErrorActionPreference = 'Continue'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$Image = 'mdtools-build:22.04'

function Test-Docker {
    docker version --format '{{.Server.Os}}' 2>$null | Out-Null
    return ($LASTEXITCODE -eq 0)
}
if (-not (Test-Docker)) {
    # start Docker Desktop and wait for it (3 minutes at most)
    $desktop = "$env:ProgramFiles\Docker\Docker\Docker Desktop.exe"
    if (-not (Test-Path $desktop)) { Write-Host 'ERROR: Docker Desktop is not installed.'; exit 1 }
    Write-Host '---- start Docker Desktop'
    Start-Process $desktop
    $until = (Get-Date).AddMinutes(3)
    while (-not (Test-Docker) -and (Get-Date) -lt $until) { Start-Sleep -Seconds 5 }
    if (-not (Test-Docker)) { Write-Host 'ERROR: Docker does not run. Start Docker Desktop.'; exit 1 }
}

# the image carries the hash of its Dockerfile: a changed Dockerfile
# builds the image again (Docker keeps the layers that did not change)
$Dockerfile = Join-Path $Root 'packaging\linux\Dockerfile'
$Hash = (Get-FileHash -Algorithm SHA256 $Dockerfile).Hash.ToLower()
$have = docker image inspect --format '{{index .Config.Labels "mdtools.dockerfile"}}' $Image 2>$null
if ($Rebuild -or $LASTEXITCODE -ne 0 -or "$have".Trim() -ne $Hash) {
    Write-Host "---- build the image $Image"
    docker build --label "mdtools.dockerfile=$Hash" -t $Image (Join-Path $Root 'packaging\linux')
    if ($LASTEXITCODE -ne 0) { Write-Host 'ERROR: the image build failed'; exit 1 }
}

$opts = @()
if ($SkipTests) { $opts += '--skip-tests' }
if ($AllowDirty) { $opts += '--allow-dirty' }
docker run --rm `
    -v "${Root}:/src" `
    -v mdtools-cargo:/opt/cargo/registry `
    -v mdtools-target:/target `
    $Image bash /src/packaging/linux/release-linux.sh @opts
exit $LASTEXITCODE
