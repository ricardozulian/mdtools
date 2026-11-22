//! Non-editor windows: the Find/Replace panel, the Insert Table dialog and
//! the box-drawing character palette. Each returns the editor command to
//! run; the app executes it against the active view.

use eframe::egui::{
    self, Align2, Context, DragValue, Key, Modal, RichText, TextEdit, Window, vec2,
};
use mdcore::editor::{BOX_PALETTE, EditCmd};

/// Find/Replace panel state.
#[derive(Default)]
pub struct FindPanel {
    /// Panel visible.
    pub open: bool,
    /// Show the replace row.
    pub replace: bool,
    query: String,
    replacement: String,
    match_case: bool,
    focus_query: bool,
}

impl FindPanel {
    /// Opens the panel seeded with `(query, match_case, replacement)`.
    pub fn show_with(&mut self, replace: bool, seed: (String, bool, String)) {
        self.open = true;
        self.replace = replace;
        if !seed.0.is_empty() {
            self.query = seed.0;
        }
        self.match_case = seed.1;
        self.replacement = seed.2;
        self.focus_query = true;
    }

    /// The Find command for the current query (None when empty).
    pub fn find_cmd(&self) -> Option<EditCmd> {
        (!self.query.is_empty()).then(|| EditCmd::Find {
            query: self.query.clone(),
            match_case: self.match_case,
        })
    }

    /// Draws the panel; returns a command to run, if any.
    pub fn ui(&mut self, ctx: &Context) -> Option<EditCmd> {
        if !self.open {
            return None;
        }
        let mut cmd = None;
        let mut open = self.open;
        Window::new(if self.replace { "Replace" } else { "Find" })
            .id(egui::Id::unique("mdpad-find"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_TOP, vec2(-24.0, 72.0))
            .show(ctx, |ui| {
                egui::Grid::new("find-grid")
                    .num_columns(2)
                    .spacing(vec2(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.label("Find");
                        let q = ui.add(
                            TextEdit::singleline(&mut self.query)
                                .desired_width(220.0)
                                .hint_text("text to find"),
                        );
                        if self.focus_query {
                            q.request_focus();
                            self.focus_query = false;
                        }
                        if q.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            cmd = self.find_cmd();
                            q.request_focus();
                        }
                        ui.end_row();
                        if self.replace {
                            ui.label("Replace");
                            let r = ui.add(
                                TextEdit::singleline(&mut self.replacement)
                                    .desired_width(220.0)
                                    .hint_text("replacement"),
                            );
                            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                cmd = self.replace_one();
                                r.request_focus();
                            }
                            ui.end_row();
                        }
                    });
                ui.checkbox(&mut self.match_case, "Match case");
                ui.horizontal(|ui| {
                    if ui.button("Find Next").clicked() {
                        cmd = self.find_cmd();
                    }
                    if self.replace {
                        if ui.button("Replace").clicked() {
                            cmd = self.replace_one();
                        }
                        if ui.button("Replace All").clicked() && !self.query.is_empty() {
                            cmd = Some(EditCmd::ReplaceAll {
                                query: self.query.clone(),
                                replacement: self.replacement.clone(),
                                match_case: self.match_case,
                            });
                        }
                    }
                });
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.open = false;
                }
            });
        self.open &= open;
        cmd
    }

    fn replace_one(&self) -> Option<EditCmd> {
        (!self.query.is_empty()).then(|| EditCmd::ReplaceOne {
            query: self.query.clone(),
            replacement: self.replacement.clone(),
            match_case: self.match_case,
        })
    }
}

/// Insert Table dialog state.
pub struct TableDialog {
    /// Dialog visible.
    pub open: bool,
    cols: usize,
    rows: usize,
}

impl Default for TableDialog {
    fn default() -> Self {
        TableDialog {
            open: false,
            cols: 3,
            rows: 2,
        }
    }
}

impl TableDialog {
    /// Draws the dialog; returns the insert command on OK.
    pub fn ui(&mut self, ctx: &Context) -> Option<EditCmd> {
        if !self.open {
            return None;
        }
        let mut cmd = None;
        let r = Modal::new(egui::Id::unique("mdpad-table")).show(ctx, |ui| {
            ui.set_width(260.0);
            ui.heading("Insert Table");
            ui.add_space(8.0);
            egui::Grid::new("table-grid").num_columns(2).show(ui, |ui| {
                ui.label("Columns");
                ui.add(DragValue::new(&mut self.cols).range(1..=12));
                ui.end_row();
                ui.label("Rows");
                ui.add(DragValue::new(&mut self.rows).range(1..=99));
                ui.end_row();
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Insert").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    cmd = Some(EditCmd::InsertTable {
                        cols: self.cols,
                        rows: self.rows,
                    });
                }
                if ui.button("Cancel").clicked() {
                    self.open = false;
                }
            });
        });
        if cmd.is_some() || r.should_close() {
            self.open = false;
        }
        cmd
    }
}

/// Box-drawing palette state.
#[derive(Default)]
pub struct BoxPalette {
    /// Palette visible.
    pub open: bool,
}

impl BoxPalette {
    /// Draws the palette; a click inserts that character at the caret.
    pub fn ui(&mut self, ctx: &Context) -> Option<EditCmd> {
        if !self.open {
            return None;
        }
        let mut cmd = None;
        let mut open = self.open;
        Window::new("Box Characters")
            .id(egui::Id::unique("mdpad-box"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -48.0))
            .show(ctx, |ui| {
                for row in BOX_PALETTE {
                    ui.horizontal(|ui| {
                        for ch in *row {
                            let b = egui::Button::new(RichText::new(*ch).monospace().size(18.0))
                                .min_size(vec2(28.0, 28.0));
                            if ui.add(b).clicked() {
                                cmd = Some(EditCmd::InsertGlyph((*ch).to_string()));
                            }
                        }
                    });
                }
                ui.label(RichText::new("Click to insert at the caret").small());
            });
        self.open = open;
        cmd
    }
}
