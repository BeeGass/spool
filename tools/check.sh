#!/usr/bin/env bash
# Checks everything that is not Rust: documents, scripts, workflows, and the libraries that others have made.
# `nix develop .#checks --command tools/check.sh` has all the programs for it. CI runs the same.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

files() { git ls-files --cached --others --exclude-standard -- "$@"; }

echo "Scripts"
files '*.sh' | xargs shellcheck
echo "Workflows"
actionlint
zizmor --quiet --offline .github
echo "Documents"
files '*.md' | xargs markdownlint-cli2
files '*.md' | xargs lychee --offline --include-fragments --no-progress --quiet
echo "The version in the documents"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
old=$(files '*.md' | xargs grep -HnoE '(spool[-_:]|spool/v|download/v)[0-9]+\.[0-9]+\.[0-9]+' | grep -vF "$version" || true)
[ -z "$old" ] || { printf 'Cargo.toml has %s, and these have another one:\n%s\n' "$version" "$old" >&2 && exit 1; }
echo "Libraries of others"
cargo deny --locked check --hide-inclusion-graph
echo "Nix"
files '*.nix' | xargs nixpkgs-fmt --check
echo "All of it is fine."
