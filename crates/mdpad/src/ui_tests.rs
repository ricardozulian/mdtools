//! UI tests: the real mdpad window, run by egui_kittest without a screen.
//! The keys, clicks and pastes go through egui as in the app; the
//! clipboard is the test clipboard in `sysclip::fake`.

use eframe::egui::{self, Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use mdcore::editor::{Editor, ViewMode};

use super::MdPad;
use crate::sysclip::fake;

/// Ctrl as egui-winit reports it on Windows and Linux.
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};
const SHIFT: Modifiers = Modifiers::SHIFT;

/// mdpad with `text` in the editor, after its first frames.
fn mdpad(text: &str) -> Harness<'static, MdPad> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 760.0))
        .build_eframe(|cc| MdPad::new(cc, None));
    h.state_mut().ed = Editor::from_text(text);
    frames(&mut h);
    h
}

/// Runs enough frames for an input to take effect.
fn frames(h: &mut Harness<'static, MdPad>) {
    h.run_steps(3);
}

fn press(h: &mut Harness<'static, MdPad>, m: Modifiers, key: Key) {
    h.key_press_modifiers(m, key);
    frames(h);
}

/// A key press as the app gets it: through `sysclip::clipboard_keys`,
/// which eframe calls before each frame (kittest does not).
fn press_app(h: &mut Harness<'static, MdPad>, m: Modifiers, key: Key) -> Vec<Event> {
    let mut events = vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: m,
    }];
    crate::sysclip::clipboard_keys(&mut events);
    for e in &events {
        h.event(e.clone());
    }
    frames(h);
    events
}

fn type_text(h: &mut Harness<'static, MdPad>, text: &str) {
    h.event(Event::Text(text.to_string()));
    frames(h);
}

fn click(h: &mut Harness<'static, MdPad>, label: &str) {
    h.get_by_label(label).click();
    frames(h);
}

/// Switches to the formatted (WYSIWYG) view; `Editor::from_text` starts
/// in Markup.
fn formatted(h: &mut Harness<'static, MdPad>) {
    h.state_mut().ed.view = ViewMode::Formatted;
    frames(h);
}

fn text(h: &Harness<'static, MdPad>) -> String {
    h.state().ed.buffer.text().to_string()
}

#[test]
fn typing_goes_into_the_document() {
    let mut h = mdpad("");
    type_text(&mut h, "Hello");
    assert_eq!(text(&h), "Hello");
    assert!(h.state().ed.modified);
}

#[test]
fn ctrl_b_makes_the_selection_bold() {
    let mut h = mdpad("word");
    press(&mut h, CTRL, Key::A);
    press(&mut h, CTRL, Key::B);
    assert_eq!(text(&h), "**word**");
}

#[test]
fn the_toolbar_button_makes_the_selection_bold() {
    let mut h = mdpad("word");
    press(&mut h, CTRL, Key::A);
    click(&mut h, "B");
    assert_eq!(text(&h), "**word**");
}

#[test]
fn ctrl_w_switches_the_view_and_the_status_bar() {
    let mut h = mdpad("# Title");
    assert_eq!(h.state().ed.view, ViewMode::Markup);
    h.get_by_label("MARKUP");
    press(&mut h, CTRL, Key::W);
    assert_eq!(h.state().ed.view, ViewMode::Formatted);
    h.get_by_label("FORMATTED");
    press(&mut h, CTRL, Key::W);
    assert_eq!(h.state().ed.view, ViewMode::Markup);
}

#[test]
fn edit_menu_copy_gives_clean_text_and_html() {
    let mut h = mdpad("Some **bold** text");
    formatted(&mut h);
    press(&mut h, CTRL, Key::A);
    click(&mut h, "Edit");
    click(&mut h, "Copy Ctrl+C");
    let (plain, html) = fake::get();
    assert_eq!(plain.as_deref(), Some("Some bold text"));
    assert!(html.is_some_and(|h| h.contains("<strong>bold</strong>")));
}

