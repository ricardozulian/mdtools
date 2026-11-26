//! Font setup: use the operating system's own UI and code fonts (real bold
//! and italic faces), with egui's built-in fonts as the fallback chain.
//! Nothing is bundled, so the binary stays small and text looks native.

use std::sync::Arc;

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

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
    // which Cargo.toml turns on for Linux only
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
fn load(candidates: &[(&str, u32)]) -> Option<FontData> {
    candidates.iter().find_map(|(path, index)| {
        let file = std::fs::File::open(path).ok()?;
        // SAFETY: a system font file, which nothing changes while mdpad
        // runs (Windows refuses writes to a mapped file).
        let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = match unsafe { memmap2::Mmap::map(&file) } {
            Ok(map) => Arc::new(map),
            Err(_) => Arc::new(std::fs::read(path).ok()?),
        };
        Some(FontData::from_blob(blob, *index))
    })
}

/// Installs system fonts (when present) in front of egui's defaults and
/// defines the styled families used by the editor.
pub fn install(ctx: &Context) {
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

    let mut add = |name: &str, faces: &[(&str, u32)]| -> Option<String> {
        let data = load(faces)?;
        defs.font_data.insert(name.to_string(), Arc::new(data));
        Some(name.to_string())
    };
    let regular = add("sys-regular", FACES.regular);
    let bold = add("sys-bold", FACES.bold);
    let italic = add("sys-italic", FACES.italic);
    let bold_italic = add("sys-bold-italic", FACES.bold_italic);
    let mono = add("sys-mono", FACES.mono);
    let mono_bold = add("sys-mono-bold", FACES.mono_bold);
    let symbols = add("sys-symbols", FACES.symbols);

    // fallback chain shared by every family: the system symbols font, then
    // egui's built-in fonts (emoji, extra coverage)
    let chain = |first: Vec<Option<String>>, base: &Vec<String>| -> Vec<String> {
        let mut v: Vec<String> = first.into_iter().flatten().collect();
        v.extend(symbols.iter().cloned());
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
        chain(vec![mono_bold, mono], &base_mono),
    );
    ctx.set_fonts(defs);
}
