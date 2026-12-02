//! Embeds the application icon and version information into the Windows
//! executable (uses `rc.exe` with MSVC or `windres` with MinGW).

fn main() {
    println!("cargo:rerun-if-changed=assets/mdpad.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/mdpad.ico")
        .set("ProductName", "mdpad")
        .set("FileDescription", "mdpad Markdown editor")
        // Explorer leaves a program without a CompanyName out of the short
        // "Open with" submenu (it shows only in "Choose another app").
        // Same name as AppPublisher in packaging/windows/mdtools.iss.
        .set("CompanyName", "Ricardo Amaral")
        .set("LegalCopyright", "MIT License");
    if let Err(e) = res.compile() {
        // a missing resource compiler must not break the build
        println!("cargo:warning=mdpad icon not embedded: {e}");
    }
}
