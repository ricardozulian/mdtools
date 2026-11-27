//! The editor widget: page layout, input (keys, text, IME, clipboard,
//! mouse), virtual scrolling, selection and caret painting.

use std::ops::Range;

use eframe::egui::{
    self, CornerRadius, Event, EventFilter, Id, ImeEvent, Key, Modifiers, Rect, ScrollArea, Sense,
    Stroke, Ui, Vec2, pos2, vec2,
};
use mdcore::editor::{Clip, EditCmd, Editor, Motion, Notice, ViewMode};
use mdcore::md::parse::BlockKind;
use unicode_segmentation::UnicodeSegmentation;

use crate::page::PageView;
use crate::sysclip;
use crate::theme::PadTheme;

/// Page geometry in points.
const PAGE_MAX_WIDTH: f32 = 860.0;
const PAGE_MARGIN_X: f32 = 48.0;
const PAGE_MARGIN_Y: f32 = 36.0;
const DESK_GUTTER: f32 = 24.0;
const CARET_BLINK: f64 = 0.53;
/// Id source of the editor widget (for focus checks elsewhere).
pub const EDITOR_ID: &str = "mdpad-editor";

/// Widget state that lives across frames.
pub struct EditorState {
    /// IME composition text not yet committed.
    preedit: Option<String>,
    /// Scroll the caret into view on the next frame.
    pub follow_caret: bool,
    /// Time of the last caret movement or edit (restarts the blink).
    last_activity: f64,
    /// Request keyboard focus on the next frame.
    pub want_focus: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState {
            preedit: None,
            follow_caret: true,
            last_activity: 0.0,
            want_focus: true,
        }
    }
}

/// What the widget produced this frame.
#[derive(Default)]
pub struct WidgetOutput {
    /// Notices from editor commands, for the status bar.
    pub notices: Vec<Notice>,
    /// Copies for the system clipboard (the app owns the clipboard).
    pub clips: Vec<Clip>,
    /// True when the code-block Copy button made a copy.
    pub copied_block: bool,
    /// True when the buffer changed.
    pub edited: bool,
}

fn key_cmd(key: Key, m: Modifiers) -> Option<EditCmd> {
    // word moves: Ctrl on Windows/Linux, Alt (Option) on macOS
    let word = m.command || m.alt;
    let mv = |motion: Motion| {
        Some(EditCmd::Move {
            motion,
            select: m.shift,
        })
    };
    match key {
        Key::ArrowLeft if word => mv(Motion::WordLeft),
        Key::ArrowRight if word => mv(Motion::WordRight),
        Key::ArrowLeft => mv(Motion::Left),
        Key::ArrowRight => mv(Motion::Right),
        Key::ArrowUp if m.command => mv(Motion::DocHome),
        Key::ArrowDown if m.command => mv(Motion::DocEnd),
        Key::ArrowUp => mv(Motion::Up),
        Key::ArrowDown => mv(Motion::Down),
        Key::Home if m.command => mv(Motion::DocHome),
        Key::End if m.command => mv(Motion::DocEnd),
        Key::Home => mv(Motion::Home),
        Key::End => mv(Motion::End),
        Key::PageUp => mv(Motion::PageUp),
        Key::PageDown => mv(Motion::PageDown),
        Key::Enter if !m.command && !m.alt => Some(EditCmd::Enter),
        Key::Tab if !m.command && !m.alt && !m.shift => Some(EditCmd::Tab),
        Key::Backspace => Some(EditCmd::Backspace),
        // classic clipboard keys (egui maps them on Windows only); Omarchy
        // sends Super+C as Ctrl+Insert. Shift+Insert is in `clipboard_key`.
        Key::Insert if m.ctrl && !m.shift => Some(EditCmd::Copy),
        Key::Delete if m.shift && !m.ctrl => Some(EditCmd::Cut),
        Key::Delete => Some(EditCmd::Delete),
        Key::Escape => Some(EditCmd::ClearSelection),
        _ => None,
    }
}

