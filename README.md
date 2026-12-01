<p align="center">
  <img src="docs/manuel/captures/icone.png" width="112" alt="">
</p>

<h1 align="center">Folie-DMX</h1>

<p align="center">
  <b>Console lumière libre pour le spectacle, sur Mac, Windows et Linux.</b><br>
  Programmer, cues et executors à la manière des grandes consoles, sons intégrés,<br>
  Art-Net, sACN, interfaces USB-DMX, MIDI, OSC et télécommande sur téléphone.
</p>

<p align="center">
  <a href="https://github.com/michaelmambole/folie-dmx/releases"><img alt="Version" src="https://img.shields.io/github/v/release/michaelmambole/folie-dmx?include_prereleases&label=version&color=f0a030"></a>
  <img alt="macOS 10.13+, Windows 10+, Linux x86_64 et ARM64" src="https://img.shields.io/badge/macOS%2010.13%2B%20%C2%B7%20Windows%2010%2B%20%C2%B7%20Linux%20x86__64%20%2F%20ARM64-333">
  <a href="LICENSE"><img alt="Licence GPL-3.0" src="https://img.shields.io/badge/licence-GPL--3.0-3a7"></a>
  <a href="https://github.com/michaelmambole/folie-dmx/actions"><img alt="Compilation" src="https://img.shields.io/github/actions/workflow/status/michaelmambole/folie-dmx/windows.yml?branch=master&label=Windows"></a>
  <a href="https://github.com/michaelmambole/folie-dmx/actions/workflows/linux.yml"><img alt="Compilation Linux" src="https://img.shields.io/github/actions/workflow/status/michaelmambole/folie-dmx/linux.yml?branch=master&label=Linux"></a>
</p>

<p align="center">
  <a href="https://github.com/michaelmambole/folie-dmx/releases"><b>Télécharger</b></a> ·
  <a href="https://github.com/michaelmambole/folie-dmx/releases"><b>Manuel PDF</b></a> ·
  <a href="docs/commandes.md">Commandes</a> ·
  <a href="ROADMAP.md">Feuille de route</a>
</p>

<p align="center">
  <img src="docs/manuel/captures/accueil-patche.png" width="900" alt="Fenêtre principale de Folie-DMX : barre STORE, CLEAR, BLIND, HIGHLIGHT, BLACKOUT, Grand Master et GO">
</p>

## Télécharger

