//! Geometry conformance suite for the editing rules.
//!
//! Every front end runs [`editing_suite`] with a factory for its own
//! formatted-view geometry (terminal cells, GUI pixels). The expected results
//! are source texts and byte offsets, so they hold for any correct geometry.
//! Lines are kept short so no case depends on where a view wraps.

use crate::editor::{EditCmd, Editor, Inline, Motion, Notice, ViewMode};
use crate::geometry::Geometry;

/// Creates a fresh formatted-view geometry for one test case.
pub type GeometryFactory<'a> = &'a mut dyn FnMut() -> Box<dyn Geometry>;

struct Case<'a> {
    name: &'static str,
    ed: Editor,
    geo: Box<dyn Geometry + 'a>,
}

impl Case<'_> {
    fn run(&mut self, cmd: EditCmd) -> crate::editor::Outcome {
        self.ed.exec(cmd, self.geo.as_mut())
    }

    fn text(&self) -> &str {
        self.ed.buffer.text()
    }

    fn mv(&mut self, motion: Motion) {
        self.run(EditCmd::Move {
            motion,
            select: false,
        });
    }

    fn expect_text(&self, want: &str) {
        assert_eq!(self.text(), want, "[{}] buffer text", self.name);
    }

    fn expect_cursor(&self, want: usize) {
        assert_eq!(self.ed.cursor, want, "[{}] cursor", self.name);
    }
}

fn case<'a>(name: &'static str, src: &str, make: GeometryFactory<'a>) -> Case<'a> {
    let mut ed = Editor::from_text(src);
    ed.view = ViewMode::Formatted;
    Case {
        name,
        ed,
        geo: make(),
    }
}

