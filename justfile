# Task runner: https://just.systems. `just` lists the recipes, `just <name>` runs one.
#
# Each stack's recipes are in just/, prefixed (`py-`) because
# imports share one namespace, except the few only one kind has, such as `pipeline` or `up`.
import? 'just/python.just'

# List the recipes (what a bare `just` runs).
default:
    @just --list

# Run the Python and playground checks. CI also runs the coverage and browser tests.
check:
    @just py-check
    @pnpm run check
    @if just --show local-check >/dev/null 2>&1; then just local-check; fi

# Run the contribution example in a temp dir: check fails, write fixes it with a diff, a second write changes nothing.
# See docs/contributions.md.
contribution-example:
    #!/usr/bin/env bash
    set -uo pipefail
    d=$(mktemp -d) && trap 'rm -rf "$d"' EXIT
    cp tests/contracts/contributions/{codemeta.json,CITATION.cff,.zenodo.json,citesync.toml} "$d"/
    cp -r "$d" "$d.before" && trap 'rm -rf "$d" "$d.before"' EXIT
    cs="uv run --quiet citesync"
    echo "== check before write (exit 1 expected)"; $cs check --root "$d"
    echo "== write"; $cs write --root "$d" && cp -r "$d" "$d.once"
    echo "== diff before/after"; diff -ru "$d.before" "$d" | sed "s|$d.before|before|;s|$d|after|"
    echo "== second write"; $cs write --root "$d" && diff -r "$d.once" "$d" && echo "no diff"
    rm -rf "$d.once"

# Fails on a survivor not in tests/mutation-baseline.txt, and on a listed one that no longer
# survives, so the list stays true. Give mutmut patterns (`just mutation 'citesync.write.x__rewrite__mutmut_*'`)
# to mutate only those; the check for listed ones then covers only the mutants they match.

# Mutation-test the modules in pyproject's [tool.mutmut].
mutation *names:
    #!/usr/bin/env bash
    set -euo pipefail
    # Byte order, so sort and comm agree on the ǁ in class method names.
    export LC_ALL=C
    # mutmut reuses results from mutants/ even after the tests change, so start clean.
    rm -rf mutants
    # The patterns hold *, so keep the shell from expanding them as file names.
    set -f
    log=$(mktemp)
    trap 'rm -f "$log"' EXIT
    # The progress output is noise, but when the unmutated suite fails (a file missing from also_copy), its tail says why.
    uv run mutmut run {{ names }} >"$log" 2>&1 || { tail -n 25 "$log" >&2; exit 1; }
    survivors=$(uv run mutmut results | sed -nE 's/^ *(.*): (survived|no tests)$/\1/p' | sort)
    listed=$(grep -v '^#' tests/mutation-baseline.txt | awk '{ print $1 }' | sort)
    new=$(comm -23 <(echo "$survivors" | sed '/^$/d') <(echo "$listed"))
    echo "$(echo "$survivors" | grep -c . || true) survivors; not in tests/mutation-baseline.txt:"
    echo "${new:-none}"
    gone=$(comm -13 <(echo "$survivors") <(echo "$listed" | sed '/^$/d'))
    if [ -n "{{ names }}" ]; then
        gone=$(echo "$gone" | while read -r mutant; do
            for pattern in {{ names }}; do
                if [[ -n $mutant && $mutant == $pattern ]]; then echo "$mutant"; break; fi
            done
        done)
    fi
    echo "listed but no longer surviving (drop them):"
    echo "${gone:-none}"
    [ -z "$new$gone" ]

# Fast enough to run on each change. Fails on a survivor not in the baseline. Run
# `just mutation` before a release, since it also finds the listed ones to drop.

# A shard K/N runs the K-th of N groups of the changed functions, balanced by mutant count, as CI does.
# The same check for the functions this branch changed since it split off a git ref (origin/main unless given).
mutation-diff base='origin/main' shard='1/1':
    #!/usr/bin/env bash
    set -euo pipefail
    patterns=$(uv run python {{ justfile_directory() }}/just/mutation_patterns.py --since "$(git merge-base {{ base }} HEAD)" --shard {{ shard }})
    if [ -z "$patterns" ]; then echo "no changed function in a mutated module for shard {{ shard }}"; exit 0; fi
    set -f
    {{ just_executable() }} --justfile {{ justfile() }} mutation $patterns

