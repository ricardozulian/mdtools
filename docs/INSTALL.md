# mdtools: quick install guide

mdtools has two Markdown editors:

- **mdpad** is an editor with windows and menus.
- **mdperfect** is an editor for the terminal.

Download the files from [idadox.ai](https://idadox.ai). This guide uses the
file names of version 0.2.0 (beta). For a different version, change the
version number in each file name.

- [Windows](#windows)
- [macOS](#macos)
- [Linux](#linux)
- [Check the download](#check-the-download)
- [Portable mode](#portable-mode)

## Windows

Windows 10 or 11, 64-bit.

### Installer (recommended)

The installer does not need administrator rights. It installs for your user
only, in `%LOCALAPPDATA%\Programs\mdtools`.

1. Download `mdtools-0.2.0-windows-x64-setup.exe`.
2. Start the file.
3. If Windows shows "Windows protected your PC", click **More info**, then
   click **Run anyway**. This beta has no code signature yet, so Windows
   does not know the publisher.
4. Select the programs: mdpad, mdperfect, or both.
5. Select the options:
   - **Add mdtools to the PATH**: lets you start `mdperfect` and `mdpad`
     from a terminal.
   - **Show mdpad in "Open with"** for `.md` files. This option does not
     change the default program.
   - **Make a desktop shortcut** for mdpad.
6. Click **Install**.
7. Open a new terminal window to use the new PATH. Terminal windows that
   are already open do not get it.

To remove mdtools, open **Settings > Apps**, find **mdtools 0.2.0**, and
click **Uninstall**. The uninstaller also removes the PATH entry.

### Portable zip

1. Download `mdtools-0.2.0-windows-x64-portable.zip`.
2. Extract the zip to a folder, for example a USB stick.
3. Start `mdpad.exe` or `mdperfect.exe` from that folder.

The programs keep their settings in the `data` folder next to them. See
[Portable mode](#portable-mode).

## macOS

macOS 11 or later, on Apple silicon or Intel.

There are three downloads:

| File | Contents |
|---|---|
| `mdtools-0.2.0-macos-universal.pkg` | Both programs, with an installer (recommended) |
| `mdpad-0.2.0-macos-universal.dmg` | mdpad only, without an installer |
| `mdperfect-0.2.0-macos-universal.tar.gz` | mdperfect only, for manual install |

This beta has no Apple notarization yet. Thus, at the first start of the
installer or of the app, macOS says that it cannot check it for malicious
software. When this occurs, do these steps one time:

1. Click **Done** (or **OK**) in the message.
2. Open **System Settings > Privacy & Security**.
3. Scroll down to **Security**. Find the line about the file and click
   **Open Anyway**.
4. Type your password or use Touch ID, then click **Open**.

### Installer (recommended)

1. Download `mdtools-0.2.0-macos-universal.pkg`.
2. Open the file. If macOS stops it, do the **Open Anyway** steps above.
3. Follow the installer. To install only one program, click **Customize**
   and clear the other one:
   - **mdpad** goes to the **Applications** folder.
   - **mdperfect** goes to `/usr/local/bin`, so the command `mdperfect`
     works in Terminal.
4. Type your password when the installer asks for it.

To remove the programs that the installer put on your Mac:

```sh
sudo sh /usr/local/share/mdtools/uninstall.sh
```

Your settings stay in `~/Library/Application Support/mdpad` and
`~/Library/Application Support/mdperfect`.

### mdpad only (dmg)

1. Download `mdpad-0.2.0-macos-universal.dmg`.
2. Open the dmg.
3. Drag **mdpad** to the **Applications** folder.
4. Open mdpad from **Applications**. If macOS stops it, do the **Open
   Anyway** steps above.

To remove mdpad, drag it from **Applications** to the Trash.

### mdperfect only (archive)

1. Download `mdperfect-0.2.0-macos-universal.tar.gz`.
2. In Terminal, extract the archive and install the program:

   ```sh
   tar -xzf mdperfect-0.2.0-macos-universal.tar.gz
   cd mdperfect-0.2.0
   sudo install -m 755 mdperfect /usr/local/bin/
   ```

3. Remove the download mark one time. Else, macOS can stop mdperfect at the
   first start:

   ```sh
   xattr -d com.apple.quarantine /usr/local/bin/mdperfect
   ```

To remove it: `sudo rm /usr/local/bin/mdperfect`

### mdperfect in Terminal

Start mdperfect with `mdperfect notes.md`.

In Terminal.app, set **Settings > Profiles > Keyboard > Use Option as Meta
key**. Then Option+letter opens the menus. Else, use F10.

## Linux

x86-64. mdpad needs glibc 2.35 or later (distributions from 2022 and
later), a desktop session with X11 or Wayland, and OpenGL. mdperfect is one
static binary and runs on any x86-64 Linux.

mdpad uses the file dialogs of the desktop: `xdg-desktop-portal` with a back
end (such as `xdg-desktop-portal-gtk`), or `zenity`. Most desktops have one.
If File > Open shows no dialog (for example in WSL), install `zenity`. The
`.deb` and `.rpm` packages recommend it, and `apt` installs it when the
system has no portal back end.

Select one format for your distribution:

| Distribution | mdpad | mdperfect |
|---|---|---|
| Debian, Ubuntu, Mint | `mdpad_0.2.0-1_amd64.deb` | `mdperfect_0.2.0-1_amd64.deb` |
| Fedora, openSUSE, RHEL | `mdpad-0.2.0-1.x86_64.rpm` | `mdperfect-0.2.0-1.x86_64.rpm` |
| Arch, Manjaro, Omarchy | `mdpad-0.2.0-1-x86_64.pkg.tar.zst` | `mdperfect-0.2.0-1-x86_64.pkg.tar.zst` |
| Any distribution, no install | `mdpad-0.2.0-linux-x86_64.AppImage` | `mdperfect-0.2.0-linux-x86_64.tar.gz` |
| Any distribution, manual install | `mdpad-0.2.0-linux-x86_64.tar.gz` | `mdperfect-0.2.0-linux-x86_64.tar.gz` |

### Debian, Ubuntu, Mint (.deb)

```sh
sudo apt install ./mdpad_0.2.0-1_amd64.deb ./mdperfect_0.2.0-1_amd64.deb
```

To remove: `sudo apt remove mdpad mdperfect`

### Fedora, openSUSE, RHEL (.rpm)

```sh
sudo dnf install ./mdpad-0.2.0-1.x86_64.rpm ./mdperfect-0.2.0-1.x86_64.rpm
```

On openSUSE, use `sudo zypper install` with the same files.

To remove: `sudo dnf remove mdpad mdperfect`

### Arch, Manjaro, Omarchy (.pkg.tar.zst)

```sh
sudo pacman -U mdpad-0.2.0-1-x86_64.pkg.tar.zst mdperfect-0.2.0-1-x86_64.pkg.tar.zst
```

To remove: `sudo pacman -R mdpad mdperfect`

### AppImage (mdpad, no install)

```sh
chmod +x mdpad-0.2.0-linux-x86_64.AppImage
./mdpad-0.2.0-linux-x86_64.AppImage
```

If the AppImage does not start because FUSE is missing, start it with
`--appimage-extract-and-run`:

```sh
./mdpad-0.2.0-linux-x86_64.AppImage --appimage-extract-and-run
```

### Archives (.tar.gz, manual install)

Extract the archive, then install for your user only:

```sh
tar -xzf mdpad-0.2.0-linux-x86_64.tar.gz
cd mdpad-0.2.0
install -Dm755 mdpad ~/.local/bin/mdpad
install -Dm644 mdpad.desktop ~/.local/share/applications/mdpad.desktop
install -Dm644 mdpad.png ~/.local/share/icons/hicolor/256x256/apps/mdpad.png
```

```sh
tar -xzf mdperfect-0.2.0-linux-x86_64.tar.gz
install -Dm755 mdperfect-0.2.0/mdperfect ~/.local/bin/mdperfect
```

Make sure that `~/.local/bin` is on your PATH. Each archive has an
`INSTALL.txt` with the steps for all users.

## Check the download

Each release has a file `SHA256SUMS` with the checksums of all files, and
`SHA256SUMS.asc` with a GPG signature. The release key is
`mdtools releases <releases@humans.idadox.ai>`, with this fingerprint:

```text
E7DE 0F37 1C6A 5460 0575 5208 72AC F46C 0ECD 3700
```

1. Download `SHA256SUMS`, `SHA256SUMS.asc` and `mdtools-release-key.asc`
   into the folder with your download.
2. Import the key one time:

   ```sh
   gpg --import mdtools-release-key.asc
   ```

3. Check the signature. The result must show "Good signature" and the
   fingerprint above:

   ```sh
   gpg --verify SHA256SUMS.asc SHA256SUMS
   ```

4. Check the files:
   - Linux: `sha256sum --ignore-missing -c SHA256SUMS`
   - macOS: `shasum -a 256 <file>`
   - Windows (PowerShell): `Get-FileHash <file>`

   On macOS and Windows, compare the hash with the line for that file in
   `SHA256SUMS`. The case of the letters is not important.

## Portable mode

Put a file `portable.txt` next to `mdpad` or `mdperfect`. The Windows
portable zip already has this file. Then the program keeps its settings,
config and recovery snapshots in a `data` folder next to it (`data/mdpad`,
`data/mdperfect`), and not in your user folders.

- To move the programs to a different computer, copy the whole folder.
- To use the normal user folders again, delete `portable.txt`.
- If the program cannot write to the `data` folder, it uses the normal
  folders and shows a message.

The Linux AppImage has its own portable form: make a folder
`mdpad-0.2.0-linux-x86_64.AppImage.home` next to the AppImage. Then mdpad
keeps its data in that folder.

macOS has no portable form. The app runs from any folder.
