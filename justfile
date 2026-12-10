# Task runner: https://just.systems. `just` lists the recipes.

# List the recipes (what a bare `just` runs).
default:
    @just --list

# Check the Rust workspace, frontend and docs tooling.
check:
    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    pnpm run check
    just docs-check

# Check the docs builder and release helper scripts.
docs-check:
    uv run --locked ruff check
    uv run --locked ruff format --check
    uv run --locked ty check
    uv run --locked pytest

# Format the Rust workspace, frontend and docs tooling.
fmt:
    cargo fmt --all
    uv run --locked ruff check --fix
    uv run --locked ruff format
    pnpm exec biome check --write playground/*.mjs playground/*.mts playwright.config.mjs playwright.rust.config.mjs

# The checks workflow skips the hooks in its SKIP list, which the stack workflows run
# instead. Here they all run, so this can fail where the checks workflow passes.

# Run every git hook over the whole repo, not just staged files. The fixers rewrite files in place.
hooks:
    prek run -a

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
    gh repo edit --description 'Generate and synchronize software citation files from package metadata. CLI, pre-commit hook and browser playground.' --homepage 'https://simonvanlierde.com/citesync/' --add-topic rust --add-topic citation --add-topic codemeta --add-topic zenodo --add-topic software-metadata --add-topic pre-commit

# Time lint, generate and citation replay in the Rust core (wall time; not part of `check`).
# Extra arguments reach divan (`just bench lint_cff`).
[positional-arguments]
bench *args:
    cargo bench --locked -p citesync-core --bench core -- "$@"

# Build the native CLI, browser Wasm, and static Playground without Python.
playground-build:
    cargo build --locked --release --bin citesync
    cargo build --locked --release --target wasm32-unknown-unknown -p citesync-wasm
    pnpm run build:app

# Build the shared documentation theme and check its links and script hashes.
docs:
    uv run --locked playground/build_docs.py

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

# Run the local checks, then build and test the site.
[positional-arguments]
ci *args: check
    {{ just_executable() }} --justfile {{ quote(justfile()) }} playground-check "$@"
