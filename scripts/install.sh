#!/bin/sh
# Review installer for macOS (T-170, T-184).
#   curl -fsSL https://github.com/0xmmhh/review-tool/releases/latest/download/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --yes        (no questions)
#
# Checks for git and the GitHub CLI (gh) first. If one is missing it finds a
# package manager, shows the exact command it would run and asks before running
# it. Then it downloads Review, checks it against SHA256SUMS and puts
# Review.app in ~/Applications and a `review` command in ~/.local/bin.
# Nothing on your computer changes before you answer "y".
#
# Flags:  -y, --yes   answer yes to every question
#         --no-deps   skip the git / gh check
#         -h, --help  this text
# Environment, for tests and forks: REVIEW_YES=1, REVIEW_REPO, REVIEW_VERSION,
# REVIEW_BASE_URL, REVIEW_APPS_DIR, REVIEW_BIN_DIR, NO_COLOR.
# scripts/install-demo.sh plays this very script against a pretend system.
set -eu

REPO=${REVIEW_REPO:-0xmmhh/review-tool}
# The release workflow writes the tag here, since /latest skips prereleases.
VERSION=${REVIEW_VERSION:-latest}
case "$VERSION" in
    latest) RELEASE=latest/download ;;
    *) RELEASE=download/$VERSION ;;
esac
BASE=${REVIEW_BASE_URL:-https://github.com/$REPO/releases/$RELEASE}
APPS=${REVIEW_APPS_DIR:-$HOME/Applications}
BIN=${REVIEW_BIN_DIR:-$HOME/.local/bin}

ASSUME_YES=${REVIEW_YES:-0}
SKIP_DEPS=0
INTERACTIVE=0
CHOICE=""

# ---------------------------------------------------------------------------
# The system, behind small functions: scripts/install-demo.sh replaces them
# to play the installer without touching anything.
# ---------------------------------------------------------------------------

sys_os() { uname -s; }
sys_arch() { uname -m; }
sys_osver() { sw_vers -productVersion 2>/dev/null || true; }
sys_has() { command -v "$1" >/dev/null 2>&1; }
sys_ver() { "$1" --version 2>/dev/null | awk 'NR==1 { print $3 }'; }
# The Command Line Tools (macOS' /usr/bin/git is a stub until they are there).
sys_clt() { xcode-select -p >/dev/null 2>&1; }
sys_brew() {
    if command -v brew >/dev/null 2>&1; then command -v brew; return 0; fi
    for b in /opt/homebrew/bin/brew /usr/local/bin/brew; do
        if [ -x "$b" ]; then echo "$b"; return 0; fi
    done
    return 1
}
sys_run() { sh -c "$1"; }
sys_run_tty() { sh -c "$1" </dev/tty; }
sys_gh_signed_in() { gh auth status >/dev/null 2>&1; }
# sys_fetch URL FILE [quiet]
sys_fetch() {
    if [ -t 1 ] && [ "${3:-}" != quiet ]; then
        curl -fL -# "$1" -o "$2"
    else
        curl -fsSL "$1" -o "$2"
    fi
}
sys_sha256() { shasum -a 256 "$1" | awk '{ print $1 }'; }
sys_unzip() { ditto -x -k "$1" "$2"; }
# sys_install_app EXTRACTED_DIR
sys_install_app() {
    xattr -dr com.apple.quarantine "$1/Review.app" 2>/dev/null || true
    mkdir -p "$APPS" "$BIN"
    rm -rf "$APPS/Review.app"
    mv "$1/Review.app" "$APPS/Review.app"
    ln -sf "$APPS/Review.app/Contents/MacOS/review" "$BIN/review"
}
sys_sleep() { sleep "$1"; }
# Is there a terminal to ask on? (also when the script itself is piped in)
sys_tty() { (: </dev/tty) 2>/dev/null; }

# ---------------------------------------------------------------------------
# What the user sees
# ---------------------------------------------------------------------------

setup_ui() {
    if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
        BOLD=$(printf '\033[1m'); DIM=$(printf '\033[2m'); RST=$(printf '\033[0m')
        RED=$(printf '\033[31m'); GRN=$(printf '\033[32m'); YLW=$(printf '\033[33m')
        CYN=$(printf '\033[36m')
    else
        BOLD=""; DIM=""; RST=""; RED=""; GRN=""; YLW=""; CYN=""
    fi
    case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
        *UTF-8*|*utf-8*|*UTF8*|*utf8*)
            T_OK="✓"; T_BAD="✗"; T_WARN="!"; T_INFO="•"; T_ASK="?"
            BOX_TL="╭"; BOX_TR="╮"; BOX_BL="╰"; BOX_BR="╯"; BOX_H="─"; BOX_V="│" ;;
        *)
            T_OK="+"; T_BAD="x"; T_WARN="!"; T_INFO="*"; T_ASK="?"
            BOX_TL="+"; BOX_TR="+"; BOX_BL="+"; BOX_BR="+"; BOX_H="-"; BOX_V="|" ;;
    esac
}

