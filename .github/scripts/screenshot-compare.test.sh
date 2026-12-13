#!/usr/bin/env bash
# Pins the completeness marker of the screenshot baselines (screenshot-complete.sh) and the way
# screenshot-compare.sh uses it: a baseline artifact without a valid `.complete` marker (a job the platform
# cancelled midway still uploaded the few shots it had taken) is skipped, with the reason, and the walk over main's
# commits goes on. `gh`, `unzip`, `npm` and `node` are stubs; nothing touches the network.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
failures=0

fail() {
  echo "::error::$1"
  failures=$((failures + 1))
}

# shots <dir> <name>... : makes the pictures.
shots() {
  local dir="$1" name
  shift
  mkdir -p "${dir}"
  for name in "$@"; do echo "png ${name}" > "${dir}/${name}"; done
}

# ---- screenshot-complete.sh -------------------------------------------------------------------------------------
d="${work}/complete"
shots "${d}" b.png a.png
bash "${here}/screenshot-complete.sh" write "${d}" > /dev/null
[[ "$(cat "${d}/.complete")" == $'anixops-screenshots-complete 1\ncount=2\na.png\nb.png' ]] || fail "marker format"
bash "${here}/screenshot-complete.sh" check "${d}" > /dev/null || fail "a fresh marker must be valid"

d="${work}/no-marker"
shots "${d}" a.png
if bash "${here}/screenshot-complete.sh" check "${d}" > /dev/null; then fail "no marker must be invalid"; fi

d="${work}/missing-file"
shots "${d}" a.png b.png
bash "${here}/screenshot-complete.sh" write "${d}" > /dev/null
rm "${d}/b.png"
if bash "${here}/screenshot-complete.sh" check "${d}" > /dev/null; then fail "fewer files than listed must be invalid"; fi

d="${work}/bad-count"
shots "${d}" a.png b.png
printf 'anixops-screenshots-complete 1\ncount=3\na.png\nb.png\n' > "${d}/.complete"
if bash "${here}/screenshot-complete.sh" check "${d}" > /dev/null; then fail "count not matching the list must be invalid"; fi

d="${work}/bad-header"
shots "${d}" a.png
printf 'something else\ncount=1\na.png\n' > "${d}/.complete"
if bash "${here}/screenshot-complete.sh" check "${d}" > /dev/null; then fail "unknown header must be invalid"; fi

d="${work}/incomplete-flag"
shots "${d}" a.png
touch "${d}/.incomplete"
if bash "${here}/screenshot-complete.sh" write "${d}" 2> /dev/null; then fail "write must refuse an .incomplete directory"; fi
[ ! -e "${d}/.complete" ] || fail "no marker may be left for an .incomplete directory"

d="${work}/empty"
mkdir -p "${d}"
if bash "${here}/screenshot-complete.sh" write "${d}" 2> /dev/null; then fail "write must refuse an empty directory"; fi

# ---- screenshot-compare.sh --------------------------------------------------------------------------------------
# Main's commits, newest first: c3 (cancelled, 1 shot, no marker), c2 (marker lists 3, 2 present), c1 (complete).
stubs="${work}/stubs"
fixtures="${work}/fixtures"
mkdir -p "${stubs}" "${fixtures}"
shots "${fixtures}/id3" a.png
shots "${fixtures}/id2" a.png b.png
printf 'anixops-screenshots-complete 1\ncount=3\na.png\nb.png\nc.png\n' > "${fixtures}/id2/.complete"
shots "${fixtures}/id1" a.png b.png c.png
bash "${here}/screenshot-complete.sh" write "${fixtures}/id1" > /dev/null

cat > "${stubs}/gh" <<'STUB'
#!/usr/bin/env bash
url="$2"
case "${url}" in
  *"/commits?"*) printf '%s\n' c3 c2 c1 ;;
  *"/artifacts?name="*)
    commit="${url#*screenshots-}"; commit="${commit%%&*}"
    case "${commit}" in
      c3) [ -z "${ONLY_ID1:-}" ] && echo id3 ;;
      c2) [ -z "${ONLY_ID1:-}" ] && echo id2 ;;
      c1) echo id1 ;;
    esac
    ;;
  */zip) echo "${url}" | sed 's|.*/artifacts/\([^/]*\)/zip|\1|' ;;
  */actions/runs*) echo 0 ;;
  */commits/c3/pulls) echo 30 ;;
  */commits/c2/pulls) ;;
  */commits/c2) echo "feat: later (#20)" ;;
  */commits/*) ;;
  */pulls/*)
    echo "body-of-${url##*/}"
    # A long description (screenshot reports, logs): 100 KB each.
    if [ -n "${BIG_BODY:-}" ]; then head -c 100000 /dev/zero | tr '\0' x; echo; fi
    ;;
