#!/usr/bin/env bash
# Essai de démarrage sans écran (CI Linux) : lance Folie-DMX dans un serveur X virtuel
# (Xvfb, rendu logiciel de Mesa), vérifie au bout de quelques secondes que la fenêtre
# existe et que le programme tourne encore, en garde une capture, puis l'arrête.
#
#   xvfb-run -a -s "-screen 0 1440x900x24" scripts/smoke-linux.sh <capture.png> <commande…>
#
# Il faut : x11-utils (xwininfo), imagemagick (import), et Mesa (mesa-vulkan-drivers).

set -uo pipefail

shot=$1
shift
log=$(mktemp)
data=$(mktemp -d)

# Réglages et sauvegarde automatique dans un dossier vide : premier lancement.
XDG_DATA_HOME="$data" RUST_LOG=${RUST_LOG:-info} "$@" >"$log" 2>&1 &
pid=$!

window=""
for _ in $(seq 1 30); do
    sleep 1
    kill -0 "$pid" 2>/dev/null || break
    window=$(xwininfo -root -tree | grep '"Folie-DMX —' || true)
    [ -n "$window" ] && break
done
# Quelques images de plus avant la capture.
[ -n "$window" ] && sleep 3

alive=0
kill -0 "$pid" 2>/dev/null && alive=1
[ "$alive" = 1 ] && import -window root "$shot" 2>/dev/null
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null

echo "--- journal de Folie-DMX"
cat "$log"
echo "---"

if grep -q "panicked" "$log"; then
    echo "Échec : panique au démarrage" >&2
    exit 1
fi
if [ "$alive" != 1 ]; then
    echo "Échec : Folie-DMX s'est arrêté tout seul" >&2
    exit 1
fi
if [ -z "$window" ]; then
    echo "Échec : pas de fenêtre principale « Folie-DMX — … » au bout de 30 s" >&2
    exit 1
fi
echo "Démarrage réussi : $window"