say() { printf '  %s\n' "$*"; }
blank() { printf '\n'; }
section() { blank; printf '  %s%s%s\n' "$BOLD" "$*" "$RST"; }
ok() { printf '  %s%s%s %s\n' "$GRN" "$T_OK" "$RST" "$*"; }
bad() { printf '  %s%s%s %s\n' "$RED" "$T_BAD" "$RST" "$*"; }
warn() { printf '  %s%s%s %s\n' "$YLW" "$T_WARN" "$RST" "$*"; }
note() { printf '  %s%s %s%s\n' "$DIM" "$T_INFO" "$*" "$RST"; }

# boxrow TEXT [STYLE]: one padded line inside the banner
boxrow() {
    printf '  %s%s%s %s%-48s%s %s%s%s\n' "$DIM" "$BOX_V" "$RST" "${2:-}" "$1" "$RST" "$DIM" "$BOX_V" "$RST"
}

banner() {
    line=""
    i=0
    while [ "$i" -lt 50 ]; do line="$line$BOX_H"; i=$((i + 1)); done
    blank
    printf '  %s%s%s%s%s\n' "$DIM" "$BOX_TL" "$line" "$BOX_TR" "$RST"
    boxrow "Review" "$BOLD"
    boxrow "Review GitHub pull requests with the keyboard"
    printf '  %s%s%s%s%s\n' "$DIM" "$BOX_BL" "$line" "$BOX_BR" "$RST"
}

# show_cmd COMMAND...: each command, as it will be typed.
show_cmd() {
    blank
    if [ "$INTERACTIVE" = 1 ] || [ "$ASSUME_YES" = 1 ]; then
        say "This will run on your computer:"
    else
        say "This would install it:"
    fi
    blank
    for c in "$@"; do
        printf '      %s$%s %s%s%s\n' "$DIM" "$RST" "$BOLD$CYN" "$c" "$RST"
    done
    blank
}

# readline PROMPT -> ANSWER (from the terminal, also when stdin is a pipe)
readline() {
    printf '%s' "$1"
    IFS= read -r ANSWER </dev/tty || return 1
}

# ask QUESTION y|n -> 0 for yes, 1 for no
ask() {
    if [ "$ASSUME_YES" = 1 ]; then
        printf '  %s%s%s %s %s[yes, --yes]%s\n' "$CYN" "$T_ASK" "$RST" "$1" "$DIM" "$RST"
        return 0
    fi
    [ "$INTERACTIVE" = 1 ] || return 1
    case "$2" in y) hint="[Y/n]" ;; *) hint="[y/N]" ;; esac
    while :; do
        readline "  $CYN$T_ASK$RST $1 $hint " || return 1
        case "${ANSWER:-$2}" in
            [Yy]|[Yy][Ee][Ss]) return 0 ;;
            [Nn]|[Nn][Oo]) return 1 ;;
            *) say "Please answer y or n." ;;
        esac
    done
}