#[test]
fn a_copy_pasted_back_keeps_its_markdown() {
    let mut h = mdpad("Some **bold** text");
    press(&mut h, CTRL, Key::A);
    h.event(Event::Copy);
    frames(&mut h);
    press(&mut h, Modifiers::NONE, Key::End);
    let (plain, _) = fake::get();
    h.event(Event::Paste(plain.unwrap()));
    frames(&mut h);
    assert_eq!(text(&h), "Some **bold** textSome **bold** text");
}

#[test]
fn classic_clipboard_keys_cut_copy_and_paste() {
    let mut h = mdpad("one");
    press(&mut h, CTRL, Key::A);
    press(&mut h, CTRL, Key::Insert);
    assert_eq!(fake::get().0.as_deref(), Some("one"));
    press(&mut h, SHIFT, Key::Delete);
    assert_eq!(text(&h), "");
    fake::set("two", None);
    press(&mut h, SHIFT, Key::Insert);
    assert_eq!(text(&h), "two");
}

/// The steps of the Omarchy check: Enter at the end of a task list, Enter
/// on the new empty item, then a paste of an own copy.
#[test]
fn enter_leaves_a_task_list_and_a_paste_goes_below_it() {
    let mut h = mdpad("Some **bold** text\n\n- [ ] a task\n- [x] done\n");
    formatted(&mut h);
    press(&mut h, CTRL, Key::Home);
    press(&mut h, SHIFT, Key::End);
    h.event(Event::Copy);
    frames(&mut h);
    press(&mut h, CTRL, Key::End);
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let (plain, _) = fake::get();
    h.event(Event::Paste(plain.unwrap()));
    frames(&mut h);
    assert_eq!(
        text(&h),
        "Some **bold** text\n\n- [ ] a task\n- [x] done\n\nSome **bold** text\n"
    );
}

#[test]
fn enter_at_the_end_of_a_paragraph_starts_a_new_one() {
    let mut h = mdpad("abc");
    formatted(&mut h);
    press(&mut h, CTRL, Key::End);
    press(&mut h, Modifiers::NONE, Key::Enter);
    type_text(&mut h, "x");
    assert_eq!(text(&h), "abc\n\nx");
}

#[test]
fn html_from_the_web_comes_in_as_markdown() {
    let mut h = mdpad("");
    fake::set(
        "Title\nSome bold text",
        Some("<h1>Title</h1><p>Some <b>bold</b> text</p>"),
    );
    h.event(Event::Paste("Title\nSome bold text".into()));
    frames(&mut h);
    assert_eq!(text(&h).trim_end(), "# Title\n\nSome **bold** text");
}

#[test]
fn paste_as_plain_text_keeps_the_text_as_it_is() {
    let mut h = mdpad("");
    fake::set("Title", Some("<h1>Title</h1>"));
    press(&mut h, CTRL.plus(SHIFT), Key::V);
    assert_eq!(text(&h), "Title");
}

#[test]
fn the_copy_button_on_a_code_block_copies_the_code_only() {
    let mut h = mdpad("```sh\nls -la\n```\n");
    formatted(&mut h);
    // the document is one code block: any point on the page is in it
    h.hover_at(egui::pos2(500.0, 300.0));
    frames(&mut h);
    click(&mut h, "Copy");
    assert_eq!(fake::get().0.as_deref(), Some("ls -la"));
    assert_eq!(text(&h), "```sh\nls -la\n```\n");
}

#[test]
fn ctrl_e_copies_the_code_block_at_the_caret() {
    let mut h = mdpad("```sh\nls -la\n```\n");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, CTRL, Key::E);
    assert_eq!(fake::get().0.as_deref(), Some("ls -la"));
}

