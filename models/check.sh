#!/usr/bin/env bash
# Repeat every check that the design rests on, which takes one to two minutes.
# A model has to hold with all its rules. Without any one of them, one of its claims has to break. And the
# case that it is about has to come up at all. A proof may have no gap and no axioms of its own.
# Usage: check.sh [how many at a time]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

say() { printf '%-5s %-14s %-24s %s\n' "$@"; }

# $1: the settings. $2: "all rules", "the case comes up", or the rule to switch off.
model() {
  local settings=$1 what=$2 module=${1%.cfg} label=$2 expected=breaks code=0 result=FAIL found steps scratch
  module=${module%%-*}
  scratch="$(mktemp -d)"
  # shellcheck disable=SC2064 # the folder's name is known now, and gone when the function ends
  trap "rm -rf '$scratch'" EXIT
  cp "$module.tla" "$scratch/"
  # The checker unpacks its own modules there. In a common folder one run reads what another only half wrote.
  mkdir "$scratch/java"
  case $what in
    "all rules") expected=holds && cp "$settings" "$scratch/$module.cfg" ;;
    "the case comes up")
      { sed '/^INVARIANT/d; /^PROPERT/d' "$settings" && echo "INVARIANT NeverSeen"; } >"$scratch/$module.cfg"
      ;;
    *) label="without $what" && sed "s/^  $what = TRUE\$/  $what = FALSE/" "$settings" >"$scratch/$module.cfg" ;;
  esac
  (cd "$scratch" && JAVA_TOOL_OPTIONS="-Xmx1500m -Djava.io.tmpdir=$scratch/java" \
    nice -n 15 tlc -workers 2 -deadlock "$module.tla") >"$scratch/out" 2>&1 || code=$?
  case $code in
    0)
      found="holds in $(sed -n 's/.* \([0-9]*\) distinct states found, 0 states.*/\1/p' "$scratch/out" | tail -1) states"
      [[ $expected == holds ]] && result=ok
      ;;
    12 | 13)
      steps=$(($(sed -n '/^State [0-9]*:/p' "$scratch/out" | wc -l) - 1))
      found="$(sed -nE 's/^Error: .* ([A-Za-z]+) (is|was) violated.*/\1/p' "$scratch/out" | head -1) breaks after $steps steps"
      [[ $expected == breaks ]] && result=ok
      ;;
    *) found="error $code: $(sed -n '/rror/p' "$scratch/out" | head -1)" ;;
  esac
  say "$result" "${settings%.cfg}" "$label" "$found"
  [[ $result == ok ]]
}

proof() {
  local all=ok out result line name
  out="$(nice -n 15 lean "$1" 2>&1)" || all=FAIL
  while IFS= read -r line; do
    result=ok
    case $line in
      *"does not depend on any axioms") ;;
      *"depends on axioms: "*)
        [[ -z "$(tr ',' '\n' <<<"${line#*[}" | tr -d '] ' | sed -E '/^(propext|(Classical\.)?choice|Quot\.sound)$/d')" ]] || result=FAIL
        ;;
      *) result=FAIL ;;
    esac
    [[ $result == ok ]] || all=FAIL
    name=${line#\'}
    say "$result" "${1%.lean}" "proof" "${name%%\'*}"
  done <<<"$out"
  [[ $all == ok ]]
}

if [[ ${1:-} == --one ]]; then
  case $2 in *.lean) proof "$2" ;; *) model "$2" "$3" ;; esac
  exit
fi

# elan loads Lean when it is needed for the first time, and says so. That is not a result.
lean --version >/dev/null 2>&1 || { echo "check.sh: lean does not start" >&2 && exit 1; }

{
  # The long ones first, so that nothing has to wait for them at the end.
  for settings in *.cfg; do printf '%s\0' "$settings" "all rules"; done
  for file in *.lean; do printf '%s\0' "$file" ""; done
  for settings in *.cfg; do
    sed '1,/^\\\* Rules/d; s/^ *\([A-Za-z]*\) = TRUE$/\1/' "$settings" | while IFS= read -r rule; do
      printf '%s\0' "$settings" "$rule"
    done
    [[ $settings == *-* ]] || printf '%s\0' "$settings" "the case comes up"
  done
} | xargs -0 -n 2 -P "${1:-2}" "$PWD/check.sh" --one
echo "All of it holds."
