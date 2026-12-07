#!/usr/bin/env bash
# easy-horizon: sync GitHub `main`. mirror GitLab `main` to the `upstream` branch, then rebuild `main` as
# `upstream` + the easy-horizon overlay (sync-main.sh, patches/*.patch, .github/workflows/easy-*.yml).
#
# Run it on your PC from your clone of github.com/GoodDay360/easy-horizon:
#   ./sync-main.sh             # mirror GitLab, rebuild main, push both to GitHub
#   ./sync-main.sh --dry-run   # build main locally (branch easy-main-built), push nothing
#   BASE=main ./sync-main.sh   # build from GitLab main (the Nightly code) instead
# By default main is built on upstream's newest stable launcher release (tag launcher@X.Y.Z).
# The patches come from this checkout's patches/. A patch that no longer applies stops the
# run and leaves `main` as it was. It only reads from GitLab; it never pushes there.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

UPSTREAM_URL=${UPSTREAM_URL:-https://gitlab.com/horizon-rust/horizon.git}
PUSH=${PUSH:-1}
BASE=${BASE:-stable}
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

# 2. The overlay comes from this checkout: sync-main.sh, patches/ and .github/workflows/easy-*.yml.
overlay=$(mktemp -d)
work=""
trap 'rm -rf "$overlay"; [ -n "$work" ] && git worktree remove --force "$work" 2>/dev/null || true' EXIT
mkdir -p "$overlay/.github/workflows"
cp -r patches sync-main.sh make-signing-key.sh "$overlay/"
cp .github/workflows/easy-*.yml "$overlay/.github/workflows/" 2>/dev/null || true

# 3. Rebuild main in a scratch worktree.
work=$(mktemp -d)
rmdir "$work"
git worktree add --detach "$work" "$upstream"
(
    cd "$work"
    find .github/workflows -maxdepth 1 -type f ! -name 'easy-*' -delete 2>/dev/null || true
    mkdir -p .github/workflows
    cp "$overlay"/.github/workflows/easy-*.yml .github/workflows/ 2>/dev/null || true
    rm -rf patches
    cp -r "$overlay/patches" "$overlay/sync-main.sh" "$overlay/make-signing-key.sh" .
    for p in patches/*.patch; do
        echo "Applying $p"
        git apply --3way --whitespace=nowarn "$p" || { echo "::error::$p no longer applies on upstream $upstream"; exit 1; }
        # --3way leaves its result staged; a clean apply must not leave conflict markers.
        if git diff --cached --name-only --diff-filter=U | grep -q .; then
            echo "::error::$p conflicts with upstream $upstream"; exit 1
        fi
    done
    git add -A
    git commit -q -m "easy-horizon: $base_name (${upstream:0:10}) + overlay"
)
built=$(git -C "$work" rev-parse HEAD)

# 4. Push only when the tree changed.
old_tree=$(git rev-parse -q --verify 'refs/remotes/origin/main^{tree}' || true)
new_tree=$(git rev-parse "$built^{tree}")
git update-ref refs/heads/easy-main-built "$built"
if [ "$old_tree" = "$new_tree" ]; then
    echo "main is up to date."
elif [ "$PUSH" = 1 ]; then
    git push --force origin "$built:refs/heads/main"
else
    echo "Built main at $built (branch easy-main-built); not pushed (PUSH=0)."
fi