/// Runs every formatted-view rule case against geometries from `make`.
/// Panics with the case name on the first failure.
pub fn editing_suite(make: GeometryFactory<'_>) {
    // ---------------------------------------------------- typing and the boundary rule
    {
        let src = "a **bold** c\n";
        let mut c = case("typing at end of bold run stays bold", src, make);
        c.ed.cursor = src.find("bold").unwrap() + 4;
        c.run(EditCmd::Insert("X".into()));
        c.expect_text("a **boldX** c\n");
    }
    {
        let src = "a **bold** c\n";
        let mut c = case("typing at start of bold run is plain", src, make);
        c.ed.cursor = src.find("**").unwrap();
        c.run(EditCmd::Insert("Y".into()));
        c.expect_text("a Y**bold** c\n");
    }
    {
        let mut c = case("typing into an empty document", "", make);
        c.run(EditCmd::Insert("h".into()));
        c.run(EditCmd::Insert("i".into()));
        c.expect_text("hi");
    }
    {
        let mut c = case("typing replaces the selection", "hello world\n", make);
        c.ed.anchor = Some(0);
        c.ed.cursor = 5;
        c.run(EditCmd::Insert("X".into()));
        c.expect_text("X world\n");
    }
    {
        let mut c = case("paste normalizes CRLF", "", make);
        c.run(EditCmd::Paste("a\r\nb".into()));
        c.expect_text("a\nb");
    }
    {
        let mut c = case("a space and a word at the paragraph end", "abc\n", make);
        c.ed.cursor = 3;
        c.run(EditCmd::Insert(" ".into()));
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("abc x\n");
    }
    {
        let src = "a ~~word~~\n";
        let mut c = case(
            "a space at the end of a styled word goes outside",
            src,
            make,
        );
        c.ed.cursor = src.find("word").unwrap() + 4;
        c.run(EditCmd::Insert(" ".into()));
        c.expect_text("a ~~word~~ \n");
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("a ~~word~~ x\n");
    }
    {
        let src = "**~~ab~~** c\n";
        let mut c = case("a space leaves all the styles that end there", src, make);
        c.ed.cursor = src.find("ab").unwrap() + 2;
        c.run(EditCmd::Insert(" ".into()));
        c.expect_text("**~~ab~~**  c\n");
    }
    {
        let src = "~~abcd~~\n";
        let mut c = case("a space inside a styled word stays inside", src, make);
        c.ed.cursor = src.find("cd").unwrap();
        c.run(EditCmd::Insert(" ".into()));
        c.expect_text("~~ab cd~~\n");
    }

    // ---------------------------------------------------- Enter
    {
        let mut c = case(
            "Enter in a paragraph starts a new paragraph",
            "hello world\n",
            make,
        );
        c.ed.cursor = 5;
        c.run(EditCmd::Enter);
        c.expect_text("hello\n\n world\n");
    }
    {
        let src = "x ~~abcd~~ y\n";
        let mut c = case("Enter inside a styled word closes and opens it", src, make);
        c.ed.cursor = src.find("cd").unwrap();
        c.run(EditCmd::Enter);
        c.expect_text("x ~~ab~~\n\n~~cd~~ y\n");
        c.expect_cursor(12);
    }
    {
        let src = "***abcd***\n";
        let mut c = case("Enter inside bold italic closes both styles", src, make);
        c.ed.cursor = src.find("cd").unwrap();
        c.run(EditCmd::Enter);
        c.expect_text("***ab***\n\n***cd***\n");
    }
    {
        let src = "a `abcd` b\n";
        let mut c = case("Enter inside a code span splits it", src, make);
        c.ed.cursor = src.find("cd").unwrap();
        c.run(EditCmd::Enter);
        c.expect_text("a `ab`\n\n`cd` b\n");
    }
    {
        let src = "~~ab~~ c\n";
        let mut c = case("Enter at the end of a styled word goes outside", src, make);
        c.ed.cursor = src.find("ab").unwrap() + 2;
        c.run(EditCmd::Enter);
        c.expect_text("~~ab~~\n\n c\n");
        c.expect_cursor(8);
    }
    {
        let src = "- **abcd**\n";
        let mut c = case("Enter inside a styled word of a list item", src, make);
        c.ed.cursor = src.find("cd").unwrap();
        c.run(EditCmd::Enter);
        c.expect_text("- **ab**\n- **cd**\n");
    }
    {
        let mut c = case(
            "Enter continues a list; Enter on an empty item exits",
            "- one\n- two\n",
            make,
        );
        c.ed.cursor = 5;
        c.run(EditCmd::Enter);
        c.expect_text("- one\n- \n- two\n");
        c.expect_cursor(8);
        c.run(EditCmd::Enter);
        c.expect_text("- one\n\n\n\n- two\n");
        c.expect_cursor(7);
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("- one\n\nx\n\n- two\n");
    }
    {
        let mut c = case(
            "Enter on an empty item at the end leaves the list",
            "- [ ] a\n- [ ] b\n",
            make,
        );
        c.ed.cursor = 15;
        c.run(EditCmd::Enter);
        c.expect_text("- [ ] a\n- [ ] b\n- [ ] \n");
        c.run(EditCmd::Enter);
        c.expect_text("- [ ] a\n- [ ] b\n\n\n");
        c.expect_cursor(17);
        c.run(EditCmd::Enter);
        c.expect_text("- [ ] a\n- [ ] b\n\n\n\n\n");
        c.expect_cursor(19);
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("- [ ] a\n- [ ] b\n\n\n\nx\n");
    }
    {
        let mut c = case("Enter at the end of the document", "abc", make);
        c.ed.cursor = 3;
        c.run(EditCmd::Enter);
        c.expect_text("abc\n\n");
        c.expect_cursor(5);
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("abc\n\nx");
    }
    {
        let mut c = case("Enter twice makes two empty lines", "abc\n", make);
        c.ed.cursor = 3;
        c.run(EditCmd::Enter);
        c.run(EditCmd::Enter);
        c.expect_text("abc\n\n\n\n\n");
        c.expect_cursor(7);
        c.mv(Motion::Up);
        c.expect_cursor(5);
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("abc\n\nx\n\n\n");
    }
    {
        let src = "abc\n\ndef\n";
        let mut c = case("Enter between two paragraphs", src, make);
        c.ed.cursor = 3;
        c.run(EditCmd::Enter);
        c.expect_text("abc\n\n\n\ndef\n");
        c.expect_cursor(5);
        c.run(EditCmd::Insert("x".into()));
        c.expect_text("abc\n\nx\n\ndef\n");
    }
    {
        let src = "abc\n\n\n\ndef\n";
        let mut c = case("the caret goes down onto an empty line and back", src, make);
        c.ed.cursor = 0;
        c.mv(Motion::Down);
        c.expect_cursor(5);
        c.mv(Motion::Down);
        c.expect_cursor(7);
        c.mv(Motion::Up);
        c.mv(Motion::Up);
        c.expect_cursor(0);
    }
    {
        let src = "abc\n\n\n\ndef\n";
        let mut c = case("Backspace on an empty line removes it", src, make);
        c.ed.cursor = 5;
        c.run(EditCmd::Backspace);
        c.expect_text("abc\n\ndef\n");
        c.expect_cursor(3);
    }
    {
        let src = "abc\n\n\n\ndef\n";
        let mut c = case(
            "Delete at the end of a paragraph removes the empty line",
            src,
            make,
        );
        c.ed.cursor = 3;
        c.run(EditCmd::Delete);
        c.expect_text("abc\n\ndef\n");
    }
    {
        let src = "abc\n\ndef\n";
        let mut c = case("a single blank line is no empty line", src, make);
        c.ed.cursor = 1;
        c.mv(Motion::Down);
        c.expect_cursor(6);
    }
    {
        let mut c = case("Enter keeps the literal ordered marker", "1. one\n", make);
        c.ed.cursor = 6;
        c.run(EditCmd::Enter);
        c.expect_text("1. one\n1. \n");
    }
    {
        let mut c = case("Enter in a task item adds an empty box", "- [ ] a\n", make);
        c.ed.cursor = 7;
        c.run(EditCmd::Enter);
        c.expect_text("- [ ] a\n- [ ] \n");
        // the caret sits after the new box, not between "- " and "[ ] "
        c.run(EditCmd::Insert("b".into()));
        c.expect_text("- [ ] a\n- [ ] b\n");
    }
    {
        let src = "> quoted text\n";
        let mut c = case("Enter continues a quote", src, make);
        c.ed.cursor = src.len() - 1;
        c.run(EditCmd::Enter);
        c.expect_text("> quoted text\n> \n");
    }

    // ---------------------------------------------------- Backspace / Delete
    {
        let src = "a **bold** c\n";
        let mut c = case(
            "Backspace removes the visible grapheme, not delimiters",
            src,
            make,
        );
        c.ed.cursor = src.find("bold").unwrap() + 4;
        c.run(EditCmd::Backspace);
        c.expect_text("a **bol** c\n");
    }
    {
        let src = "a **bold** c\n";
        let mut c = case(
            "Delete removes the visible grapheme, not delimiters",
            src,
            make,
        );
        c.ed.cursor = src.find("**").unwrap();
        c.run(EditCmd::Delete);
        c.expect_text("a **old** c\n");
    }
    {
        let mut c = case(
            "Backspace at a paragraph start joins blocks",
            "para one\n\npara two\n",
            make,
        );
        c.ed.cursor = 10;
        c.run(EditCmd::Backspace);
        c.expect_text("para onepara two\n");
        c.expect_cursor(8);
    }
    {
        let mut c = case(
            "Delete at a paragraph end joins blocks",
            "para one\n\npara two\n",
            make,
        );
        c.ed.cursor = 8;
        c.run(EditCmd::Delete);
        c.expect_text("para onepara two\n");
        c.expect_cursor(8);
    }
    {
        let mut c = case(
            "Backspace at an item start removes the marker",
            "- one\n- two\n",
            make,
        );
        c.ed.cursor = 8;
        c.run(EditCmd::Backspace);
        c.expect_text("- one\ntwo\n");
    }
    {
        let mut c = case("Backspace at a quote start strips one level", "> q\n", make);
        c.ed.cursor = 2;
        c.run(EditCmd::Backspace);
        c.expect_text("q\n");
    }

    // ---------------------------------------------------- Tab
    {
        let mut c = case("Tab outside code is refused", "text\n", make);
        c.ed.cursor = 2;
        let out = c.run(EditCmd::Tab);
        c.expect_text("text\n");
        assert_eq!(out.notice, Some(Notice::TabOnlyInCode), "[{}]", c.name);
    }
    {
        let src = "```\ncode\n```\n";
        let mut c = case("Tab in a code block indents", src, make);
        c.ed.cursor = src.find("code").unwrap();
        c.run(EditCmd::Tab);
        c.expect_text("```\n    code\n```\n");
    }

    // ---------------------------------------------------- read-only regions
    {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut c = case("tables are read-only for typing and deletion", src, make);
        c.ed.cursor = 2;
        let out = c.run(EditCmd::Insert("x".into()));
        assert_eq!(out.notice, Some(Notice::ReadOnlyHere), "[{}]", c.name);
        c.run(EditCmd::Backspace);
        c.run(EditCmd::Delete);
        c.run(EditCmd::Enter);
        c.expect_text(src);
    }
    {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut c = case(
            "tables are read-only for format and insert commands",
            src,
            make,
        );
        for cmd in [
            EditCmd::InsertRule,
            EditCmd::InsertCodeBlock,
            EditCmd::InsertTree,
            EditCmd::InsertTable { cols: 2, rows: 2 },
            EditCmd::InsertLink,
            EditCmd::InsertGlyph("─".into()),
            EditCmd::Heading(1),
            EditCmd::Inline(Inline::Bold),
        ] {
            c.ed.anchor = None;
            c.ed.cursor = 2;
            c.run(cmd);
            c.expect_text(src);
        }
        c.ed.anchor = Some(2);
        c.ed.cursor = 6;
        c.run(EditCmd::SelectionToTree);
        c.run(EditCmd::Cut);
        c.expect_text(src);
    }

    // ---------------------------------------------------- formatting in the formatted view
    {
        let mut c = case(
            "bold toggles twice back to the source",
            "**hello** world",
            make,
        );
        c.ed.anchor = Some(0); // canonical left edge of the run
        c.ed.cursor = 7;
        c.run(EditCmd::Inline(Inline::Bold));
        c.expect_text("hello world");
        c.run(EditCmd::Inline(Inline::Bold));
        c.expect_text("**hello** world");
    }
    {
        let mut c = case("heading set and removed", "title\n", make);
        c.ed.cursor = 2;
        c.run(EditCmd::Heading(2));
        c.expect_text("## title\n");
        c.run(EditCmd::Heading(0));
        c.expect_text("title\n");
    }

    // ---------------------------------------------------- caret movement
    {
        let src = "a **b** c\n";
        let mut c = case("caret never stops inside concealed delimiters", src, make);
        let mut seen = vec![0];
        for _ in 0..12 {
            let before = c.ed.cursor;
            c.mv(Motion::Right);
            if c.ed.cursor == before {
                break;
            }
            seen.push(c.ed.cursor);
        }
        assert!(
            !seen.contains(&3) && !seen.contains(&6),
            "[{}] stops: {seen:?}",
            c.name
        );
        for _ in 0..seen.len() {
            c.mv(Motion::Left);
        }
        c.expect_cursor(0);
    }
    {
        let src = "above\n\nbelow\n";
        let mut c = case("Up skips the blank line between paragraphs", src, make);
        c.ed.cursor = src.find("below").unwrap();
        c.mv(Motion::Up);
        c.expect_cursor(src.find("above").unwrap());
    }
    {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut c = case("Down skips the table header separator", src, make);
        c.ed.cursor = src.find('a').unwrap();
        c.mv(Motion::Down);
        c.expect_cursor(src.find('1').unwrap());
    }
    {
        let mut c = case("Home and End go to the row edges", "hello world\n", make);
        c.ed.cursor = 3;
        c.mv(Motion::End);
        c.expect_cursor(11);
        c.mv(Motion::Home);
        c.expect_cursor(0);
    }
    {
        let mut c = case("word motion", "one two three\n", make);
        c.mv(Motion::WordRight);
        c.expect_cursor(4);
        c.mv(Motion::WordRight);
        c.expect_cursor(8);
        c.mv(Motion::WordLeft);
        c.expect_cursor(4);
    }

    // ---------------------------------------------------- undo and copy
    {
        let mut c = case("undo works across a view toggle", "plain text\n", make);
        c.ed.cursor = 5;
        c.run(EditCmd::Insert("X".into()));
        c.expect_text("plainX text\n");
        c.run(EditCmd::ToggleView);
        c.run(EditCmd::Undo);
        c.expect_text("plain text\n");
        c.expect_cursor(5);
    }
    {
        let src = "- some **bold** text\n";
        let mut c = case("formatted copy gives clean text", src, make);
        c.ed.anchor = Some(0);
        c.ed.cursor = src.len() - 1;
        let out = c.run(EditCmd::Copy);
        assert_eq!(
            out.clipboard.as_ref().map(|c| c.plain.as_str()),
            Some("• some bold text"),
            "[{}]",
            c.name
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::cells::CellView;

    #[test]
    fn cell_geometry_passes_the_editing_suite() {
        for width in [40u16, 80, 120] {
            editing_suite(&mut || {
                let mut v = CellView::new();
                v.width = width;
                v.page_rows = 10;
                Box::new(v)
            });
        }
    }
}