/// True for Shift+Insert, the classic paste key (Omarchy sends Super+V as
/// Shift+Insert; egui turns it into a paste on Windows only).
fn is_paste_key(key: Key, m: Modifiers) -> bool {
    key == Key::Insert && m.shift && !m.ctrl
}

/// The paste command for the clipboard: its text and, when present, its
/// HTML (it comes in as Markdown when it has structure). All pastes read
/// the clipboard here, also a key paste that egui read already (`egui`):
/// on Wayland, egui's text can differ from the text of the clipboard
/// that mdpad writes. `source` names the key or menu for the trace.
pub fn paste_cmd(source: &str, egui: Option<String>) -> Option<EditCmd> {
    let own = sysclip::text();
    let html = sysclip::html();
    sysclip::trace(|| {
        format!(
            "paste from {source}: text {}, egui text {}, html {}, html as Markdown: {}",
            sysclip::preview(own.as_deref()),
            sysclip::preview(egui.as_deref()),
            sysclip::preview(html.as_deref()),
            html.as_deref()
                .and_then(mdcore::md::html::html_to_markdown)
                .as_deref()
                .map_or("none".into(), |m| sysclip::preview(Some(m))),
        )
    });
    let text = own.or(egui)?;
    Some(match html {
        Some(html) => EditCmd::PasteHtml { text, html },
        None => EditCmd::Paste(text),
    })
}

/// Word bounds around `offset` inside its line (double-click).
fn word_at(ed: &Editor, offset: usize) -> Range<usize> {
    let buf = &ed.buffer;
    let li = buf.line_of(offset);
    let start = buf.line_start(li);
    let line = buf.line(li);
    let rel = offset - start;
    for (i, w) in line.split_word_bound_indices() {
        if rel >= i && rel < i + w.len() || (rel == line.len() && i + w.len() == rel) {
            return start + i..start + i + w.len();
        }
    }
    offset..offset
}

