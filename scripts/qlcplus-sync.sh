#!/usr/bin/env bash
# Met à jour les fiches QLC+ livrées avec Folie : library/qlcplus.zip.
#
# Récupère resources/fixtures de Q Light Controller Plus (licence Apache 2.0) à un commit
# figé (QLC_COMMIT ci-dessous, ou le premier argument : un commit, ou « master »), convertit
# chaque fiche .qxf au format Open Fixture Library et ne garde que les appareils absents de
# library/ofl.zip (à mettre à jour d'abord avec scripts/ofl-sync.sh). Rapport :
# library/qlcplus-rapport.md.
set -euo pipefail
cd "$(dirname "$0")/.."

QLC_REPO="mcallegari/qlcplus"
QLC_COMMIT="${1:-6e7fdae6d71990776fe7e4d88542a23f09b0d4ec}"

if [ "$QLC_COMMIT" = "master" ]; then
    QLC_COMMIT=$(git ls-remote "https://github.com/$QLC_REPO.git" refs/heads/master | cut -f1)
fi
echo "QLC+ @ $QLC_COMMIT"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/qlc"
curl -fsSL "https://codeload.github.com/$QLC_REPO/tar.gz/$QLC_COMMIT" -o "$work/qlc.tar.gz"
tar -xzf "$work/qlc.tar.gz" -C "$work/qlc" --strip-components=1 "qlcplus-$QLC_COMMIT/resources/fixtures"

date=$(curl -fsSL "https://api.github.com/repos/$QLC_REPO/commits/$QLC_COMMIT" \
    | sed -n 's/.*"date": "\([0-9-]*\)T.*/\1/p' | head -1)
date=${date:-$(date -u +%Y-%m-%d)}

cargo run -q --release -p folie-fixture --example qlc_pack -- \
    "$work/qlc/resources/fixtures" library/ofl.zip library/qlcplus.zip library/qlcplus-rapport.md \
    "github.com/$QLC_REPO @ ${QLC_COMMIT:0:12}" "$date"
echo "library/qlcplus.zip et library/qlcplus-rapport.md à jour ($date)"
