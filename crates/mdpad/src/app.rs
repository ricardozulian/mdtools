//! The mdpad application shell: menu bar, toolbar, status bar, file
//! handling, unsaved-changes prompt and persistence around the editor.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, CentralPanel, Frame, Key, KeyboardShortcut, Layout, Margin, Modal, Modifiers,
    Panel, RichText, Ui, ViewportCommand,
};
use mdcore::editor::{Clip, EditCmd, Editor, Inline, Notice, ViewMode};

use crate::dialogs::{BoxPalette, FindPanel, TableDialog};
use crate::fonts::FontChoice;
use crate::formatted::FormattedView;
use crate::markup::MarkupView;
use crate::page::PageView;
use crate::sysclip;
use crate::theme::{DARK, LIGHT, PadTheme};
use crate::widget::{self, EditorState};
use mdcore::recovery::{Recovery, Snapshot};

/// Seconds a status-bar notice stays visible.
const NOTICE_SECS: f64 = 4.0;
/// Entries in File → Open Recent.
const RECENT_MAX: usize = 10;

/// Every user command of the shell.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cmd {
    New,
    Open,
    Save,
    SaveAs,
    LineEndings,
    Exit,
    Undo,
    Redo,
    Cut,
    Copy,
    CopyBlock,
    Paste,
    PastePlain,
    SelectAll,
    Theme,
    Font,
    KeepClipboard,
    ToggleView,
    ZoomIn,
    ZoomOut,
    Inline(Inline),
    Heading(u8),
    Rule,
    Link,
    CodeBlock,
    Tree,
    SelectionToTree,
    InsertTable,
    BoxChars,
    Find,
    Replace,
    FindNext,
    About,
}

/// Keyboard shortcuts. Entries with Shift come first so they win over the
/// same key without Shift.
const SHORTCUTS: &[(Modifiers, Key, Cmd)] = &[
    (
        Modifiers::COMMAND.plus(Modifiers::SHIFT),
        Key::V,
        Cmd::PastePlain,
    ),
    (
        Modifiers::COMMAND.plus(Modifiers::SHIFT),
        Key::S,
        Cmd::SaveAs,
    ),
    (Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z, Cmd::Redo),
    (
        Modifiers::COMMAND.plus(Modifiers::SHIFT),
        Key::X,
        Cmd::Inline(Inline::Strike),
    ),
    (Modifiers::COMMAND, Key::N, Cmd::New),
    (Modifiers::COMMAND, Key::O, Cmd::Open),
    (Modifiers::COMMAND, Key::S, Cmd::Save),
    (Modifiers::COMMAND, Key::Q, Cmd::Exit),
    (Modifiers::COMMAND, Key::Z, Cmd::Undo),
    (Modifiers::COMMAND, Key::Y, Cmd::Redo),
    (Modifiers::COMMAND, Key::A, Cmd::SelectAll),
    (Modifiers::COMMAND, Key::E, Cmd::CopyBlock),
    (Modifiers::COMMAND, Key::B, Cmd::Inline(Inline::Bold)),
    (Modifiers::COMMAND, Key::I, Cmd::Inline(Inline::Italic)),
    (Modifiers::COMMAND, Key::K, Cmd::Link),
    (Modifiers::COMMAND, Key::Num1, Cmd::Heading(1)),
    (Modifiers::COMMAND, Key::Num2, Cmd::Heading(2)),
    (Modifiers::COMMAND, Key::Num3, Cmd::Heading(3)),
    (Modifiers::COMMAND, Key::Num0, Cmd::Heading(0)),
    (Modifiers::CTRL, Key::W, Cmd::ToggleView),
    (Modifiers::COMMAND, Key::F, Cmd::Find),
    (Modifiers::COMMAND, Key::H, Cmd::Replace),
    (Modifiers::NONE, Key::F3, Cmd::FindNext),
    (Modifiers::COMMAND, Key::L, Cmd::FindNext),
    (Modifiers::COMMAND, Key::Plus, Cmd::ZoomIn),
    (Modifiers::COMMAND, Key::Equals, Cmd::ZoomIn),
    (Modifiers::COMMAND, Key::Minus, Cmd::ZoomOut),
];

