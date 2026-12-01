//! Font setup. Two choices (setting `font`; the status bar button and
//! View > Cycle Font switch them):
//! - Built-in (the default): Inter for text and JetBrains Mono for code,
//!   bundled in the binary (`assets/fonts`, SIL Open Font License 1.1), so
//!   mdpad looks the same on every system.
//! - System: the operating system's own UI and code fonts.
//!
//! Both have real bold and italic faces. Behind the chosen faces come the
//! system fonts (symbols, code, body) and egui's own fonts, for the
//! characters that the chosen faces lack.

use std::sync::Arc;

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

/// Which fonts mdpad uses for text and code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    /// Inter and JetBrains Mono, bundled in the binary.
    BuiltIn,
    /// The operating system's own fonts.
    System,
}

impl FontChoice {
    /// The name in the menu.
    pub fn name(self) -> &'static str {
        match self {
            FontChoice::BuiltIn => "Built-in",
            FontChoice::System => "System",
        }
    }

    /// The text font, for the status bar button.
    pub fn label(self) -> &'static str {
        match self {
            FontChoice::BuiltIn => "Inter",
            FontChoice::System => SYSTEM_NAMES.0,
        }
    }

    /// The text and code fonts, for the menu, the tooltip and the message.
    pub fn faces(self) -> String {
        match self {
            FontChoice::BuiltIn => "Inter (code: JetBrains Mono)".into(),
            FontChoice::System => format!("{} (code: {})", SYSTEM_NAMES.0, SYSTEM_NAMES.1),
        }
    }

    /// The factor for the text size of `self`. The system text font gets
    /// the size where its x-height (the height of "x") is Inter's, so a
    /// switch changes the face and not the apparent size.
    pub fn size_factor(self) -> f32 {
        if self == FontChoice::BuiltIn {
            return 1.0;
        }
        let inter = x_height(INTER_REGULAR.1, 0);
        let system = FACES.regular.iter().find_map(|(path, index)| {
            let bytes = std::fs::read(path).ok()?;
            x_height(&bytes, *index)
        });
        match (inter, system) {
            (Some(a), Some(b)) => (a / b).clamp(0.8, 1.25),
            _ => 1.0,
        }
    }

    /// The value of the setting `font`.
    pub fn key(self) -> &'static str {
        match self {
            FontChoice::BuiltIn => "built-in",
            FontChoice::System => "system",
        }
    }

    /// The choice for a setting value; Built-in for an empty or unknown one.
    pub fn from_key(key: &str) -> Self {
        if key == "system" {
            FontChoice::System
        } else {
            FontChoice::BuiltIn
        }
    }

    /// The next choice (the status bar button and the menu item cycle).
    pub fn other(self) -> Self {
        match self {
            FontChoice::BuiltIn => FontChoice::System,
            FontChoice::System => FontChoice::BuiltIn,
        }
    }
}

/// The names of the system text and code fonts (see `FACES`).
#[cfg(windows)]
const SYSTEM_NAMES: (&str, &str) = ("Segoe UI", "Consolas");
#[cfg(target_os = "macos")]
const SYSTEM_NAMES: (&str, &str) = ("Arial", "Menlo");
#[cfg(all(unix, not(target_os = "macos")))]
const SYSTEM_NAMES: (&str, &str) = ("System", "system mono");

/// The bundled faces: (font name, file contents).
const INTER_REGULAR: (&str, &[u8]) = (
    "inter-regular",
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
);
const INTER_BOLD: (&str, &[u8]) = (
    "inter-bold",
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
);
const INTER_ITALIC: (&str, &[u8]) = (
    "inter-italic",
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
);
const INTER_BOLD_ITALIC: (&str, &[u8]) = (
    "inter-bold-italic",
    include_bytes!("../assets/fonts/Inter-BoldItalic.ttf"),
);
const MONO_REGULAR: (&str, &[u8]) = (
    "jetbrains-mono",
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
);
const MONO_BOLD_FACE: (&str, &[u8]) = (
    "jetbrains-mono-bold",
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
);

