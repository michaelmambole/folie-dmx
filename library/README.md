# Bibliothèque de fixtures

Fichiers au format [Open Fixture Library](https://open-fixture-library.org) (OFL),
rangés par constructeur : `library/<constructeur>/<modèle>.json`. Quatre sources, de la
moins prioritaire à la plus prioritaire :

1. **`qlcplus.zip`** : les fiches de [Q Light Controller Plus](https://www.qlcplus.org)
   des appareils absents d'Open Fixture Library, converties au format OFL.
2. **`ofl.zip`** : toute la bibliothèque Open Fixture Library, copiée telle quelle à un
   commit figé du dépôt officiel, avec un index (`folie-index.json`) que Folie lit au
   démarrage ; une fiche n'est ouverte que lorsqu'on s'en sert.
3. **Les fiches de Folie** (dossiers ci-dessous) : elles remplacent la fiche OFL de même
   clé.
4. **La bibliothèque personnelle** de l'utilisateur (`library/` du dossier de données) :
   fiches importées ou modifiées, et l'archive OFL téléchargée par **Patch → Mettre à
   jour la bibliothèque** (utilisée si elle est plus récente que celle livrée).

## Open Fixture Library (`ofl.zip`)

Mise à jour avec `scripts/ofl-sync.sh` (commit noté dans le script, `master` pour le plus
récent). Le script fait passer chaque fiche par le lecteur de Folie : seules celles qui
passent entrent dans l'archive, et [`ofl-rapport.md`](ofl-rapport.md) dit lesquelles sont
écartées et pourquoi. Les anciennes clés qui renvoient vers une autre fiche (`redirectTo`)
ne sont pas reprises.

## Q Light Controller Plus (`qlcplus.zip`)

Mise à jour avec `scripts/qlcplus-sync.sh`, après `scripts/ofl-sync.sh` (commit QLC+ noté
dans le script). Chaque fiche `.qxf` est convertie au format OFL par Folie
(`crates/folie-fixture/src/qxf.rs`) ; un appareil déjà dans OFL n'est pas repris (même
constructeur et même modèle, sans tenir compte des espaces, tirets et majuscules). Les
cellules (`Head`) des barres de LED ne sont pas reprises : chaque canal reste un paramètre
de la fixture. Le bilan est dans [`qlcplus-rapport.md`](qlcplus-rapport.md).

Ces fiches sont des **versions modifiées** (converties de format) des fiches de QLC+,
distribuées sous licence Apache 2.0 : voir [`LICENSE-QLCPLUS.txt`](LICENSE-QLCPLUS.txt).
Copyright de leurs auteurs respectifs (indiqués dans chaque fiche, champ `meta.authors`) et
du projet Q Light Controller Plus (Massimo Callegari et contributeurs).

## Images de gobos (`gobos.zip`)

Vignettes PNG 64 × 64 (clair = lumière, noir = métal) des gobos que désignent les fiches :
`gobos/<nom>.png` pour les images d'Open Fixture Library (`resources/gobos`, licence MIT
ci-dessous), `qlcplus/<dossier>/<nom>.png` pour celles de QLC+ (`resources/gobos`, licence
Apache 2.0, voir [`LICENSE-QLCPLUS.txt`](LICENSE-QLCPLUS.txt)). Ce sont des **versions
modifiées** : rasterisées depuis le SVG, réduites, posées sur fond blanc. Mise à jour avec
`scripts/gobos-sync.sh`, après les deux scripts ci-dessus.

Quand Folie lit une fiche, il range dans la fiche elle-même les images qu'elle désigne :
elles suivent ensuite la fiche dans les shows et les copies modifiées. Les images des
archives GDTF importées (dossier `wheels/`) sont réduites de la même façon et rangées dans
la fiche de la bibliothèque personnelle.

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
