mod assets;
mod chrome;
mod components;
mod demo;
mod diffview;
mod gallery;
mod motion;
mod sandbox;
mod session;
mod syntax;
mod view;

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, point, prelude::*, px, size,
};

fn main() {
    let app = Application::with_platform(gpui_platform::current_platform(false))
        .with_assets(assets::Assets);
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        // Dark vibrant glass behind the window, as in the videos, whatever the
        // system appearance is.
        cx.set_window_appearance(Some(gpui::WindowAppearance::VibrantDark));
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.spawn(async move |cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(1100.), px(700.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("review".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(14.), px(14.))),
                    }),
                    app_owns_titlebar_drag: true,
                    window_background: WindowBackgroundAppearance::Blurred,
                    ..Default::default()
                },
                |window, cx| {
                    if std::env::args().any(|a| a == "--gallery") {
                        let view = cx.new(|_| gallery::Gallery::new());
                        return cx.new(|cx| gpui_component::Root::new(view, window, cx));
                    }
                    let session = load_session();
                    let view = cx.new(|cx| view::AppView::new(session, cx));
                    let focus = view.read(cx).focus.clone();
                    window.focus(&focus, cx);
                    cx.new(|cx| gpui_component::Root::new(view, window, cx))
                },
            )?;
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.activate(true);
    });
}

/// `ui [--demo | --gallery | --sandbox [--reset] | REPO [BASE]]` — defaults to the current directory.
fn load_session() -> session::Session {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--demo") {
        return session::Session::demo();
    }
    if args.iter().any(|a| a == "--sandbox") {
        let reset = args.iter().any(|a| a == "--reset");
        let dir = sandbox::default_dir();
        let repo = sandbox::ensure(&dir, reset).unwrap_or_else(|e| {
            eprintln!("review: {e}");
            std::process::exit(2);
        });
        eprintln!(
            "review: sandbox at {}{}",
            repo.display(),
            if reset { " (reset)" } else { "" }
        );
        return session::Session::load(&repo, None).unwrap_or_else(|e| {
            eprintln!("review: {e}");
            std::process::exit(2);
        });
    }
    let repo = args.first().map(String::as_str).unwrap_or(".");
    match session::Session::load(std::path::Path::new(repo), args.get(1).map(String::as_str)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("review: {e}\nusage: ui [--demo | --sandbox [--reset] | REPO [BASE]]");
            std::process::exit(2);
        }
    }
}
