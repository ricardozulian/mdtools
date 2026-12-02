# Roadmap

Planned work that is not in the current release. Each item gives the
decisions that are made and the decisions that are still open.

## Release 1: delivery

Decided (2026-12-01):

- Downloads come from idadox.ai. GitHub has the source code only
  (public since 2026-12-02, tag `v0.2.0`), with no release files.
- Keep the release chain as independent of third-party services as
  possible. Build with local scripts on our own machines: the Windows
  PC, the Mac, and Linux (Omarchy, or WSL with a container). No cloud CI.
- No platform signing in release 1 (see "Later: code signing").
- A `SHA256SUMS` file, signed with a GPG key that is for releases only.
  The Windows PC collects the files of all three systems, writes
  `SHA256SUMS` and signs it (`SHA256SUMS.asc`). The key stays on that PC
  only. Its public key goes on idadox.ai.
- License: MIT (`LICENSE`). The packages must also carry the font
  licenses (OFL) and the licenses of the Rust crates.
- Windows installer: Inno Setup (.exe), per-user install (no admin
  rights). An MSI (WiX) can come later, if companies ask for it.
- One shared version for mdcore, mdpad and mdperfect (one
  `[workspace.package] version`). The first published release is a beta:
  0.2.0 for all crates (before: mdpad and mdcore 0.1.0, mdperfect
  0.1.1). Done.
- Files: Windows, one "mdtools" installer with two components (mdpad,
  mdperfect; both on by default; mdperfect goes on the PATH). macOS,
  one "mdtools" `.pkg` with the same two choices (mdpad to
  /Applications, mdperfect to /usr/local/bin) and an uninstall script;
  also `mdpad.dmg` (drag to Applications) and the mdperfect `.tar.gz`
  (decided 2026-12-02; no mdperfect-only `.pkg`). Linux, separate packages `mdpad` and `mdperfect`.
- Linux formats: AppImage (mdpad), `.tar.gz` (both; mdperfect as a
  static musl binary), `.deb` (`cargo-deb`), `.rpm`
  (`cargo-generate-rpm`) and an Arch package (`.pkg.tar.zst`, built with
  `makepkg` on the Omarchy machine). The AUR comes later, with GitHub.
  No Flatpak for now: its sandbox breaks the clipboard keeper.

- Portable versions: a file `portable.txt` next to the program keeps the
  data in `data/` next to it (`mdcore::portable`). The Windows portable
  zip has the file. On Linux, the AppImage (with a
  `mdpad.AppImage.home` folder) and the tarballs. No portable form on
  macOS: the app already runs from any folder.
- Contact address: `releases@humans.idadox.ai`. It is the maintainer in
  the Linux packages (`Ricardo Amaral <releases@humans.idadox.ai>`;
  `MDTOOLS_MAINTAINER` changes it) and the address of the GPG release key.

The scripts are in `packaging/` (see BUILDING.md, "Release builds").

Open:

- The company name. Today it is "Ricardo Amaral" in two places:
  `CompanyName` in `crates/mdpad/build.rs` and `AppPublisher` in
  `packaging/windows/mdtools.iss`. Change both to the company name
  (possibly idadox.ai) when the company exists. Keep a `CompanyName`:
  without one, Explorer leaves mdpad out of the short "Open with"
  submenu.
- `.github/workflows/release*.yml` are from before the shared version.
  `release.yml` (mdperfect only) now runs only by hand
  (`workflow_dispatch`). `release-mdpad.yml` still runs on a push of a
  `mdpad-v*` tag. Decide if the two workflows stay, change to the
  shared version, or go. The downloads stay on idadox.ai.

## Next release: small fixes

- macOS: Cmd+W must close mdpad, as in other Mac apps (user request,
  2026-12-02). Today Cmd+W does nothing. Make it do the same as the
  window close button, with the question about unsaved changes. Add it
  for macOS only: on Windows and Linux, `Modifiers::COMMAND` is Ctrl,
  and Ctrl+W switches the view. On the Mac, the view switch stays on
  Control+W (`Modifiers::CTRL` in the `SHORTCUTS` table,
  `crates/mdpad/src/app.rs`), so there is no conflict. Show "Close ⌘W"
  in the File menu on macOS, and add a UI test.
- macOS: Replace is Cmd+H (`Modifiers::COMMAND, Key::H`), but Cmd+H is
  "Hide mdpad" in the macOS app menu, so the menu probably takes the key
  first (found in the docs check, 2026-12-02; not tested on the Mac).
  Test it. If Cmd+H hides mdpad, use Cmd+Option+F for Replace on macOS,
  as other Mac editors do, and change the shortcut text in the menu.

- mdpad dark theme at startup (found with the website screenshots,
  2026-12-02): when "Dark" is the saved theme, mdpad starts with a dark
  page but a light menu bar, toolbar and status bar. Probable cause:
  `MdPad::new` calls `ctx.set_visuals` before egui knows the system theme,
  so the visuals go into the slot of the fallback theme, and the frames
  then use egui's light visuals. Fix: set the theme preference and the
  visuals of both slots (`set_theme`, `set_visuals_of`), at startup and
  in View > Theme. Then take a new dark screenshot for the website.

## Later: mdpad with more than one window

User request (2026-12-02): mdpad with more than one window, one document
in each window.

### Facts

- Today mdpad has one window with one document (`MdPad` in
  `crates/mdpad/src/app.rs`).