/// Family names for the styled body faces.
pub const BOLD: &str = "body-bold";
/// Italic body face.
pub const ITALIC: &str = "body-italic";
/// Bold italic body face.
pub const BOLD_ITALIC: &str = "body-bold-italic";
/// Bold monospace face.
pub const MONO_BOLD: &str = "mono-bold";

/// Candidate files per face, first existing file wins: (path, ttc index).
struct Faces {
    regular: &'static [(&'static str, u32)],
    bold: &'static [(&'static str, u32)],
    italic: &'static [(&'static str, u32)],
    bold_italic: &'static [(&'static str, u32)],
    mono: &'static [(&'static str, u32)],
    mono_bold: &'static [(&'static str, u32)],
    symbols: &'static [(&'static str, u32)],
}

#[cfg(windows)]
const FACES: Faces = Faces {
    regular: &[(r"C:\Windows\Fonts\segoeui.ttf", 0)],
    bold: &[(r"C:\Windows\Fonts\segoeuib.ttf", 0)],
    italic: &[(r"C:\Windows\Fonts\segoeuii.ttf", 0)],
    bold_italic: &[(r"C:\Windows\Fonts\segoeuiz.ttf", 0)],
    mono: &[(r"C:\Windows\Fonts\consola.ttf", 0)],
    mono_bold: &[(r"C:\Windows\Fonts\consolab.ttf", 0)],
    symbols: &[(r"C:\Windows\Fonts\seguisym.ttf", 0)],
};

#[cfg(target_os = "macos")]
const FACES: Faces = Faces {
    regular: &[("/System/Library/Fonts/Supplemental/Arial.ttf", 0)],
    bold: &[("/System/Library/Fonts/Supplemental/Arial Bold.ttf", 0)],
    italic: &[("/System/Library/Fonts/Supplemental/Arial Italic.ttf", 0)],
    bold_italic: &[(
        "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
        0,
    )],
    mono: &[("/System/Library/Fonts/Menlo.ttc", 0)],
    mono_bold: &[],
    // emoji come from egui's bundled emoji font (Cargo.toml): egui cannot
    // draw Apple Color Emoji, which has color bitmaps and no outlines
    symbols: &[("/System/Library/Fonts/Apple Symbols.ttf", 0)],
};

#[cfg(all(unix, not(target_os = "macos")))]
const FACES: Faces = Faces {
    regular: &[
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
        ("/usr/share/fonts/TTF/DejaVuSans.ttf", 0),
        ("/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", 0),
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", 0),
        // Arch (Omarchy)
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", 0),
    ],
    bold: &[
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 0),
        ("/usr/share/fonts/TTF/DejaVuSans-Bold.ttf", 0),
        ("/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf", 0),
        ("/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf", 0),
        // Arch (Omarchy)
        ("/usr/share/fonts/noto/NotoSans-Bold.ttf", 0),
    ],
    italic: &[
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf", 0),
        ("/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf", 0),
        (
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Oblique.ttf",
            0,
        ),
        ("/usr/share/fonts/truetype/noto/NotoSans-Italic.ttf", 0),
        // Arch (Omarchy)
        ("/usr/share/fonts/noto/NotoSans-Italic.ttf", 0),
    ],
    bold_italic: &[
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
            0,
        ),
        ("/usr/share/fonts/TTF/DejaVuSans-BoldOblique.ttf", 0),
        (
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-BoldOblique.ttf",
            0,
        ),
        ("/usr/share/fonts/truetype/noto/NotoSans-BoldItalic.ttf", 0),
        // Arch (Omarchy)
        ("/usr/share/fonts/noto/NotoSans-BoldItalic.ttf", 0),
    ],
    mono: &[
        ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
        ("/usr/share/fonts/TTF/DejaVuSansMono.ttf", 0),
        (
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
            0,
        ),
        ("/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf", 0),
        ("/usr/share/fonts/noto/NotoSansMono-Regular.ttf", 0),
    ],
    mono_bold: &[
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
            0,
        ),
        ("/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf", 0),
        (
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono-Bold.ttf",
            0,
        ),
        ("/usr/share/fonts/truetype/noto/NotoSansMono-Bold.ttf", 0),
        ("/usr/share/fonts/noto/NotoSansMono-Bold.ttf", 0),
    ],
    // emoji (the toolbar's 🔗 and 👁) come from egui's bundled emoji font,
    // which Cargo.toml turns on for Linux and macOS
    symbols: &[
        (
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
            0,
        ),
        ("/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf", 0),
    ],
};

