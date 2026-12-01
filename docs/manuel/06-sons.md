# Sons et timecode

Folie joue les sons du spectacle et les synchronise avec la lumière : une cue lance un
son, un son fait partir des cues ou des commandes à des moments précis. Pour de petites
formes, une seule machine suffit à la régie son et lumière.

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

## Des cues calées sur un son ou sur un timecode

Une séquence peut **suivre** un temps qui défile, et faire partir chaque cue à son heure :

- la **lecture d'un son** : les cues partent quand la lecture en salle passe leur temps ;
- un **timecode MIDI** (MTC) reçu d'un séquenceur, d'un logiciel de vidéo ou d'une autre
  régie.

1. Dans la fenêtre Cues, champ **Suit** : choisissez *timecode MIDI* ou un son.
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