# The full run in N balanced groups, as the weekly CI jobs run it: shard K/N runs the K-th.
mutation-shard shard:
    #!/usr/bin/env bash
    set -euo pipefail
    script={{ justfile_directory() }}/just/mutation_patterns.py
    # A listed mutant of a function that is gone or renamed matches no shard: the first shard checks those.
    if [[ {{ shard }} == 1/* ]]; then
        orphans=$(uv run python "$script" --orphans tests/mutation-baseline.txt)
        if [ -n "$orphans" ]; then printf 'listed but matching no function (drop them):\n%s\n' "$orphans"; exit 1; fi
    fi
    patterns=$(uv run python "$script" --shard {{ shard }})
    # No patterns would make `mutation` run everything.
    if [ -z "$patterns" ]; then echo "no function in shard {{ shard }}"; exit 0; fi
    set -f
    {{ just_executable() }} --justfile {{ justfile() }} mutation $patterns

# Time `citesync check` on this repo's own files: 30 runs after 3 warm-ups, mean in the table.
# Runs the venv's script directly, since `uv run` adds more than check itself takes.
bench:
    uv sync -q
    hyperfine -N -w 3 -r 30 '.venv/bin/citesync check'

# Time `citesync lint` on a generated corpus of 10,000 files (valid, misspelt key, unknown author key, not JSON), then on one file.
# Lint exits 1 on the bad files, so hyperfine runs with -i.
bench-lint:
    #!/usr/bin/env bash
    set -euo pipefail
    uv sync -q
    dir=$(mktemp -d)
    trap 'rm -rf "$dir"' EXIT
    sed 's/"license"/"licence"/' codemeta.json > "$dir/misspelt"
    jq '.author |= map(.nick = "x")' codemeta.json > "$dir/nick"
    echo 'not json' > "$dir/notjson"
    variants=(codemeta.json "$dir/misspelt" "$dir/nick" "$dir/notjson")
    for n in $(seq 0 9999); do
        mkdir "$dir/$n"
        cp "${variants[$((n % 4))]}" "$dir/$n/codemeta.json"
    done
    hyperfine -N -i -w 1 -r 5 ".venv/bin/citesync lint $dir"
    hyperfine -N -i -w 3 -r 30 '.venv/bin/citesync lint codemeta.json'

# Measure fresh CLI processes and API replies. Both benchmarks write JSON Lines.
bench-suite: bench-cli bench-api

bench-cli:
    @uv run --locked python scripts/bench_cli.py

# Run all API cases or name one. Pass --cold to measure first requests.
[positional-arguments]
bench-api *args:
    @PYTHONPATH=api/src uv run --locked python scripts/bench_api.py "$@"

# Emit the request body for a local or preview Worker.
bench-api-body case:
    @PYTHONPATH=api/src uv run --locked python scripts/bench_api.py --body {{ quote(case) }}

# Profile the full API suite or sample one case without tracing allocations.
profile-api case='':
    mkdir -p profile
    if [ -n {{ quote(case) }} ]; then \
        PYTHONPATH=api/src uv run --locked python scripts/bench_api.py {{ quote(case) }} --profile {{ quote("profile/api-" + replace(case, "/", "-") + ".html") }}; \
    else \
        PYTHONPATH=api/src uv run --locked pyinstrument -r html -o profile/api.html scripts/bench_api.py; \
    fi

# Profile CLI startup, lint, check and write preview. Results go to profile/.
profile:
    #!/usr/bin/env bash
    set -euo pipefail
    uv sync --locked -q
    mkdir -p profile
    py=.venv/bin/python
    for name in help lint check write; do
        case "$name" in
            help) args=(--help) ;;
            lint) args=(lint tests/fixtures/synthetic-agree/codemeta.json) ;;
            check) args=(check --root tests/fixtures/synthetic-agree) ;;
            write) args=(write --diff --root tests/write/planted) ;;
        esac
        echo "== citesync ${args[*]}"
        # A write preview exits 1 when it would change a file.
        profile_run() {
            local status=0
            "$@" || status=$?
            if [[ $status == 0 || ($status == 1 && $name == write) ]]; then return 0; fi
            return "$status"
        }
        profile_run "$py" -X importtime -m citesync "${args[@]}" >/dev/null 2>"profile/$name.importtime"
        echo "-- slowest imports (cumulative us)"
        grep '^import time:' "profile/$name.importtime" | sort -t'|' -k2 -rn | sed -n '1,8p'
        profile_run "$py" -m pyinstrument -i 0.0001 -r html -o "profile/$name.html" -m citesync "${args[@]}" >/dev/null
        profile_run "$py" -m memray run -q -f -o "profile/$name.memray" -m citesync "${args[@]}" >/dev/null
        peak=$("$py" -m memray stats "profile/$name.memray" | grep -A1 'Peak memory' | tail -1 | tr -d '\t')
        echo "-- peak allocated memory: $peak"
    done
    just profile-api
    echo "HTML profiles: profile/{help,lint,check,write,api}.html"

# Fix and format every stack here, as each stack's `fmt` recipe does.
fmt:
    @just py-fmt
    @pnpm exec biome check --write playground/*.mjs playwright.config.mjs

# The checks workflow skips the hooks in its SKIP list, which the stack workflows run
# instead. Here they all run, so this can fail where the checks workflow passes.

# Run commit-stage hooks over the whole repo. The fixers rewrite files in place.
hooks:
    prek run -a

# The writer exits 1 whenever it changes a file, so the check that follows decides
# the result.

# Rewrite codemeta.json to agree with CITATION.cff, then check.
citation:
    -prek run citesync-write --hook-stage manual --all-files
    prek run citesync --all-files

# Release X.Y.Z. First run: cut CHANGELOG's [Unreleased] into [X.Y.Z] and commit it; merge that to main. Second run, on up-to-date main: sign and push tag vX.Y.Z.
release version:
    #!/usr/bin/env bash
    set -euo pipefail
    version={{ quote(version) }}
    [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a version: $version" >&2; exit 1; }
    tag=v$version
    repo=https://github.com/simonvanlierde/citesync
    [ "$(uv version --short --no-sync --directory .)" = "$version" ] || { echo "pyproject.toml is not at $version" >&2; exit 1; }
    # citesync fails while the manifests and citation files disagree. Run it before any file changes.
    prek run citesync --all-files
    git fetch --quiet origin main
    # Not grep -q: it stops reading early, and under pipefail git show then fails on a
    # changelog bigger than the pipe buffer.
    if git show origin/main:CHANGELOG.md | grep "^## \[$version\] - " >/dev/null; then
        .github/scripts/tag-release.sh "$version"
        echo "Archive it in Software Heritage: https://archive.softwareheritage.org/save/ (git, $repo). Copy the release revision's SWHID from the completed archive visit."
        exit 0
    fi
    if grep "^## \[$version\] - " CHANGELOG.md >/dev/null; then
        echo "Review the release, run just review-stamp, merge both commits to main, then run: just release $version"
        exit 0
    fi
    prev=$(sed -n 's/^## \[\([0-9][0-9.]*\)\].*/\1/p' CHANGELOG.md | head -1)
    if [ -n "$prev" ]; then link=$repo/compare/v$prev...$tag; else link=$repo/releases/tag/$tag; fi
    tmp=$(mktemp)
    trap 'rm -f "$tmp"' EXIT
    awk -v v="$version" -v d="$(date +%F)" -v repo="$repo" -v link="$link" '
        /^## \[Unreleased\]/ && !h { print; print ""; print "## [" v "] - " d; h = 1; next }
        /^\[Unreleased\]: / { print "[Unreleased]: " repo "/compare/v" v "...HEAD"; print "[" v "]: " link; l = 1; next }
        { print }
        END { if (!h) exit 1; if (!l) { print ""; print "[Unreleased]: " repo "/compare/v" v "...HEAD"; print "[" v "]: " link } }
    ' CHANGELOG.md >"$tmp" || { echo "CHANGELOG.md has no [Unreleased] section" >&2; exit 1; }
    .github/scripts/release-notes.sh "$tag" "$tmp" >/dev/null || { echo "[Unreleased] has no entries to release" >&2; exit 1; }
    cp "$tmp" CHANGELOG.md
    git add CHANGELOG.md
    git commit -s -m "chore: release $version" -- CHANGELOG.md
    echo "Review the release, run just review-stamp, merge both commits to main, then run: just release $version"

# Record that the release review covered every file in HEAD. Run it after the last review pass is clean and merge it: the tag step refuses a main that changed since.
review-stamp:
    .github/scripts/review-stamp.sh >.github/release-review
    git add .github/release-review
    if git diff --cached --quiet -- .github/release-review; then echo "The release review stamp already matches HEAD: nothing to commit"; else git commit -s -m "chore: record the release review" -- .github/release-review; fi

# Protect the default branch (no deletion, no force-push, linear history, PRs squash-merged after the always-on checks pass and one approval) and the v* tags. Turn on secret scanning with push protection, private vulnerability reporting, CodeQL default setup and Dependabot alerts. Set up release environments with required review. Safe to rerun.
repo-settings:
    #!/usr/bin/env bash
    set -euo pipefail
    err=$(mktemp)
    trap 'rm -f "$err"' EXIT
    fail() {
        cat "$err" >&2
        grep -qE 'HTTP (403|404)' "$err" && echo "Rulesets on a private repo need a paid GitHub plan (or the repo does not exist, or you lack admin rights)." >&2
        grep -q 'must be part of the ruleset source' "$err" && echo "The main ruleset lets the Renovate app bypass the review, and GitHub accepts that only once the app is installed on this repo: add it at https://github.com/apps/renovate, then rerun." >&2
        exit 1
    }
    # Merge-method switches live on the repo itself; the ruleset also limits the PR button.
    gh api -X PATCH repos/{owner}/{repo} -F allow_squash_merge=true -F allow_merge_commit=false -F allow_rebase_merge=false -F delete_branch_on_merge=true -F web_commit_signoff_required=true >/dev/null 2>"$err" || fail
    # Push protection refuses a push that holds a known secret format, before it reaches the repo.
    # A private repo without Secret Protection refuses this, so it warns instead of failing.
    if gh api -X PATCH repos/{owner}/{repo} -f 'security_and_analysis[secret_scanning][status]=enabled' -f 'security_and_analysis[secret_scanning_push_protection][status]=enabled' >/dev/null 2>"$err"; then
        echo "Turned on secret scanning and push protection."
    else
        echo "Warning: secret scanning could not be turned on (a private repo needs Secret Protection): $(cat "$err")" >&2
    fi
    # Adopt an existing ruleset by name, else one with the same target that protects the same
    # refs as the file, updating it in place. The list has no conditions, so each candidate is read.
    for name in main main-checks tags; do
        file=.github/rulesets/$name.json
        case "$name" in
            main) want='["~DEFAULT_BRANCH"]' filter='.[] | select(.target == "branch" and (.name | test("checks?") | not)) | .id' ;;
            main-checks) want='["~DEFAULT_BRANCH"]' filter='.[] | select(.target == "branch" and (.name | test("checks?"))) | .id' ;;
            tags) want='["refs/tags/v*"]' filter='.[] | select(.target == "tag") | .id' ;;
        esac
        id=$(gh api "repos/{owner}/{repo}/rulesets?includes_parents=false" --jq "first(.[] | select(.name == \"$name\") | .id) // empty" 2>"$err") || fail
        if [ -z "$id" ]; then
            candidates=$(gh api "repos/{owner}/{repo}/rulesets?includes_parents=false" --jq "$filter" 2>"$err") || fail
            for candidate in $candidates; do
                same=$(gh api "repos/{owner}/{repo}/rulesets/$candidate" --jq ".conditions.ref_name.include == $want" 2>"$err") || fail
                if [ "$same" = true ]; then
                    id=$candidate
                    break
                fi
            done
        fi
        if [ -n "$id" ]; then
            gh api -X PUT "repos/{owner}/{repo}/rulesets/$id" --input "$file" >"$err" 2>&1 || fail
            echo "Updated ruleset '$name' ($id)."
        else
            # gh prints GitHub's reason for a refusal on stdout, so fail() needs both.
            gh api -X POST repos/{owner}/{repo}/rulesets --input "$file" >"$err" 2>&1 || fail
            echo "Created ruleset '$name'."
        fi
    done
    # SECURITY.md sends reports to a private security advisory, which this turns on.
    gh api -X PUT repos/{owner}/{repo}/private-vulnerability-reporting >/dev/null 2>"$err" || fail
    echo "Turned on private vulnerability reporting."
    # CodeQL default setup scans every PR and push to main.
    if gh api -X PATCH repos/{owner}/{repo}/code-scanning/default-setup -f state=configured >"$err" 2>&1; then
        echo "Turned on CodeQL default setup."
    else
        echo "Warning: CodeQL default setup could not be turned on, so code scanning stays off: $(cat "$err")" >&2
    fi
    # Dependabot alerts let Renovate open security PRs and turn on the dependency graph.
    gh api -X PUT repos/{owner}/{repo}/vulnerability-alerts >/dev/null 2>"$err" || fail
    echo "Turned on Dependabot alerts."
    # Environments limit publishing to version tags and require review before release.
    user_id=$(gh api user --jq .id 2>"$err") || fail
    for env in pypi; do
        gh api -X PUT "repos/{owner}/{repo}/environments/$env" \
            -F "reviewers[][type]=User" \
            -F "reviewers[][id]=$user_id" \
            -F "deployment_branch_policy[protected_branches]=false" \
            -F "deployment_branch_policy[custom_branch_policies]=true" >/dev/null 2>"$err" || fail
        policies=$(gh api "repos/{owner}/{repo}/environments/$env/deployment-branch-policies" --jq '.branch_policies[].name' 2>/dev/null || true)
        if ! echo "$policies" | grep -qxF 'v*'; then
            gh api -X POST "repos/{owner}/{repo}/environments/$env/deployment-branch-policies" -f name="v*" -f type="tag" >/dev/null 2>"$err" || fail
        fi
        echo "Configured environment '$env'."
    done
    repo_full_name=$(gh api repos/{owner}/{repo} --jq .full_name 2>"$err") || fail
    owner=${repo_full_name%%/*}
    repo=${repo_full_name##*/}
    echo "PyPI pending publisher: https://pypi.org/manage/account/publishing/?provider=github&project_name=citesync&owner=$owner&repository=$repo&workflow_filename=python-release.yml&environment=pypi"
    echo "Zenodo: https://zenodo.org/account/settings/github/"
