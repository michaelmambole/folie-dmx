# Commandes de Folie-DMX

Une commande se tape :

- dans la ligne de commande `Folie>` en bas de l'écran, puis Entrée ;
- dans l'onglet Commande de la télécommande web ;
- dans une macro (une commande par ligne) ;
- dans le champ « Au départ » d'une cue (plusieurs commandes séparées par `;`) ;
- en OSC, à l'adresse `/folie/cmd` (voir le README).

Les mots-clés ne tiennent pas compte des majuscules et s'abrègent tant qu'il n'y a pas
d'ambiguïté : `fi 1 t 4 at 50` vaut `Fixture 1 Thru 4 At 50`. Dans la ligne de commande,
Tab complète le mot en cours, les flèches haut et bas rappellent les commandes passées,
et `?` (ou F1) ouvre cette aide.

## Sélectionner

| Commande | Effet |
|---|---|
| `Fixture 1` | sélectionne la fixture 1 |
| `Fixture 1 Thru 4` | les fixtures 1 à 4 |
| `Fixture 1 + 3 - 2` | ajoute la 3, retire la 2 |
| `Fixture 5.3` | la cellule 3 de la fixture 5 (projecteur à plusieurs cellules) |
| `Group 2` | le contenu du groupe 2 |
| `Group 2 + Fixture 7` | groupes et fixtures se mélangent |

Une sélection tapée complète la précédente, sauf après une valeur : `Fixture 1 At 50`
puis `Fixture 2` repart de zéro.

## Donner des valeurs