esac
exit 0
STUB
cat > "${stubs}/unzip" <<'STUB'
#!/usr/bin/env bash
# unzip -q -o <zip> -d <dir>: the "zip" holds the fixture's id.
cp -R "${FIXTURES}/$(cat "$3")/." "$5/"
STUB
printf '#!/usr/bin/env bash\nexit 0\n' > "${stubs}/npm"
cat > "${stubs}/node" <<'STUB'
#!/usr/bin/env bash
echo "node $*" >> "${NODE_LOG}"
cat "${PR_BODY_FILE:?PR_BODY_FILE must be set}" > "${NODE_LOG}.body"
STUB
chmod +x "${stubs}"/*

# run <name> [env...] : runs the comparison with a complete current run; the output is in ${work}/<name>.out
run() {
  local name="$1"
  shift
  local after="${work}/${name}-after"
  shots "${after}" a.png b.png c.png
  bash "${here}/screenshot-complete.sh" write "${after}" > /dev/null
  rm -f "${work}/node.log"
  env PATH="${stubs}:${PATH}" FIXTURES="${fixtures}" NODE_LOG="${work}/node.log" GH_TOKEN=x REPO=o/r PR=1 BASE_SHA=c3 "$@" \
    bash "${here}/screenshot-compare.sh" "${after}" "${work}/${name}-work" mac macOS > "${work}/${name}.out" 2>&1 || fail "${name}: the script failed: $(cat "${work}/${name}.out")"
}

run walk
grep -q 'Skipping the mac screenshots of main at c3 .*no .complete marker' "${work}/walk.out" || fail "walk: c3 must be skipped for the missing marker"
grep -q 'Skipping the mac screenshots of main at c2 .*listed picture c.png is missing or empty' "${work}/walk.out" || fail "walk: c2 must be skipped for the missing files"
grep -q 'Comparing with the screenshots of main at c1' "${work}/walk.out" || fail "walk: c1 must be the baseline"
grep -q -- '--before' "${work}/node.log" || fail "walk: the diff did not run"
[ -e "${work}/walk-work/before/mac-c.png" ] || fail "walk: the baseline's pictures were not used"

# The baseline (c1) is older than the base (c3): the pull requests of c3 (found by the commit's pulls) and c2 (found by
# the "(#20)" title suffix) are read too, besides this run's PR 1; a PR already listed is not read twice.
for n in body-of-1 body-of-30 body-of-20; do
    grep -q "${n}" "${work}/node.log.body" || fail "walk: the description ${n} must be included"
done
grep -q '#30 (c3)' "${work}/walk.out" || fail "walk: the warning must name the included pull requests"
run dup PR="30 1"
[ "$(grep -c body-of-30 "${work}/node.log.body")" = 1 ] || fail "dup: a listed PR must not be read twice"
# Three long descriptions together pass the kernel's 128 KiB limit for one environment string: they must reach the
# diff through a file, or every program started after them fails with "Argument list too long".
rm -f "${work}/node.log"
run big BIG_BODY=1
grep -q -- '--before' "${work}/node.log" || fail "big: the diff did not run with long descriptions"
[ "$(wc -c < "${work}/node.log.body")" -gt 300000 ] || fail "big: the long descriptions must all reach the diff"

# Only invalid baselines: a warning, not a failure, and no diff.
rm -rf "${fixtures}/id1"
shots "${fixtures}/id1" a.png
run none
grep -q '::warning::no complete mac screenshots from main' "${work}/none.out" || fail "none: expected the no-baseline warning"
[ ! -e "${work}/node.log" ] || fail "none: nothing may be compared"

# This run's own pictures without a marker fail: an incomplete capture is never a pass.
after="${work}/own-after"
shots "${after}" a.png
env PATH="${stubs}:${PATH}" FIXTURES="${fixtures}" NODE_LOG="${work}/node.log" GH_TOKEN=x REPO=o/r PR=1 BASE_SHA=c3 \
  bash "${here}/screenshot-compare.sh" "${after}" "${work}/own-work" mac macOS > "${work}/own.out" 2>&1 && fail "own: an incomplete run must fail"
grep -q '::error::.*of this run are incomplete' "${work}/own.out" || fail "own: expected the incomplete error"

# post-merge-prs.sh: a branch (manual dispatch) is compared from its merge base with main and its own open pull
# request; only refs/heads/main uses the commit's parent and the pull request it was merged from.
pm="${work}/pm-stubs"
mkdir -p "${pm}"
cat > "${pm}/gh" <<'STUB'
#!/usr/bin/env bash
case "$*" in
  *compare/main...*) echo mergebase1 ;;
  *"/pulls -f head=o:feat -f state=open"*|*"pulls"*"head=o:feat"*) echo 506 ;;
  *commits/headsha/pulls*) echo 77 ;;
  *commits/headsha*) echo parent1 ;;
  *) exit 1 ;;
esac
STUB
chmod +x "${pm}/gh"
out="$(env PATH="${pm}:${PATH}" GH_TOKEN=x REPO=o/r REF=refs/heads/feat bash "${here}/post-merge-prs.sh" headsha)"
[[ "${out}" == $'prs=506\nbase=mergebase1' ]] || fail "branch dispatch: expected merge base and the open PR, got: ${out}"
out="$(env PATH="${pm}:${PATH}" GH_TOKEN=x REPO=o/r REF=refs/heads/main bash "${here}/post-merge-prs.sh" headsha)"
[[ "${out}" == $'prs=77\nbase=parent1' ]] || fail "main: expected parent and merged PR, got: ${out}"
out="$(env PATH="${pm}:${PATH}" GH_TOKEN=x REPO=o/r REF=refs/heads/release/1.3 bash "${here}/post-merge-prs.sh" headsha)"
[[ "${out}" == $'prs=77\nbase=parent1' ]] || fail "release branch: expected parent and merged PR, got: ${out}"

if [[ "${failures}" -gt 0 ]]; then
  echo "${failures} failure(s)"
  exit 1
fi
echo "screenshot baseline marker checks passed"
