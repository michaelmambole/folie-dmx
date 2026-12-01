# Prise en main

## Ce qu'est Folie-DMX

Folie-DMX est une console lumière logicielle, libre et gratuite (licence GPL-3.0). Elle
tourne sur Mac, sur Windows et sous Linux (dont le Raspberry Pi), et pilote des projecteurs par le protocole **DMX** : une
interface USB, ou le réseau (Art-Net, sACN).

Son fonctionnement et sa ligne de commande s'inspirent de la grandMA2, la console de
référence des théâtres et des tournées. Ce qu'on apprend sur Folie sert donc aussi sur une
vraie console.

> **Version de test.** Folie-DMX est encore en pré-version. Ne l'utilisez pas seule en
> spectacle : gardez toujours une solution de secours.

### Quelques mots de vocabulaire

Si vous venez du son, la plupart des idées vous sont familières. Voici les mots que ce
manuel emploie :

| Mot | Ce que c'est | Côté son |
|---|---|---|
| **DMX** | le câble et le protocole qui portent les ordres aux projecteurs | le MIDI de la lumière |
| **Univers** | 512 canaux DMX sur un même câble | un port MIDI, avec ses canaux |
| **Canal**, **adresse** | une valeur de 0 à 255 ; l'adresse est le premier canal d'un projecteur | un numéro de CC |
| **Fixture** | un projecteur patché, avec un numéro | une piste |
| **Patch** | la liste des fixtures, de leur type et de leur adresse | le routage |
| **Trad** | projecteur traditionnel à lampe, piloté par un gradateur (un seul canal : l'intensité) | |
| **Asservi**, **lyre** | projecteur motorisé : position (pan, tilt), couleur, zoom… | |
| **Programmer** | la zone de travail où l'on règle des valeurs avant de les enregistrer | la console en mode édition |
| **Cue** | un état lumineux enregistré, avec un temps de fondu | un snapshot de mixage |
| **Séquence** | une liste de cues, jouées dans l'ordre | une playlist |
| **Executor** | le fader et les touches qui jouent une séquence | une tranche de console |
| **Preset** | une valeur réutilisable : une couleur, une position | un preset d'effet |
| **Groupe** | une sélection de fixtures mise de côté | un groupe de pistes |

## Installation

Les versions se téléchargent sur la page des releases du projet :
<https://github.com/michaelmambole/folie-dmx/releases>. Ce manuel y est aussi, en PDF.

### Sur Mac

Folie-DMX fonctionne à partir de **macOS 10.13** (High Sierra), sur les Mac Intel comme
sur les Mac Apple Silicon.

1. Téléchargez le fichier `Folie-DMX-…-macOS-universal.dmg`.
2. Ouvrez-le, puis glissez **Folie-DMX** dans le dossier **Applications**.
3. Lancez Folie-DMX depuis le dossier Applications.

L'application est signée et vérifiée par Apple (« notarisée »). Au premier lancement,
macOS rappelle seulement qu'elle vient d'Internet : cliquez sur **Ouvrir**. Si
Gatekeeper refuse malgré tout de l'ouvrir (Mac très ancien, réglages d'entreprise), faites
un clic droit sur l'application, puis **Ouvrir**, et confirmez.

La première fois que vous utilisez la réaction au son (fenêtre **Réaction au son**),
macOS demande l'accès au micro : acceptez, sinon Folie n'entend rien.

### Sur Windows

Folie-DMX fonctionne sur **Windows 10 et 11** (64 bits).

1. Téléchargez le fichier `Folie-DMX-…-Windows-x64.zip`.
2. Décompressez-le **en entier**, dans un dossier à vous (par exemple `Documents\Folie-DMX`).
   Gardez le dossier `library` à côté de `folie-dmx.exe` : ce sont les fiches des
   projecteurs.
3. Lancez `folie-dmx.exe`.

Les exécutables sont signés, mais Folie est encore peu connu de Windows : l'écran bleu
**SmartScreen** peut apparaître (« Windows a protégé votre ordinateur »). Cliquez sur
**Informations complémentaires** : l'éditeur affiché doit être *Michael Mambole*. Cliquez
alors sur **Exécuter quand même**.

Pour une Enttec DMX USB Pro, le pilote FTDI doit présenter un port COM (option « VCP »).
Pour un uDMX, voir le chapitre suivant.

### Sous Linux et sur Raspberry Pi

> **Non testé sur une vraie machine Linux.** Les versions Linux sont compilées et
> démarrées automatiquement à chaque modification (sans écran, sur Ubuntu 22.04, PC et
> ARM64), mais personne ne les a encore essayées devant un écran, ni avec une interface
> USB branchée. Vos retours sont bienvenus.

