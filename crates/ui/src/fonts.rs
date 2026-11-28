//! Nerd Fonts shipped inside the app (T-145): patched monospace families with
//! icon glyphs, SIL OFL licensed (licences in `assets/fonts/licenses`). Each
//! comes as Regular and Bold; they register with GPUI at start, so they work
//! on a Mac that has none of them installed.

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
        font!("JetBrainsMonoNerdFont-Regular.ttf"),
        font!("JetBrainsMonoNerdFont-Bold.ttf"),
        font!("GeistMonoNerdFont-Regular.otf"),
        font!("GeistMonoNerdFont-Bold.otf"),
        font!("MonaspiceNeNerdFont-Regular.otf"),
        font!("MonaspiceNeNerdFont-Bold.otf"),
        font!("CommitMonoNerdFont-Regular.otf"),
        font!("CommitMonoNerdFont-Bold.otf"),
        font!("0xProtoNerdFont-Regular.ttf"),
        font!("0xProtoNerdFont-Bold.ttf"),
        font!("VictorMonoNerdFont-Regular.ttf"),
        font!("VictorMonoNerdFont-Bold.ttf"),
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect();
    if let Err(e) = cx.text_system().add_fonts(faces) {
        eprintln!("review: could not add the bundled fonts: {e}");
    }
}
