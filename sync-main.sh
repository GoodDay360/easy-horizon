#!/usr/bin/env bash
# easy-horizon: sync GitHub `main`. mirror GitLab `main` to the `upstream` branch, then rebuild `main` as
# upstream + the easy-horizon overlay:
#   files/     our own files, copied in whole (upstream has none of them: they never conflict)
#   patches/   the small hooks in upstream's files, one patch per file at its path
#              (patches/launcher/src/backend.rs.patch), so a conflict names its file
#   .github/workflows/easy-*.yml, sync-main.sh, make-signing-key.sh, easy-test.sh, tests-skipped.txt,
#   install.sh (the one-command Linux install)
#
# Run it on your PC from your clone of github.com/GoodDay360/easy-horizon:
#   ./sync-main.sh             # mirror GitLab, rebuild main, push both to GitHub
#   (then, to release: pull request main -> build, merge; a draft release is built)
#   ./sync-main.sh --dry-run   # build main locally (branch easy-main-built), push nothing
#   BASE=stable ./sync-main.sh # build on upstream's newest stable launcher tag (launcher@X.Y.Z) instead
# By default main is built on GitLab main, which has upstream's signed release lists: a new upstream
# release key reaches this launcher through them, with no rebuild (patches/ is made against it).
# The patches come from this checkout's patches/. A patch that no longer applies stops the
# run and leaves `main` as it was. It only reads from GitLab; it never pushes there.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

UPSTREAM_URL=${UPSTREAM_URL:-https://gitlab.com/horizon-rust/horizon.git}
PUSH=${PUSH:-1}
BASE=${BASE:-main}
[ "${1:-}" = "--dry-run" ] && PUSH=0

git config user.name >/dev/null || git config user.name "easy-horizon sync"
git config user.email >/dev/null || git config user.email "easy-horizon-sync@users.noreply.github.com"

# 1. Mirror GitLab main.
git fetch --no-tags "$UPSTREAM_URL" "+refs/heads/main:refs/remotes/gitlab/main"
git fetch --no-tags origin "+refs/heads/main:refs/remotes/origin/main" \
    "+refs/heads/upstream:refs/remotes/origin/upstream" || true
gitlab_main=$(git rev-parse refs/remotes/gitlab/main)
if [ "$PUSH" = 1 ] && [ "$(git rev-parse -q --verify refs/remotes/origin/upstream || true)" != "$gitlab_main" ]; then
    git push --force origin "$gitlab_main:refs/heads/upstream"
fi
if [ "$BASE" = main ]; then
    upstream=$gitlab_main
    base_name="GitLab main"
else
    # The newest plain launcher@X.Y.Z tag (no -mirror or other suffix).
    tag=$(git ls-remote --tags --refs "$UPSTREAM_URL" 'launcher@*' | sed 's|.*refs/tags/||' \
        | grep -E '^launcher@[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1)
    [ -n "$tag" ] || { echo "No launcher@X.Y.Z tag found upstream."; exit 1; }
    git fetch --no-tags "$UPSTREAM_URL" "+refs/tags/$tag:refs/tags/$tag"
    upstream=$(git rev-parse "$tag^{commit}")
    base_name=$tag
fi
echo "Building main on $base_name (${upstream:0:10})."

# 2. The overlay comes from this checkout.
overlay=$(mktemp -d)
work=""
trap 'rm -rf "$overlay"; [ -n "$work" ] && git worktree remove --force "$work" 2>/dev/null || true' EXIT
mkdir -p "$overlay/.github/workflows"
cp -r files patches sync-main.sh make-signing-key.sh easy-test.sh tests-skipped.txt install.sh "$overlay/"
cp .github/workflows/easy-*.yml "$overlay/.github/workflows/" 2>/dev/null || true

# 3. Rebuild main in a scratch worktree.
work=$(mktemp -d)
rmdir "$work"
git worktree add --detach "$work" "$upstream"
(
    cd "$work"
    find .github/workflows -maxdepth 1 -type f ! -name 'easy-*' -delete 2>/dev/null || true
    # Upstream's Dependabot config would run Dependabot on every push to main: syncs are by hand only.
    rm -f .github/dependabot.yml .github/dependabot.yaml
    mkdir -p .github/workflows
    cp "$overlay"/.github/workflows/easy-*.yml .github/workflows/ 2>/dev/null || true
    rm -rf files patches
    cp -r "$overlay/files" "$overlay/patches" "$overlay/sync-main.sh" "$overlay/make-signing-key.sh" \
        "$overlay/easy-test.sh" "$overlay/tests-skipped.txt" "$overlay/install.sh" .
    # Our own files, whole.
    cp -r files/. .
    # The hooks in upstream's files: every patch is tried, then every one that failed is named.
    failed=()
    while IFS= read -r p; do
        if ! git apply --3way --whitespace=nowarn "$p" 2>/dev/null \
            || git diff --cached --name-only --diff-filter=U | grep -q .; then
            failed+=("$p")
            f=${p#patches/}; f=${f%.patch}
            git checkout -q HEAD -- "$f" 2>/dev/null || true
        fi
    done < <(find patches -name '*.patch' | sort)
    if [ ${#failed[@]} -gt 0 ]; then
        for p in "${failed[@]}"; do echo "::error::$p no longer applies on upstream $upstream"; done
        exit 1
    fi
    echo "Applied $(find patches -name '*.patch' | wc -l) patches and $(find files -type f | wc -l) files."
    # Upstream sometimes changes a manifest without updating every lockfile (79e902f3b6 gave
    # horizon-server-files `url` but left launcher/Cargo.lock out), and easy-release builds with
    # --locked. `cargo metadata` adds only the missing entries; it upgrades nothing.
    for d in . launcher; do
        (cd "$d" && cargo metadata --format-version 1 >/dev/null)
    done
    git add -A
    git commit -q -m "easy-horizon: $base_name (${upstream:0:10}) + overlay"
)
built=$(git -C "$work" rev-parse HEAD)

# 4. Push only when the tree changed. The new main is a commit on top of the old one (and of the
# upstream base, when that is new), never a rewrite: `build` stays an earlier point of main, so a
# pull request main -> build always merges cleanly.
old_main=$(git rev-parse -q --verify refs/remotes/origin/main || true)
old_tree=$(git rev-parse -q --verify 'refs/remotes/origin/main^{tree}' || true)
new_tree=$(git rev-parse "$built^{tree}")
if [ -n "$old_main" ]; then
    parents=(-p "$old_main")
    git merge-base --is-ancestor "$upstream" "$old_main" || parents+=(-p "$upstream")
    built=$(git log -1 --format=%B "$built" | git commit-tree "$new_tree" "${parents[@]}")
fi
git update-ref refs/heads/easy-main-built "$built"
if [ "$old_tree" = "$new_tree" ]; then
    echo "main is up to date."
elif [ "$PUSH" = 1 ]; then
    git push origin "$built:refs/heads/main"
    echo "Pushed main. To release: open a pull request main -> build on GitHub and merge it (a draft release is built)."
else
    echo "Built main at $built (branch easy-main-built); not pushed (PUSH=0)."
fi
