#!/usr/bin/env bash
# Collects the licenses of everything that comes with SPOOL and was made by others.
# Usage: packaging/notices.sh <file>. Needs cargo-about.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

part() { printf '%.0s=' {1..78} && printf '\n%s\n\n' "$1" && cat "$2" && echo; }

{
  cat <<'END'
SPOOL has the MIT license. It comes with the following parts that others have made, each with its own license.

END
  part "Inter, the letters of the app: https://github.com/rsms/inter" crates/app/static/fonts/inter-licence.txt
  part "JetBrains Mono, its numbers: https://github.com/JetBrains/JetBrainsMono" crates/app/static/fonts/mono-licence.txt
  part "ha-bambulab, what the printer's messages mean: https://github.com/greghesp/ha-bambulab" packaging/notices/ha-bambulab.txt
  part "go2rtc, the live picture: https://github.com/AlexxIT/go2rtc" packaging/notices/go2rtc.txt
  cargo about generate --workspace --config packaging/notices/about.toml packaging/notices/about.hbs </dev/null
} >"$1"
