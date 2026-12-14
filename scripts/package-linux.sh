#!/usr/bin/env bash
# Construit Folie-DMX pour Linux, pour l'architecture de la machine (x86_64 ou aarch64) :
# un AppImage et un paquet .deb. Prévu pour la CI (.github/workflows/linux.yml), sur
# Ubuntu 22.04 : glibc 2.35, ce qui couvre Debian 12 et Raspberry Pi OS Bookworm (2.36).
#
#   scripts/package-linux.sh
#
# Il faut : cargo, dpkg-deb et dpkg-shlibdeps (paquet dpkg-dev), curl, et les paquets de
# compilation listés dans le workflow.
#
# Variables :
#   APPIMAGETOOL   chemin d'appimagetool (défaut : téléchargé depuis AppImage/appimagetool)
#   OUT_DIR        où poser les paquets (défaut : dist/ du dépôt)

set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
out_dir=${OUT_DIR:-"$repo/dist"}

step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\033[31mÉchec : %s\033[0m\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || fail "à lancer sous Linux"
arch=$(uname -m)
case "$arch" in
    x86_64) deb_arch=amd64 ;;
    aarch64) deb_arch=arm64 ;;
    *) fail "architecture non prévue : $arch" ;;
esac

cd "$repo"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
commit=$(git rev-parse --short HEAD)
name="Folie-DMX-$version-$commit-Linux-$arch"
mkdir -p "$out_dir"

work=$(mktemp -d "${TMPDIR:-/tmp}/package-linux.XXXXXX")
trap 'rm -rf "$work"' EXIT

# --- Compilation --------------------------------------------------------------
step "Compilation ($arch)"
cargo build --release --locked --bin folie-dmx --bin folie
bins=(target/release/folie-dmx target/release/folie)

# --- Arborescence commune : /usr ----------------------------------------------
# share/folie-dmx/library à côté de bin/ : c'est là que Folie cherche sa bibliothèque
# de fiches (library_dir dans crates/folie-app/src/app.rs).
step "Arborescence"
usr="$work/usr"
install -Dm755 -t "$usr/bin" "${bins[@]}"
strip "$usr"/bin/*
mkdir -p "$usr/share/folie-dmx"
cp -R library "$usr/share/folie-dmx/library"
install -Dm644 packaging/linux/60-folie-dmx.rules "$usr/share/folie-dmx/60-folie-dmx.rules"
install -Dm644 packaging/linux/folie-dmx.desktop "$usr/share/applications/folie-dmx.desktop"
install -Dm644 LICENSE "$usr/share/doc/folie-dmx/copyright"

FOLIE_ICONSET="$work/iconset" cargo test -q -p folie-app --locked macos_iconset >/dev/null
for size in 16 32 128 256 512; do
    install -Dm644 "$work/iconset/icon_${size}x${size}.png" "$usr/share/icons/hicolor/${size}x${size}/apps/folie-dmx.png"
done

chmod -R u=rwX,go=rX "$usr"

# --- AppImage -----------------------------------------------------------------
step "AppImage"
appdir="$work/Folie-DMX.AppDir"
mkdir -p "$appdir"
cp -R "$usr" "$appdir/usr"
cp packaging/linux/folie-dmx.desktop "$appdir/folie-dmx.desktop"
cp "$usr/share/icons/hicolor/256x256/apps/folie-dmx.png" "$appdir/folie-dmx.png"
ln -s folie-dmx.png "$appdir/.DirIcon"
cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/folie-dmx" "$@"
EOF
chmod 755 "$appdir/AppRun"

tool=${APPIMAGETOOL:-}
if [ -z "$tool" ]; then
    tool="$work/appimagetool"
    curl -fsSL -o "$tool" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage"
    chmod 755 "$tool"
fi
# Pas de FUSE dans les conteneurs de CI : appimagetool s'extrait et se lance.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$arch "$tool" --no-appstream "$appdir" "$out_dir/$name.AppImage"

# --- Paquet .deb ----------------------------------------------------------------
step "Paquet .deb"
deb="$work/deb"
mkdir -p "$deb/DEBIAN"
cp -R "$usr" "$deb/usr"
rm "$deb/usr/share/folie-dmx/60-folie-dmx.rules"
install -Dm644 packaging/linux/60-folie-dmx.rules "$deb/lib/udev/rules.d/60-folie-dmx.rules"

# Dépendances déduites des bibliothèques liées, comme le fait l'empaquetage Debian.
mkdir -p "$work/shlibs/debian"
printf 'Source: folie-dmx\n\nPackage: folie-dmx\nArchitecture: any\n' > "$work/shlibs/debian/control"
depends=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$deb/usr/bin/folie-dmx" "$deb/usr/bin/folie" | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ] || fail "dépendances introuvables"
installed_size=$(du -sk "$deb/usr" | cut -f1)

cat > "$deb/DEBIAN/control" <<EOF
Package: folie-dmx
Version: $version
Architecture: $deb_arch
Maintainer: Michaël Mambole
Installed-Size: $installed_size
Depends: $depends, ffmpeg
Recommends: xdg-utils
Section: misc
Priority: optional
Homepage: https://github.com/michaelmambole/folie-dmx
Description: console lumière DMX libre
 Folie-DMX pilote des projecteurs en DMX : patch avec les fiches Open Fixture
 Library et GDTF, programmation, cues et executors, effets, réaction au son,
 MIDI, OSC et télécommande web. Sorties Art-Net, sACN et interfaces USB
 (Enttec DMX USB Pro et Open DMX, DMX4ALL, uDMX).
EOF
cat > "$deb/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
# Règle udev des interfaces USB : prise en compte sans redémarrer.
if [ "$1" = configure ] && command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules 2>/dev/null || true
    udevadm trigger --subsystem-match=usb --subsystem-match=tty 2>/dev/null || true
fi
EOF
chmod 755 "$deb/DEBIAN/postinst"
dpkg-deb --root-owner-group --build "$deb" "$out_dir/$name.deb"

step "Fait"
echo "Dépendances du .deb : $depends"
ls -l "$out_dir/$name.AppImage" "$out_dir/$name.deb"
