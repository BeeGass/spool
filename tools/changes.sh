#!/usr/bin/env bash
# Prints what CHANGELOG.md says about a version, for the page of its release.
# Usage: tools/changes.sh <version>
set -euo pipefail
awk -v start="## $1 " '
  index($0, start) == 1 { found = 1; next }
  found && /^## / { exit }
  found { print }
  END { exit !found }
' "$(dirname "${BASH_SOURCE[0]}")/../CHANGELOG.md"
