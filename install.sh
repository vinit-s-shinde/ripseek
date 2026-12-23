#!/bin/sh
# ripseek installer for macOS and Linux
# Usage: curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh

set -eu

REPO="vinit-s-shinde/ripseek"
INSTALL_DIR="${HOME}/.local/bin"
BINARY="${INSTALL_DIR}/ripseek"

os="$(uname -s)"
case "$os" in
    Darwin)
        asset="ripseek-macos"
        ;;
    Linux)
        asset="ripseek-linux"
        ;;
    *)
        echo "Unsupported operating system: $os (expected Darwin or Linux)." >&2
        exit 1
        ;;
esac

url="https://github.com/${REPO}/releases/latest/download/${asset}"

mkdir -p "$INSTALL_DIR"
tmp="${INSTALL_DIR}/.ripseek.tmp.$$"
trap 'rm -f "$tmp"' EXIT INT TERM

echo "Downloading ripseek for ${os} from ${url} ..."
if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$tmp"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$tmp" "$url"
else
    echo "curl or wget is required to download ripseek." >&2
    exit 1
fi

chmod +x "$tmp"
mv -f "$tmp" "$BINARY"

echo "Installed ripseek to ${BINARY}"
"$BINARY" --version

# Automatically configure installed AI agents to use ripseek.
# Only touches agent config directories that already exist (never creates new ones).
if "$BINARY" setup --global --yes >/dev/null 2>&1; then
    echo "Configured installed AI agents to use ripseek (run 'ripseek setup --dry-run' to preview)."
else
    echo "Note: ripseek setup did not modify any agent config (no installed agent dirs found)."
fi

case ":${PATH:-}:" in
    *":${INSTALL_DIR}:"*)
        ;;
    *)
        echo ""
        echo "Note: ${INSTALL_DIR} is not on your PATH."
        echo "Add it to your shell profile, for example:"
        echo '  export PATH="$HOME/.local/bin:$PATH"'
        ;;
esac
