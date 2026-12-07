//! Review queue model (v1-01, PROMPT §3.A): GitHub PRs grouped into
//! sections, plus the local working-tree review, with a keyboard selection.
//! Pure logic; `view/` renders it and `git` fetches it.

use std::collections::HashSet;

use git::{PrRef, QueueItem, QueueSection};

/// Rows shown per section before "Show N older".
pub const SECTION_LIMIT: usize = 5;

/// Where the queue's data currently comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueStatus {
    /// Nothing on screen yet; the first fetch is running.
    Loading,
    /// Shown from the disk cache (saved at unix `.0`); a refresh is running.
    Cached(u64),
    /// Fresh from GitHub.
    Fresh,
    /// The last fetch failed; whatever is on screen stays.
    Failed(String),
    /// GitHub is not used (`--demo`).
    Offline,
}

/// What a selectable row opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Local,
    Pr(PrRef),
}

/// One rendered row, in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Section {
        section: Option<QueueSection>,
        count: usize,
    },
    Local,
    /// Index into `QueueModel::items`.
    Item(usize),
    ShowOlder {
        section: QueueSection,
        hidden: usize,
    },
}

impl Row {
    fn selectable(&self) -> bool {
        matches!(self, Row::Local | Row::Item(_))
    }
}

/// Section titles exactly as in the videos.
pub fn section_title(section: Option<QueueSection>) -> &'static str {
    match section {
        None => "Local changes",
        Some(QueueSection::Yours) => "Your pull requests",
        Some(QueueSection::WaitingForYou) => "Waiting for you",
        Some(QueueSection::Reviewed) => "Reviewed by you",
        Some(QueueSection::Involved) => "Mentioned or commented",
    }
}

/// Display order: what waits for your review first (user's choice,
/// 2026-11-28; the video had yours first).
const ORDER: [QueueSection; 4] = [
    QueueSection::WaitingForYou,
    QueueSection::Reviewed,
    QueueSection::Yours,
    QueueSection::Involved,
];

#[derive(Debug, Clone)]
pub struct QueueModel {
    pub items: Vec<QueueItem>,
    pub status: QueueStatus,
    pub has_local: bool,
    /// Sections whose older rows are shown.
    pub expanded: HashSet<QueueSection>,
    /// Index among the selectable rows.
    pub selected: usize,
    /// `/`: only PRs whose title, repo or author contain this (T-117).
    pub filter: String,
}

impl QueueModel {
    pub fn new(has_local: bool, status: QueueStatus) -> Self {
        Self {
            items: Vec::new(),
            status,
            has_local,
            expanded: HashSet::new(),
            selected: 0,
            filter: String::new(),
        }
    }

    /// Replace the items, keeping the selection on the same PR if it is still there.
    pub fn set_items(&mut self, items: Vec<QueueItem>) {
        let keep = self.target();
        self.items = items;
        self.selected = keep
            .and_then(|t| {
                self.selectable()
                    .iter()
                    .position(|r| self.row_target(r) == Some(t.clone()))
            })
            .unwrap_or(0);
    }

    /// Open PR count (the "58 open pull requests" subtitle and `Queue · N`).
    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// All rows in display order.
    /// Whether item `it` passes the `/` filter.
    fn matches(&self, it: &QueueItem) -> bool {
        let f = self.filter.trim().to_lowercase();
        f.is_empty()
            || [
                it.title.as_str(),
                it.author.as_str(),
                it.pr.repo.as_str(),
                it.pr.owner.as_str(),
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(&f))
            || it.pr.number.to_string() == f.trim_start_matches('#')
    }

