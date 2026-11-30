#!/bin/sh
# Write the public tree: the project and nothing around it (T-170).
#   scripts/export-public.sh <empty-dir>
# Takes an allowlist of tracked files (no screenshots, docs, task cards,
# CLAUDE.md or dev scripts) and uses release/README.public.md as README.md.
# Then checks the tree for anything that must not be there.
set -eu
cd "$(dirname "$0")/.."
out=${1:?usage: export-public.sh <empty-dir>}
mkdir -p "$out"
[ -z "$(ls -A "$out")" ] || { echo "export: $out is not empty" >&2; exit 1; }

# What goes public.
KEEP="Cargo.toml Cargo.lock rustfmt.toml LICENSE .gitignore crates assets
scripts/bundle.sh scripts/check.sh scripts/install.sh scripts/install.ps1
.github/workflows/ci.yml .github/workflows/release.yml"

# shellcheck disable=SC2086
git ls-files -z -- $KEEP | xargs -0 tar -cf - | tar -xf - -C "$out"
cp release/README.public.md "$out/README.md"

# Nothing that belongs to the private workspace may come along.
bad=$(cd "$out" && find . -type f \( -name '*.png' -o -name '*.mp4' -o -name '*.gif' -o -name '*.mov' \
    -o -name 'CLAUDE.md' -o -name 'HANDOFF.md' -o -name 'INDEX.md' \) | grep -v '^./crates/ui/assets/' || true)
[ -z "$bad" ] || { echo "export: unexpected files:\n$bad" >&2; exit 1; }
if (cd "$out" && grep -rIlE '/Users/gibon|docs/|tasks/|HANDOFF|CLAUDE\.md|review-tool-handoff|shot\.sh' --exclude-dir=target --exclude=Cargo.lock .) | grep -q .; then
    echo "export: references to private files in:" >&2
    (cd "$out" && grep -rInE '/Users/gibon|docs/|tasks/|HANDOFF|CLAUDE\.md|review-tool-handoff|shot\.sh' --exclude-dir=target --exclude=Cargo.lock . | head -20) >&2
    exit 1
fi
echo "exported $(cd "$out" && find . -type f | wc -l | tr -d ' ') files to $out"