Folie-DMX fonctionne sur les PC 64 bits (`x86_64`) et sur l'ARM 64 bits (`aarch64`) :
**Raspberry Pi 4 ou 5** avec un système 64 bits, par exemple Raspberry Pi OS Bookworm,
pour en faire une petite console autonome. Il faut un système de 2022 ou plus récent
(glibc 2.35) : Ubuntu 22.04, Debian 12, Fedora 36, Raspberry Pi OS Bookworm et suivants.
L'affichage passe par Vulkan ou OpenGL : sur un Raspberry Pi, celui de Mesa, installé
d'office.

Deux formats, au choix :

- **AppImage** (`Folie-DMX-…-Linux-x86_64.AppImage`, ou `…-aarch64.AppImage` pour le
  Raspberry Pi) : un seul fichier, pour toutes les distributions. Rendez-le exécutable
  (clic droit → Propriétés → Permissions, ou `chmod +x Folie-DMX-*.AppImage`), puis
  lancez-le. S'il ne démarre pas, il manque souvent FUSE : installez le paquet `fuse3`
  (ou `libfuse2` sur un système plus ancien), ou lancez-le avec l'option
  `--appimage-extract-and-run`.
- **Paquet .deb** (Debian, Ubuntu, Raspberry Pi OS) : `sudo apt install
  ./Folie-DMX-…-Linux-aarch64.deb`. Folie-DMX apparaît dans le menu des applications, et
  la règle d'accès aux interfaces USB (ci-dessous) est installée avec.

#### Accès aux interfaces USB

Sous Linux, une interface USB appartient d'abord à l'administrateur : sans réglage, Folie
affiche « accès refusé à l'interface » en l'ouvrant. Deux façons de lui en donner le droit :

1. **Le groupe `dialout`** (interfaces FTDI : Enttec, Open DMX, DMX4ALL). Dans un
   terminal :

   ```text
   sudo usermod -aG dialout $USER
   ```

   puis fermez la session et rouvrez-la (ou redémarrez). Sur Raspberry Pi OS, le premier
   compte est déjà dans ce groupe.
2. **La règle udev de Folie-DMX** (interfaces FTDI et uDMX). Le paquet .deb l'installe.
   Avec l'AppImage, elle se trouve dans le dépôt, `packaging/linux/60-folie-dmx.rules` :

   ```text
   sudo cp 60-folie-dmx.rules /etc/udev/rules.d/
   sudo udevadm control --reload-rules && sudo udevadm trigger
   ```

   puis débranchez et rebranchez l'interface. Elle donne l'accès à la personne connectée
   devant l'écran, et au groupe `dialout`.

Le **uDMX** a besoin de la règle udev : le groupe `dialout` ne suffit pas.

Les interfaces FTDI apparaissent sous la forme `/dev/ttyUSB0`, `/dev/ttyUSB1`… Le son et
le MIDI passent par ALSA (et PipeWire ou PulseAudio, qui le reprennent).

## Premier lancement

Au premier lancement, la fenêtre principale propose de patcher vos projecteurs, d'ouvrir
un show ou d'en commencer un nouveau. Elle rappelle aussi les raccourcis des fenêtres et
des touches principales.

![L'accueil, avant tout patch.](captures/accueil.png){width=100%}

Tant que rien n'est sélectionné, cet accueil reste affiché. Dès que vous sélectionnez des
fixtures, la fenêtre principale devient le **Programmer** (voir le chapitre *Sélection,
programmer, groupes, presets et effets*).

### L'écran principal

![La fenêtre principale, avec quatre lyres sélectionnées.](captures/programmer.png){width=100%}

De haut en bas :

- **La barre du haut** : le nom du show (et « Non enregistré » s'il a changé ; un clic
  l'enregistre), les menus **Fichier** et **Fenêtres**, puis les touches de jeu, et à
  droite l'état des sorties.
- **Le Programmer** : les fixtures sélectionnées et leurs réglages, par famille (Dimmer,
  Position, Couleur, Faisceau, Focus, Contrôle).
- **La ligne de commande** `Folie>` : on y tape des commandes comme sur une grandMA2. Le
  bouton `?` à côté ouvre l'aide des commandes. La réponse de Folie s'affiche à droite,
  en vert si tout va bien, en rouge sinon.
- **La barre d'état** : le nombre de fixtures patchées, la cadence de sortie (environ
  44 Hz) et l'état de la sortie DMX.

![La barre du haut.](captures/barre-du-haut.png){width=100%}

Les touches de jeu, au centre de la barre du haut :

| Touche | Rôle |
|---|---|
| **STORE** | arme l'enregistrement : le clic suivant sur un groupe, un preset, une cue ou un executor y enregistre (touche S ; Échap désarme) |
| **CLEAR** | vide le programmer |
| **BLIND** | prépare sans toucher à la scène (voir plus loin) |
| **HIGHLIGHT** | allume la sélection en blanc, à fond, pour la repérer (touche H) |
| **BLACKOUT** | coupe toute la sortie (touche B) |
| **GM** | le Grand Master : l'intensité générale |
| **Exec 1**, **Back**, **GO** | le GO principal, sur l'executor sélectionné (barre d'espace) |

