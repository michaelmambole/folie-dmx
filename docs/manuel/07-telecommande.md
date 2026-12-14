# Télécommande, OSC et MIDI

## Télécommande web

Un téléphone ou une tablette devient une télécommande, sans rien installer : il suffit
d'un navigateur et du même réseau que l'ordinateur. Pratique pour faire le point depuis
la scène, ou envoyer les GO depuis la coulisse.

Le bouton **Télécommande** de la barre du haut ouvre ses réglages. Tout est coupé tant
qu'on ne l'active pas, et seul le réseau local est accepté.

![Le menu Télécommande : adresse, QR code, codes d'accès ; puis l'OSC.](captures/telecommande.png){width=40%}

1. **Activer la télécommande**.
2. Sur le téléphone, ouvrez l'adresse affichée, ou scannez le **QR code**. Si
   l'ordinateur est sur plusieurs réseaux (Wi-Fi et Ethernet), choisissez celui du
   téléphone.
3. Le téléphone demande un code :
   - le **code régie** donne accès à tout ;
   - le **code lecture** ne donne que GO, Back et Flash.

**Nouveaux codes** en tire d'autres (les appareils connectés sont déconnectés).
**Couper la télécommande** déconnecte tout et ferme l'accès. La pastille de la barre du
haut indique combien d'appareils sont connectés (« Télécommande · 1 »).

Sur le téléphone :

- **Executors** : les executors de la page, avec leurs faders, leurs touches, leur
  couleur, la cue en cours et le compte à rebours des Follow et Wait ; le GO principal ;
  le changement de page.
- **Sons** : lancer, arrêter, tout arrêter, avec ce qui joue et où en est la lecture. Le
  code lecture n'y a droit que si la case **Le code lecture lance aussi les sons** est
  cochée.
- **Commande** (code régie) : une ligne de commande, les groupes, les presets par
  famille et les macros.
