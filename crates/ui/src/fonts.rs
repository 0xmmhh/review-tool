//! The fonts shipped inside the app: OpenMono (interface) and OpenMono Nerd
//! (code, with the Nerd Fonts icons), the default look (T-214, was Ioskeley),
//! SIL OFL (`assets/fonts/licenses`; the icon sets' own licences in
//! `OpenMonoNerd-glyphs`). Regular and Bold register with GPUI at start, so
//! they work where they are not installed. Other fonts are the user's to
//! install; Settings offers the installed ones.

use std::borrow::Cow;

use gpui::App;

macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!("../../../assets/fonts/", $file)) as &[u8]
    };
}

/// Add every bundled face to the text system.
pub fn register(cx: &mut App) {
    let faces: Vec<Cow<'static, [u8]>> = [
        // The default interface and code fonts (OFL, T-214).
        font!("OpenMono-Regular.ttf"),
        font!("OpenMono-Bold.ttf"),
        font!("OpenMonoNerd-Regular.ttf"),
        font!("OpenMonoNerd-Bold.ttf"),
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect();
    if let Err(e) = cx.text_system().add_fonts(faces) {
        eprintln!("review: could not add the bundled fonts: {e}");
    }
}
