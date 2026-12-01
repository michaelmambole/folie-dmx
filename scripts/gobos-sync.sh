#!/usr/bin/env bash
# Met à jour les vignettes de gobos livrées avec Folie : library/gobos.zip.
#
# Récupère les images de gobos d'Open Fixture Library (resources/gobos, licence MIT) et de
# QLC+ (resources/gobos, licence Apache 2.0) aux mêmes commits que les fiches (à mettre à
# jour d'abord avec scripts/ofl-sync.sh et scripts/qlcplus-sync.sh), puis rasterise et réduit
# celles que désignent les fiches de library/ (64 × 64, PNG).
#
#   scripts/gobos-sync.sh [commit OFL] [commit QLC+]
set -euo pipefail
cd "$(dirname "$0")/.."

OFL_COMMIT="${1:-$(sed -n 's/^OFL_COMMIT="\${1:-\([0-9a-f]*\)}"/\1/p' scripts/ofl-sync.sh)}"
QLC_COMMIT="${2:-$(sed -n 's/^QLC_COMMIT="\${1:-\([0-9a-f]*\)}"/\1/p' scripts/qlcplus-sync.sh)}"
echo "Gobos : OFL @ $OFL_COMMIT, QLC+ @ $QLC_COMMIT"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/ofl" "$work/qlc"
curl -fsSL "https://codeload.github.com/OpenLightingProject/open-fixture-library/tar.gz/$OFL_COMMIT" \
    | tar -xz -C "$work/ofl" --strip-components=1 "open-fixture-library-$OFL_COMMIT/resources/gobos"
curl -fsSL "https://codeload.github.com/mcallegari/qlcplus/tar.gz/$QLC_COMMIT" \
    | tar -xz -C "$work/qlc" --strip-components=1 "qlcplus-$QLC_COMMIT/resources/gobos"

cargo run -q --release -p folie-fixture --features pack --example gobo_pack -- \
    "$work/ofl/resources/gobos" "$work/qlc/resources/gobos" library library/gobos.zip
echo "library/gobos.zip à jour"
