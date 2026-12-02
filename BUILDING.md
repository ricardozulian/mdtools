# Building and installing mdtools (mdperfect and mdpad) from scratch

This repository is a Cargo workspace with three crates:

| Crate | What it is |
|---|---|
| `crates/mdperfect` | The terminal editor (this guide's main subject) |
| `crates/mdpad` | The graphical editor; see [mdpad](#mdpad-the-graphical-editor) |
| `crates/mdcore` | The shared editing core (a library, no binary) |

Run the commands below from the repository root. `-p mdperfect` or
`-p mdpad` picks the program to build.

mdperfect is a single Rust binary with no runtime dependencies. Building it
needs three things: the Rust toolchain (`rustup`), a platform C
linker/toolchain, and this repository. The result is one file — installing
it "system-wide" is nothing more than putting that file on the `PATH`.

Requires Rust 1.88 or newer (edition 2024). `rustup` always installs the
latest stable, so a fresh install is fine.

---

## Windows 10/11

### 1. Install the build tools

**Route A — MSVC toolchain (recommended if you have or don't mind
installing Visual Studio Build Tools, ~2 GB):**

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install Rustlang.Rustup
```

Open a **new** terminal so `PATH` refreshes. Done — rustup's default
`x86_64-pc-windows-msvc` toolchain will just work.

**Route B — GNU toolchain (no Visual Studio, ~400 MB MinGW instead):**

```powershell
winget install Rustlang.Rustup
winget install BrechtSanders.WinLibs.POSIX.UCRT
```

Open a new terminal, then tell rustup to use the GNU flavor:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup default stable-x86_64-pc-windows-gnu
```

> Note: the GNU toolchain needs MinGW's `as.exe`/`dlltool.exe` on `PATH`
> during builds — that is what the WinLibs package provides. If cargo
> fails with a `dlltool ... CreateProcess` error, the WinLibs `mingw64\bin`
> directory is not on your `PATH`.

### 2. Build

```powershell
git clone <repo-url> mdperfect
cd mdperfect
cargo build --release -p mdperfect
```

The binary is `target\release\mdperfect.exe` (~1 MB).

### 3. Install

**Per-user (simplest — `%USERPROFILE%\.cargo\bin` is already on PATH):**

```powershell
cargo install --path crates/mdperfect
```

**True system-wide (all users):** copy the exe to a shared directory and
add it to the machine `PATH` (needs an elevated/Administrator PowerShell):

```powershell
New-Item -ItemType Directory -Force "C:\Program Files\mdperfect"
Copy-Item target\release\mdperfect.exe "C:\Program Files\mdperfect\"
[Environment]::SetEnvironmentVariable(
    "Path",
    [Environment]::GetEnvironmentVariable("Path", "Machine") + ";C:\Program Files\mdperfect",
    "Machine")
```

Open a new terminal and run `mdperfect somefile.md` from anywhere.

---

## macOS (Intel and Apple Silicon)

### 1. Install the build tools

```sh
xcode-select --install        # Apple's command-line tools (clang + linker)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

(If you use Homebrew, `brew install rustup && rustup-init` works too.)

### 2. Build

```sh
git clone <repo-url> mdperfect
cd mdperfect
cargo build --release -p mdperfect
```

The binary is `target/release/mdperfect`, built natively for your CPU
(arm64 on Apple Silicon, x86_64 on Intel).

### 3. Install

**Per-user:**

```sh
cargo install --path crates/mdperfect       # lands in ~/.cargo/bin, already on PATH
```

**System-wide:**

```sh
sudo install -m 755 target/release/mdperfect /usr/local/bin/
```

(`/usr/local/bin` is on every macOS PATH; on a pristine Apple Silicon
machine the directory may not exist yet — `sudo mkdir -p /usr/local/bin`
first.) Self-compiled binaries are not affected by Gatekeeper.

Terminal tip: in Terminal.app enable *Profiles → Keyboard → "Use Option
as Meta key"* so `Alt+letter` opens menus; otherwise use `F10`.

### Cross-compiling the other architecture (optional)

```sh
rustup target add x86_64-apple-darwin      # or aarch64-apple-darwin
cargo build --release -p mdperfect --target x86_64-apple-darwin
```

---

## Linux

### 1. Install the build tools

A C toolchain and rustup:

```sh
# Debian/Ubuntu
sudo apt update && sudo apt install -y build-essential git curl

# Fedora
sudo dnf install -y gcc git curl

# Arch
sudo pacman -S --needed base-devel git curl

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

No X11/Wayland development headers are needed — the clipboard crate uses
pure-Rust protocol implementations.

### 2. Build

```sh
git clone <repo-url> mdperfect
cd mdperfect
cargo build --release -p mdperfect
```

The binary is `target/release/mdperfect`.

**Optional — fully static binary (runs on any distro, any libc):**

```sh
sudo apt install -y musl-tools          # Debian/Ubuntu; musl on others
rustup target add x86_64-unknown-linux-musl
cargo build --release -p mdperfect --target x86_64-unknown-linux-musl
# binary: target/x86_64-unknown-linux-musl/release/mdperfect
```

### 3. Install

**Per-user:**

```sh
cargo install --path crates/mdperfect       # ~/.cargo/bin, already on PATH
```

**System-wide:**

```sh
sudo install -m 755 target/release/mdperfect /usr/local/bin/
```

Run `mdperfect somefile.md` from anywhere.

---

## mdpad (the graphical editor)

mdpad needs the same toolchain as mdperfect. It has no extra build
dependencies on any platform: the GPU, window and input libraries load at
run time.

```sh
cargo build --profile release-gui -p mdpad
# Windows: target\release-gui\mdpad.exe   others: target/release-gui/mdpad
```

Use the `release-gui` profile, not `--release`: it optimizes for speed
(text layout) instead of size. Install it the same way as mdperfect, for
example `cargo install --path crates/mdpad --profile release-gui`.

mdpad draws with OpenGL by default (about 9 MB binary, 2 MB of it the
built-in fonts; with a 1 MB document about 55 MB in Task Manager, 79 MB
working set). Its
window library, glutin 0.32.3, is vendored in `third_party/glutin` with a
one-line fix for Windows GPU drivers that report too many pixel formats
(see `third_party/glutin/PATCHED.md`). For machines without usable OpenGL,
for example Windows on ARM, build the wgpu renderer instead (DirectX 12,
Metal or Vulkan; about 10.5 MB binary, 200 MB RAM):

```sh
cargo build --profile release-gui -p mdpad --no-default-features --features wgpu
```

On Linux, run mdpad in a desktop session with X11 or Wayland and working
OpenGL (ES) 3 drivers. File dialogs use the XDG desktop
portal (`xdg-desktop-portal`) with a back end such as
`xdg-desktop-portal-gtk`, or `zenity` when there is no portal back end.
Desktop environments install one of them. WSL has neither: install
`zenity` there.

The icon comes from `packaging/make_icon.ps1` (Windows PowerShell), which
writes `assets/mdpad.png` and `crates/mdpad/assets/mdpad.ico` /
`icon-64.rgba`.

## Release builds

Releases are built with local scripts on our own machines, with no cloud
service. All crates share one version (`[workspace.package] version` in
`Cargo.toml`). Each script writes its files to `dist/<version>/` and
stops when the working tree has uncommitted changes (`--allow-dirty` /
`-AllowDirty` for a test build).

On the Windows PC, one script does the Windows steps, the Linux steps
and the signature:

```powershell
powershell -ExecutionPolicy Bypass -File packaging\release.ps1
```

It signs only when the macOS and Arch files are in `dist/<version>/`
too. Else it shows the commands for the Mac and Omarchy; after them,
run it again with `-SignOnly`. The steps one by one:

| Machine | Command | Files |
|---|---|---|
| Windows | `powershell -ExecutionPolicy Bypass -File packaging\windows\release-windows.ps1` | Inno Setup installer, portable zip |
| Windows + Docker | `powershell -ExecutionPolicy Bypass -File packaging\linux\release-linux.ps1` | AppImage, `.tar.gz`, `.deb`, `.rpm` (built in Ubuntu 22.04: glibc 2.35) |
| Arch (Omarchy) | `bash packaging/linux/arch/release-arch.sh` | `.pkg.tar.zst` (from the Linux `.tar.gz` files) |
| Mac | `bash packaging/macos/release-macos.sh` | `mdtools` `.pkg` (both programs), `mdpad.dmg`, mdperfect `.tar.gz` (universal) |
| Windows, last | `powershell -ExecutionPolicy Bypass -File packaging\sign-release.ps1` | `SHA256SUMS`, `SHA256SUMS.asc` (GPG) |

Tools: the scripts get most of them on the first run. Windows:
Inno Setup 6 (the script installs it with winget). Linux: Docker
Desktop (the script starts it and builds the image from
`packaging/linux/Dockerfile`). Mac: the Xcode command line tools and
rustup (the script adds the two Apple targets). Signature: the GPG of
Git for Windows (the first signature makes the release key, after a
question, and writes a backup of the secret key). Python 3 everywhere
for `packaging/licenses.py`, which writes
`THIRD-PARTY-LICENSES.txt` from `cargo metadata`.

Release 0.2.0 has no platform signing (see `ROADMAP.md`): the macOS app
has an ad-hoc signature only, and the Windows installer is unsigned.

## Updating and uninstalling

Update: `git pull` in the repo, rebuild, and repeat the install step (both
`cargo install --path crates/mdperfect` and `install`/`Copy-Item` overwrite in place).

Uninstall: delete the one binary —
`~/.cargo/bin/mdperfect` / `/usr/local/bin/mdperfect` /
`C:\Program Files\mdperfect\mdperfect.exe` — plus the config file if you
want a clean slate:

- Linux: `~/.config/mdperfect/config.toml`
- macOS: `~/Library/Application Support/mdperfect/config.toml`
- Windows: `%APPDATA%\mdperfect\config.toml`

## Verifying a build

```sh
cargo test --workspace                                   # all crates, with mdpad's UI tests
cargo clippy --workspace --all-targets -- -D warnings    # lint gate before each release
```
