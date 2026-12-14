# Sélection, programmer, groupes, presets et effets

## Sélectionner

Tout commence par une **sélection** : les fixtures sur lesquelles on va agir. On
sélectionne :

- à la souris, dans les fenêtres **Patch**, **Fixtures** ou **Scène**, ou en cliquant un
  **groupe** ;
- au clavier, dans la ligne de commande :

| Commande | Effet |
|---|---|
| `Fixture 1` | la fixture 1 |
| `Fixture 1 Thru 4` | les fixtures 1 à 4 |
| `Fixture 1 + 3 - 2` | ajoute la 3, retire la 2 |
| `Fixture 31.3` | la cellule 3 de la fixture 31 |
| `Group 2` | le contenu du groupe 2 |
| `Group 1 + Fixture 11` | groupes et fixtures se mélangent |

Les mots s'abrègent : `fi 1 t 4` vaut `Fixture 1 Thru 4`. **Tab** complète le mot en
cours, et les flèches haut et bas rappellent les commandes déjà tapées.

L'ordre dans lequel on sélectionne est gardé : il sert notamment à étaler les effets
d'une fixture à l'autre.

### Filtrer : IfOutput et IfProg

Pour retrouver des fixtures d'après ce qu'elles font :

| Commande | Garde les fixtures… |
|---|---|
| `IfOutput` | allumées (intensité qui sort au-dessus de 0) |
| `IfOutput At 50 Thru 75` | dont l'intensité qui sort est dans cette plage |
| `IfOutput Preset 4.1` | qui sortent ce preset, d'où qu'il vienne |
| `IfOutput Executor 3` | qui prennent au moins une valeur de l'executor 3 |
| `IfOutput Cue 5` | que change la cue 5, si elle est en cours sur l'executor sélectionné |
| `IfProg` | qui ont des valeurs dans le programmer |
| `IfProg Preset 4.1`, `IfProg Attribute "Pan"` | qui ont ce preset, ou ce paramètre, dans le programmer |

Seul, le filtre cherche dans tout le patch ; après une sélection, il ne garde que les
siennes : `Group 3 IfOutput` donne les fixtures allumées du groupe 3. Les filtres
s'enchaînent (`Group 3 IfOutput Executor 2 IfProg`) et s'abrègent : `ifo`, `ifp`. Si
rien ne passe, la sélection ne change pas.

## Le Programmer

Dès qu'une sélection existe, la fenêtre principale montre le **Programmer** : le titre
(« 4 sélectionnées », et le type), les numéros sélectionnés, puis tous les paramètres,
rangés par famille.

![Le Programmer : quatre lyres, avec dimmer, position et couleur réglés.](captures/programmer.png){width=100%}

Chaque paramètre a une barre qu'on glisse à la souris, et sa valeur en % (ou en DMX, ou
en degrés pour pan et tilt). Pour les paramètres à plages (shutter, roue de couleurs,
programmes…), un menu propose les fonctions de l'appareil par leur nom (« Ouvert »,
« Strobe »…).

La couleur du nom dit d'où vient la valeur :

| Couleur | Origine |
|---|---|
| rouge | le **programmer** : vous l'avez réglée |
| orange | un **executor** qui joue |
| violet | un **effet** |
| cyan | **parqué** : figé par Park (voir « Park » au chapitre des cues) |
| gris | la valeur **par défaut** de l'appareil |

- **Option-clic / Alt-clic** sur une barre relâche ce paramètre : il revient à ce que jouent les
  executors, ou à sa valeur par défaut.
- Un clic sur le titre d'une famille (DIMMER, POSITION…) la replie ou la déplie.
- **Full** : dimmer à 100 % et shutter ouvert.
- **Retirer** (R) : le programmer lâche la sélection ; **Release** (Maj R) : voir plus bas.
- **Park** : fige la sélection à ce qu'elle sort ; la touche devient **Unpark** quand
  toute la sélection est parquée.
