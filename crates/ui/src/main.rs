// A release build on Windows is a GUI app: no console window behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ask;
mod assets;
mod avatars;
mod chrome;
mod components;
mod demo;
mod diffview;
mod fonts;
mod gallery;
mod markdown;
mod motion;
mod queue;
mod refs;
mod rows;
mod sandbox;
mod session;
mod settings;
mod settings_panel;
mod setup;
mod timeline;
mod transitions;
mod view;
mod worst;
mod yank;

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, point, prelude::*, px, size,
};

/// Launched from Finder or the Dock, the app gets launchd's bare PATH
/// (`/usr/bin:/bin:…`), so `gh` (Homebrew) and the agent (`~/.local/bin`)
/// are not found. Inside an `.app` bundle, take the login shell's PATH.
fn use_login_path() {
    let in_bundle = std::env::current_exe()
        .is_ok_and(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"));
    if !in_bundle {
        return;
    }
    if let Some(path) = agent::acp::login_path() {
        // SAFETY: first thing in `main`, before any other thread exists.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// Narrowest window. A tiled half of a 1280 pt screen is 640 pt, and a window
/// that cannot get that small sticks out past the screen edge (T-173).
const MIN_WINDOW_W: f32 = 560.;

fn main() {
    use_login_path();
    session::secure_app_dir();
    let app = Application::with_platform(gpui_platform::current_platform(false))
        .with_assets(assets::Assets);
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        fonts::register(cx);
        // GPUI hides the pointer on every key that types a letter (j, R…)
        // until the mouse moves; in a keyboard-driven app it kept vanishing
        // (user, 2026-11-28).
        cx.set_cursor_hide_mode(gpui::CursorHideMode::Never);
        cx.bind_keys([
            gpui::KeyBinding::new("tab", view::NextTabKey, Some(view::KEY_CONTEXT)),
            gpui::KeyBinding::new("shift-tab", view::PrevTabKey, Some(view::KEY_CONTEXT)),
        ]);
        // Text fields, the window's vibrancy and the toolkit follow the chosen
        // palette, whatever the system appearance is (T-131).
        chrome::apply_appearance(settings::theme().appearance, cx);
        // REVIEW_WINDOW=640x800 opens the window at that size (dev, to try narrow layouts).
        let (w, h) = std::env::var("REVIEW_WINDOW")
            .ok()
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or((1280., 800.));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        cx.spawn(async move |cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(MIN_WINDOW_W), px(520.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("review".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(14.), px(14.))),
                    }),
                    app_owns_titlebar_drag: true,
                    // Windows 11 draws Mica under the window; the macOS blur
                    // there is the older acrylic, which lags when moved.
                    window_background: if cfg!(windows) {
                        WindowBackgroundAppearance::MicaBackdrop
                    } else {
                        WindowBackgroundAppearance::Blurred
                    },
                    ..Default::default()
                },
                |window, cx| {
                    if std::env::args().any(|a| a == "--gallery") {
                        let view = cx.new(|_| gallery::Gallery::new());
                        return cx.new(|cx| gpui_component::Root::new(view, window, cx));
                    }
                    let (session, opts) = load_session();
                    let view = cx.new(|cx| view::AppView::new(session, opts, cx));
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

/// `review [--demo | --sandbox [--reset] | REPO [BASE]] [--offline]`.
///
/// The queue shows your GitHub PRs (unless `--demo`/`--offline`) and, when
/// there is one, the local review of REPO (default: the current directory).
fn load_session() -> (session::Session, view::Options) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let github = !flag("--offline") && !flag("--demo");
    // Old macOS passes `-psn_…` (process serial number) to bundled apps.
    let positional: Vec<&String> = args
        .iter()
        .filter(|a| !a.starts_with("--") && !a.starts_with("-psn_"))
        .collect();
    let local = |s: session::Session| {
        let has_local = !s.hunks.is_empty();
        (s, view::Options { github, has_local })
    };
    if flag("--demo") {
        return (
            session::Session::demo(),
            view::Options {
                github: false,
                has_local: true,
            },
        );
    }
    if flag("--sandbox") {
        let reset = flag("--reset");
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
        return local(session::Session::load(&repo, None).unwrap_or_else(|e| {
            eprintln!("review: {e}");
            std::process::exit(2);
        }));
    }
    match positional.first() {
        // An explicit repo must load.
        Some(repo) => local(
            session::Session::load(std::path::Path::new(repo.as_str()), positional.get(1).map(|s| s.as_str()))
                .unwrap_or_else(|e| {
                    eprintln!("review: {e}\nusage: review [--demo | --sandbox [--reset] | REPO [BASE]] [--offline]");
                    std::process::exit(2);
                }),
        ),
        // The current directory is optional: no repo just means no local row.
        None => local(
            session::Session::load(std::path::Path::new("."), None)
                .unwrap_or_else(|_| session::Session::empty()),
        ),
    }
}