fn shortcut_text(ctx: &egui::Context, cmd: Cmd) -> String {
    // `sysclip::clipboard_keys` turns these keys into clipboard events
    let clipboard = match cmd {
        Cmd::Cut => Some(Key::X),
        Cmd::Copy => Some(Key::C),
        Cmd::Paste => Some(Key::V),
        _ => None,
    };
    SHORTCUTS
        .iter()
        .find(|(_, _, c)| *c == cmd)
        .map(|(m, k, _)| (*m, *k))
        .or(clipboard.map(|k| (Modifiers::COMMAND, k)))
        .map(|(m, k)| ctx.format_shortcut(&KeyboardShortcut::new(m, k)))
        .unwrap_or_default()
}

/// The crash-recovery folder. Test builds have none, so they never offer
/// or write the user's snapshots.
fn recovery_dir() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        crate::storage_dir().map(|d| d.join("recovery"))
    }
}

/// What to do once unsaved changes are resolved.
#[derive(Clone, Debug)]
enum Pending {
    New,
    Open(Option<PathBuf>),
    Exit,
}

/// The application.
pub struct MdPad {
    ed: Editor,
    markup: MarkupView,
    formatted: FormattedView,
    /// Body font size of the formatted view; markup uses one point less.
    font_size: f32,
    editor: EditorState,
    theme: &'static PadTheme,
    notice: Option<(String, f64)>,
    prompt: Option<Pending>,
    allow_close: bool,
    title: String,
    recent: Vec<PathBuf>,
    about: bool,
    find: FindPanel,
    table: TableDialog,
    boxes: BoxPalette,
    recovery: Recovery,
    /// Unsaved work from crashed sessions, offered one at a time.
    orphans: Vec<Snapshot>,
    /// The system clipboard, for copies with HTML.
    clipboard: sysclip::Writer,
    /// Built-in or system fonts (setting `font`).
    font: FontChoice,
    /// A font change is waiting: egui applies new fonts at the start of
    /// the next frame, and the views lay out their text again after that.
    fonts_pending: bool,
    /// `font.size_factor()`: the system text font gets Inter's x-height.
    font_scale: f32,
}

