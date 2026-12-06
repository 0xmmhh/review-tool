//! The fonts shipped inside the app: Ioskeley Mono (interface) and its
//! IoskeleyMonoTerm Nerd Font (code), the default look (T-200), SIL OFL
//! (`assets/fonts/licenses`). Regular and Bold register with GPUI at start,
//! so they work where they are not installed. Other fonts are the user's to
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
        // The default interface and code fonts (OFL, T-200).
        font!("IoskeleyMono-Regular.ttf"),
        font!("IoskeleyMono-Bold.ttf"),
        font!("IoskeleyMonoTermNerdFont-Regular.ttf"),
        font!("IoskeleyMonoTermNerdFont-Bold.ttf"),
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect();
    if let Err(e) = cx.text_system().add_fonts(faces) {
        eprintln!("review: could not add the bundled fonts: {e}");
    }
}
