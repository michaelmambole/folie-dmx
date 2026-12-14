# Cues, séquences et executors

## Le principe

Une **cue** est un état lumineux enregistré : les valeurs que le programmer tenait au
moment du Store, avec un temps de fondu. Les cues forment une **séquence**, qu'on joue
dans l'ordre. Une séquence se joue sur un **executor** : un fader et des touches, comme
une tranche de console.

Folie fonctionne en **tracking** : une cue ne mémorise que ce qui
**change**. Une valeur reste telle quelle dans les cues suivantes jusqu'à ce qu'une autre
cue la modifie. Si la cue 3 allume les contres et que les cues 4 et 5 n'en parlent pas,
les contres restent allumés jusqu'à ce qu'une cue les éteigne. On retouche ainsi une
valeur à un seul endroit.

## Enregistrer des cues

Réglez les valeurs dans le programmer, puis :

| Commande | Effet |
|---|---|
| `Store Cue 3` | le programmer devient la cue 3 de l'executor sélectionné |
| `Store Cue` | à la suite de la dernière cue |
| `Store Cue 3 Fade 4 "Entrée"` | avec un fondu de 4 s et un nom |
| `Store Executor 3` | le programmer devient la cue suivante de l'executor 3 |

À la souris : **Store** (ou la touche S), puis un clic sur un executor
(« Enregistrer ici ») ou sur une cue de la fenêtre Cues.

- Une cue qui existe déjà est **complétée**, pas remplacée.
- Un executor vide reçoit une nouvelle séquence.
- Sans `Fade`, le fondu est de 2 s.
- Les numéros décimaux sont permis : `Store Cue 2.5` se glisse entre la 2 et la 3.
- Avec un programmer vide, `Store Cue 5` crée une **cue vide**, qui ne sert qu'à lancer une
  commande (un son, une macro, un message OSC) au bon moment.

Après un Store, pensez à vider le programmer (**CLEAR**) : sinon, ses valeurs restent
par-dessus tout ce que jouent les executors.

`Label Cue 3 "Nom"` renomme, `Delete Cue 3` supprime.

## La fenêtre Cues

La fenêtre **Cues** (Cmd 5 / Ctrl 5) montre la séquence de l'executor sélectionné.

![La fenêtre Cues : la cue 4 en cours, partie en Follow, et la cue 5 qui partira en Wait.](captures/cues.png){width=90%}

- En haut : le numéro de l'**executor** (on peut le changer ici), le nom de la séquence,
  le nombre de cues, et une barre qui montre la progression de la cue en cours.
- Pour chaque cue : son numéro, son nom, son contenu (« 4 fixtures · 2 presets »), et ses
  colonnes **départ**, **fondu** et **délai**, modifiables directement. La cue en cours
  est marquée **EN COURS**, la suivante **SUIVANTE**. « CMD » signale une commande au
  départ.
- **Clic sur un numéro** : va à cette cue (Goto).
- La croix supprime la cue.

### Le menu d'une cue

**Clic droit** sur une cue :

- **Nom** : la renommer.
- **Au départ** : une ou plusieurs commandes, séparées par `;`, qui partent quand la cue
  démarre (par un GO, un Goto, un chenillard…). Par exemple `Sound 1`, `Macro 2`,
  `Osc "Reaper" "/play"`.
- **Timecode** : un temps (`h:mm:ss.cc`) auquel la cue part toute seule. Voir le chapitre
  *Sons* et le MIDI.
- **Bloquer**, **Débloquer** : voir *Tracking*.
- **Effets** : les effets que la cue lance ou arrête.
- **Temps par famille** : un fondu et un délai propres à une famille. Par exemple, les
  lyres changent de position en 1 s pendant que l'intensité monte en 5 s.
- **Charger dans le programmer** : *Valeurs propres* ou *État suivi* (voir *Retoucher une
  cue*).
- **Copier vers**, **Déplacer vers**.

## Enchaîner : Go, Follow et Wait

Chaque cue a un **départ** (colonne *départ* de la fenêtre Cues) :

- **Go** (par défaut) : elle attend un GO ;
- **Follow** : elle part toute seule à la **fin** de la précédente (délai, fondu et temps
  propres compris) ;
