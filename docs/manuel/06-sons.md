# Sons, vidéos et timecode

Folie joue les sons du spectacle et les synchronise avec la lumière : une cue lance un
son, un son fait partir des cues ou des commandes à des moments précis. Il projette aussi
des clips vidéo et des photos sur un vidéoprojecteur. Pour de petites formes, une seule machine suffit à
la régie son, lumière et vidéo.

> La lecture des sons n'a encore été essayée qu'avec un mélangeur muet. Signalez
> craquements, décalages ou sorties mal routées.

## La fenêtre Sons

![La fenêtre Sons : un son avec ses fondus et deux marqueurs.](captures/sons.png){width=100%}

### Sorties

- **Salle** : la carte son du public.
- **Pré-écoute** : une seconde sortie, pour écouter au casque sans que la salle entende
  (voir plus bas).
- **Tout arrêter** coupe tous les sons de la salle.

### Importer

**Importer des sons…**, ou glissez des fichiers ou des dossiers entiers dans la
fenêtre. Formats : WAV, AIFF, FLAC, MP3, OGG, M4A.

À l'enregistrement du show, les fichiers sont **copiés à côté du show** : pour
`concert.folie`, dans le dossier `concert-sons`. Le show et ses sons voyagent ensemble.

Les sons sont numérotés. Glisser un son dans la liste le renumérote : les `Sound 3` des
cues et des macros, et les séquences qui suivent ce son, sont mis à jour.

### Régler un son

- **Nom**.
- **Forme d'onde** : les points d'**entrée** et de **sortie** se placent à la souris. Le
  zoom se fait avec Cmd + molette (Ctrl + molette sous Windows et Linux) ou en pinçant le pavé tactile, autour de la souris ; ou
  avec les boutons **Zoom avant**, **Zoom arrière**, **Tout** et **Entrée-sortie**.
- **Volume**, en dB ; Option-clic / Alt-clic ou double-clic : retour à 0 dB.
- **En boucle**.
- **Fondu d'entrée** et **Fondu de sortie**.
- **Groupe** d'exclusion, comme sur un sampleur : un son qui part coupe net ceux de son
  groupe.
- **Puis** : l'enchaînement (plus bas).
- Avec une carte son à plus de deux sorties, chaque son choisit sa **paire** de sorties
  (1-2, 3-4…), par exemple la façade en 1-2 et les retours en 5-6.

**Écouter** lance le son ; **Arrêter** l'arrête.

### Lancer un son depuis la lumière

| Commande | Effet |
|---|---|
| `Sound 3` | lance le son 3 (et ceux qui le suivent) |
| `Sound 3 Off` | l'arrête net |
| `Sound 3 Off Fade 2` | l'arrête en fondu de 2 s |
| `Sound Off` | arrête tous les sons |
| `Sound Off Fade 2` | tous, en fondu de 2 s |

Le plus courant : clic droit sur une cue, champ **Au départ** : `Sound 3`. Le son part
avec la cue. Dans le show de démonstration, la cue 1 « Entrée public » lance le son 1.

### Enchaînements

Chaque son peut dire lequel le suit (**Puis**) :

- à la fin, sans blanc ;
- après une pause ;
- en fondu croisé : l'un descend pendant que l'autre monte.

L'enchaînement est réglé à l'échantillon près. `Sound 3` lance toute la chaîne. Un son
qui renvoie à lui-même, ou une chaîne qui revient au début, tourne en boucle. Un son
arrêté (à la main, par `Sound Off`, par son groupe) ne passe pas la main ; un son en
boucle non plus.

### Marqueurs

Sous la forme d'onde, chaque son peut porter des **marqueurs** : un temps, un nom et une
commande quelconque (`Go Executor 2; Macro 3`, `Sound 4`, `Osc "Reaper" "/marker" 2`…).
Quand la lecture **en salle** passe un marqueur, sa commande part.

- **Ajouter un marqueur** le pose au temps de la lecture ; un **double-clic** sur la forme
  d'onde le pose à cet endroit.
- Les marqueurs se déplacent à la souris sur la forme d'onde, et se retirent par leur
  croix.

### Pré-écoute

La **pré-écoute** est une seconde sortie : la prise casque du Mac, une autre carte son, ou
une autre paire de sorties de la carte de la salle (un seul flux audio, la même horloge).

- **Écouter** joue alors dans le casque, sans que la salle entende ;
- un **clic sur la forme d'onde** fait écouter à partir de cet endroit ;
- **En salle** lance le son pour le public.

La pré-écoute ne déclenche rien dans le show : ni marqueurs, ni cues qui suivent le son,
ni groupes d'exclusion. `Sound Off` ne la coupe pas.

## La fenêtre Vidéos

Folie projette des clips et des photos en plein écran sur un second écran : un vidéoprojecteur branché
en HDMI, un écran LED, une télévision.

