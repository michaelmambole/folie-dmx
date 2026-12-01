#!/usr/bin/env bash
# Met à jour la copie d'Open Fixture Library livrée avec Folie : library/ofl.zip.
#
# Récupère le dossier fixtures/ du dépôt officiel à un commit figé (OFL_COMMIT ci-dessous,
# ou le premier argument : un commit, ou « master » pour le plus récent), fait passer chaque
# fiche par le lecteur de Folie et range celles qui passent dans une archive compressée
# avec un index. Le rapport des fiches écartées va dans library/ofl-rapport.md.
#
#   scripts/ofl-sync.sh            # commit figé
#   scripts/ofl-sync.sh master     # dernière version d'OFL (pensez à reporter le commit ici)
set -euo pipefail
cd "$(dirname "$0")/.."

OFL_REPO="OpenLightingProject/open-fixture-library"
OFL_COMMIT="${1:-d4cc0dd6dc58eddb5edcca2186292b421dc8bf92}"

if [ "$OFL_COMMIT" = "master" ]; then
    OFL_COMMIT=$(git ls-remote "https://github.com/$OFL_REPO.git" refs/heads/master | cut -f1)
fi
echo "Open Fixture Library @ $OFL_COMMIT"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/ofl"
curl -fsSL "https://codeload.github.com/$OFL_REPO/tar.gz/$OFL_COMMIT" -o "$work/ofl.tar.gz"
tar -xzf "$work/ofl.tar.gz" -C "$work/ofl" --strip-components=1 "open-fixture-library-$OFL_COMMIT/fixtures"

# Date du commit : la plus récente des archives (livrée, téléchargée par l'utilisateur) l'emporte.
date=$(curl -fsSL "https://api.github.com/repos/$OFL_REPO/commits/$OFL_COMMIT" \
    | sed -n 's/.*"date": "\([0-9-]*\)T.*/\1/p' | head -1)
date=${date:-$(date -u +%Y-%m-%d)}

cargo run -q --release -p folie-fixture --example ofl_pack -- \
    "$work/ofl/fixtures" library/ofl.zip library/ofl-rapport.md \
    "github.com/$OFL_REPO @ ${OFL_COMMIT:0:12}" "$date"
echo "library/ofl.zip et library/ofl-rapport.md à jour ($date)"
