#!/usr/bin/env bash
# easy-horizon: makes the key launcher updates are signed with (once). The private key goes straight
# into the GitHub secret RELEASE_SIGNING_KEY (the release workflow signs with it) and is never shown
# or kept; the public key is printed, for crates/horizon-release-sign/easy-release-keys.txt, which
# the launcher builds in to check its updates. Running it again replaces the key: launchers built
# with the old public key then refuse new updates, so it refuses unless --replace is given.
set -euo pipefail
repo=GoodDay360/easy-horizon
if gh secret list --repo "$repo" | grep -q '^RELEASE_SIGNING_KEY\b' && [ "${1:-}" != --replace ]; then
    echo "RELEASE_SIGNING_KEY is already set. Pass --replace to make a new key (old launchers then refuse updates)."
    exit 1
fi
umask 077
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
openssl genpkey -algorithm ed25519 -outform DER -out "$work/key"
openssl pkey -inform DER -in "$work/key" -pubout -outform DER | tail -c 32 | base64 > "$work/pub"
base64 -w0 < "$work/key" | gh secret set RELEASE_SIGNING_KEY --repo "$repo"
echo "Secret RELEASE_SIGNING_KEY set on $repo."
echo "Public key (goes in crates/horizon-release-sign/easy-release-keys.txt):"
cat "$work/pub"