- **Prog Time** : les changements du programmer partent en fondu (voir plus bas). La touche
  est ambre quand il est allumé ; à côté, son fondu et son délai.

### Donner des valeurs au clavier

| Commande | Effet |
|---|---|
| `Fixture 1 Thru 4 At 50` | dimmer à 50 % |
| `At 70` | sur la sélection en cours |
| `Group 2 At Full` | à 100 % |
| `At + 10`, `At - 10` | 10 points de plus ou de moins |
| `Fixture 11 Attribute "Pan" At 50` | un autre paramètre, par son nom |
| `Fixture 1 Thru 6 At 0 Thru 100` | en éventail sur la sélection |
| `Attribute "Pan" At 0 Thru 100 Thru 0` | éventail aller-retour |
| `Preset 4.1` | applique un preset |
| `At Preset 4.1 Fade 3` | le preset, avec un fondu (et `Delay`) |
| `Fixture 1 Thru 4 At Fixture 7` | les valeurs de la fixture 7 |
| `Attribute "Pan" At Fixture 7` | seulement son pan |

**At Fixture** recopie ce que tient la fixture 7 (son programmer, sinon ce qu'elle sort).
Chaque paramètre prend celui de même nom, à défaut celui du même attribut : une lyre et
un wash d'une autre marque partagent ainsi leur couleur ou leur position. Une valeur qui
venait d'un preset reste liée à ce preset.

**L'éventail** étale les valeurs d'un bout à l'autre de la
sélection, dans l'ordre où on l'a faite : un dégradé de dimmer, des lyres qui s'ouvrent en
éventail. Avec trois valeurs, il fait un aller-retour : `At 0 Thru 100 Thru 0` met le
milieu de la sélection à 100 % et les bords à 0 %. Pour l'inverser, sélectionnez dans
l'autre sens : `Fixture 6 Thru 1`.

**Fan et Wings** changent la forme de tous les éventails, valeurs et
temps :

| Commande | Effet |
|---|---|
| `Fan 2` | inversé |
| `Fan 3` | depuis le centre : le milieu au début de la plage |
| `Fan 4` | vers le centre : les bords au début, le milieu à la fin |
| `Fan 5` | au hasard |
| `Fan Off` ou `Fan 1` | linéaire, le réglage de départ |
| `Wings 2` | deux ailes en miroir : avec 8 lyres, `At 0 Thru 100` monte de 1 à 4 et redescend de 5 à 8 |
| `Wings Off` | une seule aile |

Ils restent réglés jusqu'à ce qu'on les change (Folie redémarre en linéaire, sans ailes) ;
le message d'un éventail les rappelle.

Une sélection tapée complète la précédente, sauf après une valeur : `Fixture 1 At 50` puis
`Fixture 2` repart de zéro.

### La couleur

Pour les appareils à LED, le cadre **Couleur** propose un sélecteur : un carré (saturation
et luminosité) et une bande (teinte). L'aperçu **visée** montre la couleur demandée,
**actuelle** celle que sort réellement l'appareil. Des pastilles donnent les couleurs
courantes en un clic.

**Gélatines** ouvre les nuanciers **Lee** et **Rosco** : on cherche une gélatine par sa
référence ou son nom, et Folie en reproduit la teinte (approchée) avec les LED.

### Vider le programmer

Le programmer garde les valeurs réglées tant qu'on ne le vide pas : elles passent
par-dessus les executors.

| Action | Effet |
|---|---|
| `Clear` | vide la sélection ; une seconde fois, vide le programmer |
| `ClearAll`, ou la touche **CLEAR** | vide la sélection et le programmer d'un coup |
| touche **R**, ou **Retirer** | le programmer lâche la sélection, qui revient aux executors ou à ses valeurs par défaut |

### Temps du programmer et Prog Time

Chaque paramètre du programmer peut porter son propre **fondu** et son propre **délai**.
Ils s'écrivent après la valeur, et s'étalent sur la sélection comme l'éventail :

| Commande | Effet |
|---|---|
| `Fixture 1 Thru 6 At 100 Delay 0 Thru 1` | les six s'allument l'une après l'autre, sur 1 s |
| `At 50 Fade 3` | fondu de 3 s pour cette valeur |
| `Attribute "Pan" At 20 Fade 4 Delay 1` | pour le pan seul |
| `Fixture 1 Thru 6 Delay 0 Thru 1` | sans valeur : pour tous les paramètres de la sélection, et les valeurs données ensuite |
| `Delay 0 Thru 1 Thru 0` | aller-retour : le milieu attend le plus |

Les temps s'affichent à droite de la barre (« délai 0–1 s »).

**À la souris**, la section **TEMPS** en haut du Programmer (repliée au départ : un clic
sur son titre) montre une **frise**, comme des pistes : une ligne par fixture, dans
l'ordre de sélection. Le pointillé est le délai, la rampe le fondu, la barre pleine la
valeur atteinte.

![La frise des temps : quatre lyres qui s'allument depuis le centre.](captures/frise-temps.png){width=100%}

- **Pour** : la famille visée (Dimmer, Position, Couleur…) ou tous les paramètres. Pour le
  Dimmer, l'intensité seule : un shutter en fondu passerait par ses strobes.
- **Linéaire**, **Inversé**, **Depuis le centre**, **Vers le centre**, **Hasard** :
  l'ordre des départs. Hasard refait un tirage à chaque clic.
- **Ailes** : coupe la sélection en 2, 3 ou 4 blocs qui rejouent la forme, un sur deux en
  miroir. Forme et ailes sont les mêmes que `Fan` et `Wings` en ligne de commande (voir
  plus bas) : elles valent aussi pour les éventails de valeurs.
- **Étalement** : l'écart entre la première fixture qui part et la dernière ; **Fondu** :
  celui de toutes les pistes.
- Chaque **départ** et chaque **fin de rampe** se glisse à la souris, piste par piste.
- **Essayer** rejoue la sélection depuis ce qui est sous le programmer, à ces temps, même
  Prog Time éteint : on voit la cascade avant de l'enregistrer.
- **Effacer les temps** les retire : la cue prendra son propre fondu. Au **Store**, ils entrent dans
la cue comme temps propres de chaque paramètre : ils se retrouvent et se retouchent dans la
fenêtre Tracking. `At Cue 5` les recharge, `Update` réécrit ceux qui ont changé, `Clear`
les efface.

**Prog Time** les joue en direct. Allumé (touche **Prog Time**, ou `ProgTime`), chaque
changement du programmer glisse de ce qui sort vers la nouvelle valeur, au temps propre du
paramètre, sinon au fondu et au délai de Prog Time (2 s par défaut, `ProgTime 3` pour 3 s).
Cela vaut pour les valeurs, les presets, Retirer, `At Cue` et `Clear`, qui ramène tout en
douceur vers ce que jouent les executors. Highlight, Park et Blackout restent instantanés.
`ProgTime Off` revient aux changements immédiats ; Folie redémarre toujours Prog Time
éteint.

Éteint, les temps restent dans le programmer et partent avec la cue, mais la scène change
tout de suite.

### Release : enregistrer un « rien »

**Release** (Maj R, ou la commande `Release`) marque la sélection comme **relâchée** :
la prochaine cue enregistrée la relâchera, c'est-à-dire qu'à cette cue, la séquence cesse
de tenir ces fixtures. C'est l'outil pour rendre la main dans une séquence qui suit les
valeurs d'une cue à l'autre (voir *Tracking*).

## Blind : préparer sans toucher la scène

En **Blind** (touche BLIND, ou commande `Blind`), on travaille dans un programmer à part :
rien de ce que l'on règle ne sort, mais **Store** l'enregistre. La scène garde le
programmer « live ». C'est l'outil pour préparer la cue suivante pendant que la
représentation continue.

![BLIND allumé dans la barre du haut.](captures/barre-blind.png){width=100%}

Un bandeau bleu « BLIND » rappelle dans le Programmer qu'on est en blind. On en sort par
la même touche, ou par `Blind Off`.

## Highlight : repérer la sélection

**Highlight** (touche H, bouton HIGHLIGHT ou commande `Highlight`) allume la sélection à
fond, ouverte et en blanc : dimmer à 100 %, shutter ouvert, couleurs, gobos, prisme et
iris à leur valeur par défaut. La position et le zoom ne bougent pas.

![HIGHLIGHT allumé (jaune) dans la barre du haut.](captures/barre-highlight.png){width=100%}

Le highlight passe par-dessus le programmer et les executors, mais **rien n'est
enregistré** : un Store garde les valeurs du programmer. Le Grand Master et le Blackout
restent maîtres.

Pour faire le point projecteur par projecteur : sélectionnez toutes les lyres, allumez le
highlight, puis **flèche droite** (`Next`) ne garde que la fixture suivante, **flèche
gauche** (`Previous`) la précédente, en boucle. `All` rend la sélection entière.
`Highlight Off` (ou H) l'éteint.

## Oops : annuler

**Oops** (commande `Oops`, ou Cmd Z / Ctrl Z hors de la ligne de commande) annule la dernière
opération de programmation. On remonte ainsi jusqu'à 30 opérations, une par une.

Oops annule les Store, Delete, Update, Label, Copy et Move ; les valeurs données au
programmer ; les réglages faits à la souris (temps et départ d'une cue, éditions dans
Tracking ou les faders, patch). Un glissé compte pour une seule opération.

Oops n'annule pas le **jeu** : Go, Back, Off, faders d'executors, Blackout, Grand Master,
tempo, page. Il ne fait pas entrer ni sortir du Blind. Ouvrir un show oublie l'historique.

## Groupes

Un **groupe** garde une sélection, dans son ordre, pour la retrouver d'un clic : les
trads de face, les lyres, les PAR du sol.

![La fenêtre Groupes du show de démonstration.](captures/groupes.png){width=60%}

- **Enregistrer** : sélectionnez, puis **Store** et un clic sur une case libre ; ou
  tapez `Store Group 3 "Lyres"`. Un groupe existant est remplacé.
- **Rappeler** : un clic sur la case, ou `Group 3`.
- **Renommer, supprimer** : clic droit sur la case, ou `Label Group 3 "Jardin"`,
  `Delete Group 3`.
- **Ajouter des fixtures** sans tout réenregistrer : sélectionnez-les, puis clic droit sur la
  case, **Ajouter la sélection** ; ou `Store Group 3 Merge`.
- **Déplacer, copier** : glisser la case sur une autre la déplace (sur une case prise, les
  deux s'échangent) ; Option-glisser (Alt sous Windows) la copie. Au clic droit, **Vers la
  case** fait de même avec un numéro. En commande : `Move Group 3 At 7`, `Copy Group 3 At 7`.

Une pastille sur la case indique comment le groupe correspond à la sélection en cours :
jaune quand il est exactement la sélection, verte quand il la contient entière, ambre
quand il en contient une partie.

## Presets

Un **preset** garde une valeur pour la réutiliser : une couleur, une position, un réglage
de faisceau. Les presets sont rangés par **famille**, numérotées ainsi :

| Famille | Numéro |
|---|---|
| Dimmer | 1 |
| Position | 2 |
| Gobo | 3 |
| Couleur | 4 |
| Faisceau | 5 |
| Focus | 6 |
| Contrôle | 7 |

Le preset 4.2 est donc la case 2 des couleurs.

![La fenêtre Presets, famille Couleur.](captures/presets.png){width=60%}

- **Enregistrer** : réglez les valeurs, puis `Store Preset 4.1 "Rouge"`, ou **Store** et un
  clic sur une case de l'onglet voulu. Seules les valeurs de cette famille entrent dans
  le preset.
- **Appliquer** : sélectionnez des fixtures, puis un clic sur la case, ou `Preset 4.1`.

**Presets en éventail.** Un preset peut aussi retenir un éventail plutôt que des
valeurs : réglez un dégradé (`Fixture 1 Thru 8 At 0 Thru 100 Thru 0`), puis
`Store Preset 1.5 Fan "Pic"`, ou **Store**, la case **En éventail**, et une case libre.
Folie garde, pour chaque attribut, les valeurs de la sélection dans son ordre, réduites à
5 points au plus. Appliqué, le preset étale ces points sur la sélection du moment, quel
que soit son nombre de fixtures, en suivant Fan et Wings : la même vague tient sur 3
comme sur 24 projecteurs. Les valeurs entrent dans le programmer sans lien avec le
preset. Dans la fenêtre Presets, une petite courbe signale ces cases.

Un preset ne sert pas qu'aux fixtures avec lesquelles on l'a enregistré. Il vaut pour :

1. **les fixtures enregistrées** : leurs propres valeurs (preset *sélectif*) ;
2. **les autres fixtures du même type** : les valeurs d'un appareil identique du preset
   (preset *global*). Une lyre ajoutée au patch reprend ainsi les positions et les couleurs
   déjà faites ;
3. **tous les autres appareils**, pour les paramètres continus (dimmer, pan, tilt,
   mélange de couleurs, température, zoom, focus, iris) : la valeur du même attribut
   (preset *universel*). Les roues, gobos et shutters, propres à chaque fiche, n'en font
   pas partie.

La pastille de couverture de la case tient compte de ces fixtures. Une cue qui les
utilise suit le preset comme les autres.
- **Renommer, supprimer** : clic droit, ou `Label Preset 4.1 "…"`, `Delete Preset 4.1`.
- **Retoucher** sans tout réenregistrer : réglez les valeurs dans le programmer, puis clic
  droit sur la case.
  - **Mettre à jour** (`Update Preset 4.1`) : seules les valeurs que le preset contient déjà
    changent.
  - **Fusionner** (`Store Preset 4.1 Merge`) : les autres valeurs du programmer s'y ajoutent
    aussi.

  Le nom reste, et les cues qui jouent le preset suivent.
- **Déplacer, copier** : comme les groupes (glisser, Option-glisser, ou **Vers la case**),
  dans la même famille : `Move Preset 4.1 At 5`. Les cues et les effets qui jouent un preset
  déplacé suivent son nouveau numéro.

Une cue enregistrée avec un preset s'en souvient : si l'on modifie le preset plus tard,
toutes les cues qui l'utilisent suivent (la fenêtre Tracking affiche alors « P4.1 » au lieu
d'une valeur). Une pastille rouge sur la case signale un preset présent dans le
programmer.

## Effets

Un **effet** fait varier des paramètres en boucle : un cercle de lyres, une vague
d'intensité, un arc-en-ciel. La fenêtre **Effets** (Cmd 7 / Ctrl 7) les rassemble.

![La fenêtre Effets : un Cercle en cours sur les lyres.](captures/effets.png){width=80%}

- **Tempo** : le tempo du show, en BPM, sur lequel les effets et les chenillards se
  calent. **Tap** : tapez en rythme pour le régler ; ou `Tempo 128`.
- **Masters** : quatre masters de vitesse, M1 à M4, chacun avec son BPM et sa touche
  **Tap** ; ou `Speed 2 At 96`. Un executor peut en suivre un au lieu du tempo du show
  (ses options, rubrique **Tempo**).
- **Modèles** : sélectionnez des fixtures puis cliquez un modèle, ou tapez `Effect 4`.
  1 Sinus dimmer, 2 Chenillard, 3 Vague, 4 Cercle, 5 Arc-en-ciel, 6 Pulse,
  7 Scintillement, 8 Pas couleurs, 9 Parcours.
- **En cours dans le programmer** : chaque effet lancé, avec ses réglages :
  - **Vitesse** : en temps du tempo, ou en hertz ;
  - **Éventail** : le décalage de phase d'une fixture à l'autre, et sa forme
    (Linéaire, Inversé, Depuis le centre, Vers le centre, Hasard), comme `Fan` ;
  - **Ailes** et **Blocs** : répètent l'éventail en miroir ou groupent les fixtures par
    paquets. Un effet lancé alors que `Fan` ou `Wings` sont réglés prend leur forme et
    leurs ailes : `Wings 2` puis `Effect 2` donne un chenillard qui part des deux bords ;
  - **Fondus** d'entrée et de sortie : l'effet grandit à son lancement et s'efface à son
    arrêt au lieu de couper net ;
  - pour chaque paramètre : la forme (Sinus, Rampe montante ou descendante, Carré,
    Triangle, Aléatoire), **Absolu** (des valeurs fixes) ou **Relatif** (autour de la
    valeur actuelle), l'amplitude (« de… à… ») et la **phase**.
- **Au pool** range l'effet réglé dans **Mes effets**, pour le relancer d'un clic.
  **Arrêter** l'arrête.

**Effets à pas.** Un effet peut aussi passer d'un état à
un autre : la rangée **Pas** de chaque effet en cours les aligne, et l'effet les joue
l'un après l'autre sur un cycle, chaque fixture décalée selon l'éventail.

![Le modèle Pas couleurs : trois pas rouge, vert, bleu, en vague sur les lyres.](captures/effets-pas.png){width=80%}

- **+ Preset** ajoute un pas qui est un preset du show, de n'importe quelle famille :
  trois presets de couleur font un chenillard de couleurs en un seul effet. C'est une
  référence vivante : modifier le preset modifie l'effet, et chaque fixture prend ses
  propres valeurs du preset.
- **+ Programmer** ajoute un pas fait des valeurs que le programmer donne aux cibles de
  l'effet : réglez une position, ajoutez-la, réglez la suivante… pour dessiner un
  parcours.
- Un clic sur un pas ouvre son menu : **Avancer**, **Reculer** (changer sa place dans
  le cycle) ou **Retirer le pas**.
- **Transition** : la part de chaque pas passée à glisser depuis le précédent. À 0 %,
  l'effet saute d'un pas à l'autre ; à 100 %, il glisse sans jamais s'arrêter.
- **Arrondi** : une courbe passe par les pas au lieu d'aller droit de l'un à l'autre.
  Quatre positions en carré tracent alors un cercle, huit une forme plus libre.
- Il faut au moins deux pas. Un paramètre qu'un pas ne touche pas garde, pendant ce
  pas, la valeur qui est sous l'effet. Vitesse, éventail, ailes, blocs et fondus
  valent aussi pour les pas, et un effet peut avoir à la fois des pas et des lignes
  d'onde.

**Dessiner un parcours.** Sélectionnez les lyres et lancez le modèle **9 Parcours** :
un effet vide, à glissé arrondi. Réglez une première position et tapez `Step` (ou
**+ Programmer**), puis la suivante et `Step`, et ainsi de suite. Dès deux pas, les
lyres suivent le parcours ; un éventail le leur fait parcourir l'une après l'autre.

En ligne de commande, `Step` agit sur le dernier effet lancé : `Step Preset 4.1`,
`Step Delete 2`, `Step Transition 50`, `Step Off`.

Les effets du programmer apparaissent aussi en pastilles violettes dans le Programmer ;
un clic sur une pastille arrête l'effet. Un effet présent dans le programmer est
enregistré dans la cue suivante, comme une valeur.