![La fenêtre Vidéos : un clip projeté, ses fondus, un marqueur, et l'aperçu de la sortie.](captures/videos.png){width=100%}

> La sortie vidéo n'a encore été essayée que hors écran. Signalez saccades, décalages
> entre l'image et le son, ou une sortie qui s'ouvre sur le mauvais écran.

### La sortie

- **Écran** : l'écran du vidéoprojecteur. Folie y ouvre une fenêtre sans bord, en plein
  écran, noire quand rien ne joue. Le choix est gardé avec l'ordinateur, pas dans le show.
  Un écran débranché est signalé ; la sortie revient quand on le rebranche.
- **Mire** : quadrillage, cercle et barres de couleur, pour la mise au point et le cadrage
  du projecteur.
- **Tout arrêter** (`Video Off`) coupe tous les clips.
- **Échap** sur la sortie la ferme : utile si l'on a choisi par erreur l'écran principal,
  que la sortie recouvre alors.
- L'**aperçu**, à droite, montre ce qui sort.

### Les clips

**Importer…** ou glisser des fichiers sur la fenêtre : des vidéos (MP4, MOV, M4V, MKV,
WEBM, AVI, MPG, MXF) ou des photos (PNG, JPEG, HEIC, HEIF, AVIF, TIFF, BMP, WEBP). Comme
les sons, ils sont copiés à côté du show à l'enregistrement, dans le dossier
`concert-videos`.

Pour chaque clip :

- **Entrée** et **Sortie** : la partie projetée ;
- **Fondu d'entrée** depuis le noir. Si un autre clip passe, il descend pendant ce temps :
  c'est un fondu enchaîné ;
- **Fondu de sortie** vers le noir, avant la sortie ;
- **Boucle** : de l'entrée à la sortie, jusqu'à `Video Off` ;
- **Volume** du son du clip. Il passe par la carte son de la salle (fenêtre Sons), et
  l'image se cale sur lui. `Sound Off` ne le coupe pas : `Video Off` le fait ;
- des **marqueurs**, comme pour les sons : une commande part quand la projection passe
  leur temps (`Go Executor 2`, `Macro 3`, `Video 4`…).

Une **photo** n'a que trois réglages : sa **durée** (*jusqu'à l'arrêt* par défaut : elle
reste jusqu'à `Video Off` ou au clip suivant) et ses **fondus** d'entrée et de sortie. Une
photo prise en portrait au téléphone est redressée, et projetée avec des bandes noires sur
les côtés.

Un clip ou une photo se lance avec `Video 2`, depuis la ligne de commande, la commande « Au départ »
d'une cue, une macro, un marqueur de son, la télécommande ou l'OSC. `Video 2 Off Fade 3`
l'éteint en 3 secondes.

### FFmpeg

Folie décode les vidéos avec **FFmpeg**, un programme libre lancé à côté. Il est fourni
avec l'app Mac et le zip Windows (dossier `ffmpeg`, avec sa licence) ; le paquet Linux
l'installe comme dépendance. S'il manque, la fenêtre Vidéos le signale en rouge.

## Des cues calées sur un son, un clip ou un timecode

Une séquence peut **suivre** un temps qui défile, et faire partir chaque cue à son heure :

- la **lecture d'un son** : les cues partent quand la lecture en salle passe leur temps ;
- la **projection d'un clip** : de même, au temps du clip ;
- un **timecode MIDI** (MTC) reçu d'un séquenceur, d'un logiciel de vidéo ou d'une autre
  régie.

1. Dans la fenêtre Cues, champ **Suit** : choisissez *timecode MIDI*, un son ou un clip.
2. Clic droit sur une cue, champ **Timecode** : son temps de départ, en `h:mm:ss.cc`.
   **Maintenant** prend le temps suivi à l'instant : pendant l'écoute du son, on cale
   ainsi une cue à l'oreille.

Une cue qui a un temps de timecode est repérée dans la liste. Quand le timecode saute (on
reprend la bande plus loin), la séquence se cale sur la dernière cue passée. Le timecode
reçu s'affiche aussi sur la télécommande.

Pour recevoir le MTC, activez le MIDI et choisissez l'entrée (chapitre suivant). Sur un
même ordinateur, un séquenceur envoie son timecode par un port MIDI virtuel : le
gestionnaire **IAC** sur Mac (Configuration audio et MIDI), **loopMIDI** sous Windows ; sous Linux, les ports ALSA des applications se relient
directement (`aconnect`, ou l'onglet MIDI d'un gestionnaire comme qpwgraph).

## Réaction au son

La fenêtre **Réaction au son** fait réagir la lumière à la musique : un micro, une carte
son, ou la sortie d'un logiciel (par exemple Reaper, à travers BlackHole sur Mac).

![La fenêtre Réaction au son.](captures/reaction-son.png){width=60%}

1. Choisissez l'**Appareil** d'entrée et le **Canal**, et au besoin le **Gain** (pour une
   entrée trop faible ; chaque bande se règle ensuite seule de 0 à 100 %).
2. **Écouter** ouvre l'entrée (macOS demande l'accès au micro la première fois).
3. L'**Analyse** montre le niveau, les bandes (Graves, Médiums, Aigus), le beat et le
   tempo détectés. **Le tempo suit le beat** cale les effets et les chenillards sur la
   musique.
4. **Ajouter une réaction**, pour l'executor sélectionné :
   - **Pas sur le beat** : un Go tous les N beats ;
   - **Fader au niveau** : une bande (Niveau, Graves, Médiums, Aigus) pilote le fader de
     l'executor, entre deux bornes ;
   - **Flash sur le beat**.

Les réactions sont enregistrées dans le show.
