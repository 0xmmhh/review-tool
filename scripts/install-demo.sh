#!/bin/sh
# Plays scripts/install.sh against a pretend Mac, to see what it looks like:
# every question, command preview, error and way out, without installing or
# changing anything. It is the real installer: only the functions that touch
# the system (sys_*) are replaced, so the screens are exactly the real ones.
#
#   sh scripts/install-demo.sh            pick a situation from a list
#   sh scripts/install-demo.sh 5          play situation 5
#   sh scripts/install-demo.sh 5 --yes    the same, with a flag for the installer
set -eu

here=$(cd "$(dirname "$0")" && pwd)
REVIEW_LIB=1
# shellcheck source=install.sh
. "$here/install.sh"
VERSION=v0.1.0-beta.1
BASE=https://github.com/0xmmhh/review-tool/releases/download/$VERSION

# --- the pretend system -----------------------------------------------------
S_GIT=1; S_CLT=1; S_GH=1; S_BREW=1; S_PORT=0; S_SIGNED=1
S_CLT_POLLS=0       # sys_clt calls until the Command Line Tools "finish"
S_FAIL=0            # 1: the install command fails; 2: only the first time
S_FAILED=0
S_NET=ok            # ok | fail
S_SUM=ok            # ok | bad
S_TTY=1
S_LOGIN=ok          # ok | fail
HASH=9f2c1d7a45be03a1c8d6e4f7b2a09d3e5c1f8a6b7d4e2f0a1b3c5d7e9f102468

DEMO_BOLD=""; DEMO_RST=""; DEMO_YLW=""
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
    DEMO_BOLD=$(printf '\033[1m'); DEMO_RST=$(printf '\033[0m'); DEMO_YLW=$(printf '\033[33m')
fi

nap() { sleep "${1:-0.4}"; }

sys_os() { echo Darwin; }
sys_arch() { echo arm64; }
sys_osver() { echo 15.2; }
sys_tty() { [ "$S_TTY" = 1 ] && (: </dev/tty) 2>/dev/null; }
sys_has() {
    case "$1" in
        git) [ "$S_GIT" = 1 ] ;;
        gh) [ "$S_GH" = 1 ] ;;
        port) [ "$S_PORT" = 1 ] ;;
        *) return 0 ;;
    esac
}
git_ready() { [ "$S_GIT" = 1 ]; }
sys_ver() {
    case "$1" in
        git) echo 2.45.1 ;;
        gh) echo 2.62.0 ;;
    esac
}
sys_clt() {
    if [ "$S_CLT_POLLS" -gt 0 ]; then
        S_CLT_POLLS=$((S_CLT_POLLS - 1))
        if [ "$S_CLT_POLLS" = 0 ]; then S_CLT=1; S_GIT=1; fi
    fi
    [ "$S_CLT" = 1 ]
}
sys_brew() {
    [ "$S_BREW" = 1 ] || return 1
    echo /opt/homebrew/bin/brew
}
sys_gh_signed_in() { [ "$S_SIGNED" = 1 ]; }
sys_sleep() { nap 0.1; }

# A failing install command, as Homebrew would report it.
demo_fails() {
    if [ "$S_FAIL" = 1 ] || { [ "$S_FAIL" = 2 ] && [ "$S_FAILED" = 0 ]; }; then
        S_FAILED=1
        return 0
    fi
    return 1
}

sys_run() {
    case "$1" in
        "xcode-select --install")
            echo "xcode-select: note: install requested for command line developer tools"
            nap
            S_CLT_POLLS=3
            ;;
        *"Homebrew/install"*)
            echo "==> Checking for \`sudo\` access (which may request your password)..."
            nap
            echo "==> This script will install:"
            echo "/opt/homebrew/bin/brew"
            nap 0.6
            echo "==> Downloading and installing Homebrew..."
            nap 0.8
            echo "==> Installation successful!"
            S_BREW=1
            ;;
        *"install gh")
            if demo_fails; then
                case "$1" in
                    sudo*) echo "Error: port: Failed to fetch gh-2.62.0: could not resolve host" >&2 ;;
                    *)
                        echo "==> Fetching downloads for: gh"
                        nap
                        echo "curl: (6) Could not resolve host: ghcr.io" >&2
                        echo "Error: gh: Failed to download resource \"gh_bottle_manifest\"" >&2
                        ;;
                esac
                return 1
            fi
            echo "==> Fetching downloads for: gh"
            nap
            echo "==> Pouring gh--2.62.0.arm64_sequoia.bottle.tar.gz"
            nap 0.6
            echo "/opt/homebrew/Cellar/gh/2.62.0: 213 files, 41.6MB"
            S_GH=1
            ;;
        *) echo "demo: no pretend output for: $1" >&2; return 1 ;;
    esac
}