/// The first candidate font file that opens. The file is memory-mapped, not
/// read: only the pages egui touches (the glyphs in use) take RAM, and
/// they are shared file pages, not private memory (about 6 MB less).
fn load(candidates: &[(&str, u32)]) -> Option<(FontData, String)> {
    candidates.iter().find_map(|(path, index)| {
        let file = std::fs::File::open(path).ok()?;
        // SAFETY: a system font file, which nothing changes while mdpad
        // runs (Windows refuses writes to a mapped file).
        let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = match unsafe { memmap2::Mmap::map(&file) } {
            Ok(map) => Arc::new(map),
            Err(_) => Arc::new(std::fs::read(path).ok()?),
        };
        Some((FontData::from_blob(blob, *index), path.to_string()))
    })
}

/// The font file (and face index) that fontconfig gives for `pattern`,
/// the desktop's own choice for "sans-serif" or "monospace".
#[cfg(all(unix, not(target_os = "macos")))]
fn fontconfig(pattern: &str) -> Option<(String, u32)> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", pattern])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut lines = text.lines();
    let file = lines.next()?.trim().to_string();
    let index = lines
        .next()
        .and_then(|i| i.trim().parse().ok())
        .unwrap_or(0);
    (out.status.success() && !file.is_empty()).then_some((file, index))
}

/// The desktop's own fonts, after mdpad's own choice in each chain: they
/// cover the symbols that the chosen faces lack (box lines, arrows).
fn desktop_fallbacks() -> Vec<(String, u32)> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ["sans-serif", "monospace"]
            .into_iter()
            .filter_map(fontconfig)
            .collect()
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    Vec::new()
}

/// Symbols of the check sample: each one must come from some font of the
/// chain, or it shows as a box.
const PROBE: &str = "—→←┌─┐⚠✅❌📄😀🔗👁♻";

/// With `MDPAD_TRACE`: writes which font of each family has each probe
/// symbol, once (the fonts are ready after the first frame).
pub fn trace_coverage(ctx: &Context) {
    static DONE: std::sync::Once = std::sync::Once::new();
    if !crate::trace::on() {
        return;
    }
    DONE.call_once(|| {
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let chars = ctx.fonts_mut(|f| f.characters(&family).clone());
            for c in PROBE.chars() {
                let fonts = chars.get(&c).map_or("MISSING".into(), |v| v.join(", "));
                crate::trace::line("fonts", || {
                    format!("{family:?} {c} U+{:04X}: {fonts}", c as u32)
                });
            }
        }
    });
}