| Commande | Effet |
|---|---|
| `Fixture 1 Thru 4 At 50` | dimmer à 50 % |
| `At 70` | sur la sélection en cours |
| `Group 2 At Full` | dimmer à 100 % |
| `At + 10` | 10 points de plus que la valeur en cours |
| `At - 10` | 10 points de moins |
| `Fixture 1 Attribute "Pan" At 50` | un autre paramètre que le dimmer, par son nom |
| `Fixture 1 Thru 6 At 0 Thru 100` | en éventail : 0 % pour la première, 100 % pour la dernière |
| `Attribute "Pan" At 0 Thru 100 Thru 0` | aller-retour : le milieu de la sélection à 100 % |
| `Preset 4.1` | applique le preset 4.1 à la sélection |
| `Fixture 1 Thru 4 At Preset 4.1 Fade 3` | le preset, avec des temps (`Delay` aussi) ; le lien au preset est gardé |
| `Fixture 1 Thru 4 At Fixture 7` | les valeurs de la fixture 7 (son programmer, sinon ce qu'elle sort) |
| `Attribute "Pan" At Fixture 7` | seulement son pan ; `Fade` et `Delay` marchent aussi |
| `Effect 2` | lance l'effet modèle 2 sur la sélection |
| `Fixture 2 Release` | marque la sélection comme relâchée : la cue enregistrée la relâchera |
| `Release` | idem, sur la sélection en cours |

L'éventail suit l'ordre de sélection : `Fixture 6 Thru 1 At 0 Thru 100` le retourne.

Avec `At Fixture 7`, chaque paramètre prend celui de même nom chez la fixture 7, à défaut
celui du même attribut : deux modèles différents échangent ce qu'ils ont en commun. Une
valeur que la fixture 7 tient d'un preset reste liée à ce preset.

## Filtrer la sélection : IfOutput et IfProg

| Commande | Garde les fixtures… |
|---|---|
| `IfOutput` | dont l'intensité qui sort est au-dessus de 0 |
| `IfOutput At 50 Thru 75` | dont l'intensité qui sort est entre 50 et 75 % (`IfOutput At 100` : pile 100 %) |
| `IfOutput Preset 4.1` | qui sortent les valeurs du preset 4.1, d'où qu'elles viennent |
| `IfOutput Executor 3` | dont au moins une valeur qui sort vient de l'executor 3 |
| `IfOutput Cue 5` | que change la cue 5, en cours sur l'executor sélectionné |
| `IfProg` | qui ont des valeurs dans le programmer |
| `IfProg Preset 4.1` | qui ont le preset 4.1 dans le programmer |
| `IfProg Attribute "Pan"` | qui ont du pan dans le programmer |
| `IfOutput Group 3`, `IfProg Group 3` | qui sont aussi dans le groupe 3 |

Seul sur la ligne, le filtre cherche dans tout le patch. Après une sélection, il ne garde que
les siennes : `Group 3 IfOutput`, `Fixture 1 Thru 20 IfProg`. Les filtres s'enchaînent :
`Group 3 IfOutput Executor 2 IfProg`. La sélection devient ce qui reste, dans son ordre ; la
ligne de commande dit combien. Si rien ne passe, la sélection ne change pas.

L'intensité est celle qui sort vraiment, Grand Master compris. On compare à 0,5 % près, pour
les fondus et les arrondis. Une valeur du programmer n'est pas comptée comme venant d'un executor.

### Fan et Wings : la forme des éventails

Un réglage commun décide comment tout éventail se répartit sur la sélection : les valeurs
(`At 0 Thru 100`), les temps (`Delay 0 Thru 1`) et la frise des temps du Programmer.

| Commande | Effet |
|---|---|
| `Fan 1` | linéaire : de la première fixture sélectionnée à la dernière (réglage de départ) |
| `Fan 2` | inversé : de la dernière à la première |
| `Fan 3` | depuis le centre : le milieu au début de la plage, les bords à la fin |
| `Fan 4` | vers le centre : les bords au début, le milieu à la fin |
| `Fan 5` | au hasard (nouveau tirage à chaque `Fan 5`) |
| `Fan Off` | revient au linéaire |
| `Wings 2` | coupe la sélection en 2 ailes, la seconde en miroir de la première |
| `Wings Off` | une seule aile |

Avec 8 lyres, `Wings 2` puis `At 0 Thru 100` monte de 0 à 100 % sur les lyres 1 à 4 et
redescend de 100 à 0 % sur les lyres 5 à 8. Les ailes vont jusqu'à 8 ; une aile sur deux est en
miroir. Un effet lancé (`Effect 2`, ou depuis Mes effets) prend aussi la forme et les
ailes, sauf au réglage de départ : il garde alors les siennes. Fan et Wings restent réglés jusqu'à ce qu'on les change, et ne sont pas
enregistrés dans le show : le message d'un éventail les rappelle quand ils ne sont pas au
réglage de départ.

Un preset s'applique aussi aux fixtures qui n'y sont pas : elles prennent les valeurs d'un
appareil du même type enregistré dans le preset, à défaut celles du même attribut
(dimmer, pan, tilt, mélange de couleurs, zoom…) sur n'importe quel appareil du preset.

Les presets s'écrivent famille.numéro. Familles :

| Famille | Numéro |
|---|---|
| Dimmer | 1 |
| Position | 2 |
| Gobo | 3 |
| Couleur | 4 |
| Faisceau | 5 |
| Focus | 6 |
| Contrôle | 7 |

Effets modèles : 1 Sinus dimmer, 2 Chenillard, 3 Vague, 4 Cercle, 5 Arc-en-ciel,
6 Pulse, 7 Scintillement, 8 Pas couleurs (un effet à pas : rouge, vert, bleu),
9 Parcours (effet à pas vide, à remplir avec `Step`). Ceux du pool « Mes effets » se lancent depuis la fenêtre Effets.

### Effets à pas

Un effet peut passer d'un pas à l'autre sur un cycle.
Les commandes `Step` agissent sur le dernier effet lancé dans le programmer :

| Commande | Effet |
|---|---|
| `Step` | ajoute un pas fait des valeurs que le programmer donne aux cibles de l'effet |
| `Step Preset 4.1` | ajoute un pas : le preset 4.1 (référence vivante) |
| `Step Delete 2` | retire le pas 2 |
| `Step Transition 50` | chaque pas passe la moitié de sa durée à glisser depuis le précédent (0 : saut, 100 : glissé continu) |
| `Step Off` | retire tous les pas |

Pour dessiner un parcours : sélectionnez les lyres, `Effect 9` (le modèle vide
« Parcours », à glissé arrondi), puis réglez une position et tapez `Step`, la suivante et
`Step`… Quatre positions en carré tracent un cercle ; un éventail le fait parcourir à
la sélection.

## Programmer

| Commande | Effet |
|---|---|
| `Clear` | vide la sélection ; une seconde fois, vide le programmer |
| `ClearAll` | vide la sélection et le programmer d'un coup |
| `Blind` | entre en blind (ou en sort) : on prépare sans toucher la scène |
| `Blind Off` | sort du blind |

## Temps du programmer et Prog Time

Chaque paramètre du programmer peut avoir son propre fondu et son propre délai. Ils sont
enregistrés dans la cue au Store, et joués tout de suite si Prog Time est allumé.

| Commande | Effet |
|---|---|
| `Fixture 1 Thru 6 At 100 Delay 0 Thru 1` | délais étalés de 0 à 1 s sur le dimmer : les fixtures s'allument l'une après l'autre |
| `At 50 Fade 3` | fondu de 3 s pour la valeur tapée |
| `Attribute "Pan" At 20 Fade 4 Delay 1` | fondu et délai pour le pan seul |
| `Fixture 1 Thru 6 Delay 0 Thru 1` | sans valeur sur la ligne : tous les paramètres de la sélection |
| `Delay 0 Thru 1 Thru 0` | aller-retour : le milieu de la sélection attend 1 s |
| `ProgTime` | allume Prog Time (ou l'éteint) |
| `ProgTime 2` | l'allume, avec un fondu de 2 s pour ce qui n'a pas de temps propre |
| `ProgTime 2 Delay 1` | avec un délai en plus |
| `ProgTime Off` | l'éteint : le programmer change tout de suite |

`Fade` et `Delay` suivent l'ordre de sélection, comme l'éventail des valeurs. Ils se placent
après la valeur, dans n'importe quel ordre. Une valeur tapée sur la même ligne part déjà avec
ses temps ; sinon, les temps servent aux valeurs données ensuite.

Prog Time allumé, chaque changement du programmer glisse de ce qui sort vers la nouvelle
valeur : valeurs, presets, `Release`, `At Cue 5`, et `Clear`, qui ramène tout en fondu vers
ce que jouent les executors. Un paramètre sans temps propre prend celui de Prog Time.
Highlight, Park et Blackout restent instantanés. Le réglage n'est pas enregistré dans le
show : Folie redémarre Prog Time éteint.

`Clear` efface aussi les temps du programmer. `At Cue 5` reprend ceux de la cue, et
`Update` réécrit ceux qui ont changé.

## Highlight : repérer la sélection

| Commande | Effet |
|---|---|
| `Highlight` | allume ou éteint le highlight |
| `Highlight Off` | l'éteint |
| `Next` | ne garde que la fixture suivante de la sélection |
| `Previous` | la précédente |
| `All` | rend la sélection entière |

Le highlight passe les fixtures sélectionnées à fond, ouvertes et en blanc :

- dimmer à 100 % ;
- shutter sur « Open » ;
- couleurs, gobos, prisme et iris à leur valeur par défaut (le blanc ouvert) ;
- la position et le zoom ne bougent pas.

Il passe par-dessus le programmer et les executors, mais rien n'est enregistré : un `Store`
garde les valeurs du programmer. Le Grand Master et le Blackout restent maîtres.

`Next` et `Previous` parcourent la sélection une fixture à la fois, en boucle ; le
highlight la suit. On fait le point d'une lyre, `Next`, la suivante. `All` rend la
sélection d'origine.

Touches hors de la ligne de commande : H pour le highlight, flèche droite pour Next,
flèche gauche pour Previous. Le bouton HIGHLIGHT de la barre du haut est jaune tant que
le highlight est allumé.

## Enregistrer, renommer, supprimer

| Commande | Effet |
|---|---|
| `Store Group 3 "Cour"` | la sélection devient le groupe 3 (remplacé s'il existe) |
| `Store Preset 4.1 "Rouge"` | les valeurs de couleur du programmer deviennent le preset 4.1 |
| `Store Preset 1.5 Fan "Pic"` | preset en éventail : retient l'éventail des valeurs de la sélection (2 à 5 points), pour l'étaler ensuite sur n'importe quelle sélection |
| `Store Cue 3` | le programmer devient la cue 3 de l'executor sélectionné |
| `Store Cue` | à la suite de la dernière cue |
| `Store Cue 3 Fade 4 "Entrée"` | avec un fondu de 4 s et un nom |
| `Store Executor 3` | le programmer devient la cue suivante de l'executor 3 |
| `Store Macro 3 "Ballet"` | crée la macro 3 (ses lignes s'écrivent dans la fenêtre Macros) |
| `Label Group 3 "Jardin"` | renomme ; de même `Label Preset 4.1`, `Label Cue 3`, `Label Macro 3` |
| `Delete Group 3` | supprime ; de même `Delete Preset 4.1`, `Delete Cue 3`, `Delete Macro 3` |
| `Update Preset 4.1` | les valeurs du programmer remplacent celles du preset ; rien n'est ajouté |
| `Store Preset 4.1 Merge` | les valeurs du programmer s'ajoutent au preset (ou y remplacent les siennes) |
| `Store Group 3 Merge` | la sélection s'ajoute au groupe ; `Update Group 3` fait de même |

`Store Group` et `Store Preset` remplacent tout. `Update` et `Merge` retouchent sans rien
perdre : le nom reste, et les cues qui jouent le preset suivent. Comme pour Store Preset, les
valeurs prises sont celles de la sélection, ou de tout le programmer sans sélection. Un preset
en éventail se refait avec `Store Preset 4.1 Fan`.

### Cue only : ne pas toucher aux cues suivantes

Une cue ne mémorise que ce qui change : une valeur enregistrée dans la cue 5 continue dans
les cues 6, 7… jusqu'à la première qui change le même paramètre (tracking). Avec `CueOnly`,
le changement reste dans la cue : la cue suivante reçoit en dur ce qu'elle voyait avant.

| Commande | Effet |
|---|---|
| `Store Cue 5 CueOnly` | enregistre dans la cue 5 sans changer les cues suivantes |
| `Update CueOnly` | met à jour la cue chargée de même ; `Update Cue 5 CueOnly` aussi |

La case **Cue only** de la fenêtre Cues fait de même pour tous les Store Cue et Update,
tant qu'elle est cochée. La ligne de commande dit combien de valeurs ont été écrites dans la
cue suivante. `Oops` annule le tout.

Une cue qui existe déjà est complétée, pas remplacée. Un executor sans séquence en reçoit
une nouvelle. Dans Store, `Fade` ne vaut que pour les cues. Avec un programmer vide, `Store Cue 5`
crée une cue vide : elle ne porte qu'une commande « Au départ » (clic droit sur la cue),
pour lancer un son, une macro, un message OSC au bon moment.

## Annuler : Oops

| Commande | Effet |
|---|---|
| `Oops` | annule la dernière opération de programmation |

Cmd Z (Ctrl Z sous Windows et Linux) fait de même hors de la ligne de commande. On remonte ainsi jusqu'à 30 opérations,
une par une, de la plus récente à la plus ancienne.

Oops annule :

- les Store, Delete, Update, Label, Copy et Move ;
- les valeurs données au programmer (en blind, le programmer blind) ;
- les réglages faits à la souris : temps et départ d'une cue, éditions dans Tracking ou
  les faders, patch. Un glissé compte pour une seule opération.

Oops n'annule pas le jeu : Go, Back, Off, faders d'executors, Blackout, Grand Master,
tempo, page. Il ne fait pas non plus entrer ni sortir du Blind. Ouvrir un show oublie
l'historique.

## Copier et déplacer des cues

| Commande | Effet |
|---|---|
| `Copy Cue 3 At 5` | crée la cue 5 avec l'aspect de la cue 3 |
| `Move Cue 3 At 2.5` | la cue 3 devient la cue 2.5 |
| `Copy Cue 3 At 5 Tracking` | sans protéger les cues qui suivent |
| `Move Cue 3 At 2.5 Tracking` | idem pour un déplacement |

Une cue ne mémorise que ce qui change. Copy et Move font en sorte que :

- la cue arrivée ait, à sa nouvelle place, exactement l'aspect de la cue d'origine ;
- les cues qui suivent gardent leur aspect. La
  première cue après chaque changement reçoit en dur les valeurs qu'elle voyait avant ;
  la ligne de commande dit combien.

Avec `Tracking`, la nouvelle cue se propage au contraire aux cues suivantes, jusqu'à la
première qui change la même chose.

Le numéro d'arrivée doit être libre. La cue garde son nom, ses temps, son départ et sa
commande « Au départ ». Elle perd son temps TC, qui ne vaudrait plus à sa nouvelle place.
Ses effets la suivent tels qu'ils sont écrits. À la souris : clic droit sur une cue dans la
fenêtre Cues, « Copier vers » ou « Déplacer vers ». `Oops` annule.

## Copier et déplacer groupes, presets, macros, executors

| Commande | Effet |
|---|---|
| `Copy Group 3 At 7` | le groupe 7 reçoit une copie du 3 ; de même `Copy Macro 2 At 9` |
| `Copy Preset 4.1 At 5` | copie dans la même famille (`At 4.5` aussi) |
| `Move Preset 4.1 At 5` | le preset 4.1 devient le 4.5 |
| `Copy Executor 3 At 6` | copie l'executor et sa séquence vers la place 6 |
| `Move Executor 3 At 2.5` | l'executor 3 va en place 5 de la page 2 |

Copy demande une case libre. Move vers une case prise échange les deux.

Déplacer garde les liens : les cues et les effets qui jouent un preset suivent son nouveau
numéro, les executors qui lancent une macro la suivent, un executor emporte sa séquence,
ses options, sa macro et ses réactions au son. Une copie d'executor reçoit sa propre
séquence : on les modifie ensuite séparément. Un executor qui joue ne change pas de place
(Off d'abord). Les lignes de texte (macros, commandes « Au départ ») ne sont pas réécrites.

À la souris : glisser une case sur une autre la déplace, Option-glisser (Alt sous Windows
et Linux) la copie. Pour un executor, on glisse son numéro sur une autre carte. Le clic
droit propose aussi « Vers la case » ou « Vers l'executor », avec Copier et Déplacer.
`Oops` annule.

## Retoucher une cue

On charge la cue dans le programmer, on la modifie, puis `Update` la réécrit. En blind, on prépare ainsi la cue suivante sans que la scène bouge.

| Commande | Effet |
|---|---|
| `At Cue 5` | les valeurs propres de la cue 5 (ce qu'elle change elle-même) entrent dans le programmer |
| `At Cue 5 Tracking` | l'état complet de la cue 5, valeurs suivies des cues précédentes comprises |
| `Fixture 1 Thru 4 At Cue 5` | seulement les valeurs de ces fixtures |
| `At Executor 3 Cue 5` | la cue 5 de l'executor 3 |
| `Update` | réécrit la cue chargée ; sans cue chargée, la cue en cours de l'executor sélectionné |
| `Update Cue 5` | réécrit la cue 5 de l'executor sélectionné |
| `Update Executor 3 Cue 5` | la cue 5 de l'executor 3 |

Sans sélection, `At Cue 5` charge toute la cue et sélectionne ses fixtures. À la souris :
clic droit sur une cue dans les fenêtres Cues et Tracking, « Charger dans le programmer ».

`Update` respecte le tracking : une valeur que la cue suit déjà telle quelle n'y est pas
écrite en dur, elle continue de venir de la cue précédente. Seules les valeurs qui changent
quelque chose sont écrites ; la ligne de commande dit combien ont changé, combien sont
ajoutées et combien étaient déjà identiques. Le programmer est gardé : `ClearAll` le vide
(et oublie la cue chargée).

## Jouer les executors et les cues

L'executor sélectionné est celui du GO principal : `Go`, `Back`, `Off`, `Goto Cue`,
`Store Cue`, `Assert` sans numéro s'appliquent à lui, comme la touche Espace. On le voit :

- en haut de l'écran, à côté de GO et Back : « Exec 1 », en jaune ;
- dans la fenêtre Executors, son numéro est en jaune ;
- dans les fenêtres Cues et Tracking, dans le champ EXECUTOR ;
- sur la télécommande, sous GO et Back, et par un liseré jaune sur sa carte.

On le choisit :

- en cliquant sur le numéro d'un executor dans la fenêtre Executors ;
- avec le champ EXECUTOR des fenêtres Cues et Tracking (une place de la page en cours) ;
- en tapant `Executor 3` (ou `Executor 2.5` pour la page 2, place 5) ;
- avec `Store Executor 3`, qui enregistre dans l'executor 3 et le sélectionne.

`Go Executor 2` joue l'executor 2 sans changer la sélection.

| Commande | Effet |
|---|---|
| `Go` | cue suivante de l'executor sélectionné |
| `Back` | cue précédente |
| `Off` | éteint l'executor sélectionné |
| `Go Executor 2` | sur l'executor 2 de la page en cours ; de même `Back Executor 2`, `Off Executor 2` |
| `Go Executor 2.5` | page 2, place 5 |
| `Off All` | éteint tous les executors, sauf ceux qui sont protégés |
| `Goto Cue 5` | va à la cue 5 de l'executor sélectionné |
| `Executor 3` | sélectionne l'executor 3 (il devient celui du GO principal) |
| `Executor 3 At 50` | son fader à 50 % |
| `Executor 3 Fader 2 At 50` | son deuxième fader (un fader en plus, voir les options de l'executor) à 50 % ; `Fader 1` : le principal |
| `Assert` | l'executor sélectionné reprend la main sur ce qu'il tient |
| `Assert Executor 3` | idem pour l'executor 3 |
| `Pause` | fige l'executor sélectionné : fondu, attente, chenillard et effets ; `Pause` ou `Go` le relance |
| `Pause Executor 3` | idem pour l'executor 3 |
| `Fix Executor 3` | fixe l'executor 3 sur toutes les pages, ou le défixe |
| `Block Cue 3` | écrit en dur dans la cue 3 les valeurs qu'elle suit |
| `Unblock Cue 3` | retire de la cue 3 les valeurs identiques à celles qu'elle suivrait |
| `Page 2` | affiche la page 2 d'executors |
| `Page +` | page suivante |
| `Page -` | page précédente |
| `Tempo 128` | tempo des chenillards et des effets, de 1 à 999 BPM |
| `Speed 2 At 96` | master de vitesse 2 à 96 BPM (masters 1 à 4) |

Pendant une pause, la jauge de l'executor passe en ambre et affiche « pause ». Go relance
la transition là où elle s'était arrêtée, sans passer à la cue suivante. Back, Off ou Goto
lèvent la pause et partent de ce qui était figé.

**Masters de vitesse.** Un executor suit par défaut le tempo du show. Dans ses réglages
(clic droit sur son numéro, rubrique Tempo), il peut suivre l'un des 4 masters de vitesse.
Cela vaut pour ses effets calés sur le tempo et pour son chenillard quand il suit le tempo.
Les masters se règlent dans la fenêtre Effets, au clavier ou au Tap, ou par `Speed`.
Deux chenillards peuvent ainsi tourner à deux vitesses sans toucher au tempo des autres.

Chaque page a 20 places : 1 à 10 avec fader, 11 à 20 en boutons. Il y a 99 pages.
Sans page, un executor fixé l'emporte sur celui de la page en cours.

## Enchaîner les cues : Follow et Wait

Chaque cue a un départ, réglé dans la colonne **départ** de la fenêtre Cues :

- **Go** (par défaut) : elle attend un Go ;
- **Follow** : elle part toute seule à la fin de la précédente, délai, fondu et temps
  propres compris ;
- **Wait** : elle part toute seule quelques secondes après le *départ* de la précédente,
  même si son fondu n'est pas fini.

| Commande | Effet |
|---|---|
| `Cue 3 Follow` | la cue 3 part à la fin de la cue 2 |
| `Cue 3 Wait 2` | la cue 3 part 2 s après le départ de la cue 2 |
| `Cue 3 Go` | la cue 3 attend de nouveau un Go |

L'enchaînement part d'un Go, d'un Goto, d'un timecode ou d'une cue elle-même en Follow :
une cue en Follow derrière une autre en Follow s'enchaîne aussi. Un Back, un Off ou un
Flash l'arrêtent. Un Go pendant l'attente passe tout de suite à la cue suivante. La fenêtre
Cues, la carte de l'executor et la télécommande montrent le compte à rebours.

## Grand Master

Le Grand Master est le fader général d'intensité, dans la barre du haut (« GM ») :

- il baisse tous les dimmers de la sortie, programmer compris ;
- il ne touche ni aux couleurs, ni aux positions ;
- le Blackout coupe par-dessus, quelle que soit sa valeur.

| Commande | Effet |
|---|---|
| `GrandMaster At 80` | Grand Master à 80 % |
| `GrandMaster At + 10` | 10 points de plus |
| `GrandMaster At Full` | retour à 100 % |

Double-clic sur le fader GM : retour à 100 %. Il se pilote aussi :

- en OSC, `/folie/gm` de 0 à 1 ;
- en MIDI, en l'associant dans la fenêtre MIDI ;
- depuis la télécommande web, avec le code régie.

Sa valeur est gardée dans les réglages de l'ordinateur, pas dans le show : un show ouvert
sur une autre machine ne sort pas plus sombre que prévu. En dessous de 100 %, « GM » passe
en ambre dans la barre du haut.

## Park : figer des projecteurs

Un paramètre parqué sort à sa valeur actuelle, quoi que fassent le programmer, les
executors, les effets ou le Grand Master. Seul le Blackout le coupe. Sert aux servitudes
(lumière de travail, machine à fumée) ou à garder un projecteur en place pendant un réglage.

| Commande | Effet |
|---|---|
| `Fixture 5 Park` | la fixture 5 garde ce qu'elle sort, tous paramètres |
| `Park Fixture 5` | idem |
| `Park` | parque la sélection (ou la touche **Park** du Programmer) |
| `Fixture 5 Unpark` | la libère |
| `Unpark All` | libère tout ce qui est parqué |

Le park est enregistré dans le show. Les fixtures parquées portent la marque « park »
dans les fenêtres Fixtures et Patch.

## Macros

| Commande | Effet |
|---|---|
| `Macro 2` | lance la macro 2 |
| `Wait 2` | dans une macro seulement : attend 2 s avant la ligne suivante |

## Sons

| Commande | Effet |
|---|---|
| `Sound 3` | lance le son 3 (et ceux qui le suivent) |
| `Sound 3 Off` | l'arrête net |
| `Sound 3 Off Fade 2` | l'arrête en fondu de 2 s |
| `Sound Off` | arrête tous les sons |
| `Sound Off Fade 2` | tous, en fondu de 2 s |

La pré-écoute de la fenêtre Sons ne passe pas par ces commandes : `Sound Off` ne coupe pas
le casque.

## Vidéos

Les clips et les photos de la fenêtre Vidéos sont projetés en plein écran sur l'écran
choisi (le vidéoprojecteur). Un clip qui part fait descendre celui d'avant pendant son
fondu d'entrée. Une photo reste jusqu'à son arrêt, au clip suivant ou à la fin de sa durée.

| Commande | Effet |
|---|---|
| `Video 2` | projette le clip 2 (avec son son), ou la photo 2 |
| `Video 2 Off` | l'éteint net |
| `Video 2 Off Fade 2` | l'éteint en fondu au noir de 2 s |
| `Video Off` | éteint tous les clips ; `Video Off Fade 2` en fondu |

`Sound Off` ne coupe pas le son des clips : `Video Off` le fait.

## OSC

| Commande | Effet |
|---|---|
| `Osc "Reaper" "/play"` | message OSC vers la destination « Reaper » du show |
| `Osc "Reaper" "/marker" 3` | avec une valeur : entier, réel (`0.5`), négatif ou texte entre guillemets |

Les destinations se règlent dans le menu Télécommande.

## Forcer des canaux DMX

Pour essayer une adresse ou un appareil sans le patcher. Les valeurs sont en DMX (0 à 255),
ou en pourcentage avec `%`. Une adresse s'écrit `17` (univers 1) ou `2.17` (univers 2) ;
un numéro seul reste dans l'univers de l'adresse précédente.

| Commande | Effet |
|---|---|
| `Dmx 17 At 255` | force le canal 17 de l'univers 1 à 255 |
| `Dmx 1 Thru 12 + 20 At 50 %` | les canaux 1 à 12 et 20, à 50 % (128) |
| `Dmx 2.1 Thru 24 At Full` | les canaux 1 à 24 de l'univers 2, à 255 |
| `Dmx 1 Thru 12 At 0 Thru 255` | un éventail de 0 à 255 sur les 12 canaux |
| `Dmx Universe 2 At 0` | tout l'univers 2 à 0 |
| `Dmx 1 Thru 12 Off` | rend ces canaux à Folie |
| `Dmx Off` | rend tous les canaux forcés |

Un canal forcé passe par-dessus tout : programmer, executors, Grand Master. Seul le
Blackout le coupe. Il reste forcé jusqu'à `Dmx Off`, jusqu'à ce que le programmer soit vidé,
ou jusqu'à **Relâcher les canaux forcés** (fenêtre Sortie DMX). La barre du haut compte
les canaux forcés ; un clic sur cette pastille les rend tous.

Plus de 64 canaux allumés d'un coup (strobes, moteurs, fumée…) : Folie demande de valider
la même commande une seconde fois (flèche haut puis Entrée). Une macro, la commande d'une
cue ou un marqueur de son l'envoient directement.

## Interfaces DMX

L'interface se choisit dans la pastille de sortie (en haut à droite) ou par le bouton
**Interface** de la fenêtre Sortie DMX. Pour un port série, on indique le type d'interface ;
il est retenu pour ce port.

| Interface | Statut |
|---|---|
| Enttec DMX USB Pro et compatibles | essayée sur matériel |
| Enttec Open DMX USB, Eurolite USB-DMX512 (non PRO), clones FTDI | non testée sur matériel |
| DMX4ALL (NanoDMX, Mini-USB-DMX, STAGE-PROFI) | non testée sur matériel |
| uDMX (Anyma) ; sous Windows, pilote WinUSB à installer avec Zadig ; sous Linux, règle udev | non testée sur matériel |

Une interface USB sort un seul univers (réglage « univers » de la fenêtre Sortie DMX) ;
les autres partent en Art-Net.

## Abréviations

| Mot | S'écrit aussi |
|---|---|
| Fixture | `fi` |
| Group | `g`, `gr` |
| GrandMaster | `gm` |
| Preset | `p` |
| Page | `pa` |
| Thru | `t` |
| Back | `b` |
| Off | `o` |
| Executor | `exec` |
| Effect | `eff` |
| Macro | `m` |
| Delete | `de`, `del` |
| IfOutput | `ifo` |
| IfProg | `ifp` |
| Fade | `fa` |
| Wait | `w` |
| Store | `st` (malgré Step) |
| Tracking | `tr` (malgré Transition) |

Les autres mots s'abrègent par leur début, tant qu'un seul mot commence ainsi :
`stor`, `lab`, `mac`, `up`, `prog`. Un début ambigu est refusé avec la liste des possibilités :
`c` peut être Clear, ClearAll, Copy, Cue ou CueOnly (`cu` reste Cue).

## Raccourcis clavier

Hors de la ligne de commande :

| Touche | Effet |
|---|---|
| Espace | Go de l'executor sélectionné |
| P | Pause de l'executor sélectionné, ou reprise |
| S | arme Store : le clic suivant sur un groupe, un preset, une cue ou un executor y enregistre (Échap désarme) |
| B | Blackout |
| H | Highlight |
| flèche droite, flèche gauche | Next, Previous : fixture suivante, précédente de la sélection |
| R | Retirer : le programmer lâche la sélection |
| Maj-R | Release : la sélection est marquée relâchée, pour la prochaine cue |
| F1 | cette aide |

Avec Cmd sur Mac, Ctrl sous Windows et Linux :

| Mac | Windows, Linux | Effet |
|---|---|---|
| Cmd 1, Cmd 2… | Ctrl 1, Ctrl 2… | ouvre ou ferme une fenêtre (voir le menu Fenêtres) |
| Option Cmd 1 à 9 | Ctrl Maj 1 à 9 | rappelle une disposition des fenêtres |
| Cmd Z | Ctrl Z | Oops : annule la dernière opération de programmation |
| Cmd S, Cmd O, Cmd N | Ctrl S, Ctrl O, Ctrl N | enregistrer, ouvrir, nouveau show |

Ailleurs aussi, Ctrl remplace Cmd et Alt remplace Option sous Windows et Linux : Cmd-clic devient
Ctrl-clic, Option-clic devient Alt-clic. Les dispositions font exception : Ctrl Alt vaut AltGr
sur un clavier français, elles passent donc par Ctrl Maj.

## Copies de secours

À chaque enregistrement (Cmd S, Ctrl S sous Windows et Linux), Folie garde une copie datée du show dans son dossier de
données, dans `copies/<nom du show>/`. Il en garde les 10 plus récentes. Fichier >
Copies de secours les liste par date et heure ; en choisir une la rouvre à la place du
show. Elle reste à enregistrer : Cmd S remplace alors le show par cette version (et en fait
une nouvelle copie). Les sons y gardent leur chemin complet.

Ces copies s'ajoutent à la sauvegarde automatique toutes les 30 s, qui ne sert qu'à
récupérer des modifications non enregistrées après un arrêt brutal.

## Ce qui manque encore

Pas encore d'Assign, ni de sélection par motifs (un projecteur sur deux, blocs). Les cues se rangent sur la séquence de
l'executor sélectionné, sans `Sequence 3` en ligne de commande.