    /// Set the `/` filter; the selection goes back to the top.
    pub fn set_filter(&mut self, f: &str) {
        if self.filter != f {
            self.filter = f.to_string();
            self.selected = 0;
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let filtering = !self.filter.trim().is_empty();
        if self.has_local && !filtering {
            rows.push(Row::Section {
                section: None,
                count: 1,
            });
            rows.push(Row::Local);
        }
        for section in ORDER {
            let idx: Vec<usize> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| it.section == section && self.matches(it))
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                continue;
            }
            rows.push(Row::Section {
                section: Some(section),
                count: idx.len(),
            });
            let shown = if self.expanded.contains(&section) || filtering {
                idx.len()
            } else {
                idx.len().min(SECTION_LIMIT)
            };
            rows.extend(idx[..shown].iter().map(|&i| Row::Item(i)));
            if shown < idx.len() {
                rows.push(Row::ShowOlder {
                    section,
                    hidden: idx.len() - shown,
                });
            }
        }
        rows
    }

    fn selectable(&self) -> Vec<Row> {
        self.rows().into_iter().filter(Row::selectable).collect()
    }

    fn row_target(&self, row: &Row) -> Option<Target> {
        match row {
            Row::Local => Some(Target::Local),
            Row::Item(i) => self.items.get(*i).map(|it| Target::Pr(it.pr.clone())),
            _ => None,
        }
    }

    /// Whether `row` is the selected one.
    pub fn is_selected(&self, row: &Row) -> bool {
        self.selectable().get(self.selected) == Some(row)
    }

    /// Where the selected row sits in [`rows`](Self::rows), to scroll to it.
    pub fn selected_row_index(&self) -> Option<usize> {
        let selected = self.selectable().get(self.selected).cloned()?;
        self.rows().iter().position(|r| *r == selected)
    }

    /// `j` / `k`.
    pub fn move_selection(&mut self, delta: isize) {
        let n = self.selectable().len();
        if n == 0 {
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, n as isize - 1) as usize;
    }

    /// What `Enter` opens.
    pub fn target(&self) -> Option<Target> {
        self.selectable()
            .get(self.selected)
            .and_then(|r| self.row_target(r))
    }

    /// A click on `row`: it becomes the selected one. False when it cannot
    /// be selected (a heading, "Show N older").
    pub fn select(&mut self, row: &Row) -> bool {
        match self.selectable().iter().position(|r| r == row) {
            Some(pos) => {
                self.selected = pos;
                true
            }
            None => false,
        }
    }

    /// `p`: the first PR waiting for your review.
    pub fn select_first_waiting(&mut self) -> Option<Target> {
        let pos = self.selectable().iter().position(
            |r| matches!(r, Row::Item(i) if self.items[*i].section == QueueSection::WaitingForYou),
        )?;
        self.selected = pos;
        self.target()
    }

    /// "Show N older" for `section`.
    pub fn expand(&mut self, section: QueueSection) {
        self.expanded.insert(section);
    }

    pub fn item(&self, pr: &PrRef) -> Option<&QueueItem> {
        self.items.iter().find(|it| &it.pr == pr)
    }
}

/// Unix seconds of an RFC 3339 UTC timestamp like `2026-11-24T10:12:00Z`
/// (fractional seconds and offsets other than `Z` are tolerated/ignored).
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    // Days from civil (Howard Hinnant).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec)
}