# choose QUESTION KEY LABEL [KEY LABEL ...] -> CHOICE (one of the keys)
# With --yes a failed step quits; with no terminal it carries on.
choose() {
    q=$1
    shift
    first=$1
    if [ "$ASSUME_YES" = 1 ]; then CHOICE=q; return 0; fi
    if [ "$INTERACTIVE" != 1 ]; then CHOICE=c; return 0; fi
    blank
    say "$q"
    keys=""
    while [ "$#" -ge 2 ]; do
        printf '      %s%s%s  %s\n' "$BOLD" "$1" "$RST" "$2"
        keys="$keys$1"
        shift 2
    done
    while :; do
        readline "  $CYN$T_ASK$RST Your choice [$first]: " || { CHOICE=q; return 0; }
        CHOICE=$(printf '%s' "${ANSWER:-$first}" | cut -c1 | tr 'A-Z' 'a-z')
        case "$keys" in
            *"$CHOICE"*) return 0 ;;
            *) say "Please type one of: $keys" ;;
        esac
    done
}

quit() {
    blank
    say "Stopped here. You can run the installer again any time."
    exit 1
}

fail() {
    blank
    bad "$1"
    [ -z "${2:-}" ] || say "  $2"
    blank
    exit 1
}

# pause MESSAGE: wait for Enter (or, unattended, a moment).
pause() {
    if [ "$INTERACTIVE" = 1 ] && [ "$ASSUME_YES" != 1 ]; then
        readline "  $CYN$T_ASK$RST $1 " || true
    fi
}

usage() {
    cat <<'EOF'
Review installer for macOS.

  curl -fsSL <release>/install.sh | sh
  curl -fsSL <release>/install.sh | sh -s -- --yes

  -y, --yes    answer yes to every question
  --no-deps    skip the git / gh check
  -h, --help   this text
EOF
}

# ---------------------------------------------------------------------------
# Steps
# ---------------------------------------------------------------------------

git_ready() {
    sys_has git || return 1
    # Without the Command Line Tools /usr/bin/git only opens an install dialog.
    if [ "$(sys_os)" = Darwin ] && [ "$(command -v git)" = /usr/bin/git ] && ! sys_clt; then
        return 1
    fi
    return 0
}

report_deps() {
    if git_ready; then ok "git  $(sys_ver git)"; else bad "git  not found"; fi
    if sys_has gh; then
        ok "gh   $(sys_ver gh)"
    else
        bad "gh   not found   ${DIM}the GitHub CLI: Review reads GitHub through it${RST}"
    fi
}

# run_step COMMAND -> 0 done, 1 skipped after a failure
run_step() {
    while :; do
        blank
        note "Running: $1"
        if sys_run "$1" </dev/null; then
            ok "Finished"
            return 0
        else
            code=$?
        fi
        blank
        bad "That command failed (exit code $code)."
        choose "What would you like to do?" \
            r "Run it again" \
            c "Continue without it" \
            q "Quit the installer"
        case "$CHOICE" in
            r) continue ;;
            c) return 1 ;;
            *) quit ;;
        esac
    done
}

wait_for_clt() {
    blank
    say "A window opened: it installs Apple's Command Line Tools (this includes git)."
    say "Follow it, then come back here."
    if [ "$INTERACTIVE" = 1 ] && [ "$ASSUME_YES" != 1 ]; then
        while ! sys_clt; do
            pause "Press Enter when the installation has finished (Ctrl-C stops)."
            sys_clt || warn "Not finished yet."
        done
    else
        waited=0
        while ! sys_clt && [ "$waited" -lt 900 ]; do
            sys_sleep 5
            waited=$((waited + 5))
        done
    fi
}