- **Wait** : elle part toute seule quelques secondes après le **départ** de la précédente,
  même si son fondu n'est pas fini.

| Commande | Effet |
|---|---|
| `Cue 3 Follow` | la cue 3 part à la fin de la cue 2 |
| `Cue 3 Wait 2` | la cue 3 part 2 s après le départ de la cue 2 |
| `Cue 3 Go` | la cue 3 attend de nouveau un GO |

L'enchaînement part d'un Go, d'un Goto, d'un timecode, ou d'une cue elle-même en Follow.
Un Back, un Off ou un Flash l'arrêtent. Un GO pendant l'attente passe tout de suite à la
cue suivante. La fenêtre Cues, la carte de l'executor et la télécommande montrent le
compte à rebours (« DANS 9.5 S », « suite dans 9.5 s »).

## Les executors

La fenêtre **Executors** (Cmd 6 / Ctrl 6) montre une **page** d'executors : 20 places, 1 à 10
avec un fader, 11 à 20 en boutons. Il y a 99 pages.

![La fenêtre Executors : la séquence du spectacle, un chenillard, un effet avec son fader Vitesse, un Flash et une macro.](captures/executors.png){width=100%}

Chaque carte montre : le numéro et le nom, le mode, la cue en cours (en grand) et la
suivante, une barre de progression (ou le pas du chenillard), le fader et ses touches.

- **Go**, **Back**, **Off** : cue suivante, cue précédente, extinction.
- Le **fader** dose l'executor (selon sa fonction, ci-dessous).
- **Tout éteindre** : éteint tous les executors, sauf ceux qui sont protégés (`Off All`).
- **Page** : ‹ et › changent de page (`Page 2`, `Page +`, `Page -`) ; chaque page peut
  porter un nom.
- **Clic sur le numéro** d'un executor : le sélectionne. **Clic droit** : ses options.

### L'executor sélectionné et le GO principal

L'executor sélectionné est celui du **GO principal** : la barre d'espace, la touche GO de
la barre du haut, et les commandes `Go`, `Back`, `Off`, `Goto Cue`, `Store Cue` sans
numéro. On le reconnaît à son numéro jaune et au liseré jaune de sa carte ; la barre du
haut affiche « Exec 1 ».

On le choisit en cliquant son numéro, avec le champ EXECUTOR des fenêtres Cues et
Tracking, ou en tapant `Executor 3` (`Executor 2.5` : page 2, place 5).

| Commande | Effet |
|---|---|
| `Go`, `Back`, `Off` | sur l'executor sélectionné |
| `Go Executor 2` | sur l'executor 2 de la page en cours, sans changer la sélection ; de même `Back Executor 2`, `Off Executor 2` |
| `Goto Cue 5` | va à la cue 5 |
| `Executor 3 At 50` | fader de l'executor 3 à 50 % |
| `Executor 3 Fader 2 At 50` | son deuxième fader (un fader en plus) à 50 % ; `Fader 3` : le troisième |
| `Off All` | éteint tout, sauf les executors protégés |
| `Assert` | l'executor sélectionné reprend la main sur ce qu'il tient (`Assert Executor 3`) |
| `Pause` | fige l'executor sélectionné ; `Pause` ou `Go` le relance (`Pause Executor 3`) |
| `Fix Executor 3` | fixe l'executor 3 sur toutes les pages, ou le défixe |

### Pause

La touche **Pause** (ou **P**), entre Back et GO dans la barre du haut, fige l'executor du GO
principal : le fondu en cours, l'attente d'une cue en Follow ou en Wait, le chenillard et
les effets de la cue. La touche passe en ambre, et la jauge de l'executor affiche
« pause ». **Pause** ou **GO** le relance là où il s'était arrêté, sans passer à la cue
suivante. Back, Off ou Goto lèvent la pause et partent de ce qui était figé.

### Les options d'un executor

**Clic droit** sur le numéro d'un executor ouvre ses options.

