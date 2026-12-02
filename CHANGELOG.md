# Changelog

All notable changes to mdtools (mdpad, mdperfect and their shared core,
mdcore). From 0.2.0, all three use one version number.

## 0.2.0 (beta, not published yet)

The first release of mdtools as one project. mdpad is new. mdperfect
continues from its own 0.1.1.

### mdpad (new): the graphical editor

- Two views of one document: Markup (the Markdown text, with colors) and
  Formatted (WYSIWYG). Ctrl+W switches the views. Editing works in both.
- Built-in fonts, the same on all systems: Inter for text and JetBrains
  Mono for code (SIL Open Font License 1.1). The font button in the
  status bar (or View > Cycle Font) switches to the system fonts and back.
  The system text font gets the same x-height as Inter.
- Find and Replace, an Insert Table dialog, a box-drawing palette,
  headings, lists, task lists, links, code blocks and rules.
- Clipboard: a copy gives clean text and HTML to other programs, and
  keeps the Markdown inside mdtools. A paste of HTML from a web page,
  Word, Google Docs or mail becomes Markdown. Edit > Paste as Plain Text
  keeps the text as it is.
- Line endings: the status bar button rotates LF, CRLF and CR for the
  next save. A file with mixed line endings shows a message.
- Crash recovery: unsaved work is saved every 30 seconds. After a crash,
  the next start offers to restore it.
- OpenGL renderer by default (about 9 MB binary). A wgpu build is
  available for machines without OpenGL.
- Light and dark themes, zoom, recent files, drag and drop.
- Open with: on Windows, the installer adds mdpad to "Open with" for
  `.md` files. On macOS, mdpad shows in Finder's Open With and opens
  files from a double-click or a drop on its Dock icon. mdpad does not
  make itself the default app.
- Linux: when the system has no file dialog (no portal back end and no
  zenity, as in WSL), File > Open and Save As show a message that tells
  what to install. The `.deb` and `.rpm` packages recommend zenity.

### mdperfect (from 0.1.1)

- Wayland clipboard on Linux (it had X11 only).
- When the terminal window closes, mdperfect saves the unsaved work and
  stops. Before, it could run at 100% CPU after the window closed
  (patched crossterm, see `third_party/crossterm/PATCHED.md`).
- Crash recovery: a panic or a closed terminal keeps the unsaved work,
  and the next start offers to restore it.
- DOS Blue theme with fixed colors, so it stays readable with any
  terminal palette.
- Strikethrough in magenta (DOS Blue) or red (Terminal theme), because
  some terminals do not show the strike line.
- A status message stays after a mouse click on a menu item.
- Incremental layout: a keystroke in a 1 MB document is fast.
- The same clipboard behavior as mdpad (clean text and HTML out, HTML
  paste as Markdown).

### Both programs

- Linux: the last copy stays on the clipboard after the program exits
  (a small keeper process). Edit > Keep Copy After Exit turns it off.
- Formatted view: a caret place on empty lines; a space or Enter at the
  end of a styled word goes outside the style.
- An empty task item puts the caret after its checkbox.
- Line endings rotate LF, CRLF and CR; recovery keeps the line ending.