step_deps() {
    section "Checking what Review needs"
    need_git=0
    need_gh=0
    git_ready || need_git=1
    sys_has gh || need_gh=1
    report_deps
    if [ "$need_git" = 0 ] && [ "$need_gh" = 0 ]; then
        return 0
    fi

    blank
    if [ "$need_git" = 1 ] && [ "$need_gh" = 1 ]; then
        say "Missing: git and gh."
    elif [ "$need_git" = 1 ]; then
        say "Missing: git."
    else
        say "Missing: gh."
    fi

    # The commands, in the order they would run.
    cmd_git=""
    cmd_pm=""
    cmd_gh=""
    brew_path=""
    pm=none
    if brew_path=$(sys_brew); then
        pm=brew
        ok "Package manager: Homebrew ${DIM}($brew_path)${RST}"
    elif sys_has port; then
        pm=port
        ok "Package manager: MacPorts"
    elif [ "$need_gh" = 1 ]; then
        warn "No package manager found (looked for Homebrew and MacPorts)."
    fi

    [ "$need_git" = 1 ] && cmd_git="xcode-select --install"
    if [ "$need_gh" = 1 ]; then
        case "$pm" in
            brew) cmd_gh="brew install gh" ;;
            port) cmd_gh="sudo port install gh" ;;
            none) offer_homebrew ;;
        esac
    fi

    count=0
    for c in "$cmd_git" "$cmd_pm" "$cmd_gh"; do
        [ -z "$c" ] || count=$((count + 1))
    done
    if [ "$count" = 0 ]; then
        finish_deps 0
        return 0
    fi

    # What will run, word for word, before anything does.
    set --
    [ -z "$cmd_git" ] || set -- "$@" "$cmd_git"
    [ -z "$cmd_pm" ] || set -- "$@" "$cmd_pm"
    [ -z "$cmd_gh" ] || set -- "$@" "$cmd_gh"
    show_cmd "$@"
    [ -z "$cmd_git" ] || note "xcode-select opens a window from Apple; it can take a few minutes."
    [ -z "$cmd_pm" ] || note "That is Homebrew's own installer; it may ask for your password."
    if [ "$count" = 1 ]; then q="Run it now?"; else q="Run these $count commands now?"; fi
    if ask "$q" y; then
        if [ -n "$cmd_git" ]; then
            if run_step "$cmd_git"; then wait_for_clt; fi
        fi
        if [ -n "$cmd_pm" ]; then
            if run_step "$cmd_pm"; then
                PATH="$(dirname "$brew_path"):$PATH"
                export PATH
            else
                cmd_gh=""
            fi
        fi
        if [ -n "$cmd_gh" ]; then
            run_step "$cmd_gh" || true
        fi
    else
        blank
        if [ "$INTERACTIVE" = 1 ]; then
            say "Skipped. To do it yourself later:"
        else
            say "Not asked (no terminal to answer on; --yes runs it). To do it yourself:"
        fi
        blank
        for c in "$@"; do
            printf '      %s$%s %s\n' "$DIM" "$RST" "$c"
        done
        finish_deps 0
        return 0
    fi
    finish_deps 1
}

# finish_deps RAN: after commands ran, look again; either way say what is still missing.
finish_deps() {
    if [ "$1" = 1 ]; then
        section "Checking again"
        report_deps
    fi
    if ! git_ready || ! sys_has gh; then
        blank
        warn "Without gh, Review works for local repositories but not for GitHub"
        say "  pull requests (https://cli.github.com). Everything needs git."
    fi
}

# No package manager: offer Homebrew's own installer, or leave it to the user.
offer_homebrew() {
    choose "How do you want to get gh?" \
        h "Install Homebrew first (its official script), then gh" \
        m "I will install it myself (https://cli.github.com)" \
        s "Skip gh for now"
    case "$CHOICE" in
        h)
            cmd_pm='/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"'
            if [ "$(sys_arch)" = arm64 ]; then
                brew_path=/opt/homebrew/bin/brew
            else
                brew_path=/usr/local/bin/brew
            fi
            cmd_gh="$brew_path install gh"
            ;;
        m)
            blank
            say "Install it from https://cli.github.com, then run this installer again."
            ;;
        *) ;;
    esac
}

