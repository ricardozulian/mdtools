# mdperfect

A Markdown editor for the terminal that works like the editors you miss:
MS-DOS Edit's interface, WordPerfect's simplicity. One small static binary
(~1 MB) for Windows, macOS and Linux.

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
- **Line endings**: File → Line Endings toggles LF (Unix/macOS) ⇄ CRLF
  (Windows), applied on save and shown in the status bar. Opened files
  keep whatever they came with.
- **YAML**: front matter is highlighted key-by-key; `.yaml`/`.yml` files
  open in a dedicated YAML mode.
- **Clipboard = the system clipboard.** Nothing is retained in-app.
  Works over SSH via OSC 52 (copy only).
- **DOS-style everything**: Alt+letter menus (`F10` too), bordered dialogs
  with shadows, a Find/Replace dialog, a file-open dialog with a directory
  listing, unsaved-changes prompts.
- **Two themes**, persisted in your config dir: classic DOS blue and a
  terminal-native theme that follows your colors (View → Theme).
- Mouse works (click, drag-select, wheel, menus) but never gets in the
  keyboard's way.

## Keys

| Key | Action |
|---|---|
| `Alt+F/E/V/I/T/H`, `F10` | Menus (File, Edit, View, Insert, Format, Help) |
| `Ctrl+W` | Toggle Markup / Formatted view |
| Arrows, `Home`, `End`, `PgUp`, `PgDn` | Move |
| `Ctrl+←/→` | Word jump; `Ctrl+Home/End` document start/end |
| `Shift` + any motion | Select |
| `Ctrl+A` | Select all |
| `Ctrl+X/C/V` (also `Shift+Del`, `Ctrl+Ins`, `Shift+Ins`) | Cut / Copy / Paste |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo |
| `Ctrl+B`, `Ctrl+I` | Bold, Italic (more styles in the Format menu) |
| `Ctrl+F`, `Ctrl+R` | Find, Replace |
| `F3` (DOS Edit) or `Ctrl+L` (Borland/WordStar) | Repeat last find |
| `Ctrl+S`, `Ctrl+Q` | Save, Quit |
| `Esc` | Close menu/dialog, clear selection |

## Install

Grab a binary from [Releases](../../releases) — there is nothing else to
install. Or build from source:

```sh
cargo build --release   # ~1 MB binary in target/release
```

Full from-scratch instructions (toolchain setup and system-wide install
for Windows, macOS and Linux) are in [BUILDING.md](BUILDING.md).

## Terminal notes

- **Windows**: works in Windows Terminal and legacy conhost.
- **macOS Terminal.app**: Option+letter types accented characters by
  default — use `F10` for the menus, or enable "Use Option as Meta key".
- **Mouse capture** takes over the terminal's own text selection; use
  `Shift+drag` for the terminal's native selection, or just select with
  the keyboard.
- Files keep their original line endings (CRLF/LF) on save; switch them
  under File → Line Endings.
