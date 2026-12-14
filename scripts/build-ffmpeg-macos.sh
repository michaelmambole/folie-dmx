#!/usr/bin/env bash
# Compile ffmpeg et ffprobe pour l'app Mac : Universal (Apple Silicon et Intel), liés en
# statique, sans bibliothèque extérieure (seulement les décodeurs de FFmpeg, le décodage
# matériel VideoToolbox et la zlib du système). Licence LGPL : compatible avec la GPL de Folie.
#
#   scripts/build-ffmpeg-macos.sh
#
# Le résultat est gardé dans ~/Library/Caches/folie/ffmpeg-<version>-macos/ (ffmpeg, ffprobe,
# LICENSE.md, VERSION) : scripts/package-macos.sh l'y prend. Rien n'est refait s'il est là.
#
# Variables :
#   FFMPEG_CACHE   dossier du résultat (défaut ci-dessus)

set -euo pipefail

version=9.1
# SHA-256 de ffmpeg-$version.tar.xz : celui qu'épingle la formule Homebrew de FFmpeg
# (`brew info --json=v2 ffmpeg`), une source indépendante de ffmpeg.org.
sha256=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
min_macos=10.13

out=${FFMPEG_CACHE:-"$HOME/Library/Caches/folie/ffmpeg-$version-macos"}

step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\033[31mÉchec : %s\033[0m\n' "$*" >&2; exit 1; }

if [ -x "$out/ffmpeg" ] && [ -x "$out/ffprobe" ]; then
    echo "Déjà construit : $out"
    exit 0
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/ffmpeg-macos.XXXXXX")
trap 'rm -rf "$work"' EXIT

step "Sources de FFmpeg $version"
tarball="$work/ffmpeg-$version.tar.xz"
curl -fL --proto '=https' -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$version.tar.xz"
received=$(shasum -a 256 "$tarball" | cut -d' ' -f1)
[ -n "$sha256" ] || fail "pas de somme de contrôle connue ; celle du fichier reçu est $received (à vérifier, puis à écrire dans ce script)"
[ "$received" = "$sha256" ] || fail "somme de contrôle inattendue : $received"

for arch in arm64 x86_64; do
    step "Compilation $arch"
    src="$work/src-$arch"
    mkdir "$src"
    tar -xf "$tarball" -C "$src" --strip-components 1
    # Intel : sans nasm, les routines assembleur x86 sont laissées de côté (le décodage
    # matériel VideoToolbox fait l'essentiel).
    asm=()
    [ "$arch" = x86_64 ] && asm=(--disable-x86asm)
    (
        cd "$src"
        ./configure \
            --prefix="$work/install-$arch" \
            --arch="$arch" --target-os=darwin --enable-cross-compile \
            --cc="clang -arch $arch" \
            --extra-cflags="-mmacosx-version-min=$min_macos" \
            --extra-ldflags="-mmacosx-version-min=$min_macos" \
            --disable-autodetect --enable-videotoolbox --enable-audiotoolbox --enable-zlib \
            --disable-shared --enable-static \
            --disable-ffplay --disable-doc --disable-network --disable-debug \
            --disable-devices --disable-indevs --disable-outdevs \
            ${asm[@]+"${asm[@]}"} >"$work/configure-$arch.log" 2>&1 || { tail -30 "$work/configure-$arch.log"; fail "configure $arch"; }
        make -j"$(sysctl -n hw.ncpu)" >"$work/make-$arch.log" 2>&1 || { tail -30 "$work/make-$arch.log"; fail "make $arch"; }
    )
done

step "Universal"
mkdir -p "$out"
for tool in ffmpeg ffprobe; do
    lipo -create -output "$out/$tool" "$work/src-arm64/$tool" "$work/src-x86_64/$tool"
    # Rien d'autre que les bibliothèques du système.
    # (Lignes en retrait : les bibliothèques ; les autres nomment chaque architecture.)
    if otool -L "$out/$tool" | grep $'^\t' | grep -v -e $'^\t/usr/lib/' -e $'^\t/System/Library/'; then
        fail "$tool dépend d'une bibliothèque hors du système"
    fi
done
cp "$work/src-arm64/LICENSE.md" "$work/src-arm64/COPYING.LGPLv2.1" "$out/"
"$out/ffmpeg" -hide_banner -version | head -1 >"$out/VERSION"
lipo -info "$out/ffmpeg"
cat "$out/VERSION"
echo "Prêt : $out"