sys_run_tty() {
    echo "? Where do you use GitHub? GitHub.com"
    echo "? What is your preferred protocol for Git operations on this host? HTTPS"
    echo "? Authenticate Git with your GitHub credentials? Yes"
    echo "? How would you like to authenticate GitHub CLI? Login with a web browser"
    nap
    echo "! First copy your one-time code: 4F2A-9C1D"
    echo "- Press Enter to open github.com in your browser..."
    nap 0.8
    if [ "$S_LOGIN" = fail ]; then
        echo "error: the login was cancelled" >&2
        return 1
    fi
    echo "✓ Authentication complete."
    echo "✓ Logged in as demo-user"
    S_SIGNED=1
}

sys_fetch() {
    nap 0.3
    if [ "$S_NET" = fail ]; then
        echo "curl: (6) Could not resolve host: github.com" >&2
        return 1
    fi
    if [ "${3:-}" != quiet ]; then
        i=0
        printf '  '
        while [ "$i" -lt 40 ]; do printf '#'; i=$((i + 1)); nap 0.03; done
        printf ' 100.0%%\n'
    fi
    case "$2" in
        */SHA256SUMS) printf '%s  Review-arm64.zip\n' "$HASH" >"$2" ;;
        *) echo demo >"$2" ;;
    esac
}
sys_sha256() {
    if [ "$S_SUM" = bad ]; then
        echo 00000000000000000000000000000000000000000000000000000000deadbeef
    else
        echo "$HASH"
    fi
}
sys_unzip() { mkdir -p "$2/Review.app"; }
sys_install_app() { nap; }

# --- the situations ---------------------------------------------------------

describe() {
    printf '\n  %s%s%s\n' "$DEMO_BOLD" "$1" "$DEMO_RST"
    printf '  %s\n' "$2"
}

scenario() {
    case "$1" in
        1) describe "1. Everything is already installed" \
            "git and gh are there and gh is signed in: the installer says little and installs Review."
            ;;
        2) describe "2. gh is missing, Homebrew is available" \
            "Answer y to install gh with brew, or n to see what happens when you decline."
            S_GH=0
            ;;
        3) describe "3. git and gh are missing (no Command Line Tools)" \
            "xcode-select opens an Apple window; the installer waits for it. Needs Homebrew for gh."
            S_GIT=0; S_CLT=0; S_GH=0; S_BREW=1; S_SIGNED=0
            ;;
        4) describe "4. gh is missing and there is no package manager" \
            "The installer offers Homebrew's own script, or leaves it to you."
            S_GH=0; S_BREW=0; S_SIGNED=0
            ;;
        5) describe "5. The install command fails (then works on the second try)" \
            "Pick r to run it again, c to continue without gh, q to quit."
            S_GH=0; S_FAIL=2
            ;;
        6) describe "6. gh is installed but not signed in" \
            "The installer offers gh auth login. Answer y, or n to do it later."
            S_SIGNED=0
            ;;
        7) describe "7. The login is cancelled" \
            "gh auth login fails; the installer carries on and says how to sign in later."
            S_SIGNED=0; S_LOGIN=fail
            ;;
        8) describe "8. The download fails (no network)" \
            "A clear error with where to look, and nothing is installed."
            S_NET=fail
            ;;
        9) describe "9. The checksum does not match" \
            "The file is refused and nothing is installed."
            S_SUM=bad
            ;;
        10) describe "10. No terminal to ask on (piped, no --yes)" \
            "It does not install git or gh and prints the commands to run yourself."
            S_GH=0; S_TTY=0
            ;;
        *) return 1 ;;
    esac
}

menu() {
    printf '\n  %sReview installer: demo%s\n' "$DEMO_BOLD" "$DEMO_RST"
    cat <<'MENU'
  Nothing here installs or changes anything. Pick a situation to play:

      1   Everything is already installed
      2   gh is missing, Homebrew is available
      3   git and gh are missing (no Command Line Tools)
      4   gh is missing and there is no package manager
      5   The install command fails (then works on the second try)
      6   gh is installed but not signed in
      7   The login is cancelled
      8   The download fails (no network)
      9   The checksum does not match
      10  No terminal to ask on (piped, no --yes)
      q   Quit

MENU
    printf '  Your choice: '
    IFS= read -r pick </dev/tty || exit 0
    case "$pick" in q|Q|"") exit 0 ;; esac
}

if [ "$#" -ge 1 ]; then
    pick=$1
    shift
else
    menu
fi
scenario "$pick" || { echo "demo: no situation \"$pick\" (1-10)" >&2; exit 2; }

printf '\n  %s%s DEMO: a pretend Mac, nothing is installed or changed %s\n' \
    "$DEMO_YLW" "-----" "-----$DEMO_RST"
code=0
(main "$@") || code=$?
printf '  %s%s DEMO ends here (the installer exited with %s) %s\n\n' \
    "$DEMO_YLW" "-----" "$code" "-----$DEMO_RST"