step_login() {
    sys_has gh || return 0
    if sys_gh_signed_in; then
        section "GitHub sign-in"
        ok "gh is signed in to github.com"
        return 0
    fi
    section "GitHub sign-in"
    warn "gh is not signed in to github.com."
    say "Review reads your pull requests through gh, so it needs you signed in."
    show_cmd "gh auth login"
    note "It asks a few questions and opens your browser. Review never sees the token."
    if ask "Sign in now?" y; then
        if sys_run_tty "gh auth login"; then
            ok "Signed in"
        else
            warn "Sign-in did not finish. Run  gh auth login  when you are ready."
        fi
    else
        say "Later: run  gh auth login  (Review also reminds you on its first start)."
    fi
}

step_install() {
    ZIP="Review-$ARCH.zip"
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT

    section "Installing Review $VERSION"
    note "From $BASE"
    sys_fetch "$BASE/$ZIP" "$tmp/$ZIP" ||
        fail "Could not download $ZIP." \
            "Check your connection, or the releases page: https://github.com/$REPO/releases"
    ok "Downloaded $ZIP"
    sys_fetch "$BASE/SHA256SUMS" "$tmp/SHA256SUMS" quiet ||
        fail "Could not download SHA256SUMS." "Nothing was installed."

    want=$(grep " $ZIP\$" "$tmp/SHA256SUMS" | awk '{ print $1 }' || true)
    [ -n "$want" ] || fail "$ZIP is not in SHA256SUMS." "Nothing was installed."
    have=$(sys_sha256 "$tmp/$ZIP")
    if [ "$want" != "$have" ]; then
        fail "The checksum of $ZIP does not match SHA256SUMS." \
            "The file may be damaged or replaced. Nothing was installed."
    fi
    ok "Checksum matches SHA256SUMS ${DIM}($(printf '%s' "$have" | cut -c1-12)...)${RST}"

    sys_unzip "$tmp/$ZIP" "$tmp/out"
    [ -d "$tmp/out/Review.app" ] || fail "The archive has no Review.app." "Nothing was installed."
    sys_install_app "$tmp/out"
    ok "Installed $APPS/Review.app"
    ok "Linked   $BIN/review"
}

finish() {
    section "Done"
    say "Open Review:   ${BOLD}open \"$APPS/Review.app\"${RST}"
    case ":$PATH:" in
        *":$BIN:"*) say "Or in a terminal: ${BOLD}review${RST}" ;;
        *) say "To use the  review  command, add $BIN to your PATH." ;;
    esac
    say "On its first start Review checks GitHub sign-in and your AI agent (optional)."
    blank
}

main() {
    setup_ui
    for a in "$@"; do
        case "$a" in
            -y|--yes) ASSUME_YES=1 ;;
            --no-deps) SKIP_DEPS=1 ;;
            -h|--help) usage; exit 0 ;;
            *) echo "install: unknown option $a (try --help)" >&2; exit 2 ;;
        esac
    done
    if sys_tty; then INTERACTIVE=1; fi

    if [ "$(sys_os)" != Darwin ]; then
        fail "This script installs the macOS app." \
            "On Windows run install.ps1 (see the README). Linux builds are not published yet."
    fi
    case "$(sys_arch)" in
        arm64) ARCH=arm64 ;;
        x86_64) ARCH=x86_64 ;;
        *) fail "Unsupported CPU: $(sys_arch)" ;;
    esac

    banner
    blank
    say "Version  $VERSION"
    say "System   macOS $(sys_osver) ($ARCH)"
    if [ "$ASSUME_YES" = 1 ]; then
        say "Mode     --yes: no questions"
    elif [ "$INTERACTIVE" = 1 ]; then
        say "Mode     asks before it changes anything"
    else
        say "Mode     no terminal to ask on: it will not install git or gh"
    fi

    [ "$SKIP_DEPS" = 1 ] || step_deps
    step_login
    step_install
    finish
}

[ "${REVIEW_LIB:-}" = 1 ] || main "$@"
