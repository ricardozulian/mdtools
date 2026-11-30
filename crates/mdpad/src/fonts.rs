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
    let regular = add("sys-regular", FACES.regular);
    let bold = add("sys-bold", FACES.bold);
    let italic = add("sys-italic", FACES.italic);
    let bold_italic = add("sys-bold-italic", FACES.bold_italic);
    let mono = add("sys-mono", FACES.mono);
    let mono_bold = add("sys-mono-bold", FACES.mono_bold);
    let symbols = add("sys-symbols", FACES.symbols);
    let desktop: Vec<String> = desktop_fallbacks()
        .iter()
        .enumerate()
        .filter_map(|(i, (path, index))| add(&format!("desktop-{i}"), &[(path.as_str(), *index)]))
        .collect();

    // fallback chain shared by every family: the system symbols font, the
    // code font (box lines), the desktop's own fonts, then egui's built-in
    // fonts (emoji, extra coverage)
    let chain = |first: Vec<Option<String>>, base: &Vec<String>| -> Vec<String> {
        let mut v: Vec<String> = first.into_iter().flatten().collect();
        for f in symbols.iter().chain(mono.iter()).chain(desktop.iter()) {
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
    /// this machine (on Omarchy the body font has no box lines).
    #[test]
    fn the_font_chains_have_the_sample_symbols() {
        let ctx = Context::default();
        install(&ctx);
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let id = FontId::new(14.0, family.clone());
            let missing: String = PROBE
                .chars()
                .filter(|&c| !ctx.fonts_mut(|f| f.has_glyph(&id, c)))
                .collect();
            assert!(missing.is_empty(), "{family:?} lacks {missing:?}");
        }
    }
}