À droite : la pastille de la **sortie DMX** (« Virtuelle » tant qu'aucune interface n'est
choisie), **Art-Net** et **sACN** quand ils sont actifs, **Télécommande**, et le choix
d'affichage des valeurs en **%** ou en **DMX** (0 à 255).

### Les fenêtres

Comme dans une station audio, chaque outil a sa propre fenêtre, qu'on place où l'on veut,
sur un ou plusieurs écrans. Elles s'ouvrent et se ferment depuis le menu **Fenêtres**, ou
au clavier.

> **Raccourcis Mac, Windows et Linux.** Ce manuel donne les raccourcis Mac d'abord :
> « Cmd 1 / Ctrl 1 ». Sous Windows et Linux, Ctrl remplace Cmd et Alt remplace Option
> (Cmd-clic devient Ctrl-clic, Option-clic devient Alt-clic), sauf pour les dispositions
> de fenêtres, qui passent par Ctrl Maj (Ctrl Alt vaut AltGr sur un clavier français).
> Les bulles d'aide de Folie affichent les touches du système utilisé.

![Le menu Fenêtres.](captures/menu-fenetres.png){width=32%}

| Fenêtre | Mac | Windows | Pour |
|---|---|---|---|
| Patch | Cmd 1 | Ctrl 1 | déclarer les projecteurs |
| Fixtures | Cmd F | Ctrl F | voir et sélectionner les fixtures, avec leurs valeurs |
| Groupes | Cmd 2 | Ctrl 2 | les groupes de fixtures |
| Presets | Cmd 3 | Ctrl 3 | les presets, par famille |
| Sortie DMX | Cmd 4 | Ctrl 4 | interfaces, Art-Net, sACN, canaux et faders |
| Cues | Cmd 5 | Ctrl 5 | les cues de la séquence de l'executor sélectionné |
| Executors | Cmd 6 | Ctrl 6 | les faders et touches qui jouent les séquences |
| Effets | Cmd 7 | Ctrl 7 | les effets (mouvements, chenillards de couleur…) |
| Tracking | Cmd 8 | Ctrl 8 | toutes les valeurs de toutes les cues, en tableau |
| Scène | Cmd 9 | Ctrl 9 | les projecteurs en 3D |
| Macros | Cmd 0 | Ctrl 0 | les suites de commandes |
| Sons, Réaction au son, MIDI, Éditeur de fiches | menu | menu | |

Le même raccourci ferme la fenêtre si elle est ouverte.

**Fenêtres → Rassembler les fenêtres** ramène toutes les fenêtres sur l'écran de la
fenêtre principale : utile si une fenêtre est restée sur un écran débranché.

**Dispositions.** **Fenêtres → Enregistrer la disposition…** garde les fenêtres ouvertes,
leurs positions et leurs tailles dans une case de 1 à 9. On la rappelle par le menu ou par
**Option Cmd 1** à **Option Cmd 9** sur Mac, **Ctrl Maj 1** à **Ctrl Maj 9** sous Windows et Linux : une disposition pour le patch,
une pour la programmation, une pour le spectacle. Les dispositions appartiennent à
l'ordinateur, pas au show.

## Un premier show, pas à pas

Cet exemple allume quatre projecteurs, enregistre deux cues et les joue. Il suppose un
projecteur traditionnel sur gradateur ; adaptez le type à votre matériel.

1. **Patcher.** Ouvrez le Patch (Cmd 1 sur Mac, Ctrl 1 sous Windows et Linux). Dans *Ajouter des fixtures*, choisissez le
   **Type** (pour des trads : *Générique Gradateur 8 bits*, proposé d'office ; sinon
   tapez le nom de l'appareil dans le champ de recherche de la liste) et le **Mode** du
   projecteur, la **Quantité** (4), le premier **numéro** de
   fixture (1) et l'**adresse** DMX (laissez *auto* pour la première adresse libre), puis
   **Patcher**. Les quatre fixtures sont créées et sélectionnées.
2. **Régler.** Tapez `Fixture 1 Thru 4 At 50` puis Entrée : les quatre projecteurs
   s'allument à 50 %. On peut aussi glisser la barre **Dimmer** du Programmer.
3. **Enregistrer une cue.** Tapez `Store Cue 1 "Lever"` : la cue 1 est créée sur
   l'executor 1.
4. **Une seconde cue.** Tapez `At 100`, puis `Store Cue 2 Fade 5 "Plein"` : une cue à
   100 %, avec un fondu de 5 secondes.
5. **Vider le programmer.** Cliquez **CLEAR** (ou tapez `ClearAll`) : le programmer ne
   tient plus rien, les projecteurs s'éteignent.
6. **Jouer.** Appuyez sur la **barre d'espace** (ou **GO**) : la cue 1 entre. Encore une
   fois : la cue 2 monte en 5 secondes. **Back** revient en arrière.
7. **Enregistrer le show.** Cmd S (Ctrl S sous Windows et Linux). Le show est un fichier `.folie`.

Les chapitres suivants détaillent chaque étape.
