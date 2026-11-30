#!/usr/bin/env bash
# Produit le manuel utilisateur en PDF : captures d'écran (show de démonstration dessiné
# hors écran par les tests d'interface), puis Markdown -> Typst (pandoc) -> PDF (typst).
#
#   scripts/manuel.sh               captures, puis PDF
#   scripts/manuel.sh --pdf-seul    PDF avec les captures déjà présentes
#
# Outils : pandoc et typst (brew install pandoc typst).
# Résultat : dist/Folie-DMX-<version>-manuel.pdf
# Les captures sont dans docs/manuel/captures/ ; les sources dans docs/manuel/*.md.

set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
out_dir=${OUT_DIR:-"$repo/dist"}
build="$repo/target/manuel"
captures="$repo/docs/manuel/captures"

step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\033[31mÉchec : %s\033[0m\n' "$*" >&2; exit 1; }

command -v pandoc >/dev/null || fail "pandoc introuvable (brew install pandoc)"
command -v typst >/dev/null || fail "typst introuvable (brew install typst)"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

if [ "${1:-}" != "--pdf-seul" ]; then
    step "Captures d'écran (show de démonstration)"
    rm -rf "$captures"
    mkdir -p "$captures"
    FOLIE_MANUAL_CAPTURES="$captures" cargo test -q -p folie-app --locked manual_captures -- --ignored
fi
[ -f "$captures/icone.png" ] || fail "pas de captures dans $captures : lancer sans --pdf-seul"

step "Chapitres (pandoc)"
rm -rf "$build"
mkdir -p "$build"
cp -R "$captures" "$build/captures"
cp docs/manuel/manuel.typ "$build/"
# La référence des commandes reprend docs/commandes.md (aussi affiché par F1 dans Folie).
sed -e '1s/^# .*/# Référence des commandes/' \
    -e 's/(voir le README)/(voir le chapitre Télécommande, OSC et MIDI)/' \
    docs/commandes.md > "$build/09-commandes.md"
chapters=(docs/manuel/0[1-8]-*.md "$build/09-commandes.md" docs/manuel/1[0-9]-*.md)
# --columns large : pas de largeurs de colonnes imposées, typst les ajuste au contenu.
pandoc --from markdown --to typst --wrap=none --columns=1000 -o "$build/corps.typ" "${chapters[@]}"

step "PDF (typst)"
mkdir -p "$out_dir"
pdf="$out_dir/Folie-DMX-$version-manuel.pdf"
typst compile \
    --root "$build" \
    --font-path crates/folie-app/assets/fonts \
    --input version="$version" \
    --input date="$(LC_ALL=fr_FR.UTF-8 date '+%B %Y' 2>/dev/null || date '+%Y-%m')" \
    "$build/manuel.typ" "$pdf"
echo "Manuel : $pdf"
