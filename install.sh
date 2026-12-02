#!/bin/sh
# Installs Feather for the current user, without sudo (Linux x86_64, macOS).
#
#   curl -fsSL https://raw.githubusercontent.com/HorusExE69/feather/main/install.sh | sh
#
# Puts `feather` and its short name `fth` in ~/.local/bin, a menu entry with
# the icon (Linux) or ~/Applications/Feather.app (macOS), and links the
# Claude SKILL to ~/.claude/skills/feather. Run it again to update.
#
# Settings (environment variables):
#   FEATHER_PREFIX   where to install (default ~/.local): bin/ and share/feather/
#   FEATHER_VERSION  a release tag (v0.1.0) instead of the latest release
#   FEATHER_ARCHIVE  a feather-*.tar.gz already on disk instead of downloading
#
#   sh install.sh --uninstall    removes what this script installed

set -eu

REPO="HorusExE69/feather"
PREFIX="${FEATHER_PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin"
SHARE="$PREFIX/share/feather"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
DESKTOP="$DATA_HOME/applications/feather.desktop"
APP="$HOME/Applications/Feather.app"
SKILL_LINK="$HOME/.claude/skills/feather"

say() { printf '%s\n' "$*"; }
fail() { printf 'feather : %s\n' "$*" >&2; exit 1; }

uninstall() {
    rm -f "$BIN/feather" "$BIN/fth" "$DESKTOP"
    rm -rf "$SHARE"
    if [ "$(uname -s)" = Darwin ]; then
        rm -rf "$APP"
    fi
    # Only our link: a folder of the user's own stays.
    if [ -L "$SKILL_LINK" ]; then
        rm -f "$SKILL_LINK"
    fi
    say "Feather est désinstallé (la config dans ~/.config/feather reste)."
}

if [ "${1:-}" = "--uninstall" ]; then
    uninstall
    exit 0
fi

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) TARGET=linux-x86_64 ;;
    Darwin-*) TARGET=macos-universal ;;
    *) fail "pas de version pour $(uname -s) $(uname -m) (Linux x86_64 et macOS seulement ; sous Windows, install.ps1)" ;;
esac

WORK="$(mktemp -d "${TMPDIR:-/tmp}/feather-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT INT TERM

if [ -n "${FEATHER_ARCHIVE:-}" ]; then
    cp "$FEATHER_ARCHIVE" "$WORK/feather.tar.gz"
else
    if [ -n "${FEATHER_VERSION:-}" ]; then
        URL="https://github.com/$REPO/releases/download/$FEATHER_VERSION/feather-$TARGET.tar.gz"
    else
        URL="https://github.com/$REPO/releases/latest/download/feather-$TARGET.tar.gz"
    fi
    say "Téléchargement de $URL"
    if command -v curl >/dev/null 2>&1; then
        curl -fL --progress-bar -o "$WORK/feather.tar.gz" "$URL" || fail "téléchargement impossible"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --show-progress -O "$WORK/feather.tar.gz" "$URL" || fail "téléchargement impossible"
    else
        fail "il faut curl ou wget"
    fi
fi

mkdir -p "$WORK/x"
tar -xzf "$WORK/feather.tar.gz" -C "$WORK/x" || fail "archive illisible"
[ -f "$WORK/x/feather" ] || fail "l'archive ne contient pas feather"
"$WORK/x/feather" --version >/dev/null 2>&1 || fail "ce binaire ne démarre pas sur cette machine"

# The binary: copied next to the old one, then renamed over it, so that a
# Feather running right now keeps its file and the next launch gets the new.
mkdir -p "$BIN" "$SHARE"
cp "$WORK/x/feather" "$BIN/.feather.new"
chmod 755 "$BIN/.feather.new"
mv -f "$BIN/.feather.new" "$BIN/feather"
ln -sf feather "$BIN/fth"

# Icon and SKILL, replaced as a whole.
rm -rf "$SHARE/skill"
for file in feather.png feather.icns; do
    if [ -f "$WORK/x/$file" ]; then
        cp "$WORK/x/$file" "$SHARE/"
    fi
done
if [ -d "$WORK/x/skill" ]; then
    cp -R "$WORK/x/skill" "$SHARE/skill"
fi

if [ "$TARGET" = linux-x86_64 ]; then
    mkdir -p "$(dirname "$DESKTOP")"
    cat > "$DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=Feather
GenericName=Éditeur de code
Comment=Un éditeur de code rapide et minimaliste
Exec="$BIN/feather" %F
Icon=$SHARE/feather.png
Terminal=false
Categories=Development;TextEditor;IDE;
MimeType=text/plain;text/x-csrc;text/x-chdr;text/x-c++src;text/x-python;text/x-shellscript;text/x-makefile;text/markdown;
StartupWMClass=feather
StartupNotify=true
EOF
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$(dirname "$DESKTOP")" >/dev/null 2>&1 || true
    fi
else
    # A small app bundle that starts the installed binary: Feather in the
    # Dock, Spotlight and Launchpad.
    rm -rf "$APP"
    mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
    cp "$SHARE/feather.icns" "$APP/Contents/Resources/feather.icns" 2>/dev/null || true
    cat > "$APP/Contents/MacOS/Feather" <<EOF
#!/bin/sh
exec "$BIN/feather" "\$@"
EOF
    chmod 755 "$APP/Contents/MacOS/Feather"
    VERSION="$("$BIN/feather" --version | sed 's/^feather //')"
    cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Feather</string>
    <key>CFBundleIdentifier</key><string>io.github.horusexe69.feather</string>
    <key>CFBundleExecutable</key><string>Feather</string>
    <key>CFBundleIconFile</key><string>feather</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
fi

# The SKILL for Claude Code: a link, so that an update updates it too. A
# folder of the user's own is left alone.
if [ -d "$SHARE/skill" ]; then
    if [ -e "$SKILL_LINK" ] && [ ! -L "$SKILL_LINK" ]; then
        say "SKILL : $SKILL_LINK existe déjà (pas un lien), laissé tel quel."
    else
        mkdir -p "$(dirname "$SKILL_LINK")"
        ln -sfn "$SHARE/skill" "$SKILL_LINK"
    fi
fi

say ""
say "$("$BIN/feather" --version) installé dans $BIN (feather et fth)."
case ":$PATH:" in
    *":$BIN:"*) say "Lance-le avec : feather ." ;;
    *)
        say "$BIN n'est pas dans ton PATH. Ajoute cette ligne à ~/.zshrc (ou ~/.bashrc) :"
        say "    export PATH=\"$BIN:\$PATH\""
        ;;
esac