#[test]
fn new_with_unsaved_changes_asks_first() {
    let mut h = mdpad("");
    type_text(&mut h, "draft");
    press(&mut h, CTRL, Key::N);
    h.get_by_label("Unsaved changes");
    assert_eq!(text(&h), "draft");
    click(&mut h, "Cancel");
    assert_eq!(text(&h), "draft");
    press(&mut h, CTRL, Key::N);
    click(&mut h, "Don't Save");
    assert_eq!(text(&h), "");
    assert!(!h.state().ed.modified);
}

#[test]
fn undo_and_redo_keys() {
    let mut h = mdpad("");
    type_text(&mut h, "abc");
    press(&mut h, CTRL, Key::Z);
    assert_eq!(text(&h), "");
    press(&mut h, CTRL, Key::Y);
    assert_eq!(text(&h), "abc");
}

#[test]
fn ctrl_c_and_ctrl_v_use_the_clipboard_of_mdpad() {
    let mut h = mdpad("Some **bold** text");
    formatted(&mut h);
    press(&mut h, CTRL, Key::A);
    assert!(matches!(press_app(&mut h, CTRL, Key::C)[..], [Event::Copy]));
    assert_eq!(fake::get().0.as_deref(), Some("Some bold text"));
    press(&mut h, CTRL, Key::End);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let ev = press_app(&mut h, CTRL, Key::V);
    assert!(matches!(&ev[..], [Event::Paste(t)] if t == "Some bold text"));
    assert_eq!(
        text(&h),
        "Some **bold** text

Some **bold** text"
    );
    press(&mut h, CTRL, Key::A);
    assert!(matches!(press_app(&mut h, CTRL, Key::X)[..], [Event::Cut]));
    assert_eq!(text(&h), "");
}

#[test]
fn ctrl_v_with_an_empty_clipboard_does_nothing() {
    let mut h = mdpad("a");
    assert!(press_app(&mut h, CTRL, Key::V).is_empty());
    assert_eq!(text(&h), "a");
    // Ctrl+Shift+V stays a key: it is the Paste as Plain Text shortcut
    fake::set("b", Some("<h1>b</h1>"));
    let ev = press_app(&mut h, CTRL.plus(SHIFT), Key::V);
    assert!(matches!(ev[..], [Event::Key { .. }]));
    // plain "b" before "a" (the caret is at 0), not the "# b" of the HTML
    assert_eq!(text(&h), "ba");
}

/// Every galley that the views keep matches the fonts in use. A galley
/// laid out with the old fonts draws wrong glyphs from the new atlas.
fn assert_galleys_match_the_fonts(h: &Harness<'static, MdPad>) {
    use crate::page::PageView;
    let uv = |g: &egui::Galley| -> Vec<_> {
        g.rows
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|x| x.uv_rect))
            .collect()
    };
    let st = h.state();
    let views: [&dyn PageView; 2] = [&st.markup, &st.formatted];
    let mut n = 0;
    for v in views {
        for g in v.cached_galleys() {
            let fresh = h.ctx.fonts_mut(|f| f.layout_job((*g.job).clone()));
            assert_eq!(uv(&g), uv(&fresh), "stale glyphs in {:?}", g.job.text);
            n += 1;
        }
    }
    assert!(n > 0, "no galleys to check");
}

#[test]
fn the_font_button_cycles_and_the_text_uses_the_new_fonts() {
    use crate::fonts::FontChoice;
    let mut h = mdpad("# Title\n\nSome **bold** and *italic* text.\n\n```\ncode\n```\n");
    assert_galleys_match_the_fonts(&h);
    for view in [ViewMode::Markup, ViewMode::Formatted] {
        h.state_mut().ed.view = view;
        frames(&mut h);
        for _ in 0..2 {
            let now = h.state().font;
            click(&mut h, &format!("{} ♻", now.label()));
            assert_eq!(h.state().font, now.other());
            assert_galleys_match_the_fonts(&h);
        }
    }
    assert_eq!(h.state().font, FontChoice::BuiltIn);
}
