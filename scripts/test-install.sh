#!/bin/sh
# Plays every situation of scripts/install-demo.sh without a terminal and
# checks how the installer ended and what it said. Nothing is installed.
set -eu
cd "$(dirname "$0")"
export NO_COLOR=1 LANG=en_US.UTF-8

fails=0
# play SITUATION FLAG EXIT TEXT: the installer must exit with EXIT and print TEXT.
play() {
    out=$(sh install-demo.sh "$1" ${2:+"$2"} </dev/null 2>&1) || true
    if ! printf '%s\n' "$out" | grep -q "the installer exited with $3"; then
        echo "FAIL situation $1 $2: did not exit with $3"
        fails=$((fails + 1))
    fi
    if ! printf '%s\n' "$out" | grep -q -- "$4"; then
        echo "FAIL situation $1 $2: no \"$4\" in the output"
        fails=$((fails + 1))
    fi
}

sh -n install.sh
sh -n install-demo.sh
play 1 "" 0 "Installed .*Review.app"
play 2 "" 0 "Not asked"
play 2 --yes 0 "Checking again"
play 3 --yes 0 "Command Line Tools"
play 4 --yes 0 "No package manager found"
play 5 --yes 1 "That command failed"
play 6 "" 0 "gh auth login"
play 7 --yes 0 "Sign-in did not finish"
play 8 "" 1 "Could not download"
play 9 "" 1 "does not match"
play 10 "" 0 "Not asked"

if [ "$fails" -ne 0 ]; then
    echo "$fails installer check(s) failed"
    exit 1
fi
echo "installer: all situations behave"