/// Shows the editor page and handles its input. Returns notices to show.
pub fn show(
    ui: &mut Ui,
    ed: &mut Editor,
    view: &mut dyn PageView,
    theme: &PadTheme,
    font_size: f32,
    state: &mut EditorState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let id = Id::unique(EDITOR_ID);
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);

    // ---------------------------------------------------- page geometry
    let avail = ui.available_rect_before_wrap();
    let page_w = (avail.width() - 2.0 * DESK_GUTTER).clamp(320.0, PAGE_MAX_WIDTH);
    let text_w = page_w - 2.0 * PAGE_MARGIN_X;
    view.configure(text_w, theme, ed.is_yaml(), font_size);
    // the view keeps a weak handle; dropping `doc` lets the edits below
    // update the block list in place instead of copying it
    let doc = ed.doc();
    view.refresh(&ed.buffer, &doc);
    drop(doc);
    let row_h = view.row_height();
    view.set_page_rows(((avail.height() - 2.0 * PAGE_MARGIN_Y) / row_h).max(1.0) as usize);

    // ---------------------------------------------------- keyboard and text input
    let focused = ctx.memory(|m| m.has_focus(id));
    if focused {
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: false,
                },
            )
        });
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            let cmd = match ev {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if is_paste_key(key, modifiers) => paste_cmd("Shift+Insert", None),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if matches!(key, Key::C | Key::V | Key::X | Key::Insert | Key::Delete)
                        && (modifiers.ctrl || modifiers.shift)
                    {
                        sysclip::trace(|| format!("key {key:?} {modifiers:?}"));
                    }
                    key_cmd(key, modifiers)
                }
                Event::Text(t) if !t.chars().any(char::is_control) => Some(EditCmd::Insert(t)),
                Event::Paste(t) => paste_cmd("egui paste key", Some(t)),
                Event::Copy => {
                    sysclip::trace(|| "egui copy key".into());
                    Some(EditCmd::Copy)
                }
                Event::Cut => {
                    sysclip::trace(|| "egui cut key".into());
                    Some(EditCmd::Cut)
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    state.preedit = (!text.is_empty()).then_some(text);
                    None
                }
                Event::Ime(ImeEvent::Commit(t)) => {
                    state.preedit = None;
                    (!t.is_empty()).then_some(EditCmd::Insert(t))
                }
                _ => None,
            };
            if let Some(cmd) = cmd {
                let res = ed.exec(cmd, &mut *view);
                if let Some(clip) = res.clipboard {
                    out.clips.push(clip);
                }
                if let Some(n) = res.notice {
                    out.notices.push(n);
                }
                out.edited |= res.edited;
                state.follow_caret = true;
                state.last_activity = now;
            }
        }
    }
    let doc = ed.doc();
    view.refresh(&ed.buffer, &doc);
    drop(doc);

    // ---------------------------------------------------- scroll area with the page
    let follow = std::mem::take(&mut state.follow_caret);
    ScrollArea::vertical()
        .id_salt("mdpad-scroll")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let total = view.total_height() + 2.0 * PAGE_MARGIN_Y;
            let full_w = ui.available_width();
            ui.set_min_size(vec2(full_w, total.max(viewport.height())));
            let origin = ui.max_rect().min; // content (0,0) on screen
            let page_x = origin.x + ((full_w - page_w) / 2.0).max(0.0);
            let text_origin = pos2(page_x + PAGE_MARGIN_X, origin.y + PAGE_MARGIN_Y);
            let to_screen = |p: Vec2| text_origin + p;

            // page background over the visible part
            let page_rect = Rect::from_min_max(
                pos2(page_x, origin.y + viewport.min.y),
                pos2(page_x + page_w, origin.y + viewport.max.y.max(total)),
            );
            ui.painter()
                .rect_filled(page_rect, CornerRadius::ZERO, theme.page);

            // ------------------------------------------------ mouse
            let response = ui.interact(page_rect, id, Sense::click_and_drag());
            if state.want_focus || response.clicked() || response.drag_started() {
                ctx.memory_mut(|m| m.request_focus(id));
                state.want_focus = false;
            }
            if let Some(p) = response.interact_pointer_pos() {
                let local = p - text_origin;
                let off = view.offset_at_point(&ed.buffer, local);
                let shift = ctx.input(|i| i.modifiers.shift);
                if response.triple_clicked() {
                    let li = ed.buffer.line_of(off);
                    let r = ed.buffer.line_range(li);
                    ed.click(r.start, false);
                    ed.drag_to(r.end);
                } else if response.double_clicked() {
                    let w = word_at(ed, off);
                    ed.click(w.start, false);
                    ed.drag_to(w.end);
                } else if response.drag_started() || response.clicked() {
                    ed.click(off, shift);
                } else if response.dragged() {
                    ed.drag_to(off);
                    // auto-scroll when dragging past the edges
                    let y = p.y;
                    let visible = ui.clip_rect();
                    if y < visible.min.y || y > visible.max.y {
                        ui.scroll_to_rect(Rect::from_center_size(p, vec2(1.0, row_h)), None);
                    }
                }
                state.last_activity = now;
            }

            // ------------------------------------------------ visible items
            let n = view.item_count();
            let first = view.item_at_y((viewport.min.y - PAGE_MARGIN_Y).max(0.0));
            let sel = ed.sel_range();
            let painter = ui.painter().clone();
            let mut i = first;
            while i < n {
                if view.item_top(i) + PAGE_MARGIN_Y > viewport.max.y {
                    break;
                }
                view.paint_item(&ed.buffer, i, &painter, text_origin, sel.as_ref());
                i += 1;
            }

            // ------------------------------------------------ Copy button on code blocks
            if ed.view == ViewMode::Formatted
                && let Some(p) = ctx.pointer_hover_pos()
                && page_rect.contains(p)
            {
                let off = view.offset_at_point(&ed.buffer, p - text_origin);
                let blocks = ed.blocks();
                let hovered = blocks.iter().find(|b| {
                    b.kind == BlockKind::CodeBlock && b.range.start <= off && off <= b.range.end
                });
                if let Some(b) = hovered {
                    let content = b.spans.first().map_or(b.range.start, |s| s.range.start);
                    let top = view.caret_rect(&ed.buffer, content).min.y;
                    let size = vec2(52.0, row_h.min(22.0));
                    let rect = Rect::from_min_size(to_screen(vec2(text_w - size.x, top)), size);
                    let button = egui::Button::new(egui::RichText::new("Copy").small());
                    if ui
                        .put(rect, button)
                        .on_hover_text("Copy the code without fences (Ctrl+E)")
                        .clicked()
                    {
                        // copy that block; the caret and selection stay
                        let (cursor, anchor) = (ed.cursor, ed.anchor);
                        ed.cursor = content;
                        ed.anchor = None;
                        let res = ed.exec(EditCmd::CopyCodeBlock, &mut *view);
                        ed.cursor = cursor;
                        ed.anchor = anchor;
                        if let Some(clip) = res.clipboard {
                            out.clips.push(clip);
                            out.copied_block = true;
                        }
                    }
                }
            }

            // ------------------------------------------------ caret, IME, follow
            let caret = view.caret_rect(&ed.buffer, ed.cursor);
            let caret_screen =
                Rect::from_min_size(to_screen(caret.min.to_vec2()), vec2(2.0, caret.height()));
            if follow {
                ui.scroll_to_rect(caret_screen.expand2(vec2(0.0, row_h)), None);
            }
            if focused {
                if let Some(pre) = &state.preedit {
                    let g = ctx.fonts_mut(|f| {
                        f.layout_no_wrap(
                            pre.clone(),
                            egui::FontId::proportional(font_size),
                            theme.text,
                        )
                    });
                    let r = Rect::from_min_size(caret_screen.min, g.size());
                    ui.painter().rect_filled(r, CornerRadius::ZERO, theme.page);
                    ui.painter().galley(caret_screen.min, g, theme.text);
                    ui.painter().line_segment(
                        [r.left_bottom(), r.right_bottom()],
                        Stroke::new(1.0, theme.text),
                    );
                }
                let window_focused = ctx.input(|i| i.focused);
                let phase = (now - state.last_activity) % (2.0 * CARET_BLINK);
                if !window_focused || phase < CARET_BLINK {
                    ui.painter()
                        .rect_filled(caret_screen, CornerRadius::ZERO, theme.caret);
                }
                if window_focused {
                    let wait = CARET_BLINK - (phase % CARET_BLINK);
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                }
                ctx.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        purpose: Default::default(),
                        rect: page_rect,
                        cursor_rect: caret_screen,
                        should_interrupt_composition: false,
                    })
                });
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers::CTRL;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    #[test]
    fn classic_clipboard_keys() {
        assert_eq!(key_cmd(Key::Insert, CTRL), Some(EditCmd::Copy));
        assert_eq!(key_cmd(Key::Delete, SHIFT), Some(EditCmd::Cut));
        assert!(is_paste_key(Key::Insert, SHIFT));
    }

    #[test]
    fn other_insert_and_delete_keys_keep_their_meaning() {
        assert_eq!(key_cmd(Key::Delete, Modifiers::NONE), Some(EditCmd::Delete));
        assert_eq!(key_cmd(Key::Delete, CTRL), Some(EditCmd::Delete));
        assert_eq!(key_cmd(Key::Insert, Modifiers::NONE), None);
        assert_eq!(key_cmd(Key::Insert, CTRL.plus(SHIFT)), None);
        assert!(!is_paste_key(Key::Insert, CTRL.plus(SHIFT)));
        assert!(!is_paste_key(Key::Delete, SHIFT));
    }
}