/// The x-height of a TrueType or OpenType face (face `index` of a
/// collection), as a fraction of the em: `OS/2.sxHeight / head.unitsPerEm`.
/// None for a file without these values (an `OS/2` table before version 2).
fn x_height(data: &[u8], index: u32) -> Option<f32> {
    let u16_at = |o: usize| data.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |o: usize| {
        data.get(o..o + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let start = if data.get(0..4)? == b"ttcf" {
        u32_at(12 + 4 * index as usize)? as usize
    } else {
        0
    };
    let tables = u16_at(start + 4)? as usize;
    let table = |tag: &[u8; 4]| -> Option<usize> {
        (0..tables).find_map(|i| {
            let rec = start + 12 + 16 * i;
            if data.get(rec..rec + 4)? == tag {
                u32_at(rec + 8).map(|o| o as usize)
            } else {
                None
            }
        })
    };
    let units = f32::from(u16_at(table(b"head")? + 18)?);
    let os2 = table(b"OS/2")?;
    if u16_at(os2)? < 2 {
        return None;
    }
    let xh = f32::from(u16_at(os2 + 86)? as i16);
    (units > 0.0 && xh > 0.0).then(|| xh / units)
}

/// Installs the fonts of `choice` in front of the fallback fonts and egui's
/// defaults, and defines the styled families used by the editor.
pub fn install(ctx: &Context, choice: FontChoice) {
    let mut defs = FontDefinitions::default();
    let base_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let base_mono = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut loaded: Vec<String> = Vec::new();
    let mut add = |name: &str, faces: &[(&str, u32)]| -> Option<String> {
        let (data, path) = load(faces)?;
        crate::trace::line("fonts", || format!("{name}: {path}"));
        if loaded.contains(&path) && name.starts_with("desktop") {
            return None;
        }
        loaded.push(path);
        defs.font_data.insert(name.to_string(), Arc::new(data));
        Some(name.to_string())
    };
    // the system body, code and symbols fonts are also the fallbacks of the
    // built-in faces (the files are memory-mapped: unused glyphs take no RAM)
    let sys_regular = add("sys-regular", FACES.regular);
    let sys_mono = add("sys-mono", FACES.mono);
    let symbols = add("sys-symbols", FACES.symbols);
    // inserted after the last `add` (both write to `defs`)
    let mut bundled: Vec<(&str, &'static [u8])> = Vec::new();
    let (regular, bold, italic, bold_italic, mono, mono_bold) = match choice {
        FontChoice::System => (
            sys_regular.clone(),
            add("sys-bold", FACES.bold),
            add("sys-italic", FACES.italic),
            add("sys-bold-italic", FACES.bold_italic),
            sys_mono.clone(),
            add("sys-mono-bold", FACES.mono_bold),
        ),
        FontChoice::BuiltIn => {
            let mut builtin = |face: (&'static str, &'static [u8])| -> Option<String> {
                bundled.push(face);
                Some(face.0.to_string())
            };
            (
                builtin(INTER_REGULAR),
                builtin(INTER_BOLD),
                builtin(INTER_ITALIC),
                builtin(INTER_BOLD_ITALIC),
                builtin(MONO_REGULAR),
                builtin(MONO_BOLD_FACE),
            )
        }
    };
    let desktop: Vec<String> = desktop_fallbacks()
        .iter()
        .enumerate()
        .filter_map(|(i, (path, index))| add(&format!("desktop-{i}"), &[(path.as_str(), *index)]))
        .collect();
    for (name, bytes) in bundled {
        crate::trace::line("fonts", || format!("{name}: built-in"));
        defs.font_data
            .insert(name.to_string(), Arc::new(FontData::from_static(bytes)));
    }

    // fallback chain shared by every family: the system symbols font, the
    // code fonts (box lines), the desktop's own fonts, the system body font,
    // then egui's built-in fonts (emoji, extra coverage)
    let chain = |first: Vec<Option<String>>, base: &Vec<String>| -> Vec<String> {
        let mut v: Vec<String> = first.into_iter().flatten().collect();
        for f in symbols
            .iter()
            .chain(mono.iter())
            .chain(sys_mono.iter())
            .chain(desktop.iter())
            .chain(sys_regular.iter())
        {
            if !v.contains(f) {
                v.push(f.clone());
            }
        }
        for f in base {
            if !v.contains(f) {
                v.push(f.clone());
            }
        }
        v
    };

    defs.families.insert(
        FontFamily::Proportional,
        chain(vec![regular.clone()], &base_prop),
    );
    defs.families
        .insert(FontFamily::Monospace, chain(vec![mono.clone()], &base_mono));
    defs.families.insert(
        FontFamily::Name(BOLD.into()),
        chain(vec![bold, regular.clone()], &base_prop),
    );
    defs.families.insert(
        FontFamily::Name(ITALIC.into()),
        chain(vec![italic, regular.clone()], &base_prop),
    );
    defs.families.insert(
        FontFamily::Name(BOLD_ITALIC.into()),
        chain(vec![bold_italic, regular], &base_prop),
    );
    defs.families.insert(
        FontFamily::Name(MONO_BOLD.into()),
        chain(vec![mono_bold, mono.clone()], &base_mono),
    );
    ctx.set_fonts(defs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{FontId, RawInput};

    /// The symbols of the Omarchy check sample show with the fonts of
    /// this machine (on Omarchy the body font has no box lines), with each
    /// font choice.
    #[test]
    fn the_font_chains_have_the_sample_symbols() {
        for choice in [FontChoice::BuiltIn, FontChoice::System] {
            let ctx = Context::default();
            install(&ctx, choice);
            let mut out = ctx.run_ui(RawInput::default(), |_| {});
            out.textures_delta.clear();
            for family in [
                FontFamily::Proportional,
                FontFamily::Monospace,
                FontFamily::Name(BOLD.into()),
                FontFamily::Name(MONO_BOLD.into()),
            ] {
                let id = FontId::new(14.0, family.clone());
                let missing: String = PROBE
                    .chars()
                    .filter(|&c| !ctx.fonts_mut(|f| f.has_glyph(&id, c)))
                    .collect();
                assert!(
                    missing.is_empty(),
                    "{choice:?} {family:?} lacks {missing:?}"
                );
            }
        }
    }

    /// The built-in faces come first in their families.
    #[test]
    fn built_in_faces_lead_their_families() {
        let ctx = Context::default();
        install(&ctx, FontChoice::BuiltIn);
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        let first = |family: FontFamily| {
            ctx.fonts_mut(|f| f.characters(&family).get(&'a').map(|v| v[0].clone()))
        };
        assert_eq!(
            first(FontFamily::Proportional).as_deref(),
            Some("inter-regular")
        );
        assert_eq!(
            first(FontFamily::Monospace).as_deref(),
            Some("jetbrains-mono")
        );
        assert_eq!(
            first(FontFamily::Name(BOLD_ITALIC.into())).as_deref(),
            Some("inter-bold-italic")
        );
        assert_eq!(
            first(FontFamily::Name(MONO_BOLD.into())).as_deref(),
            Some("jetbrains-mono-bold")
        );
    }

    #[test]
    fn the_setting_value_round_trips() {
        for c in [FontChoice::BuiltIn, FontChoice::System] {
            assert_eq!(FontChoice::from_key(c.key()), c);
            assert_ne!(c.other(), c);
        }
        assert_eq!(FontChoice::from_key(""), FontChoice::BuiltIn);
    }

    #[test]
    fn the_system_font_gets_the_x_height_of_inter() {
        // Inter 4.1: sxHeight 1118 of 2048 units
        let inter = x_height(INTER_REGULAR.1, 0).unwrap();
        assert!((inter - 1118.0 / 2048.0).abs() < 1e-4, "{inter}");
        assert!(x_height(b"not a font", 0).is_none());
        assert_eq!(FontChoice::BuiltIn.size_factor(), 1.0);
        let f = FontChoice::System.size_factor();
        assert!((0.8..=1.25).contains(&f), "{f}");
        // Segoe UI: sxHeight 1024 of 2048, so its text is drawn larger
        #[cfg(windows)]
        assert!((f - inter / 0.5).abs() < 1e-3, "{f}");
    }
}