# Set the GitHub About box from your answers: description and a topic per stack. Adds topics, never removes yours. Safe to rerun.
repo-about:
    gh repo edit --description 'Generate and synchronize software citation files from package metadata. CLI, pre-commit hook and browser playground.' --homepage 'https://simonvanlierde.com/citesync/' --add-topic python --add-topic citation --add-topic codemeta --add-topic zenodo --add-topic software-metadata --add-topic pre-commit

# Build the native CLI, browser Wasm, and static Playground without Python.
playground-build:
    cargo build --locked --release --bin citesync
    cargo build --locked --release --target wasm32-unknown-unknown -p citesync-wasm
    pnpm run build:app

# Build the shared documentation theme and check its links and script hashes.
docs:
    uv run --frozen playground/build_docs.py

# Refresh the social card shared by the playground and docs.
og-card:
    pnpm exec playwright screenshot --browser=chromium --viewport-size=1200,630 "file://$PWD/docs/og-card.html" playground/og.png
    uv run --no-project python -c 'from hashlib import sha256; from pathlib import Path; import re; config = Path("zensical.toml"); digest = sha256(Path("playground/og.png").read_bytes()).hexdigest()[:8]; config.write_text(re.sub(r"og\.png(?:\?v=[0-9a-f]+)?", f"og.png?v={digest}", config.read_text()))'

