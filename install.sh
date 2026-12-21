#!/bin/sh
# Installs or updates Tender on macOS:
#   curl -fsSL https://raw.githubusercontent.com/rdenis96/tender/main/install.sh | sh
# It downloads the latest release with curl and puts Tender.app in /Applications (or ~/Applications).
# Files fetched by curl are not marked as downloaded, so macOS opens the unsigned app without blocking it.
set -eu

main() {
    if [ "$(uname -s)" != Darwin ]; then
        echo "This installer is for macOS. On Windows, get Tender-Setup.exe from https://github.com/rdenis96/tender/releases/latest" >&2
        exit 1
    fi

    dest=/Applications
    [ -w "$dest" ] || dest="$HOME/Applications"
    mkdir -p "$dest"

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT

    echo "Downloading Tender..."
    curl -fsSL --proto '=https' --tlsv1.2 -o "$tmp/tender.zip" \
        https://github.com/rdenis96/tender/releases/latest/download/tender-macos.zip
    ditto -x -k "$tmp/tender.zip" "$tmp/app"
    [ -d "$tmp/app/Tender.app" ] || { echo "The download did not contain Tender.app" >&2; exit 1; }

    # Quit a running copy so the new one starts clean.
    pkill -x tender 2>/dev/null || true
    rm -rf "$dest/Tender.app"
    mv "$tmp/app/Tender.app" "$dest/"
    xattr -dr com.apple.quarantine "$dest/Tender.app" 2>/dev/null || true

    echo "Installed $dest/Tender.app"
    open "$dest/Tender.app"
}

# Everything runs from main, so a script cut off mid-download by the pipe does nothing.
main "$@"
