//! Embedded assets: the Lucide icons the app uses (ISC, see
//! `assets/icons/LICENSE-LUCIDE`), redrawn with a 1.5px stroke to match
//! 1git's Phosphor outline icons.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// Every icon the app can draw. `path()` is what `svg().path(..)` loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    ArrowLeft,
    ArrowRight,
    Bot,
    Check,
    ChevronLeft,
    ChevronRight,
    ChevronsUpDown,
    CircleCheck,
    CornerDownLeft,
    GitPullRequest,
    Github,
    House,
    Inbox,
    MessageSquare,
    PanelLeft,
    RefreshCw,
    Search,
    Settings,
    SlidersHorizontal,
    Sparkles,
    Undo2,
    X,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::ArrowLeft => "icons/arrow-left.svg",
            Icon::ArrowRight => "icons/arrow-right.svg",
            Icon::Bot => "icons/bot.svg",
            Icon::Check => "icons/check.svg",
            Icon::ChevronLeft => "icons/chevron-left.svg",
            Icon::ChevronRight => "icons/chevron-right.svg",
            Icon::ChevronsUpDown => "icons/chevrons-up-down.svg",
            Icon::CircleCheck => "icons/circle-check.svg",
            Icon::CornerDownLeft => "icons/corner-down-left.svg",
            Icon::GitPullRequest => "icons/git-pull-request.svg",
            Icon::Github => "icons/github.svg",
            Icon::House => "icons/house.svg",
            Icon::Inbox => "icons/inbox.svg",
            Icon::MessageSquare => "icons/message-square.svg",
            Icon::PanelLeft => "icons/panel-left.svg",
            Icon::RefreshCw => "icons/refresh-cw.svg",
            Icon::Search => "icons/search.svg",
            Icon::Settings => "icons/settings.svg",
            Icon::SlidersHorizontal => "icons/sliders-horizontal.svg",
            Icon::Sparkles => "icons/sparkles.svg",
            Icon::Undo2 => "icons/undo-2.svg",
            Icon::X => "icons/x.svg",
        }
    }
}

fn embedded(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "icons/arrow-left.svg" => include_bytes!("../assets/icons/arrow-left.svg"),
        "icons/arrow-right.svg" => include_bytes!("../assets/icons/arrow-right.svg"),
        "icons/bot.svg" => include_bytes!("../assets/icons/bot.svg"),
        "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
        "icons/chevron-left.svg" => include_bytes!("../assets/icons/chevron-left.svg"),
        "icons/chevron-right.svg" => include_bytes!("../assets/icons/chevron-right.svg"),
        "icons/chevrons-up-down.svg" => include_bytes!("../assets/icons/chevrons-up-down.svg"),
        "icons/circle-check.svg" => include_bytes!("../assets/icons/circle-check.svg"),
        "icons/corner-down-left.svg" => include_bytes!("../assets/icons/corner-down-left.svg"),
        "icons/git-pull-request.svg" => include_bytes!("../assets/icons/git-pull-request.svg"),
        "icons/github.svg" => include_bytes!("../assets/icons/github.svg"),
        "icons/house.svg" => include_bytes!("../assets/icons/house.svg"),
        "icons/inbox.svg" => include_bytes!("../assets/icons/inbox.svg"),
        "icons/message-square.svg" => include_bytes!("../assets/icons/message-square.svg"),
        "icons/panel-left.svg" => include_bytes!("../assets/icons/panel-left.svg"),
        "icons/refresh-cw.svg" => include_bytes!("../assets/icons/refresh-cw.svg"),
        "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
        "icons/settings.svg" => include_bytes!("../assets/icons/settings.svg"),
        "icons/sliders-horizontal.svg" => include_bytes!("../assets/icons/sliders-horizontal.svg"),
        "icons/sparkles.svg" => include_bytes!("../assets/icons/sparkles.svg"),
        "icons/undo-2.svg" => include_bytes!("../assets/icons/undo-2.svg"),
        "icons/x.svg" => include_bytes!("../assets/icons/x.svg"),
        // Agent logos, drawn in their own colours with `img`.
        "logos/claude.svg" => include_bytes!("../assets/logos/claude.svg"),
        "logos/omp.svg" => include_bytes!("../assets/logos/omp.svg"),
        _ => return None,
    })
}

/// Serves the embedded icons to GPUI.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(embedded(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ALL_ICONS
            .iter()
            .map(|icon| icon.path())
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// Every icon, in file-name order.
pub const ALL_ICONS: &[Icon] = &[
    Icon::ArrowLeft,
    Icon::ArrowRight,
    Icon::Bot,
    Icon::Check,
    Icon::ChevronLeft,
    Icon::ChevronRight,
    Icon::ChevronsUpDown,
    Icon::CircleCheck,
    Icon::CornerDownLeft,
    Icon::GitPullRequest,
    Icon::Github,
    Icon::House,
    Icon::Inbox,
    Icon::MessageSquare,
    Icon::PanelLeft,
    Icon::RefreshCw,
    Icon::Search,
    Icon::Settings,
    Icon::SlidersHorizontal,
    Icon::Sparkles,
    Icon::Undo2,
    Icon::X,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_embedded_and_is_an_svg() {
        for icon in ALL_ICONS {
            let bytes = Assets
                .load(icon.path())
                .unwrap()
                .unwrap_or_else(|| panic!("{}", icon.path()));
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.contains("<svg"), "{icon:?}");
            // The GitHub mark is a filled logo; every outline icon uses 1.5px.
            if *icon != Icon::Github {
                assert!(text.contains("stroke-width=\"1.5\""), "{icon:?}");
            }
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
        for logo in ["logos/claude.svg", "logos/omp.svg"] {
            assert!(Assets.load(logo).unwrap().is_some(), "{logo}");
        }
        assert_eq!(Assets.list("icons/").unwrap().len(), ALL_ICONS.len());
    }
}