impl MdPad {
    /// Creates the app, restoring theme and recent files, and opens `path`.
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        let storage = cc.storage;
        let get = |k: &str| storage.and_then(|s| s.get_string(k)).unwrap_or_default();
        let font = FontChoice::from_key(&get("font"));
        crate::fonts::install(&cc.egui_ctx, font);
        let theme = PadTheme::by_name(&get("theme"));
        cc.egui_ctx.set_visuals(theme.visuals());
        let recent = get("recent")
            .lines()
            .filter(|l| !l.is_empty())
            .map(PathBuf::from)
            .collect();
        let mut app = MdPad {
            ed: Editor::new(),
            markup: MarkupView::new(&cc.egui_ctx),
            formatted: FormattedView::new(&cc.egui_ctx),
            font_size: 16.0,
            editor: EditorState::default(),
            theme,
            notice: None,
            prompt: None,
            allow_close: false,
            title: String::new(),
            recent,
            about: false,
            find: FindPanel::default(),
            table: TableDialog::default(),
            boxes: BoxPalette::default(),
            recovery: Recovery::new(recovery_dir()),
            orphans: Vec::new(),
            clipboard: sysclip::Writer::new(get("keep_clipboard") != "false"),
            font,
            fonts_pending: false,
            font_scale: font.size_factor(),
        };
        app.orphans = app.recovery.find_orphans();
        if let Ok(size) = get("font_size").parse::<f32>() {
            app.font_size = size.clamp(9.0, 32.0);
        }
        if let Some(msg) = mdcore::portable::mode().message() {
            app.say(msg);
        }
        if let Some(p) = path {
            match Editor::open_or_new(Some(p)) {
                Ok((ed, is_new)) => {
                    app.ed = ed;
                    if is_new {
                        app.say("New file");
                    } else {
                        app.remember_recent();
                        if app.ed.file_eol == mdcore::editor::FileEol::Mixed {
                            app.say(app.ed.open_message());
                        }
                    }
                }
                Err(e) => app.say(format!("Open failed: {e}")),
            }
        }
        app
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), f64::NAN)); // time stamped on next frame
    }

    fn notify(&mut self, n: &Notice) {
        self.say(n.text());
    }

    fn remember_recent(&mut self) {
        if let Some(p) = &self.ed.path {
            self.recent.retain(|r| r != p);
            self.recent.insert(0, p.clone());
            self.recent.truncate(RECENT_MAX);
        }
    }

    fn exec(&mut self, ctx: &egui::Context, cmd: EditCmd) {
        self.run(ctx, cmd, true);
    }

    /// Puts a copy on the system clipboard: plain text for terminals and
    /// plain editors, plus HTML for rich-text apps.
    fn put_clip(&mut self, ctx: &egui::Context, clip: &Clip) {
        if !self.clipboard.put(clip) {
            ctx.copy_text(clip.plain.clone());
        }
    }

    /// Runs an editor command against the active view; `focus_editor`
    /// gives the keyboard back to the page afterwards.
    fn run(&mut self, ctx: &egui::Context, cmd: EditCmd, focus_editor: bool) -> Option<Notice> {
        let out = match self.ed.view {
            ViewMode::Markup => self.ed.exec(cmd, &mut self.markup),
            ViewMode::Formatted => self.ed.exec(cmd, &mut self.formatted),
        };
        if let Some(clip) = &out.clipboard {
            self.put_clip(ctx, clip);
        }
        if let Some(n) = &out.notice {
            self.notify(n);
        }
        self.editor.follow_caret = true;
        self.editor.want_focus = focus_editor;
        out.notice
    }

    // ------------------------------------------------------------ files

    fn start_dir(&self) -> Option<PathBuf> {
        self.ed
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    fn dialog(&self) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "txt"])
            .add_filter("YAML", &["yaml", "yml"])
            .add_filter("All files", &["*"]);
        if let Some(dir) = self.start_dir() {
            d = d.set_directory(dir);
        }
        d
    }

    /// Linux: rfd shows no dialog when the desktop has no file chooser
    /// portal back end and no zenity (WSL, some minimal desktops). It then
    /// gives no file at once, the same as a cancel. No file that fast, with
    /// no zenity, gets a message: a person cannot cancel in 0.3 seconds.
    fn check_dialog(&mut self, started: Instant, got_file: bool) {
        #[cfg(target_os = "linux")]
        {
            let on_path = |name: &str| {
                std::env::var_os("PATH")
                    .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
            };
            if !got_file && started.elapsed() < Duration::from_millis(300) && !on_path("zenity") {
                self.say("No file dialog on this system: install xdg-desktop-portal-gtk or zenity");
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (started, got_file);
    }

    /// Runs `p` now, or asks first when there are unsaved changes.
    fn guard(&mut self, p: Pending) {
        if self.ed.modified {
            self.prompt = Some(p);
        } else {
            self.proceed(p);
        }
    }

    fn proceed(&mut self, p: Pending) {
        match p {
            Pending::New => {
                self.ed.new_doc();
                self.editor.follow_caret = true;
                self.say("New file");
            }
            Pending::Open(path) => {
                let path = path.or_else(|| {
                    let started = Instant::now();
                    let picked = self.dialog().pick_file();
                    self.check_dialog(started, picked.is_some());
                    picked
                });
                if let Some(path) = path {
                    match self.ed.load(path) {
                        Ok(()) => {
                            self.remember_recent();
                            self.editor.follow_caret = true;
                            self.say(self.ed.open_message());
                        }
                        Err(e) => self.say(format!("Open failed: {e}")),
                    }
                }
            }
            Pending::Exit => {
                // saved or deliberately discarded: nothing to recover
                self.recovery.discard();
                self.allow_close = true;
            }
        }
        self.editor.want_focus = true;
    }

    /// Saves (asking for a name when untitled). True on success.
    fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.ed.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let started = Instant::now();
                let picked = self
                    .dialog()
                    .set_file_name(self.ed.doc_name().replace("Untitled", "untitled.md"))
                    .save_file();
                self.check_dialog(started, picked.is_some());
                picked
            }
        };
        let Some(path) = path else {
            return false;
        };
        match self.ed.save_to(path) {
            Ok(()) => {
                self.remember_recent();
                self.say(format!("Saved {}", self.ed.doc_name()));
                true
            }
            Err(e) => {
                self.say(format!("Save failed: {e}"));
                false
            }
        }
    }

    // ------------------------------------------------------------ commands

    fn command(&mut self, ctx: &egui::Context, cmd: Cmd) {
        match cmd {
            Cmd::New => self.guard(Pending::New),
            Cmd::Open => self.guard(Pending::Open(None)),
            Cmd::Save => {
                self.save(false);
            }
            Cmd::SaveAs => {
                self.save(true);
            }
            Cmd::LineEndings => self.exec(ctx, EditCmd::ToggleLineEndings),
            Cmd::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Cmd::Undo => self.exec(ctx, EditCmd::Undo),
            Cmd::Redo => self.exec(ctx, EditCmd::Redo),
            Cmd::Cut => self.exec(ctx, EditCmd::Cut),
            Cmd::Copy => self.exec(ctx, EditCmd::Copy),
            Cmd::CopyBlock => {
                if self.run(ctx, EditCmd::CopyCodeBlock, true).is_none() {
                    self.say("Code block copied");
                }
            }
            Cmd::Paste => match widget::paste_cmd("menu", None) {
                Some(c) => self.exec(ctx, c),
                None => self.say("Clipboard is empty or unavailable"),
            },
            Cmd::PastePlain => match sysclip::text() {
                Some(t) => self.exec(ctx, EditCmd::PastePlain(t)),
                None => self.say("Clipboard is empty or unavailable"),
            },
            Cmd::SelectAll => self.exec(ctx, EditCmd::SelectAll),
            Cmd::Theme => {
                self.theme = if self.theme.dark { &LIGHT } else { &DARK };
                ctx.set_visuals(self.theme.visuals());
            }
            Cmd::Font => {
                self.font = self.font.other();
                crate::fonts::install(ctx, self.font);
                self.font_scale = self.font.size_factor();
                // the new fonts apply at the start of the next frame: a
                // layout now uses the old ones, so `ui` resets the views then
                self.fonts_pending = true;
                ctx.request_repaint();
                self.say(format!("Font: {}", self.font.faces()));
            }
            Cmd::KeepClipboard => self.clipboard.keep = !self.clipboard.keep,
            Cmd::ToggleView => self.exec(ctx, EditCmd::ToggleView),
            Cmd::ZoomIn => self.font_size = (self.font_size + 1.0).min(32.0),
            Cmd::ZoomOut => self.font_size = (self.font_size - 1.0).max(9.0),
            Cmd::Inline(style) => self.exec(ctx, EditCmd::Inline(style)),
            Cmd::Heading(level) => self.exec(ctx, EditCmd::Heading(level)),
            Cmd::Rule => self.exec(ctx, EditCmd::InsertRule),
            Cmd::Link => self.exec(ctx, EditCmd::InsertLink),
            Cmd::CodeBlock => self.exec(ctx, EditCmd::InsertCodeBlock),
            Cmd::Tree => self.exec(ctx, EditCmd::InsertTree),
            Cmd::SelectionToTree => self.exec(ctx, EditCmd::SelectionToTree),
            Cmd::InsertTable => {
                let res = match self.ed.view {
                    ViewMode::Markup => self.ed.check_editable(&mut self.markup),
                    ViewMode::Formatted => self.ed.check_editable(&mut self.formatted),
                };
                match res {
                    Ok(()) => self.table.open = true,
                    Err(n) => self.notify(&n),
                }
            }
            Cmd::BoxChars => self.boxes.open = !self.boxes.open,
            Cmd::Find | Cmd::Replace => {
                let seed = self.ed.find_seed();
                self.find.show_with(cmd == Cmd::Replace, seed);
                self.editor.want_focus = false;
            }
            Cmd::FindNext => {
                if self.run(ctx, EditCmd::FindNext, !self.find.open) == Some(Notice::NoSearch) {
                    self.notice = None;
                    let seed = self.ed.find_seed();
                    self.find.show_with(false, seed);
                }
            }
            Cmd::About => self.about = true,
        }
    }

    // ------------------------------------------------------------ chrome

    fn item(&mut self, ui: &mut Ui, label: &str, cmd: Cmd) {
        let ctx = ui.ctx().clone();
        let button = egui::Button::new(label).shortcut_text(shortcut_text(&ctx, cmd));
        if ui.add(button).clicked() {
            self.command(&ctx, cmd);
            ui.close();
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                self.item(ui, "New", Cmd::New);
                self.item(ui, "Open…", Cmd::Open);
                let recent = self.recent.clone();
                ui.add_enabled_ui(!recent.is_empty(), |ui| {
                    ui.menu_button("Open Recent", |ui| {
                        for p in recent {
                            if ui.button(p.display().to_string()).clicked() {
                                self.guard(Pending::Open(Some(p)));
                                ui.close();
                            }
                        }
                    });
                });
                ui.separator();
                self.item(ui, "Save", Cmd::Save);
                self.item(ui, "Save As…", Cmd::SaveAs);
                ui.separator();
                self.item(ui, "Rotate Line Endings", Cmd::LineEndings);
                ui.separator();
                self.item(ui, "Exit", Cmd::Exit);
            });
            ui.menu_button("Edit", |ui| {
                self.item(ui, "Undo", Cmd::Undo);
                self.item(ui, "Redo", Cmd::Redo);
                ui.separator();
                self.item(ui, "Cut", Cmd::Cut);
                self.item(ui, "Copy", Cmd::Copy);
                self.item(ui, "Copy Code Block", Cmd::CopyBlock);
                self.item(ui, "Paste", Cmd::Paste);
                self.item(ui, "Paste as Plain Text", Cmd::PastePlain);
                // Windows and macOS keep the copy themselves
                if cfg!(target_os = "linux") {
                    let on = if self.clipboard.keep { "On" } else { "Off" };
                    let label = format!("Keep Copy After Exit: {on}");
                    self.item(ui, &label, Cmd::KeepClipboard);
                }
                ui.separator();
                self.item(ui, "Select All", Cmd::SelectAll);
                ui.separator();
                self.item(ui, "Find…", Cmd::Find);
                self.item(ui, "Replace…", Cmd::Replace);
                self.item(ui, "Find Next", Cmd::FindNext);
            });
            ui.menu_button("View", |ui| {
                let label = match self.ed.view {
                    ViewMode::Markup => "Formatted View",
                    ViewMode::Formatted => "Markup View",
                };
                self.item(ui, label, Cmd::ToggleView);
                ui.separator();
                let label = format!("Theme: {}", self.theme.name);
                self.item(ui, &label, Cmd::Theme);
                let label = format!("Cycle Font (now {})", self.font.faces());
                self.item(ui, &label, Cmd::Font);
                self.item(ui, "Zoom In", Cmd::ZoomIn);
                self.item(ui, "Zoom Out", Cmd::ZoomOut);
            });
            ui.menu_button("Insert", |ui| {
                self.item(ui, "Table…", Cmd::InsertTable);
                self.item(ui, "Horizontal Rule", Cmd::Rule);
                self.item(ui, "Link", Cmd::Link);
                self.item(ui, "Code Block", Cmd::CodeBlock);
                ui.separator();
                self.item(ui, "Box Characters…", Cmd::BoxChars);
                self.item(ui, "Directory Tree Example", Cmd::Tree);
                self.item(ui, "Selection to Tree", Cmd::SelectionToTree);
            });
            ui.menu_button("Format", |ui| {
                self.item(ui, "Bold", Cmd::Inline(Inline::Bold));
                self.item(ui, "Italic", Cmd::Inline(Inline::Italic));
                self.item(ui, "Bold + Italic", Cmd::Inline(Inline::BoldItalic));
                self.item(ui, "Strikethrough", Cmd::Inline(Inline::Strike));
                self.item(ui, "Code", Cmd::Inline(Inline::Code));
                ui.separator();
                self.item(ui, "Heading 1", Cmd::Heading(1));
                self.item(ui, "Heading 2", Cmd::Heading(2));
                self.item(ui, "Heading 3", Cmd::Heading(3));
                self.item(ui, "Normal Text", Cmd::Heading(0));
            });
            ui.menu_button("Help", |ui| {
                self.item(ui, "About mdpad", Cmd::About);
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let mut tool = |ui: &mut Ui, text: RichText, tip: &str, cmd: Cmd| {
                if ui.button(text).on_hover_text(tip).clicked() {
                    self.command(&ctx, cmd);
                }
            };
            tool(
                ui,
                RichText::new("B").strong(),
                "Bold",
                Cmd::Inline(Inline::Bold),
            );
            tool(
                ui,
                RichText::new("I").italics(),
                "Italic",
                Cmd::Inline(Inline::Italic),
            );
            tool(
                ui,
                RichText::new("S").strikethrough(),
                "Strikethrough",
                Cmd::Inline(Inline::Strike),
            );
            tool(
                ui,
                RichText::new("</>").monospace(),
                "Code",
                Cmd::Inline(Inline::Code),
            );
            ui.separator();
            tool(ui, RichText::new("H1"), "Heading 1", Cmd::Heading(1));
            tool(ui, RichText::new("H2"), "Heading 2", Cmd::Heading(2));
            tool(ui, RichText::new("H3"), "Heading 3", Cmd::Heading(3));
            tool(ui, RichText::new("¶"), "Normal text", Cmd::Heading(0));
            ui.separator();
            tool(ui, RichText::new("🔗"), "Link", Cmd::Link);
            tool(ui, RichText::new("▦"), "Table", Cmd::InsertTable);
            tool(ui, RichText::new("—"), "Horizontal rule", Cmd::Rule);
            tool(ui, RichText::new("{ }"), "Code block", Cmd::CodeBlock);
            ui.separator();
            tool(
                ui,
                RichText::new("👁"),
                "Formatted / Markup view (Ctrl+W)",
                Cmd::ToggleView,
            );
        });
    }

    fn status_bar(&mut self, ui: &mut Ui, now: f64) {
        ui.horizontal(|ui| {
            let left = match &self.notice {
                Some((text, t)) if now - t < NOTICE_SECS => text.clone(),
                _ => self
                    .ed
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Untitled".into()),
            };
            ui.label(RichText::new(left).color(self.theme.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let buf = &self.ed.buffer;
                let li = buf.line_of(self.ed.cursor);
                let col = buf.line(li)[..self.ed.cursor - buf.line_start(li)]
                    .chars()
                    .count();
                let view = match (self.ed.is_yaml(), self.ed.view) {
                    (true, _) => "YAML",
                    (false, ViewMode::Markup) => "MARKUP",
                    (false, ViewMode::Formatted) => "FORMATTED",
                };
                let eol = format!("{} ♻", self.ed.line_ending_label());
                let tip = format!(
                    "Line endings of the next save: {}. Of the file on disk: {}.\nClick to rotate: LF, CRLF, CR.",
                    self.ed.line_ending_label(),
                    self.ed.file_eol_label()
                );
                let ctx = ui.ctx().clone();
                if ui.small_button(eol).on_hover_text(tip).clicked()
                {
                    self.command(&ctx, Cmd::LineEndings);
                }
                let font = format!("{} ♻", self.font.label());
                let tip = format!(
                    "Font: {}, {}.\nClick to cycle: {}, {}.",
                    self.font.faces(),
                    self.font.name().to_lowercase(),
                    FontChoice::BuiltIn.label(),
                    FontChoice::System.label()
                );
                if ui.small_button(font).on_hover_text(tip).clicked() {
                    self.command(&ctx, Cmd::Font);
                }
                ui.label(RichText::new(view).color(self.theme.muted));
                ui.label(
                    RichText::new(format!("Ln {}, Col {}", li + 1, col + 1))
                        .color(self.theme.muted),
                );
            });
        });
    }

    fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.prompt.clone() else {
            return;
        };
        let name = self.ed.doc_name();
        let mut choice = None;
        Modal::new(egui::Id::unique("mdpad-unsaved")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("Unsaved changes");
            ui.add_space(6.0);
            ui.label(format!("Save the changes to {name}?"));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(0);
                }
                if ui.button("Don't Save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    choice = Some(2);
                }
            });
        });
        match choice {
            Some(0) => {
                if self.save(false) {
                    self.prompt = None;
                    self.proceed(pending.clone());
                    if matches!(pending, Pending::Exit) {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
            Some(1) => {
                self.prompt = None;
                self.proceed(pending.clone());
                if matches!(pending, Pending::Exit) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Some(_) => {
                self.prompt = None;
                self.editor.want_focus = true;
            }
            None => {}
        }
    }

    fn recovery_ui(&mut self, ctx: &egui::Context) {
        let Some(snap) = self.orphans.first().cloned() else {
            return;
        };
        let total = self.orphans.len();
        let mut choice = None;
        Modal::new(egui::Id::unique("mdpad-recovery")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading("Recover unsaved work?");
            ui.add_space(6.0);
            ui.label(format!(
                "mdpad closed unexpectedly. Unsaved changes to {} from {} were kept.",
                snap.name(),
                snap.age()
            ));
            if let Some(p) = &snap.path {
                ui.label(
                    RichText::new(p.display().to_string())
                        .small()
                        .color(self.theme.muted),
                );
            }
            if total > 1 {
                ui.label(RichText::new(format!("1 of {total}")).small());
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Restore").clicked() {
                    choice = Some(true);
                }
                if ui.button("Discard").clicked() {
                    choice = Some(false);
                }
            });
        });
        match choice {
            Some(true) => {
                let view = self.ed.view;
                self.ed = Editor::from_recovered(&snap.text, snap.path.clone(), snap.eol);
                if !self.ed.is_yaml() {
                    self.ed.view = view;
                }
                self.recovery.remove(&snap);
                self.orphans.remove(0);
                self.editor.follow_caret = true;
                self.editor.want_focus = true;
                self.say(format!("Recovered {} — save to keep it", snap.name()));
            }
            Some(false) => {
                self.recovery.remove(&snap);
                self.orphans.remove(0);
                self.editor.want_focus = true;
            }
            None => {}
        }
    }

    fn about_ui(&mut self, ctx: &egui::Context) {
        if !self.about {
            return;
        }
        let r = Modal::new(egui::Id::unique("mdpad-about")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(concat!("mdpad ", env!("CARGO_PKG_VERSION")));
            ui.label("A light, fast WYSIWYG Markdown editor.");
            ui.label("Sibling of mdperfect; same editing core.");
            ui.add_space(8.0);
            ui.button("OK").clicked()
        });
        if r.inner || r.should_close() {
            self.about = false;
        }
    }
}