- Windows and Linux: each "Open with" or each start from a terminal
  starts a new mdpad process, so each file already gets its own window.
- macOS: there is one mdpad process. A file from Finder goes to the
  running mdpad (`crates/mdpad/src/macos.rs`) and replaces its document,
  after the unsaved-changes question. A second process for each file is
  not normal on a Mac (one Dock icon for each process).
- egui/eframe can show more than one window in one process ("viewports").

### Decided (2026-12-02)

- macOS only. Windows and Linux keep one window in each process (each
  file already starts its own mdpad process there).
- No tabs. Turn off the macOS automatic window tabs
  (`NSWindow.allowsAutomaticWindowTabbing = false`), so that macOS does
  not show "Show Tab Bar" or merge the windows.

### Proposed design (details not decided)

1. Move the document state out of `MdPad` into a `DocWindow` (editor,
   views, file path, find panel, dialogs, recovery). `MdPad` keeps a list
   of `DocWindow`s and the shared settings (theme, font, recent files).
   On Windows and Linux, the list always has one `DocWindow`.
2. Show each `DocWindow` in its own egui viewport.
3. macOS: File > New Window (Cmd+Shift+N; Cmd+N stays "New") and a
   Window menu with the open windows.
4. A file from Finder opens in a new window, or in the front window if
   that window is empty and not changed.
5. Quit asks about the unsaved changes of each window. Cmd+W closes one
   window (see "Next release": Cmd+W). The last Cmd+W closes mdpad.
6. Crash recovery keeps one snapshot for each window.
7. Recent files (user request, 2026-12-02): one File > Open Recent list
   for all windows, updated at once when any window opens or saves a
   file. Also give each file to macOS
   (`NSDocumentController.noteNewRecentDocumentURL`), so that it shows in
   the Dock icon menu and in Apple menu > Recent Items.

   Fact: today each mdpad process keeps its own copy of the list and
   writes it to `app.ron` when it closes. On Windows and Linux, with two
   mdpad processes, the process that closes last overwrites the files of
   the other one. Fix this too: read the list from `app.ron` again
   before each change, and write it at once.

### Open decisions

1. Does mdpad open all the windows again at the next start?

## Later: code signing and notarization

Decided (2026-12-01): release 1 ships without platform signing. Add the
signing later, if the programs get interest.

- Windows: a code-signing certificate (since 2023 on a hardware token),
  used locally with `signtool`, plus a timestamp server. Until then, the
  user sees "Unknown publisher" and a SmartScreen warning.
- macOS: Apple Developer Program (US$99 a year) for Developer ID signing,
  and notarization with `notarytool` (Apple's service: no local method).
  Until then, on macOS 15 the user must allow the app in System Settings
  > Privacy & Security. The download page must show these steps.
- The release scripts must have one place for each signing step, so that
  signing needs no other change.

## Release 2: print and export (mdpad, maybe mdperfect)

Decided (2026-12-01): print is not in release 1. Do it in release 2.

### Facts

- mdpad draws with egui. egui has no page layout and no printer access.
- mdcore already converts Markdown to HTML for Copy
  (`crates/mdcore/src/editor/clean.rs`, `html_of`).
- pandoc does not print. It converts only.
- pandoc does not make a PDF alone. It needs a PDF engine: typst,
  xelatex or lualatex (TeX), wkhtmltopdf (no longer maintained) or
  weasyprint. pdflatex fails on arrows and emoji: do not use it.
- Without an engine, pandoc writes Word (.docx), OpenDocument (.odt),
  EPUB and HTML.
- In pandoc 3.9, the `gfm` reader has `+yaml_metadata_block` on by
  default (YAML front matter works).

### Proposed design (the user agreed to the idea, not to the details)

The model is the Texts app: pandoc is optional, never forced.

1. Find pandoc on the PATH and in the usual install folders. On macOS,
   an app from the Dock does not get the shell PATH: also look in
   `/opt/homebrew/bin` and `/usr/local/bin`.
2. Find a PDF engine. Proposed order: typst, xelatex, lualatex.
3. File > Export: PDF, Word, OpenDocument, EPUB, HTML. Enable each item
   only when its tools are present. Without pandoc, show one disabled
   item that says to install pandoc from pandoc.org.
4. File > Print:
   - With pandoc and an engine: make a PDF in a temp folder and open it
     in the system PDF viewer. The user prints from the viewer. On macOS
     and Linux, `lpr` can also print the PDF directly.
   - Without pandoc (proposed base): convert with `html_of`, add a print
     stylesheet (margins, tables, code blocks, page breaks), write a temp
     HTML file and open it in the browser with `window.print()`.
5. Give the text to pandoc on stdin (`-f gfm`), so that unsaved changes
   are included and no temp Markdown file is necessary.
6. Show the pandoc error text in a dialog when pandoc fails.
7. Put the detection and the conversion in mdcore, so that mdperfect can
   use them too.

### Open decisions

1. Print without pandoc: keep the browser print as the base (proposed),
   or show Print only when pandoc and an engine are present?
2. Engine order, and a setting to choose the engine.
3. Formats: all five, or PDF and Word only?
4. mdperfect: Export in the same release?

### Test notes

The Windows development PC has pandoc 3.9, MiKTeX (xelatex, lualatex)
and wkhtmltopdf. It has no typst.
