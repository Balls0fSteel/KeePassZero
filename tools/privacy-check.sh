#!/bin/sh
# Privacy guard for commits and pushes. A net under the human review, not a replacement.
#
#   tools/privacy-check.sh --staged           check what is staged          (pre-commit)
#   tools/privacy-check.sh --message FILE     check a commit message        (commit-msg)
#   tools/privacy-check.sh --commits          check commit ids from stdin   (pre-push)
#   tools/privacy-check.sh --range A..B       check every commit in a range
#
# Offending lines are hidden unless --show is given or PRIVACY_CHECK_SHOW=1 is set.
#
# The rules below are generic. Strings that are personal to you (names, addresses, host
# names) go into .git/info/privacy-patterns, one extended regular expression per line,
# '#' for comments. Git never tracks that file.
#
# A line that must break a rule on purpose ends with the marker:  privacy-check: allow

set -u
LC_ALL=C
export LC_ALL

usage() {
  echo "usage: privacy-check.sh (--staged | --message FILE | --commits | --range A..B) [--show]" >&2
  exit 2
}

show=${PRIVACY_CHECK_SHOW:-0}
mode=
arg=
while [ $# -gt 0 ]; do
  case "$1" in
    --staged) mode=staged ;;
    --commits) mode=commits ;;
    --message | --range)
      [ $# -ge 2 ] || usage
      mode=${1#--}
      arg=$2
      shift
      ;;
    --show) show=1 ;;
    *) usage ;;
  esac
  shift
done
[ -n "$mode" ] || usage

common=$(git rev-parse --git-common-dir 2>/dev/null) || {
  echo "privacy-check: not inside a Git repository" >&2
  exit 2
}
local_patterns=$common/info/privacy-patterns
tmp=$(mktemp -d "${TMPDIR:-/tmp}/privacy-check.XXXXXX") || exit 2
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
findings=0
MARKER='privacy-check: allow'

# finding CONTEXT LABEL FILE   (FILE holds "where:text" lines)
finding() {
  findings=$((findings + 1))
  if [ "$show" = 1 ]; then
    printf '  %s: %s\n' "$1" "$2" >&2
    sed 's/^/      /' "$3" >&2
  else
    printf '  %s: %s, in: %s\n' "$1" "$2" "$(cut -d: -f1 "$3" | sort -u | tr '\n' ' ')" >&2
  fi
}

# rule CONTEXT FILE LABEL REGEX [ALLOWED] [-i]
# Reports lines of FILE that match REGEX once text matching ALLOWED has been removed.
rule() {
  r_in=$2
  if [ -n "${5-}" ]; then
    ALLOWED=$5 awk '{ gsub(ENVIRON["ALLOWED"], ""); print }' "$2" >"$tmp/cleaned"
    r_in=$tmp/cleaned
  fi
  grep -v -F -e "$MARKER" "$r_in" | grep -E ${6-} -e "$4" >"$tmp/hits" 2>/dev/null
  [ -s "$tmp/hits" ] && finding "$1" "$3" "$tmp/hits"
  return 0
}

# scan_local CONTEXT FILE: the owner's own patterns
scan_local() {
  [ -f "$local_patterns" ] || return 0
  n=0
  while IFS= read -r pat || [ -n "$pat" ]; do
    n=$((n + 1))
    case "$pat" in '' | '#'*) continue ;; esac
    rule "$1" "$2" "local pattern $n" "$pat"
  done <"$local_patterns"
}

# scan CONTEXT FILE: generic rules, then local ones
scan() {
  [ -s "$2" ] || return 0
  rule "$1" "$2" 'home folder path' \
    '(/Users/|/home/)[A-Za-z0-9._-]+/|[A-Za-z]:\\Users\\[A-Za-z0-9._-]+' \
    '(/Users/|/home/)(Shared|runner|user|you)/'
  rule "$1" "$2" 'e-mail address' \
    '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z][A-Za-z]+' \
    '[A-Za-z0-9._%+-]+@(([a-z0-9-]+\.)*example\.(com|org|net)|users\.noreply\.github\.com|github\.com|[23]x\.[a-z]+)'
  rule "$1" "$2" 'private network address' \
    '(^|[^0-9.])(10\.[0-9]+|192\.168|172\.(1[6-9]|2[0-9]|3[01]))\.[0-9]+\.[0-9]+([^0-9.]|$)'
  rule "$1" "$2" 'signing identifier' \
    '(DEVELOPMENT_TEAM|DevelopmentTeam|PROVISIONING_PROFILE(_SPECIFIER)?)[" ]*[=:][" ]*[A-Za-z0-9-]{8,}'
  rule "$1" "$2" 'private key' \
    '-----BEGIN [A-Z ]*PRIVATE KEY-----'
  rule "$1" "$2" 'access token' \
    '(ghp|gho|ghs|ghu)_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}'
  scan_local "$1" "$2"
}

