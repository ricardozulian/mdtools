//! The editor widget: page layout, input (keys, text, IME, clipboard,
//! mouse), virtual scrolling, selection and caret painting.

use std::ops::Range;

use eframe::egui::{
    self, CornerRadius, Event, EventFilter, Id, ImeEvent, Key, Modifiers, Rect, ScrollArea, Sense,
    Stroke, Ui, Vec2, pos2, vec2,
};
use mdcore::editor::{EditCmd, Editor, Motion, Notice};
use unicode_segmentation::UnicodeSegmentation;

use crate::markup::MarkupView;
use crate::theme::PadTheme;

/// Page geometry in points.
const PAGE_MAX_WIDTH: f32 = 860.0;
const PAGE_MARGIN_X: f32 = 48.0;
const PAGE_MARGIN_Y: f32 = 36.0;
const DESK_GUTTER: f32 = 24.0;
const CARET_BLINK: f64 = 0.53;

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
        Key::Delete => Some(EditCmd::Delete),
        Key::Escape => Some(EditCmd::ClearSelection),
        _ => None,
    }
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
    view: &mut MarkupView,
    theme: &PadTheme,
    state: &mut EditorState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let id = Id::unique("mdpad-editor");
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);

    // ---------------------------------------------------- page geometry
    let avail = ui.available_rect_before_wrap();
    let page_w = (avail.width() - 2.0 * DESK_GUTTER).clamp(320.0, PAGE_MAX_WIDTH);
    let text_w = page_w - 2.0 * PAGE_MARGIN_X;
    view.configure(text_w, theme, ed.is_yaml(), view.font_size);
    view.refresh(&ed.buffer);
    let row_h = view.row_height();
    view.page_rows = ((avail.height() - 2.0 * PAGE_MARGIN_Y) / row_h).max(1.0) as usize;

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
                } => key_cmd(key, modifiers),
                Event::Text(t) if !t.chars().any(char::is_control) => Some(EditCmd::Insert(t)),
                Event::Paste(t) => Some(EditCmd::Paste(t)),
                Event::Copy => Some(EditCmd::Copy),
                Event::Cut => Some(EditCmd::Cut),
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
                let res = ed.exec(cmd, view);
                if let Some(text) = res.clipboard {
                    ctx.copy_text(text);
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
    view.refresh(&ed.buffer);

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
                pos2(
                    page_x + page_w,
                    origin.y + viewport.max.y.max(total),
                ),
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

            // ------------------------------------------------ visible lines
            let n = view.line_count();
            let first = view.line_at_y((viewport.min.y - PAGE_MARGIN_Y).max(0.0));
            let sel = ed.sel_range();
            let mut li = first;
            while li < n {
                let top = view.line_top(li);
                if top + PAGE_MARGIN_Y > viewport.max.y {
                    break;
                }
                let galley = view.galley(&ed.buffer, li);
                let line_origin = to_screen(vec2(0.0, top));
                if let Some(s) = &sel {
                    for r in view.selection_rects(&ed.buffer, li, s) {
                        ui.painter().rect_filled(
                            r.translate(line_origin.to_vec2()),
                            CornerRadius::ZERO,
                            theme.selection,
                        );
                    }
                }
                ui.painter().galley(line_origin, galley, theme.text);
                li += 1;
            }

            // ------------------------------------------------ caret, IME, follow
            let caret = view.caret_rect(&ed.buffer, ed.cursor);
            let caret_screen = Rect::from_min_size(
                to_screen(caret.min.to_vec2()),
                vec2(2.0, caret.height()),
            );
            if follow {
                ui.scroll_to_rect(caret_screen.expand2(vec2(0.0, row_h)), None);
            }
            if focused {
                if let Some(pre) = &state.preedit {
                    let g = ctx.fonts_mut(|f| {
                        f.layout_no_wrap(
                            pre.clone(),
                            egui::FontId::monospace(view.font_size),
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