# Build and serve the playground locally; no citation data leaves the browser.
playground: playground-build docs
    PLAYGROUND_PORT=8468 node playground/serve-proof.mjs

# Frontend checks and browser tests against a fresh build; the tests start their own server.
# Extra arguments reach Playwright (`just playground-check --project=chromium`).
[positional-arguments]
playground-check *args: playground-build docs
    pnpm run check
    pnpm run test:browser:rust "$@"
    pnpm run test:browser "$@"

# What CI runs beyond `just check`: the real-name test, the 80% coverage gate, and the playground
# build with its browser tests. Arguments reach Playwright, as in playground-check.
[positional-arguments]
ci *args: check
    #!/usr/bin/env bash
    set -euo pipefail
    uv run --script tests/contracts/shared-names/fetch_real_names.py
    report=$(mktemp) && trap 'rm -f "$report"' EXIT
    REQUIRE_REAL_NAMES=1 uv run --locked pytest -q --cov --cov-report=json:"$report"
    jq -e '.totals.percent_statements_covered >= 80' "$report" >/dev/null || { echo "coverage under 80%" >&2; exit 1; }
    {{ just_executable() }} --justfile {{ quote(justfile()) }} playground-check "$@"

# A repo's own recipes that copier updates never touch. A `local-check` recipe there runs
# at the end of `just check`.
import? 'just/local.just'
