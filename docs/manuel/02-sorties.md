# Interfaces et sorties DMX

Folie calcule en permanence l'état de chaque canal, environ 44 fois par seconde, et
l'envoie à une interface USB, au réseau, ou aux deux. Tant qu'aucune interface n'est
choisie, la sortie est **virtuelle** : tout fonctionne, rien ne sort.

Ce calcul a lieu dans un moteur séparé de l'interface : une fenêtre qui rame ne fait pas
saccader la lumière.

## Interfaces USB

### Choisir l'interface

L'interface se choisit dans la pastille de sortie, en haut à droite (« Virtuelle » au
départ), ou par le bouton **Interface** de la fenêtre **Sortie DMX**.

![Le menu des interfaces : sortie virtuelle, ports série, recherche.](captures/menu-interfaces.png){width=45%}

Le menu liste :

- la sortie **virtuelle** ;
- chaque **port série** de l'ordinateur ; ceux d'une puce FTDI (la plupart des
  interfaces DMX) sont marqués `[FTDI]` ;
- les **uDMX** branchés ;
- **Rechercher les interfaces**, après avoir branché une interface.

Beaucoup d'interfaces utilisent la même puce FTDI : Folie ne peut pas deviner laquelle est
branchée. Pour un port série, un sous-menu demande donc le **type d'interface**. Ce choix
est retenu pour ce port : au lancement suivant, Folie ouvre de lui-même le premier port
FTDI avec le type choisi (Enttec USB Pro par défaut), sinon un uDMX s'il y en a un.

### Interfaces prises en charge

| Interface | Statut |
|---|---|
| **Enttec DMX USB Pro** et compatibles | essayée sur matériel |
| **Enttec Open DMX USB**, Eurolite USB-DMX512 (non PRO), clones FTDI simples | non testée sur matériel |
| **DMX4ALL** (NanoDMX, Mini-USB-DMX, USB-DMX STAGE-PROFI MK2 et MK3) | non testée sur matériel |
| **uDMX** (Anyma) et ses copies | non testée sur matériel |

Les interfaces « non testées » ont été écrites d'après la documentation de leur fabricant,
sans avoir encore été essayées sur un vrai boîtier ; Folie les signale par un texte ambre.
Si vous en avez une, dites-nous si elle marche.

Quelques précisions :

- **Enttec USB Pro** : l'interface produit elle-même le signal DMX ; c'est la plus sûre.
- **Open DMX et clones FTDI** : c'est l'ordinateur qui fabrique le signal DMX, ce qui
  le rend plus sensible à la charge de la machine.
- **DMX4ALL** : seuls les canaux qui changent partent. Les anciens modèles à 19 200 bauds
  ne sont pas gérés.
- **uDMX sous Windows** : il faut d'abord associer le pilote **WinUSB** au uDMX avec
  l'outil gratuit **Zadig** (<https://zadig.akeo.ie>). Rien à installer sur Mac. Sous
  Linux, il faut la règle udev de Folie-DMX (voir « Accès aux interfaces USB » au chapitre
  Prise en main).
- **Linux, « accès refusé à l'interface »** : le compte n'a pas le droit d'ouvrir le port.
  Ajoutez-le au groupe `dialout` ou installez la règle udev (même section).

### Un seul univers par interface USB

Une interface USB sort **un univers**. Celui qu'elle envoie se règle dans la fenêtre
**Sortie DMX**, champ *univers* à côté du bouton Interface. Les autres univers du patch
partent en Art-Net.

### Interface débranchée

Si l'interface est débranchée en cours de route, la pastille passe au rouge
(« … débranchée ») et la barre d'état le signale. Folie tente de la rouvrir chaque
seconde et la reprend dès qu'elle revient ; la ligne de commande annonce alors
« … reconnectée ».

### Diagnostic en ligne de commande

