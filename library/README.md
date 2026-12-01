# Bibliothèque de fixtures

Fichiers au format [Open Fixture Library](https://open-fixture-library.org) (OFL),
rangés par constructeur : `library/<constructeur>/<modèle>.json`. Trois sources, de la
moins prioritaire à la plus prioritaire :

1. **`ofl.zip`** : toute la bibliothèque Open Fixture Library, copiée telle quelle à un
   commit figé du dépôt officiel, avec un index (`folie-index.json`) que Folie lit au
   démarrage ; une fiche n'est ouverte que lorsqu'on s'en sert.
2. **Les fiches de Folie** (dossiers ci-dessous) : elles remplacent la fiche OFL de même
   clé.
3. **La bibliothèque personnelle** de l'utilisateur (`library/` du dossier de données) :
   fiches importées ou modifiées, et l'archive OFL téléchargée par **Patch → Mettre à
   jour la bibliothèque** (utilisée si elle est plus récente que celle livrée).

## Open Fixture Library (`ofl.zip`)

Mise à jour avec `scripts/ofl-sync.sh` (commit noté dans le script, `master` pour le plus
récent). Le script fait passer chaque fiche par le lecteur de Folie : seules celles qui
passent entrent dans l'archive, et [`ofl-rapport.md`](ofl-rapport.md) dit lesquelles sont
écartées et pourquoi. Les anciennes clés qui renvoient vers une autre fiche (`redirectTo`)
ne sont pas reprises.

## Fiches de Folie

| Fichier | Origine |
|---|---|
| `generique/*.json` | Écrites pour Folie-DMX : fiches génériques (constructeur « Générique », en tête de liste dans le Patch) |
| `martin/rush-mh-2-wash.json` | Open Fixture Library (licence MIT, voir ci-dessous) |
| `martin/rush-mh-6-wash.json` | Écrit pour Folie-DMX d'après le manuel Martin, révision D (absent d'OFL) |
| `showtec/sunstrip-active-mkii.json` | Open Fixture Library (licence MIT) |
| `robe/robin-ledbeam-350.json` | Écrit d'après la table DMX Robe v1.4 (absent d'OFL) |
| `starway/servo-color-4k.json` | Open Fixture Library (licence MIT), vérifié avec le manuel Starway |
| `starway/suprakolor-hd.json` | Écrit d'après le manuel Starway « SupraKolor » 2014 v2, mode TOUR (absent d'OFL) |

### Fiches génériques

Pour un appareil absent de la bibliothèque, ou pour patcher vite. Les modes reprennent
les ordres de canaux les plus courants : choisir celui qui correspond au manuel de
l'appareil.

| Fiche | Modes |
|---|---|
| Gradateur 8 bits | 1 canal : intensité |
| Gradateur 16 bits | 2 canaux : intensité, intensité fine |
| LED RGB, RGBW, RGBA, RGBWA+UV | couleurs seules ; Dimmer + couleurs ; couleurs + Dimmer ; Dimmer + couleurs + Strobe ; couleurs + Dimmer + Strobe |
| Changeur CMY | CMY ; Dimmer CMY ; CMY Dimmer |
| Lyre spot | 10 canaux en 8 bits, 12 en 16 bits : pan, tilt, vitesse, dimmer, shutter, roue de couleurs, gobos, rotation, prisme, focus |
| Lyre wash | 10 canaux en 8 bits, 12 en 16 bits : pan, tilt, vitesse, dimmer, shutter, RGBW, zoom |

Les couleurs sont à 0 par défaut, le shutter ouvert et le pan/tilt au milieu. Les
positions des roues de la lyre spot sont indicatives.

## Licence des fichiers issus d'OFL (dont `ofl.zip`)

```text
MIT License

Copyright (c) 2017 Florian & Felix Edelmann

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