Chaque [release](https://github.com/michaelmambole/folie-dmx/releases) contient :

| Fichier | Pour |
|---|---|
| `Folie-DMX-…-macOS-universal.dmg` | Mac Intel et Apple Silicon, macOS 10.13 et plus. Signé et notarisé par Apple. |
| `Folie-DMX-…-Windows-x64.zip` | Windows 10 et 11, 64 bits. Exécutable signé. |
| `Folie-DMX-…-Linux-x86_64.AppImage` | PC sous Linux, 64 bits (Ubuntu 22.04, Debian 12, Fedora 36 et suivants). ⚠️ Non testé sur une vraie machine Linux. |
| `Folie-DMX-…-Linux-aarch64.AppImage` | Raspberry Pi 4 et 5 en système 64 bits (Raspberry Pi OS Bookworm et suivants), autres ARM64. ⚠️ Non testé sur une vraie machine. |
| `Folie-DMX-…-Linux-….deb` | Les mêmes, en paquet Debian, Ubuntu, Raspberry Pi OS : menu des applications et règle d'accès aux interfaces USB compris. |
| `Folie-DMX-…-manuel.pdf` | Le manuel utilisateur illustré, en français. |

Sous Windows, SmartScreen peut encore afficher un avertissement le temps que le certificat
gagne en réputation : « Informations complémentaires », puis « Exécuter quand même ».

Sous Linux, l'AppImage se rend exécutable (`chmod +x`) puis se lance. Pour les interfaces
USB, le compte doit être dans le groupe `dialout` ou la règle udev
[packaging/linux/60-folie-dmx.rules](packaging/linux/60-folie-dmx.rules) être installée
(le .deb s'en charge) : voir le [manuel](docs/manuel/01-prise-en-main.md#sous-linux-et-sur-raspberry-pi).
Les versions Linux sont compilées et démarrées sans écran par la CI à chaque modification ;
on peut aussi les télécharger depuis l'onglet [Actions](https://github.com/michaelmambole/folie-dmx/actions/workflows/linux.yml).

Le projet est en **pré-version** : utilisable, mais à essayer en répétition avant de lui
confier un spectacle.

## Ce que fait Folie-DMX

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/manuel/captures/executors.png" alt="Fenêtre Executors">
<b>Cues et executors.</b> Séquences avec tracking, départs Go, Follow ou Wait, temps par
paramètre, chenillards, modes Flash, Swop, Kill, pages, Grand Master, Oops.
</td>
<td width="50%" valign="top">
<img src="docs/manuel/captures/tracking.png" alt="Fenêtre Tracking">
<b>Tracking.</b> Chaque paramètre, cue par cue : ce que la cue change et ce qu'elle suit.
On édite au clic droit, ou on recharge une cue (<code>At Cue</code>) puis <code>Update</code>.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/manuel/captures/faders-cue-suivante.png" alt="Sortie DMX et faders">
<b>Sortie DMX.</b> Plusieurs univers en Art-Net, sACN, interface USB. Mode <i>invité</i>
pour jouer à côté d'une grandMA2. Les faders montrent et éditent la cue suivante en bleu.
</td>
<td valign="top">
<img src="docs/manuel/captures/scene.png" alt="Vue de scène 3D">
<b>Scène.</b> Une vue 3D des projecteurs, faisceaux et couleurs compris, pour préparer
sans être en salle.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/manuel/captures/sons.png" alt="Fenêtre Sons">
<b>Sons.</b> Lecture intégrée (WAV, AIFF, FLAC, MP3…) avec entrée et sortie, fondus,
enchaînements, marqueurs qui lancent des cues, pré-écoute au casque.
</td>
<td valign="top">
<img src="docs/manuel/captures/patch.png" alt="Patch">
<b>Patch et fiches.</b> Plus de 2 200 appareils livrés (Open Fixture Library et QLC+), fiches génériques,
recherche par constructeur, modèle ou canaux, import GDTF et QLC+, éditeur de fiches.
</td>
</tr>
</table>

Et aussi : ligne de commande à la syntaxe grandMA2 (avec complétion et aide F1), groupes,
presets, effets, macros, Blind, Highlight, télécommande web sur téléphone, OSC (dont Reaper),
MIDI (MiniLab 3, apprentissage, MSC, timecode MTC), réaction au son, sauvegarde automatique
et copies de secours.

## Manuel

Le **manuel utilisateur** (PDF, en français) est joint à chaque
[release](https://github.com/michaelmambole/folie-dmx/releases) : installation, interfaces
et Art-Net, patch, programmation, cues et executors, sons, télécommande, OSC et MIDI,
référence des commandes. Ses sources sont dans [docs/manuel/](docs/manuel/README.md) ;
`scripts/manuel.sh` refait ses captures d'écran et le PDF.

Les commandes (ligne `Folie>`, macros, cues, télécommande) sont décrites dans
[docs/commandes.md](docs/commandes.md), aussi affiché dans Folie : touche F1, bouton `?`
à côté de la ligne de commande, ou `?` tapé dedans.

## Interfaces DMX prises en charge

Une interface USB sort un univers (réglable dans la fenêtre **Sortie DMX**) ; les autres
univers partent en Art-Net. L'interface se choisit dans la pastille de sortie de la barre du
haut ou dans la fenêtre Sortie DMX : pour chaque port série, on indique le type d'interface
(souvent la même puce FTDI, impossible à distinguer automatiquement). Le type choisi pour un
port est retenu ; au lancement, Folie ouvre le premier port FTDI avec ce type (USB Pro par
défaut), sinon un uDMX s'il y en a un.

| Interface | Statut | Notes |
|---|---|---|
| **Enttec DMX USB Pro** et compatibles | ✅ essayée sur matériel | 250 000 bauds, ~25 trames/s |
| **Enttec Open DMX USB**, Eurolite USB-DMX512 (non PRO), clones FTDI simples | ⚠️ non testée sur matériel | l'ordinateur produit le DMX (break, MAB, 513 octets à 250 000 bauds 8N2, 40 trames/s) dans un thread ; break et MAB durent ~1 ms à cause de la latence USB |
| **DMX4ALL** (NanoDMX, Mini-USB-DMX, USB-DMX STAGE-PROFI MK2/MK3) | ⚠️ non testée sur matériel | protocole de la [page officielle](https://www.dmx4all.de/third-party-developers/) : 38 400 bauds, blocs `0xFF` ; seuls les canaux qui changent partent ; les anciens modèles à 19 200 bauds ne sont pas gérés |
| **uDMX** (Anyma) et copies | ⚠️ non testée sur matériel | libusb intégrée (rien à installer sur Mac) ; **Windows : associer le pilote WinUSB avec [Zadig](https://zadig.akeo.ie)** ; Linux : règle udev |
| Art-Net, sACN | ✅ | réseau, en plus de l'interface USB |

Détails et limites de chaque pilote en tête de son fichier dans `crates/folie-dmx/src/`.

Les shows sont des fichiers `.folie` (JSON lisible) qui embarquent les fiches
de fixtures utilisées. Réglages et sauvegarde automatique :
`~/Library/Application Support/Folie-DMX/` sur Mac, `%APPDATA%\Folie-DMX\` sous Windows,
`~/.local/share/Folie-DMX/` sous Linux.

La bibliothèque de fixtures est dans [library/](library/README.md) (format OFL).
Un autre dossier peut être utilisé avec la variable `FOLIE_LIBRARY`.

## Télécommande et OSC

Bouton **Télécommande** de la barre du haut ; tout est coupé tant qu'on ne l'active pas,
et seul le réseau local est accepté.

- **Web** : le téléphone ouvre l'adresse affichée (ou scanne le QR code) et donne un code :
  *régie* (tout) ou *lecture* (GO, Back, Flash). Onglet **Sons** : lancer, arrêter,
  tout arrêter, avec ce qui joue et où en est la lecture ; le code lecture n'y a droit
  que si la case « Le code lecture lance aussi les sons » est cochée. Avec le code régie :
  bouton **Blind** (et un bandeau tant qu'il est actif), **Tempo** et **Tap**, état du
  programmer ; les faders de vitesse et de crossfade s'affichent comme sur la console ;
  l'onglet Commande a aussi les presets (par famille) et les macros ; le timecode reçu
  s'affiche à côté du nom du show, et un executor dont la séquence suit le TC ou un son
  le dit. Sans l'interface :
  `cargo run -p folie-remote --example demo`, puis http://localhost:8090 (codes 1234 et 5678).
- **OSC** (UDP, port 8000 par défaut, retour d'état vers le port 9000 du client) :

| Adresse | Effet |
|---|---|
| `/folie/exec/3/fader 0.75` | fader de la place 3 de la page en cours (0 à 1) ; `2.5` : page 2, place 5 |
| `/folie/exec/3/go`, `back`, `off`, `press` | touches de l'executor (une valeur 0, le relâchement, est ignorée) |
| `/folie/exec/3/flash 1` / `0` | Flash enfoncé / relâché |
| `/folie/go`, `/folie/back` | executor sélectionné |
| `/folie/page 2`, `/folie/page/next`, `/folie/page/prev` | page d'executors |
| `/folie/blackout 1` / `0` (sans valeur : bascule), `/folie/offall`, `/folie/group 3` | |
| `/folie/cmd "Fixture 1 At 50"` | une ligne de commande |
| `/folie/sound/3`, `/folie/sound/3/off` (fondu 1 s), `/folie/sound/off` | sons du show |
| `/folie/blind 1` / `0` (sans valeur : bascule), `/folie/tap` | blind, tap tempo |

Retour d'état : `/folie/exec/N/fader`, `/name`, `/cue`, `/on` (N : place 1 à 20 de la page
en cours), `/folie/page`, `/folie/page/name`, `/folie/blackout`, `/folie/blind`, `/folie/tempo`.

### Reaper

**Folie pilote Reaper** : dans le menu Télécommande, « Ajouter Reaper » crée la destination
`127.0.0.1:8000` (enregistrée dans le show). Clic droit sur une cue, champ *Au départ* :

```text
Osc "Reaper" "/marker" 3; Osc "Reaper" "/play"
```

La commande part au départ de la cue (GO, Goto, chenillard…), repérée « CMD » dans la liste.
Elle accepte aussi toute commande Folie (`Macro 2`, `Go Executor 5`…), séparées par « ; ».
Reaper comprend notamment `/play`, `/stop`, `/marker N`, `/region N`, `/action N`.

**Reaper pilote Folie** : dans Reaper, Préférences > Control/OSC/web > Add > OSC, fichier de
motifs *Default*, envoi (Device IP / port) vers cet ordinateur et le port OSC de Folie. Dans
Folie, cocher « Suivre les marqueurs de Reaper » : le marqueur N fait `Goto Cue N` sur
l'executor sélectionné.

Sur un même ordinateur, Reaper écoute déjà le port 8000 : mettre l'écoute OSC de Folie sur
un autre port (8001 par exemple), sinon l'un des deux ne démarre pas.

## Bibliothèque de fiches

Folie est livré avec **toute la bibliothèque [Open Fixture Library](https://open-fixture-library.org)**
(651 appareils, `library/ofl.zip`), **1631 fiches de [QLC+](https://www.qlcplus.org)**
converties pour les appareils absents d'OFL (`library/qlcplus.zip`), et des **fiches génériques** (gradateurs 8 et 16 bits,
LED RGB, RGBW, RGBA, RGBWA+UV avec ou sans dimmer et strobe, CMY, lyres spot et wash),
rangées sous le constructeur « Générique », en tête de liste. Dans le Patch, la liste
**Type** se filtre en tapant un constructeur, un modèle ou un nombre de canaux
(« martin 14 », « rgbw », « 12ch »). **Mettre à jour la bibliothèque** télécharge la
dernière version d'OFL dans la bibliothèque personnelle, sans toucher à vos fiches.

Les vôtres vont dans la bibliothèque personnelle, à côté des réglages (`library/` du
dossier Folie-DMX). **Rechercher en ligne…** trouve un appareil dans OFL et importe sa
fiche ; **Importer un fichier…** range une fiche OFL (`.json`), GDTF (`.gdtf`) ou QLC+
(`.qxf`), convertie en OFL au passage. Une fiche personnelle de même nom qu'une fiche
livrée la remplace : c'est ainsi qu'on la corrige. Détails dans
[library/README.md](library/README.md).

**Patch → Modifier la fiche… / Nouvelle fiche…** ouvrent l'éditeur de fiches (aussi dans
le menu Fenêtres) : canaux (nom, 8/16 bits, valeur par défaut, plages typées : couleur
d'émetteur, couleur fixe, shutter, angles de pan/tilt, roue…), modes (ordre DMX, cases
vides, duplication) et cellules (canaux modèles « $pixelKey » répétés par cellule). La
fiche est vérifiée en direct et enregistrée dans la bibliothèque personnelle.
Les shows embarquent leurs fiches et restent lisibles sur une autre machine.

## MIDI

Fenêtre **MIDI** (menu Fenêtres) : choisir les entrées (toutes par défaut) et un port de
retour. **Nouvelle association**, puis toucher un bouton ou un fader du contrôleur :
il est associé, et on choisit l'action (fader, touche, Go, Back, Off ou Flash d'un
executor de la page affichée, Go/Back de l'executor sélectionné, page, blackout,
groupe, ligne de commande). **Profil** remplit les associations d'un contrôleur connu
(Arturia MiniLab 3 : faders et encodeurs sur les faders des executors 1 à 10, encodeur
principal sur les pages, pads sur
leurs touches et leur Flash, pads allumés à la couleur de leur executor (pleine quand il
joue, en veilleuse sinon ; ambre sans couleur), touches blanches du clavier sur les
executors à boutons 11 à 15 et Go/Back). Le retour allume les LED des boutons quand l'executor joue
et renvoie la position des faders (faders motorisés). Le **MIDI Show Control** est
compris (GO avec ou sans numéro de cue, STOP, RESUME, ALL_OFF ; la liste de cues
désigne l'executor) et le **timecode MTC** reçu fait partir les cues : clic droit sur une
cue → Timecode (h:mm:ss.cc, ou « Maintenant » pour le temps reçu). Quand la bande
saute, la séquence se cale sur la dernière cue passée. Un séquenceur pilote Folie
par un port MIDI virtuel (gestionnaire IAC sur macOS, loopMIDI sous Windows).

## Sons

Fenêtre **Sons** (menu Fenêtres) : importer ou glisser des fichiers ou des dossiers (WAV, AIFF, FLAC, MP3, OGG,
M4A), régler pour chacun le point d'entrée et de sortie (à la souris sur la forme
d'onde), le volume, les fondus et la boucle, écouter, choisir la sortie audio. Les sons
partent par les commandes `Sound 3`, `Sound 3 Off Fade 2`, `Sound Off`, par exemple dans
le champ « Au départ » d'une cue. À l'enregistrement, ils sont copiés à côté du show
(`concert.folie` -> dossier `concert-sons`). Une séquence peut **suivre la lecture d'un
son** (fenêtre Cues, « Suit ») : ses cues qui ont un temps TC partent quand la lecture
passe ce temps (« Maintenant », pendant l'écoute, cale une cue à l'oreille).

La forme d'onde se zoome (Cmd + molette, Ctrl sous Windows et Linux, ou pincer, autour de la souris ; boutons Zoom,
« Tout », « Entrée-sortie »). Le volume revient à 0 dB par Option-clic (Alt-clic sous Windows et Linux) ou double-clic.
Glisser un son dans la liste le renumérote : les `Sound 3` des cues et des macros et
les séquences qui le suivent sont mis à jour. Comme sur un sampleur, un **groupe**
d'exclusion fait qu'un son qui part coupe net ceux de son groupe.

**Marqueurs** : sous la forme d'onde, chaque son peut porter des marqueurs (double-clic
sur la forme d'onde, ou « Ajouter un marqueur » au temps de la lecture), avec un nom et une
commande quelconque (`Go Executor 2; Macro 3`, `Sound 4`, `Osc "Reaper" "/marker" 2`…).
Quand la lecture en salle passe un marqueur, sa commande part. Ils se déplacent à la
souris sur la forme d'onde ; la pré-écoute ne les déclenche pas.

**Pré-écoute** : une seconde sortie (prise casque du Mac, autre carte son…), choisie
sous la sortie Salle. « Écouter » y joue sans que la salle entende, et un clic sur la
forme d'onde fait écouter depuis ce point ; « En salle » lance le son pour le public.
La pré-écoute ne déclenche rien dans le show : ni les cues qui suivent le son, ni les
groupes d'exclusion.

Avec une carte à plus de deux sorties, chaque son choisit sa paire (1-2, 3-4…), par
exemple la façade en 1-2 et les retours en 5-6. La pré-écoute peut être sur la même
carte que la salle, sur une autre paire (un seul flux audio, la même horloge) ;
`Sound Off` ne la coupe pas.

**Enchaînements** : chaque son peut dire lequel le suit (« Puis »), à la fin sans blanc,
après une pause, ou en fondu croisé (l'un descend pendant que l'autre monte), à
l'échantillon près. `Sound 3` lance toute la chaîne ; un son qui renvoie à lui-même, ou
une chaîne qui revient au début, tourne en boucle. Un son arrêté (à la main, par
`Sound Off`, par son groupe) ne passe pas la main ; un son en boucle non plus.

## Réaction au son

Fenêtre **Son** (menu Fenêtres) : choisir l'entrée (micro, carte son, BlackHole pour la sortie
de Reaper…), le canal, puis **Écouter** (macOS demande l'accès au micro la première fois).
Réactions par executor, enregistrées dans le show : *Pas sur le beat* (Go tous les N beats),
*Fader au niveau* (une bande pilote le fader, entre deux bornes), *Flash sur le beat*.
« Le tempo suit le beat » cale effets et chenillards sur la musique.

## Développement

### Compiler et lancer

Rust 1.95 minimum (`rustup update`).

```bash
cargo run -p folie-app                               # interface graphique

cargo run -- ports                                   # lister les ports (FTDI en premier)
cargo run -- test                                    # sortie virtuelle, canaux 1-4
cargo run -- info --port /dev/cu.usbserial-XXXX      # interroger l'USB Pro
cargo run -- test --port /dev/cu.usbserial-XXXX --channels 1-8 --seconds 20
cargo run -- test --port /dev/cu.usbserial-XXXX --interface open-dmx   # ou dmx4all
cargo run -- test --interface udmx
```

Sous Linux (Debian, Ubuntu), il faut d'abord les en-têtes d'ALSA et de xcb :

```bash
sudo apt install build-essential pkg-config libasound2-dev libxcb1-dev libxcb-randr0-dev
```

Les ports s'appellent alors `/dev/ttyUSB0`… ; `scripts/package-linux.sh` produit l'AppImage
et le .deb de l'architecture de la machine (c'est ce que fait la CI,
[.github/workflows/linux.yml](.github/workflows/linux.yml)).

### Structure

| Crate | Rôle |
|---|---|
| `crates/folie-dmx` | Types DMX (`Universe`), trait `DmxOutput`, interfaces USB (Enttec USB Pro, Open DMX, DMX4ALL, uDMX), Art-Net, sACN |
| `crates/folie-fixture` | Modèle de fixtures, import OFL, patch, rendu attributs → DMX |
| `crates/folie-show` | Fichier de show `.folie` : lecture, écriture atomique |
| `crates/folie-control` | Console : sélection, groupes, presets, ligne de commande |
| `crates/folie-audio` | Réaction au son : entrée audio, niveaux par bande, beat, tempo |
| `crates/folie-remote` | Télécommande web (axum, WebSocket, page embarquée) et OSC |
| `crates/folie-engine` | Moteur temps réel : thread dédié à ~44 Hz, commandes par canal, état publié |
| `crates/folie-cli` | Binaire `folie` : diagnostic et tests matériels |
| `crates/folie-app` | Binaire `folie-dmx` : interface graphique (egui) |

Principe clé : **le moteur ne dépend jamais de l'interface**. Il reçoit des commandes
et publie un instantané de son état ; une interface lente ne peut pas faire
saccader la sortie DMX.

### Tests

Tests : `cargo test`. Pour enregistrer une image de l'interface pendant le test
d'interface : `FOLIE_UI_CAPTURE=<dossier> cargo test -p folie-app`. Les captures du manuel
viennent d'un test à part, lancé par `scripts/manuel.sh`.

Sous Linux, les tests passent sans écran : les tests d'interface (egui_kittest) ne
dessinent que si on leur demande des captures. La CI essaie en plus de démarrer l'AppImage
et le .deb dans un écran virtuel (Xvfb, rendu logiciel de Mesa) : `scripts/smoke-linux.sh`.

Voir [ROADMAP.md](ROADMAP.md) pour la suite.

## Licence

Folie-DMX est un logiciel libre, sous licence [GNU GPL v3](LICENSE) ou ultérieure.
Les polices embarquées (Inter, JetBrains Mono) sont sous licence SIL OFL ; les fiches de
projecteurs de `library/` viennent en grande partie d'Open Fixture Library (MIT) et de Q Light Controller Plus
(Apache 2.0, converties), voir `library/README.md`.