Folie est livré avec un petit outil de diagnostic, `folie` (`folie.exe` sous Windows ;
sur Mac, dans `Folie-DMX.app/Contents/MacOS/` ; sous Linux, installé avec le paquet .deb,
ou dans l'AppImage, `usr/bin/folie`), à lancer dans un terminal :

| Commande | Effet |
|---|---|
| `folie ports` | liste les ports série, interfaces FTDI en premier |
| `folie info --port <port>` | interroge une Enttec USB Pro |
| `folie test --port <port>` | fait « respirer » les canaux 1 à 4 sur l'interface |
| `folie test --port <port> --interface open-dmx` | idem, pour une Open DMX (ou `dmx4all`) |
| `folie test --interface udmx` | idem, sur un uDMX |

## La fenêtre Sortie DMX

![La fenêtre Sortie DMX : sortie, Art-Net sur deux univers, sACN, grille des canaux et faders.](captures/sortie-dmx.png){width=100%}

En haut, la ligne **Sortie** résume ce qui part réellement, la cadence et le nombre
d'erreurs. Viennent ensuite les réglages Art-Net et sACN, puis :

- **la grille** : les 512 canaux de l'univers choisi (onglets *Univers 1*, *Univers 2*…).
  Un canal patché est teinté, sa valeur s'affiche, un canal forcé à la main est en rouge.
  Survolez un canal pour savoir à quelle fixture et quel paramètre il appartient ;
- **la sélection** : un clic choisit un canal (les faders s'y placent). Pour en choisir
  plusieurs, glissez dans la grille, Maj-clic pour une plage, Cmd-clic (Ctrl sous Windows
  et Linux) pour en ajouter ou en retirer un. La barre **Sélection** les règle ensemble :
  un niveau commun en DMX, **Plein**, **Zéro**, **Éventail** (de 0 à 255 dans l'ordre),
  **Rendre**. Elle affiche la commande équivalente (`Dmx 3 Thru 6 + 10`), et **Ligne de
  commande** la recopie, prête à recevoir sa valeur ;
- **les faders** : 16 canaux à la fois (pages ‹ ›). Bouger un fader **force** le canal,
  par-dessus tout le reste ; il apparaît en rouge. Double-clic : plein ou zéro ; clic
  droit : relâcher. **Relâcher les canaux forcés** les rend tous au moteur.

Les faders servent à essayer un appareil canal par canal, ou à dépanner. Le mode
**Cue suivante** est décrit au chapitre des cues.

La ligne de commande force aussi des canaux, plusieurs à la fois, en valeurs DMX :
`Dmx 17 At 255`, `Dmx 1 Thru 12 At 50 %`, `Dmx 2.1 Thru 2.24 At 0 Thru 255` (un éventail sur
l'univers 2), `Dmx Universe 2 At 0`. `Dmx Off` les rend tous. Au-delà de 64 canaux allumés
d'un coup, Folie demande de valider la commande une seconde fois. Tant que des canaux sont
forcés, une pastille rouge les compte dans la barre du haut ; un clic les rend tous.
Comme toute commande, `Dmx` marche aussi depuis la télécommande, en OSC (`/folie/cmd`) ou
dans une macro : pratique pour essayer un projecteur au pied de l'appareil, téléphone en main.

## Art-Net

Art-Net transporte le DMX sur un réseau Ethernet ou Wi-Fi, vers des boîtiers appelés
**nodes**, ou vers une autre console. Il part **en plus** de l'interface USB.

Dans la fenêtre Sortie DMX :

- **Actif** : envoie chaque univers du patch en Art-Net. Une pastille **Art-Net** verte
  apparaît alors dans la barre du haut.
- **Destination** : l'adresse IP d'un node ou d'une console, ou une adresse de diffusion
  (`255.255.255.255`, `2.255.255.255`…).

### Plusieurs univers

Chaque univers du patch a sa ligne :

- la case **Univers N** l'envoie ou non ;
- **Art-Net** : son adresse de port Art-Net, de 0 à 32767, affichée aussi sous la forme
  *net : sous-réseau : univers* ;
- **vers** : une destination propre à cet univers ; vide, il suit la destination commune ;
- **invité** : le mode invité, ci-dessous.

Par défaut, l'univers N de Folie part sur l'adresse Art-Net N-1 : la plupart des
consoles lisent l'Art-Net 0 sur leur univers 1. Deux univers envoyés sur la même adresse sont signalés en
rouge.

On patche jusqu'à 64 univers ; chacun suit les mêmes règles.

### Mode invité : jouer à côté d'une autre console

Le mode invité permet à Folie de jouer à côté d'une autre console, par exemple pour
ajouter quelques effets à l'installation d'un théâtre, quand la console de la salle
**fusionne** l'Art-Net reçu avec le sien en HTP (la plus haute valeur l'emporte).

Un univers en invité n'envoie que les canaux que Folie pilote réellement : programmer,
executors allumés, canaux forcés. Tous les autres partent à 0, et la console de la salle
garde la main dessus. La case **Voir ce qui part en Art-Net**, au-dessus de la grille,
montre ce qui part vraiment.

Côté console de la salle, il faut qu'elle reçoive l'Art-Net de Folie sur l'univers voulu
et le fusionne (dans ses réglages réseau). La fusion n'a encore été
essayée qu'en test : faites un essai avant le spectacle.

### Réponse aux ArtPoll

Les consoles cherchent les nodes Art-Net présents sur le réseau (message *ArtPoll*).
Tant que l'Art-Net est actif, Folie leur répond et se présente sous le nom « Folie-DMX »,
avec la liste de ses univers. La fenêtre Sortie DMX indique par qui Folie a été vue et
quand (« vue par 192.168.1.10 (il y a 3 s) »), ou « aucune console ne l'a interrogée ».

« Pas d'annonce » veut dire que le port Art-Net 6454 est déjà pris par un autre logiciel
de l'ordinateur : l'Art-Net part quand même, mais les consoles ne voient pas Folie dans
leur liste de nodes. (Sur les captures de ce manuel, produites hors réseau, c'est ce
qui s'affiche.)

## sACN

sACN (E1.31) est l'autre grand protocole réseau. Dans la fenêtre Sortie DMX :

- **Actif** : envoie l'univers 1 de Folie en sACN, en plus de la sortie choisie ;
- **Univers** : le numéro d'univers sACN ;
- **Node** : vide, l'envoi part en multicast vers tous les récepteurs de cet univers ;
  sinon, l'adresse d'un node ;
- **Priorité** : de 0 à 200 (100 par défaut) ; un récepteur suit la source de plus haute
  priorité.

Pour l'instant, seul l'univers 1 part en sACN ; les autres univers passent par Art-Net.

Les réglages de sortie (interface, Art-Net, sACN) appartiennent à l'ordinateur, pas au
show : un show ouvert sur une autre machine utilise les sorties de cette machine.
