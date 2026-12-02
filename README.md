# mdtools

Two Markdown editors with one editing core. Both have the same two
editable views of a document — the Markdown source and a formatted
(WYSIWYG) view, switched with `Ctrl+W` — and the same editing rules,
crash recovery, and copy and paste.

| Tool | Runs in | Binary |
|---|---|---|
| [**mdperfect**](#mdperfect) | A terminal: Windows, macOS, Linux, over SSH, in tmux. MS-DOS Edit's interface. | ~1 MB |
| [**mdpad**](#mdpad) | A desktop window: a clean page with real fonts. | ~9 MB |

```
crates/mdcore     the shared editing core (parser, editing rules, clipboard, recovery)
crates/mdperfect  the terminal editor
crates/mdpad      the graphical editor
```

> [!WARNING]
> **Version 0.2.0 is a beta. Use it on copies of important files.**
> Both editors keep a crash-recovery snapshot of unsaved work (every 30
> seconds; mdperfect also at once when the terminal closes or the program
> fails) and offer it back at the next start. They have no autosave and no backup-file
> rotation. Saving writes directly to the selected path; a process crash,
> power loss, full disk, storage error, or operating-system failure during a
> save can leave that file incomplete or empty. Keep important documents in
> version control or another backup system and verify saved output before
> relying on it.
>
> Formatted-view editing is new and deliberately blocks edits in tables and
> raw HTML, which must be changed in Markup view. Complex or unusual Markdown
> may not map exactly as expected. Files must be valid UTF-8 text. Version
> 0.2.0 should be considered suitable for evaluation and backed-up work, not
> as the only copy of irreplaceable data.

## mdperfect

A Markdown editor for the terminal that works like the editors you miss:
MS-DOS Edit's interface, WordPerfect's simplicity. One small binary
(~1 MB) for Windows, macOS and Linux.

<p align="center">
  <img src="assets/mdperfect.png"
       alt="mdperfect editing Markdown in its formatted terminal view"
       width="900">
</p>


```
 File  Edit  View  Help
┌──────────────────────────────────────────────┐
│  # The document                              │
│                                              │
│  Edit the **markup**, or press Ctrl+W and    │
│  edit the formatted text directly.           │
└──────────────────────────────────────────────┘
 F10=Menu │ Ctrl+W=View │ ... │ MARKUP │ Ln 1, Col 1
```

## mdpad

**mdpad** is the windowed editor, with the same two views and the same
editing rules as mdperfect:

<p align="center">
  <img src="assets/mdpad-screenshot.png"
       alt="mdpad editing Markdown in its formatted view"
       width="900">
</p>

- A clean page with real heading sizes, bold and italic faces, lists with
  bullets and check boxes, quote bars, code boxes and table grids.
- **Ctrl+W** switches between the formatted (WYSIWYG) view and the
  syntax-colored Markdown source; both are editable.
- Menus, a toolbar, Find/Replace, Insert Table, box characters, native file
  dialogs, drag-and-drop, light and dark themes, zoom.
- Built-in fonts, the same on every system: Inter for text and JetBrains
  Mono for code (SIL Open Font License 1.1, in `crates/mdpad/assets/fonts`).
  The font button in the status bar (or View → Cycle Font) switches to
  the system's own fonts and back.
- Crash recovery: unsaved changes are snapshotted every 30 seconds and
  offered back if mdpad closes unexpectedly.
- Copy gives clean text to other programs, formatted text to Word and
  mail, and keeps the Markdown inside mdpad. Code blocks have a **Copy**
  button (see [Copy and paste](#copy-and-paste)).
- "Open with" for `.md` files: the Windows installer adds mdpad to
  Explorer's list, and on macOS mdpad shows in Finder's Open With and
  opens files from a double-click or the Dock. mdpad does not make itself
  the default app.
- Built for large files: only the visible text is laid out, and edits
  re-parse only the blocks around them (about 1 ms per keystroke on a
  1 MB document; mdperfect about 3 ms with its redraw).

```sh
cargo run --profile release-gui -p mdpad -- notes.md
```

See [BUILDING.md](BUILDING.md#mdpad-the-graphical-editor) for details.

## The one feature that matters

**Two editable views of the same document**, toggled instantly with `Ctrl+W`:

- **Markup view** — the raw Markdown source with syntax highlighting.
  Selecting and copying gives you the raw text, tags included.
- **Formatted view** — rendered bold/italic/headings/lists/quotes/tables,
  syntax concealed, soft-wrapped like a word processor. You can *type here
  too*: edits map back to the underlying Markdown. Selecting and copying
  gives you clean text, exactly what you see.

The caret keeps its position across toggles. Typing at the end of a bold
word continues in bold; typing just before it stays plain — the classic
word-processor rule. Enter inside a list continues the list (Enter on an
empty item leaves it). Tables and raw HTML render in the formatted view but
are edited in markup view (the status bar reminds you).

## Copy and paste

Inside the editor, a copy keeps its Markdown. Outside, other programs get
text without the Markdown tags:

| Copy from | Other programs get | Rich-text apps (Word, mail) get | A paste in the same editor gets |
|---|---|---|---|
| Formatted view | the text as you see it | formatted text (HTML) | the Markdown |
| Markup view | the Markdown source | the Markdown source | the Markdown source |
| `Ctrl+E` (Edit → Copy Code Block) | the code only: no fence lines, no final newline | a code block | the fenced block |

- **Commands into a shell**: put the caret anywhere in a code block and
  press `Ctrl+E`, then paste into the terminal. There is no final newline,
  so the shell does not run the command before you press Enter. mdpad also
  shows a **Copy** button on a code block under the mouse.
- The editor recognizes its own last copy: when the pasted text is the
  same, it inserts the Markdown, so bold, lists and headings survive. A
  paste into a code block always inserts the plain text.
- Over SSH, mdperfect copies with OSC 52, which carries plain text only.

**Pasting from a web page, Word, Google Docs or mail** brings in Markdown:
headings, bold, italic, strikethrough, links, images, lists (also Word's),
task lists, quotes, code blocks and tables. Text that only looks like
Markdown is escaped (`2 \* 3`). When the copied HTML has no such
structure (colored code from an editor, a terminal's screen), the plain
text comes in. A paste into a code block is always plain text.

- **Paste as Plain Text** (Edit menu; `Ctrl+Shift+V` in mdpad) inserts
  the text exactly as it is.
- Both editors also take the classic keys `Ctrl+Ins`, `Shift+Ins` and
  `Shift+Del`. On Linux with Omarchy, `Super+C/V/X` therefore work in mdpad:
  Omarchy sends them as `Ctrl+Ins`, `Shift+Ins` and `Ctrl+X`.
- mdperfect reads the HTML on `Ctrl+V` and Edit → Paste. A terminal's own
  paste carries text only: on Linux and macOS, mdperfect then uses the
  HTML of the local clipboard when its text is the same. **Windows
  Terminal** takes `Ctrl+V` for its own paste: use Edit → Paste
  (`Alt+E`, `P`) to get the Markdown, or remove `Ctrl+V` from the
  terminal's key bindings.

**After the editor closes, the last copy stays on the clipboard.** Windows
and macOS do this themselves. On Linux (Wayland and X11) the program that
copied must serve the copy, so at exit the editor starts a small process
that holds it, as `wl-copy` does. It shows as `mdperfect --keep-clipboard`
or `mdpad --keep-clipboard`, uses about 3 MB, and ends when another program
copies something or when you log out. It writes no files.

- To turn it off, use Edit → **Keep Copy After Exit** (Linux only). In
  mdperfect, the setting is also `keep_clipboard = false` in
  `~/.config/mdperfect/config.toml`.
- With a clipboard manager that keeps copies (for example
  `wl-clip-persist`), you can turn it off.

## Everything else

- **CommonMark + GFM**: tables, strikethrough, task lists. Headings get
  distinct looks per level in the formatted view (H1 underlined bright,
  H2 yellow, H3+ cyan).
- **Format menu** (`Alt+T`): toggle bold/italic/bold+italic/strikethrough/
  code around the selection (`Ctrl+B` for bold), set Heading 1–3 or back
  to normal text.
- **Insert menu** (`Alt+I`): table skeleton (pick columns × rows),
  horizontal rule, link, code block, a box-drawing character palette
  (─ │ ┌ ┼ ═ ║ …) that stays open while you draw, a directory-tree
  template, and *Selection to Tree* — select indented lines and it
  converts them into a ├──/└── tree in a code fence.
- **Line endings**: File → Rotate Line Endings goes to the next type: LF
  (Unix, Linux, macOS) → CRLF (Windows) → CR (classic Mac OS). The change
  applies on save. Opened files keep the type they came with. The status
  bar shows the type of the next save; in mdpad, a click on it (`LF ♻`)
  also rotates the type. A file with more than one type opens with a
  message, and saves with the type of most of its lines.
- **YAML**: front matter is highlighted key-by-key; `.yaml`/`.yml` files
  open in a dedicated YAML mode.
- **Clipboard = the system clipboard** (see [Copy and paste](#copy-and-paste)).
  Works over SSH via OSC 52 (copy only).
- **DOS-style everything**: Alt+letter menus (`F10` too), bordered dialogs
  with shadows, a Find/Replace dialog, a file-open dialog with a directory
  listing, unsaved-changes prompts.
- **Two themes**, persisted in your config dir: classic DOS blue and a
  terminal-native theme that follows your colors (View → Theme).
- Mouse works (click, drag-select, wheel, menus) but never gets in the
  keyboard's way.

## Keys

The menu keys are for mdperfect. mdpad has the same editing keys, with
`Ctrl+H` for Replace. On macOS, mdpad uses `Cmd` in place of `Ctrl`.

| Key | Action |
|---|---|
| `Alt+F/E/V/I/T/H`, `F10` | Menus (File, Edit, View, Insert, Format, Help) |
| `Ctrl+W` | Toggle Markup / Formatted view |
| Arrows, `Home`, `End`, `PgUp`, `PgDn` | Move |
| `Ctrl+←/→` | Word jump; `Ctrl+Home/End` document start/end |
| `Shift` + any motion | Select |
| `Ctrl+A` | Select all |
| `Ctrl+X/C/V` (also `Shift+Del`, `Ctrl+Ins`, `Shift+Ins`) | Cut / Copy / Paste |
| `Ctrl+E` | Copy the code block at the caret (code only, for a shell) |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo |
| `Ctrl+B`, `Ctrl+I` | Bold, Italic (more styles in the Format menu) |
| `Ctrl+F`, `Ctrl+R` | Find, Replace |
| `F3` (DOS Edit) or `Ctrl+L` (Borland/WordStar) | Repeat last find |
| `Ctrl+S`, `Ctrl+Q` | Save, Quit |
| `Esc` | Close menu/dialog, clear selection |

## Install

Download the installer, the packages or the portable version from
[idadox.ai](https://idadox.ai) — there is nothing else to install. The
steps for each system are in [docs/INSTALL.md](docs/INSTALL.md). Or
build from source, at
[github.com/ricardozulian/mdtools](https://github.com/ricardozulian/mdtools):

```sh
cargo build --release -p mdperfect   # ~1 MB binary in target/release
```

Full from-scratch instructions (toolchain setup and system-wide install
for Windows, macOS and Linux) are in [BUILDING.md](BUILDING.md).

### Portable mode

Put a file `portable.txt` next to `mdpad` or `mdperfect` (the Windows
portable zip has one). The program then keeps its settings, config and
recovery snapshots in a `data` folder next to it (`data/mdpad`,
`data/mdperfect`), not in your user folders. If that folder cannot be
written, the program uses the normal folders and shows a message. The
Linux AppImage has its own form: a folder with the AppImage's file name
plus `.home` (for example `mdpad-0.2.0-linux-x86_64.AppImage.home`) next
to the AppImage keeps mdpad's data.

## Version and compatibility

- This is the `0.2.0` beta, the first release of mdpad and mdperfect as
  one project with one version number (see [CHANGELOG.md](CHANGELOG.md)).
  Behavior, shortcuts, configuration, and formatted-view editing rules may
  change in later `0.x` releases.
- Building requires Rust 1.88 or newer because the project uses Rust 2024.
  The checked-in `Cargo.lock` fixes the dependency versions used by this
  release.
- Documents remain plain UTF-8 Markdown; mdperfect has no proprietary file
  format. Invalid UTF-8 files are rejected instead of being converted.
- Each release runs the full test suite on Windows, macOS and Linux
  (Ubuntu 22.04 in the build container) with current stable Rust. Terminal
  behavior still varies by emulator, shell, keyboard protocol, remote
  session, and multiplexer.
- Opening preserves detected LF, CRLF or CR line endings. A file with
  mixed line endings saves with the type of most of its lines. Changing
  File -> Rotate Line Endings intentionally rewrites the whole file with the
  selected style on the next save.

## Terminal notes

- **Windows**: works in Windows Terminal and legacy conhost.
- **macOS Terminal.app**: Option+letter types accented characters by
  default — use `F10` for the menus, or enable "Use Option as Meta key".
- **Linux / legacy terminals**: `Ctrl+I` and Tab can be indistinguishable.
  The terminal keeps that old secret, not mdperfect; use Format -> Italic
  when `Ctrl+I` arrives as Tab.
- **Zellij and other multiplexers** may capture Alt+letter or Ctrl+letter
  shortcuts before mdperfect receives them. Use `F10` and the menus as the
  reliable fallback.
- **Small terminals**: modal dialogs require at least 50 columns by 16 rows.
  Resize the terminal or press `Esc` when the status line shows the size
  warning.
- **Mouse capture** takes over the terminal's own text selection; use
  `Shift+drag` for the terminal's native selection, or just select with
  the keyboard. A native selection copies the screen as drawn (wrapped
  lines, borders); to copy a command, use `Ctrl+E` instead.
- **Pasting**: on Linux and macOS, mdperfect turns on bracketed paste, so a
  terminal paste (`Ctrl+Shift+V`, a right click, a paste over SSH) arrives
  as one edit, not as typed keys.
- **tmux over SSH**: tmux passes an OSC 52 copy to your local clipboard
  only with `set -g set-clipboard on` in `~/.tmux.conf`.
- Files keep their original line endings (LF, CRLF or CR) on save;
  change them under File → Rotate Line Endings.