- Avec le code régie : **Blind** (avec un bandeau tant qu'il est actif), **Tempo** et
  **Tap**, le Grand Master, l'état du programmer. Le timecode reçu s'affiche à côté du
  nom du show.

## OSC

L'**OSC** permet de piloter Folie depuis TouchOSC, QLab, Reaper ou une surface de
contrôle, et de renvoyer son état. Ses réglages sont sous ceux de la télécommande :

- **Port** : celui où Folie écoute (8000 par défaut) ;
- **Port de retour** : celui où le client attend l'état (9000 pour TouchOSC ; 0 : le port
  d'où il écrit) ;
- **Autorisés** : les adresses IP acceptées, séparées par des virgules ; vide, tout le
  réseau local. Il n'y a pas de code : limitez l'accès si le réseau est partagé.

Puis **Activer l'OSC**.

### Messages reçus

| Adresse | Effet |
|---|---|
| `/folie/exec/3/fader 0.75` | fader de la place 3 de la page en cours (0 à 1) ; `/folie/exec/2.5/…` : page 2, place 5 |
| `/folie/exec/3/fader2 0.5`, `fader3` | les faders en plus de l'executor (ses options) |
| `/folie/exec/3/go`, `back`, `off`, `press` | touches de l'executor (une valeur 0, le relâchement, est ignorée) |
| `/folie/exec/3/flash 1` puis `0` | Flash enfoncé, relâché |
| `/folie/go`, `/folie/back` | GO principal, sur l'executor sélectionné |
| `/folie/page 2`, `/folie/page/next`, `/folie/page/prev` | page d'executors |
| `/folie/blackout 1` ou `0` (sans valeur : bascule) | Blackout |
| `/folie/offall` | tout éteindre |
| `/folie/group 3` | sélectionne le groupe 3 |
| `/folie/gm 0.8` | Grand Master, de 0 à 1 |
| `/folie/cmd "Fixture 1 At 50"` | n'importe quelle ligne de commande |
| `/folie/sound/3`, `/folie/sound/3/off` (fondu 1 s), `/folie/sound/off` | sons du show |
| `/folie/blind 1` ou `0` (sans valeur : bascule) | Blind |
| `/folie/tap` | tap tempo |

### État renvoyé

Folie renvoie au client : `/folie/exec/N/fader` (et `fader2`, `fader3` pour un executor
qui en a), `/folie/exec/N/name`,
`/folie/exec/N/cue`, `/folie/exec/N/on` (N : place 1 à 20 de la page en cours),
`/folie/page`, `/folie/page/name`, `/folie/blackout`, `/folie/blind`, `/folie/tempo`.

### Envoyer de l'OSC

Folie peut aussi **envoyer** de l'OSC, par exemple pour piloter Reaper ou QLab depuis
une cue. Dans **Envoi OSC**, donnez un nom et une adresse (`127.0.0.1:8000`) à chaque
destination, puis **Ajouter**. Les destinations sont enregistrées dans le show.

| Commande | Effet |
|---|---|
| `Osc "Reaper" "/play"` | message vers la destination « Reaper » |
| `Osc "Reaper" "/marker" 3` | avec une valeur : entier, réel (`0.5`), négatif ou texte entre guillemets |

### Avec Reaper

**Folie pilote Reaper.** **Ajouter Reaper** crée la destination `127.0.0.1:8000` (Reaper
sur le même ordinateur). Clic droit sur une cue, champ **Au départ** :

```text
Osc "Reaper" "/marker" 3; Osc "Reaper" "/play"
```

Reaper comprend notamment `/play`, `/stop`, `/marker N`, `/region N`, `/action N`.

**Reaper pilote Folie.** Dans Reaper : *Préférences → Control/OSC/web → Add → OSC*,
fichier de motifs *Default*, envoi (*Device IP / port*) vers l'ordinateur de Folie et son
port OSC. Dans Folie, cochez **Suivre les marqueurs de Reaper** : le marqueur N fait
`Goto Cue N` sur l'executor sélectionné.

Sur un même ordinateur, Reaper écoute déjà le port 8000 : mettez l'écoute OSC de Folie sur
un autre port (8001 par exemple), sinon l'un des deux ne démarre pas.

## MIDI

La fenêtre **MIDI** (menu Fenêtres) relie Folie à un contrôleur MIDI : faders, pads et
encodeurs pilotent les executors.

![La fenêtre MIDI, avec le profil Arturia MiniLab 3 chargé.](captures/midi.png){width=70%}

1. Cochez **MIDI actif**. **Relire les ports** après avoir branché un contrôleur.
2. **Entrées** : les ports écoutés (tous par défaut).
3. **Retour vers** : un port de sortie vers le contrôleur, pour allumer les LED des
   boutons quand l'executor joue et renvoyer la position des faders (faders motorisés).

### Apprendre une commande

**Nouvelle association**, puis touchez un bouton ou un fader du contrôleur : il est
associé. Choisissez ensuite l'action :

- pour un executor de la page affichée : **Fader**, **Touche**, **Go**, **Back**,
  **Off** ou **Flash** ; pour un fader, son numéro : 1 le principal, 2 et 3 les faders
  en plus de l'executor ;
- **Go** et **Back** de l'executor sélectionné ;
- **Tout éteindre** ;
- **Page suivante**, **Page précédente**, ou **Page (encodeur)** ;
- **Blackout** (bascule), **Grand Master** ;
- un **Groupe** ;
- une **Commande** : une ligne de commande exécutée à l'appui.

**Apprendre** sur une ligne existante la réassocie à une autre commande du contrôleur ;
**Retirer** la supprime. Les associations appartiennent à l'ordinateur, pas au show.

### Le profil Arturia MiniLab 3

**Profil → Arturia MiniLab 3** remplace les associations par celles du MiniLab 3 :

- faders et encodeurs sur les faders des executors 1 à 10 ;
- l'encodeur principal sur les pages ;
- les pads sur les touches et le Flash des executors 1 à 8, allumés à la couleur de leur
  executor (pleine quand il joue, en veilleuse sinon ; ambre sans couleur) ;
- les touches blanches du clavier sur les executors à boutons 11 à 15, plus Go et Back.

Choisissez le MiniLab comme port de **retour** pour que les pads s'allument.

### MIDI Show Control

Cochez **MIDI Show Control** pour que Folie obéisse aux ordres MSC d'une régie (QLab,
console son…) : **GO** (avec ou sans numéro de cue), **STOP**, **RESUME**, **ALL_OFF**.
La liste de cues désigne l'executor (liste 2 : executor 2). L'**Identifiant** filtre les
messages ; 127 répond à tous.

### Timecode MTC

Le timecode MIDI reçu fait partir les cues qui ont un temps de timecode, dans les
séquences qui suivent le *timecode MIDI* : voir le chapitre *Sons, vidéos et timecode*.