![Les options d'un executor : ici un chenillard à 120 BPM.](captures/executor-options.png){width=65%}

**Mode** :

| Mode | Comportement |
|---|---|
| **Go** | Go, Back, Off : on avance dans la séquence |
| **Flash** | allumé à fond tant que la touche est maintenue |
| **Bascule** | un appui allume, le suivant éteint |
| **Swop** | comme Flash, et les autres executors s'éteignent pendant l'appui |
| **Kill** | Go, et tous les autres executors s'éteignent |

**Fader** :

| Fonction | Rôle |
|---|---|
| **Master** | dose l'intensité |
| **Temp** | dose l'intensité ; l'executor ne joue que fader levé |
| **Vitesse** | vitesse des effets et du chenillard, de x0 à x2 |
| **Crossfade** | fait la transition vers la cue suivante à la main |

**En plus** : jusqu'à deux faders de plus, chacun avec une autre fonction. La carte de
l'executor s'élargit et prend les places suivantes, qui doivent être vides ; chaque fader
porte le nom de sa fonction. Un Master et une Vitesse côte à côte, par exemple : on dose
la lumière d'une main et la vitesse de l'effet de l'autre. Le fader Vitesse est violet,
et part du milieu (vitesse normale). Rien ne s'enregistre sur une place recouverte.

**Le fader mène tout** (avec un fader Master ou Temp) : d'ordinaire, seule l'intensité
suit le fader ; la couleur, la position, le gobo… s'appliquent en entier dès que
l'executor joue. Avec cette option, fader en bas, ils gardent ce qu'il y a dessous, et
glissent vers ceux de l'executor à mesure qu'on le monte. La carte l'indique par
« mène tout ».

Les faders en plus se pilotent aussi en ligne de commande (`Executor 3 Fader 2 At 50`),
en OSC (`/folie/exec/3/fader2`), en MIDI (action **Fader**, numéro de fader 2 ou 3) et
depuis la télécommande, où la carte s'élargit de la même façon.

**Tempo** : *Show* (le tempo du show) ou l'un des masters de vitesse *M1* à *M4*. C'est
le tempo des effets de ses cues calés sur le tempo, et de son chenillard quand il suit le
tempo. Deux chenillards peuvent ainsi tourner à deux vitesses différentes.

**Démarrage** : la cue jouée quand on rallume l'executor (*1re cue*, *Cue en cours*,
*Suivante*) ; **Boucler en fin de séquence** ; **Auto start** (lever le fader allume
l'executor) et **Auto stop** (fader à 0 : il s'éteint).

**Temps** : la durée de l'extinction (**Off**), et un temps propre au **Back** (sinon, le
fondu de la cue).

**Priorité** : *Basse*, *Normale* ou *Haute*. Un executor de priorité plus haute l'emporte
sur les autres pour les fixtures qu'ils se disputent. **Ooo** (Off on Overwritten) :
l'executor s'éteint quand d'autres ont repris tout ce qu'il tenait. **MIB** (Move in
Black) : les fixtures éteintes prennent d'avance la position de la cue suivante, pour ne
pas bouger en pleine lumière.

**Protections** : ignorer **Tout éteindre**, les **Swop** et les **Kill** des autres ;
**Fixé** : l'executor reste à sa place sur toutes les pages.