impl eframe::App for MdPad {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        sysclip::clipboard_keys(&mut raw.events);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        crate::fonts::trace_coverage(&ctx);
        if self.fonts_pending {
            // the fonts of the last frame's change are in use now
            self.fonts_pending = false;
            self.markup.reset_layout();
            self.formatted.reset_layout();
        }
        if let Some((_, t)) = &mut self.notice
            && t.is_nan()
        {
            *t = now;
            ctx.request_repaint_after(Duration::from_secs_f64(NOTICE_SECS));
        }

        // crash-recovery snapshot of unsaved work
        if let Some(wait) = self.recovery.tick(&self.ed, now) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }

        // window close with unsaved changes
        if ctx.input(|i| i.viewport().close_requested()) && self.ed.modified && !self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.prompt = Some(Pending::Exit);
        }

        // files dropped on the window
        if let Some(path) =
            ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()))
        {
            self.guard(Pending::Open(Some(path)));
        }

        // files from Finder: Open With, a double-click, the Dock icon
        #[cfg(target_os = "macos")]
        if self.prompt.is_none()
            && let Some(path) = crate::macos::take_opened()
        {
            self.guard(Pending::Open(Some(path)));
        }

        // global shortcuts (taken before the editor sees the keys)
        if self.prompt.is_none() && !self.about && !self.table.open && self.orphans.is_empty() {
            // a focused text field (the Find box) keeps its own edit keys
            let other_field = ctx.memory(|m| {
                m.focused()
                    .is_some_and(|id| id != egui::Id::unique(crate::widget::EDITOR_ID))
            });
            for (m, k, cmd) in SHORTCUTS {
                if other_field && matches!(cmd, Cmd::Undo | Cmd::Redo | Cmd::SelectAll) {
                    continue;
                }
                if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(*m, *k))) {
                    self.command(&ctx, *cmd);
                }
            }
        }

        Panel::top("mdpad-menu").show(ui, |ui| self.menu_bar(ui));
        Panel::top("mdpad-toolbar")
            .frame(Frame::side_top_panel(&ctx.global_style()).inner_margin(Margin::symmetric(8, 4)))
            .show(ui, |ui| self.toolbar(ui));
        Panel::bottom("mdpad-status").show(ui, |ui| self.status_bar(ui, now));
        CentralPanel::default()
            .frame(Frame::NONE.fill(self.theme.desk))
            .show(ui, |ui| {
                let modal_open = self.prompt.is_some()
                    || self.about
                    || self.table.open
                    || !self.orphans.is_empty();
                if modal_open {
                    self.editor.want_focus = false;
                }
                let (view, size): (&mut dyn PageView, f32) = match self.ed.view {
                    ViewMode::Markup => (&mut self.markup, self.font_size - 1.0),
                    ViewMode::Formatted => (&mut self.formatted, self.font_size),
                };
                // to half points: the glyphs stay sharp
                let size = (size * self.font_scale * 2.0).round() / 2.0;
                let out = widget::show(ui, &mut self.ed, view, self.theme, size, &mut self.editor);
                for n in &out.notices {
                    self.notify(n);
                }
                for clip in &out.clips {
                    self.put_clip(ui.ctx(), clip);
                }
                if out.copied_block {
                    self.say("Code block copied");
                }
            });

        self.recovery_ui(&ctx);
        self.prompt_ui(&ctx);
        self.about_ui(&ctx);
        // find panel keeps the keyboard so Enter can repeat the search
        if let Some(cmd) = self.find.ui(&ctx) {
            self.run(&ctx, cmd, false);
        }
        if let Some(cmd) = self.table.ui(&ctx) {
            self.exec(&ctx, cmd);
        }
        if let Some(cmd) = self.boxes.ui(&ctx) {
            self.exec(&ctx, cmd);
        }

        let title = format!(
            "{}{} — mdpad",
            if self.ed.modified { "● " } else { "" },
            self.ed.doc_name()
        );
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("theme", self.theme.name.to_string());
        storage.set_string("font_size", self.font_size.to_string());
        storage.set_string("keep_clipboard", self.clipboard.keep.to_string());
        storage.set_string("font", self.font.key().to_string());
        let recent: Vec<String> = self
            .recent
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        storage.set_string("recent", recent.join("\n"));
    }
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod ui_tests;