# check_names CONTEXT FILE: FILE holds one path per line
check_names() {
  [ -s "$2" ] || return 0
  grep -Ei '\.(kdbx|kdb|key|keyx)(\..*)?$' "$2" | grep -v '^tests/fixtures/' | sed 's/$/:/' >"$tmp/bad"
  [ -s "$tmp/bad" ] && finding "$1" 'database or key file outside tests/fixtures/' "$tmp/bad"
  grep -Ei -e '(^|/)(Local\.xcconfig(\.[^/]*)?|\.DS_Store|\.env(\.[^/]*)?)$' \
    -e '(^|/)xcuserdata/|\.(xcarchive|dSYM)/|^packaging/windows/[^/]+\.local\.' \
    -e '\.(mobileprovision|provisionprofile|p12|p8|pfx|pem|cer|certSigningRequest|keychain-db|pkg|pdb|xcuserstate)$' \
    "$2" | grep -Fvx 'apple/Config/Local.xcconfig.example' | sed 's/$/:/' >"$tmp/bad"
  [ -s "$tmp/bad" ] && finding "$1" 'local or signing file' "$tmp/bad"
  sed 's/^/file name:/' "$2" >"$tmp/namelines"
  scan "$1" "$tmp/namelines"
}

# check_message CONTEXT FILE: FILE holds the message text
check_message() {
  sed -e '/^# -\{1,\} >8 -\{1,\}$/,$d' -e '/^#/d' -e 's/^/message:/' "$2" >"$tmp/msg"
  scan "$1" "$tmp/msg"
  rule "$1" "$tmp/msg" 'AI attribution' \
    '(co-authored-by|signed-off-by):.*(claude|anthropic|codex|openai|chatgpt|gemini|copilot)|generated (with|by) .*(claude|codex|chatgpt|gemini|copilot)|noreply@anthropic\.com' \
    '' -i
}

# added_lines: reads a patch made with --no-prefix, prints "path:text" per added line
added_lines() {
  awk '
    /^diff --git / { inhunk = 0; next }
    !inhunk && /^\+\+\+ / { path = substr($0, 5); next }
    /^@@/ { inhunk = 1; next }
    inhunk && /^\+/ { print path ":" substr($0, 2) }
  '
}

DIFF_OPTS='--no-color --no-ext-diff --no-textconv --no-prefix -U0 --diff-filter=ACMR'

check_staged() {
  git diff --cached --name-only --diff-filter=ACMR >"$tmp/names"
  # shellcheck disable=SC2086
  git diff --cached $DIFF_OPTS | added_lines >"$tmp/added"
  check_names 'staged' "$tmp/names"
  scan 'staged' "$tmp/added"
  {
    git var GIT_AUTHOR_IDENT 2>/dev/null
    git var GIT_COMMITTER_IDENT 2>/dev/null
  } | sed -e 's/ [0-9]* [-+][0-9]*$//' -e 's/^/identity:/' | sort -u >"$tmp/ident"
  scan_local 'staged' "$tmp/ident"
}

check_commit() {
  ctx="commit $(git rev-parse --short "$1")"
  git diff-tree --no-commit-id --name-only -r -m --root --diff-filter=ACMR "$1" | sort -u >"$tmp/names"
  # shellcheck disable=SC2086
  git diff-tree --no-commit-id -p -m --root $DIFF_OPTS "$1" | added_lines >"$tmp/added"
  git log -1 --format=%B "$1" >"$tmp/rawmsg"
  git log -1 --format='identity:%an <%ae>%nidentity:%cn <%ce>' "$1" | sort -u >"$tmp/ident"
  check_names "$ctx" "$tmp/names"
  scan "$ctx" "$tmp/added"
  check_message "$ctx" "$tmp/rawmsg"
  scan_local "$ctx" "$tmp/ident"
}

case "$mode" in
  staged) check_staged ;;
  message) check_message 'commit message' "$arg" ;;
  range)
    git rev-list "$arg" >"$tmp/commits" || exit 2
    while read -r c; do check_commit "$c"; done <"$tmp/commits"
    ;;
  commits)
    cat >"$tmp/commits"
    while read -r c; do check_commit "$c"; done <"$tmp/commits"
    ;;
esac

if [ "$findings" -gt 0 ]; then
  echo "privacy-check: $findings finding(s). Redact or remove them, then try again." >&2
  echo "  Add --show (or PRIVACY_CHECK_SHOW=1) to see the lines. A deliberate exception" >&2
  echo "  ends its line with '$MARKER'." >&2
  exit 1
fi
exit 0