En bas : le **nom**, une **couleur** de repère (bande et fond teinté sur la carte, sur la
télécommande et sur les pads du MiniLab 3), **Jouer une autre séquence**, **Lancer une
macro** (l'executor devient une touche de macro), **Vers l'executor** (copier ou déplacer
vers une autre place : `6`, ou `2.6` sur une autre page) et **Vider l'executor**.

**Déplacer un executor** : glisser son numéro sur une autre carte. Sur une place prise, les
deux s'échangent. Option-glisser (Alt sous Windows) le copie, avec une copie de sa séquence
qu'on modifie ensuite séparément. En commande : `Move Executor 3 At 6`,
`Copy Executor 3 At 2.6`. L'executor emporte sa séquence, ses options, sa macro et ses
réactions au son. Un executor qui joue ne change pas de place : **Off** d'abord.

### Chenillards

Un **chenillard** fait défiler les cues tout seul, en boucle : chaque cue devient un
**pas**. Dans les options, cochez **Chenillard**, puis réglez :

- **Vitesse** en pas par minute (BPM), ou **Suivre le tempo du show** (ou du master de
  vitesse choisi dans **Tempo**) ;
- **Fondu entre pas**, en part de la durée d'un pas (0 % : coupé net) ;
- **Sens** : *Avant*, *Arrière*, *Aller-retour* ou *Hasard*.

Pour l'enregistrer : un pas par Store sur le même executor (`Store Executor 2` répété),
puis l'option Chenillard. La carte affiche « chenillard 120 » et le pas en cours.

## Tracking

La fenêtre **Tracking** (Cmd 8 / Ctrl 8) montre toute la séquence en tableau : une colonne par
cue, une ligne par paramètre.

![La fenêtre Tracking : en blanc les valeurs que la cue change, en gris celles qu'elle suit.](captures/tracking.png){width=100%}

- Une valeur en **blanc** est **changée** par cette cue ; en **gris**, elle est **suivie**
  d'une cue précédente. En rouge, une valeur **relâchée** ; « B » une valeur **bloquée** ;
  une pastille, un **preset** (« P2.1 ») ; un trait violet, un **effet**.
- La colonne de la cue en cours est surlignée.
- **Seulement les changements** masque les valeurs suivies.
- Un clic sur une case permet de modifier la valeur dans la cue, de la **relâcher ici**,
  et de régler les temps.

### Bloquer

`Block Cue 3` (ou **Bloquer** au clic droit) écrit **en dur** dans la cue 3 les valeurs
qu'elle suit : elle ne dépendra plus des cues précédentes. Utile avant de réordonner des
cues, ou pour une cue de secours. `Unblock Cue 3` (**Débloquer**) fait l'inverse : il
retire de la cue les valeurs identiques à celles qu'elle suivrait.

### Cue only

Par défaut, ce qu'on enregistre dans une cue continue dans les suivantes, jusqu'à la
première qui change le même paramètre. Pour changer une cue au milieu d'une séquence sans
toucher à la suite :

- `Store Cue 5 CueOnly`, `Update CueOnly` (ou `Update Cue 5 CueOnly`) ;
- ou la case **Cue only** en haut de la fenêtre Cues : tant qu'elle est cochée, tous les
  Store Cue et Update se font ainsi. Elle se décoche quand Folie redémarre.

La cue suivante reçoit alors en dur ce qu'elle voyait avant ; la ligne de commande dit
combien de valeurs. `Oops` annule le tout.

## Retoucher une cue : At Cue et Update

On charge la cue dans le programmer, on la modifie, puis `Update` la réécrit.

| Commande | Effet |
|---|---|
| `At Cue 5` | les valeurs propres de la cue 5 (ce qu'elle change elle-même) entrent dans le programmer |
| `At Cue 5 Tracking` | l'état complet de la cue 5, valeurs suivies comprises |
| `Fixture 1 Thru 4 At Cue 5` | seulement les valeurs de ces fixtures |
| `At Executor 3 Cue 5` | la cue 5 de l'executor 3 |
| `Update` | réécrit la cue chargée ; sans cue chargée, la cue en cours de l'executor sélectionné |
| `Update Cue 5` | réécrit la cue 5 |
| `Update Executor 3 Cue 5` | la cue 5 de l'executor 3 |

Sans sélection, `At Cue 5` charge toute la cue et sélectionne ses fixtures. À la souris :
clic droit sur une cue (fenêtres Cues et Tracking), **Charger dans le programmer**.

`Update` respecte le tracking : une valeur que la cue suit déjà telle quelle n'y est pas
écrite. La ligne de commande dit combien de valeurs ont changé, combien sont ajoutées et
combien étaient déjà identiques. Le programmer est gardé : `ClearAll` le vide.

En **Blind**, on prépare ainsi la cue suivante sans que la scène bouge.

## Copier et déplacer des cues

| Commande | Effet |
|---|---|
| `Copy Cue 3 At 5` | crée la cue 5 avec l'aspect de la cue 3 |
| `Move Cue 3 At 2.5` | la cue 3 devient la cue 2.5 |
| `Copy Cue 3 At 5 Tracking` | sans protéger les cues qui suivent |
| `Move Cue 3 At 2.5 Tracking` | idem pour un déplacement |

Puisqu'une cue ne mémorise que ce qui change, déplacer une cue pourrait changer l'aspect
des suivantes. Copy et Move l'évitent :

- la cue arrivée a, à sa nouvelle place, exactement l'aspect de la cue d'origine ;
- les cues qui suivent gardent leur aspect : la première cue après chaque changement
  reçoit en dur les valeurs qu'elle voyait avant. La ligne de commande dit combien.

Avec `Tracking`, la nouvelle cue se propage au contraire aux cues suivantes.

Le numéro d'arrivée doit être libre. La cue garde son nom, ses temps, son départ et sa
commande ; elle perd son temps de timecode. À la souris : clic droit sur une cue,
**Copier vers** ou **Déplacer vers**.

## Les faders DMX et la cue suivante

Dans la fenêtre **Sortie DMX**, les faders montrent un **repère bleu** : la valeur du
canal dans la **cue suivante** de l'executor sélectionné. On voit ainsi d'un coup d'œil
ce qui va bouger au prochain GO.

![Les faders en mode Cue suivante : ils montrent la cue 5 « Rouge » et y écrivent.](captures/faders-cue-suivante.png){width=100%}

Le bouton **Cue suivante** fait passer les faders sur cette cue : ils la montrent et y
**écrivent**, sans toucher la scène. Glisser un fader modifie la cue ; clic droit :
relâcher ou retirer la valeur. Bleu vif : valeur enregistrée dans la cue ; bleu pâle :
valeur qu'elle suit d'une cue précédente.

## Grand Master et Blackout

Le **Grand Master** (GM, dans la barre du haut) est le fader général d'intensité :

- il baisse tous les dimmers de la sortie, programmer compris ;
- il ne touche ni aux couleurs, ni aux positions ;
- en dessous de 100 %, « GM » passe en ambre.

`GrandMaster At 80` (ou `gm at 80`), `GrandMaster At + 10`, `GrandMaster At Full`.
**Double-clic** (ou Option-clic / Alt-clic) sur le fader : retour à 100 %. Il se pilote aussi en OSC,
en MIDI et depuis la télécommande.

Sa valeur reste dans les réglages de l'ordinateur, pas dans le show : un show ouvert sur
une autre machine ne sort pas plus sombre que prévu.

Le **Blackout** (touche B, ou BLACKOUT) coupe toute la sortie, par-dessus tout, quel que
soit le Grand Master. Un second appui rallume.

## Park : figer des projecteurs

Un projecteur **parqué** garde ce qu'il sort, quoi que fassent le programmer, les
executors, les effets ou le Grand Master ; seul le Blackout le coupe. C'est utile pour une
servitude (lumière de travail, machine à fumée) ou pour garder une lyre en place pendant
un réglage.

| Commande | Effet |
|---|---|
| `Fixture 5 Park` | la fixture 5 reste à ses valeurs actuelles, tous paramètres |
| `Park` | parque la sélection (ou la touche **Park** du Programmer) |
| `Fixture 5 Unpark` | la libère |
| `Unpark All` | libère tout |

Les valeurs parquées sont en **cyan** dans le Programmer et la fenêtre Fixtures, et le
tableau du patch marque la fixture « park ». Le park est enregistré dans le show.

## Macros

Une **macro** est une suite de commandes, une par ligne, lancée d'un clic.

![La fenêtre Macros, avec les lignes de la macro 1 en cours de modification.](captures/macros.png){width=80%}

- **Créer** : `Store Macro 3 "Ballet"`, ou **Store** puis un clic sur une case libre.
- **Écrire les lignes** : clic droit sur la case, **Modifier les lignes**. Chaque ligne est
  vérifiée pendant la saisie ; les fautes sont signalées en rouge.
- `Wait 2` (dans une macro seulement) attend 2 secondes avant la ligne suivante.
- **Déplacer, copier** : glisser la case, Option-glisser, ou **Vers la case** au clic droit ;
  `Move Macro 3 At 5`, `Copy Macro 3 At 5`. Les executors qui la lancent suivent. Une ligne
  qui appelle `Macro 3` n'est pas réécrite.
- **Lancer** : un clic sur la case, `Macro 3`, ou un executor réglé sur **Lancer une
  macro**. Un clic pendant qu'elle tourne l'arrête.
