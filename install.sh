#!/usr/bin/env bash
# Easy Horizon for Linux, in one command:
#
#   curl -fsSL https://raw.githubusercontent.com/GoodDay360/easy-horizon/main/install.sh | bash
#
# Installs the newest release for this user only (no sudo), so the launcher can update itself:
#   ~/.local/share/easy-horizon/horizon-launcher    the program
#   ~/.local/bin/easy-horizon                       a command to start it
#   your applications menu                          "Easy Horizon", with its icon
# The download is checked against the release's SHA256SUMS before anything is installed.
#
#   ... | bash -s -- --uninstall    removes all of the above (your worlds and settings stay)
set -euo pipefail

REPO="GoodDay360/easy-horizon"
ASSET="easy-horizon-linux-x86_64.tar.gz"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
INSTALL_DIR="$DATA_HOME/easy-horizon"
BIN_DIR="${EASY_HORIZON_BIN_DIR:-$HOME/.local/bin}"
BIN="$INSTALL_DIR/horizon-launcher"
LINK="$BIN_DIR/easy-horizon"

say() { printf '%s\n' "$*"; }
fail() { printf '❌ %s\n' "$*" >&2; exit 1; }

if [ "${1:-}" = "--uninstall" ]; then
    say "Removing Easy Horizon..."
    [ -x "$BIN" ] && "$BIN" desktop-entry --remove >/dev/null 2>&1 || true
    rm -f "$LINK"
    rm -rf "$INSTALL_DIR"
    say "✅ Easy Horizon is removed. Your worlds, versions and settings are kept."
    exit 0
fi

[ "$(uname -s)" = Linux ] || fail "This installer is for Linux. On Windows and macOS, download Easy Horizon from https://github.com/$REPO/releases/latest"
case "$(uname -m)" in
    x86_64 | amd64) ;;
    *) fail "Easy Horizon is built for x86_64 Linux only; this computer is $(uname -m)." ;;
esac
for tool in curl tar sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || fail "$tool is needed: install it with your package manager, then run this again."
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
url="https://github.com/$REPO/releases/latest/download"

say "Downloading Easy Horizon..."
curl -fL --progress-bar "$url/$ASSET" -o "$tmp/$ASSET" || fail "The download failed: $url/$ASSET"
curl -fsSL "$url/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "The release's SHA256SUMS couldn't be downloaded."

say "Checking the download..."
want=$(awk -v f="$ASSET" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || fail "$ASSET isn't listed in the release's SHA256SUMS."
have=$(sha256sum "$tmp/$ASSET" | cut -d' ' -f1)
[ "$have" = "$want" ] || fail "The download is damaged or was changed (its SHA-256 doesn't match). Nothing was installed."

mkdir -p "$tmp/x"
tar -xzf "$tmp/$ASSET" -C "$tmp/x" || fail "The download couldn't be unpacked."
[ -f "$tmp/x/horizon-launcher" ] || fail "The release doesn't hold the launcher program."

say "Installing into $INSTALL_DIR..."
mkdir -p "$INSTALL_DIR" "$BIN_DIR"
# Beside, then renamed over: a running launcher keeps working, and a broken copy is never left.
install -m 755 "$tmp/x/horizon-launcher" "$BIN.new"
mv -f "$BIN.new" "$BIN"
ln -sf "$BIN" "$LINK"

# The launcher puts itself in the applications menu, with its icon (its desktop-entry command).
if "$BIN" desktop-entry >/dev/null 2>&1; then
    command -v update-desktop-database >/dev/null 2>&1 \
        && update-desktop-database "$DATA_HOME/applications" >/dev/null 2>&1 || true
    menu="✅ It's in your applications menu as \"Easy Horizon\"."
else
    menu="⚠️  It couldn't add itself to the applications menu; start it with: $LINK"
fi

# Libraries the launcher needs that this system lacks, if any.
missing=$(ldd "$BIN" 2>/dev/null | awk '/not found/ { print $1 }' | sort -u | tr '\n' ' ')

say ""
say "✅ Easy Horizon $("$BIN" --version 2>/dev/null | awk '{ print $2 }') is installed."
say "$menu"
case ":$PATH:" in
    *":$BIN_DIR:"*) say "   In a terminal: easy-horizon" ;;
    *) say "   In a terminal: $LINK   (add $BIN_DIR to your PATH to type just easy-horizon)" ;;
esac
say "   It updates itself; run this again any time to reinstall."
if [ -n "$missing" ]; then
    say ""
    say "⚠️  These libraries are missing, install them with your package manager: $missing"
    say "   (usually: libxkbcommon, wayland, vulkan loader, fontconfig, alsa-lib)"
fi
say ""
say "You need Minecraft: Java Edition 26.3 files on this PC (the official launcher, Modrinth App or"
say "similar): Easy Horizon plays offline names only and takes the game's files from that install."