/// The reverse of [`parse_rfc3339`]: `2026-12-07T10:00:00Z` (UTC).
pub fn format_rfc3339(unix: i64) -> String {
    let (days, rest) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// "2h ago", "11h ago", "2d ago", "2w ago" as in the queue rows.
pub fn relative_time(rfc3339: &str, now_unix: i64) -> String {
    let Some(t) = parse_rfc3339(rfc3339) else {
        return String::new();
    };
    let s = (now_unix - t).max(0);
    match s {
        0..60 => "now".to_string(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86_400 => format!("{}h ago", s / 3600),
        86_400..604_800 => format!("{}d ago", s / 86_400),
        604_800..2_592_000 => format!("{}w ago", s / 604_800),
        _ => format!("{}mo ago", s / 2_592_000),
    }
}

/// Avatar color for a repo: a stable pick from the video's palette
/// (green, teal, blue, red, violet, amber).
pub fn repo_color(repo: &str) -> u32 {
    const PALETTE: [u32; 6] = [0x4caf50, 0x1abc9c, 0x2196f3, 0xe53935, 0x9c6ade, 0xf2a03d];
    let h = repo.bytes().fold(2_166_136_261u32, |h, b| {
        (h ^ b as u32).wrapping_mul(16_777_619)
    });
    PALETTE[h as usize % PALETTE.len()]
}

/// `12345` as `12,345`: counts are never shown as a raw digit run.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `s` cut in the middle to at most `max` characters (`dependabot/ca…refresh`),
/// for text that differs at both ends: branches, paths, repository names.
pub fn middle(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max || max < 3 {
        return s.to_string();
    }
    let keep = max - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// A PR title for places that draw plain text: GitHub shows `code` spans
/// in titles, here the backticks would only show up as noise.
pub fn plain_title(title: &str) -> String {
    title.replace('`', "")
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_get_thousands_separators() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(12_345), "12,345");
        assert_eq!(count(1_234_567), "1,234,567");
    }

    #[test]
    fn middle_keeps_both_ends() {
        assert_eq!(middle("short", 10), "short");
        let m = middle("dependabot/cargo/crates/fff-nvim/lockfile-refresh", 20);
        assert_eq!(m.chars().count(), 20);
        assert!(m.starts_with("dependabot"));
        assert!(m.ends_with("refresh"));
        assert!(m.contains('…'));
        // Multi-byte text is cut on characters, never inside one.
        assert_eq!(middle("修正修正修正修正修正", 5).chars().count(), 5);
    }

    #[test]
    fn plain_title_drops_backticks() {
        assert_eq!(plain_title("use `LazyLock` here"), "use LazyLock here");
    }

    use super::*;

    fn item(n: u64, section: QueueSection) -> QueueItem {
        QueueItem {
            pr: PrRef::new("octo", "repo", n),
            title: format!("PR {n}"),
            author: "octo".into(),
            comments: 0,
            updated_at: "2026-11-24T10:00:00Z".into(),
            section,
            is_draft: false,
        }
    }

    #[test]
    fn rows_put_waiting_first_and_limit_to_five() {
        let mut q = QueueModel::new(true, QueueStatus::Fresh);
        let mut items = vec![item(1, QueueSection::WaitingForYou)];
        items.extend((10..17).map(|n| item(n, QueueSection::Yours)));
        q.set_items(items);
        let rows = q.rows();
        assert_eq!(
            rows[0],
            Row::Section {
                section: None,
                count: 1
            }
        );
        assert_eq!(rows[1], Row::Local);
        assert_eq!(
            rows[2],
            Row::Section {
                section: Some(QueueSection::WaitingForYou),
                count: 1
            }
        );
        assert_eq!(
            rows[4],
            Row::Section {
                section: Some(QueueSection::Yours),
                count: 7
            }
        );
        assert_eq!(
            rows[10],
            Row::ShowOlder {
                section: QueueSection::Yours,
                hidden: 2
            }
        );
        q.expand(QueueSection::Yours);
        assert!(!q.rows().iter().any(|r| matches!(r, Row::ShowOlder { .. })));
    }

    #[test]
    fn selection_moves_over_selectable_rows_and_survives_refresh() {
        let mut q = QueueModel::new(true, QueueStatus::Fresh);
        q.set_items(vec![
            item(1, QueueSection::Yours),
            item(2, QueueSection::Yours),
        ]);
        assert_eq!(q.target(), Some(Target::Local));
        q.move_selection(1);
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 1))));
        q.move_selection(5);
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 2))));
        q.move_selection(-9);
        assert_eq!(q.target(), Some(Target::Local));

        q.move_selection(2);
        // A refresh that puts a new PR first keeps the selection on #2.
        q.set_items(vec![
            item(3, QueueSection::Yours),
            item(1, QueueSection::Yours),
            item(2, QueueSection::Yours),
        ]);
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 2))));
    }

    #[test]
    fn rfc3339_formats_back_what_it_parses() {
        for t in [
            "2026-12-07T10:05:09Z",
            "2024-02-29T23:59:59Z",
            "1999-01-01T00:00:00Z",
        ] {
            assert_eq!(format_rfc3339(parse_rfc3339(t).unwrap()), t);
        }
    }

    #[test]
    fn a_click_selects_its_row_but_not_a_heading() {
        let mut q = QueueModel::new(true, QueueStatus::Fresh);
        q.set_items(vec![
            item(1, QueueSection::Yours),
            item(2, QueueSection::Yours),
        ]);
        let rows = q.rows();
        let second = rows
            .iter()
            .find(|r| matches!(r, Row::Item(i) if q.items[*i].pr.number == 2))
            .cloned()
            .unwrap();
        assert!(q.select(&second));
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 2))));
        let heading = rows.iter().find(|r| !r.selectable()).cloned().unwrap();
        assert!(!q.select(&heading));
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 2))));
    }

    #[test]
    fn p_selects_the_first_pr_waiting_for_you() {
        let mut q = QueueModel::new(false, QueueStatus::Fresh);
        q.set_items(vec![
            item(1, QueueSection::Yours),
            item(9, QueueSection::WaitingForYou),
        ]);
        assert_eq!(
            q.select_first_waiting(),
            Some(Target::Pr(PrRef::new("octo", "repo", 9)))
        );
        // Only your own PRs: nothing to jump to.
        let mut own = QueueModel::new(true, QueueStatus::Fresh);
        own.set_items(vec![item(4, QueueSection::Yours)]);
        assert_eq!(own.select_first_waiting(), None);
        let mut empty = QueueModel::new(false, QueueStatus::Fresh);
        assert_eq!(empty.select_first_waiting(), None);
    }

    #[test]
    fn rfc3339_and_relative_times() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(
            parse_rfc3339("2026-11-24T10:12:00.123Z").map(|t| t % 60),
            Some(0)
        );
        assert_eq!(parse_rfc3339("garbage"), None);
        let t = parse_rfc3339("2026-11-24T10:00:00Z").unwrap();
        assert_eq!(
            relative_time("2026-11-24T10:00:00Z", t + 2 * 3600),
            "2h ago"
        );
        assert_eq!(
            relative_time("2026-11-24T10:00:00Z", t + 11 * 3600),
            "11h ago"
        );
        assert_eq!(
            relative_time("2026-11-24T10:00:00Z", t + 2 * 86_400),
            "2d ago"
        );
        assert_eq!(
            relative_time("2026-11-24T10:00:00Z", t + 14 * 86_400),
            "2w ago"
        );
        assert_eq!(relative_time("2026-11-24T10:00:00Z", t + 30), "now");
    }

    #[test]
    fn repo_colors_are_stable() {
        assert_eq!(repo_color("fff"), repo_color("fff"));
    }

    #[test]
    fn the_filter_matches_title_repo_author_and_number() {
        let mut q = QueueModel::new(true, QueueStatus::Fresh);
        q.set_items(vec![
            item(4, QueueSection::Yours),
            item(9, QueueSection::WaitingForYou),
        ]);
        let shown = |q: &QueueModel| {
            q.rows()
                .iter()
                .filter(|r| matches!(r, Row::Item(_) | Row::Local))
                .count()
        };
        assert_eq!(shown(&q), 3);
        q.set_filter("#9");
        assert_eq!(shown(&q), 1);
        assert_eq!(q.target(), Some(Target::Pr(PrRef::new("octo", "repo", 9))));
        q.set_filter("OCTO");
        assert_eq!(shown(&q), 2, "the local review hides while filtering");
        q.set_filter("nothing like it");
        assert_eq!(shown(&q), 0);
        q.set_filter("");
        assert_eq!(shown(&q), 3);
    }
}

/// Whether `err` is GitHub being out of reach (no network, DNS, a timeout),
/// not a problem with the account: `gh` says `dial tcp …: i/o timeout`.
pub fn is_network_error(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    [
        "could not resolve",
        "no such host",
        "network",
        "timed out",
        "timeout",
        "dial tcp",
        "connection",
        "tls handshake",
    ]
    .iter()
    .any(|p| e.contains(p))
}

/// Whether `err` means GitHub is not set up here (no `gh`, or not signed
/// in): the Setup checklist fixes it, retrying does not.
pub fn needs_setup(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    ((e.contains("no such file") || e.contains("not found")) && e.contains("gh"))
        || e.contains("gh auth login")
        || e.contains("not logged")
        || e.contains("authentication")
        || e.contains("401")
}

/// A GitHub/gh failure in words a user can act on (T-091): missing CLI,
/// not logged in, offline; anything else is its first line.
pub fn friendly_error(err: &str) -> String {
    let e = err.to_ascii_lowercase();
    if (e.contains("no such file") || e.contains("not found")) && e.contains("gh") {
        format!(
            "The GitHub CLI (gh) is not installed: {}, then gh auth login",
            shell::platform::INSTALL_GH
        )
    } else if e.contains("gh auth login")
        || e.contains("not logged")
        || e.contains("authentication")
        || e.contains("401")
    {
        "Not signed in to GitHub".into()
    } else if is_network_error(err) {
        "GitHub is unreachable: check the connection".into()
    } else {
        err.lines()
            .next()
            .unwrap_or("unknown error")
            .trim()
            .to_string()
    }
}

#[cfg(test)]
mod friendly_tests {
    use super::friendly_error;

    #[test]
    fn common_gh_failures_say_what_to_do() {
        assert!(
            friendly_error("gh: No such file or directory (os error 2)")
                .contains(shell::platform::INSTALL_GH)
        );
        let login = "To get started with GitHub CLI, please run:  gh auth login";
        assert_eq!(friendly_error(login), "Not signed in to GitHub");
        assert!(super::needs_setup(login));
        assert!(super::needs_setup(
            "gh: No such file or directory (os error 2)"
        ));
        assert!(!super::needs_setup("error connecting to api.github.com"));
        let dial = "gh failed: Post \"https://api.github.com/graphql\": dial tcp 140.82.121.4:443: i/o timeout";
        assert_eq!(
            friendly_error(dial),
            "GitHub is unreachable: check the connection"
        );
        assert!(super::is_network_error(dial) && !super::needs_setup(dial));
        assert!(
            friendly_error("error connecting to api.github.com\ncould not resolve host")
                .contains("unreachable")
        );
        assert_eq!(friendly_error("boom\nstack"), "boom");
    }
}
