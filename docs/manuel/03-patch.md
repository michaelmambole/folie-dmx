# Patch et bibliothèque de fiches

## Le patch

Le **patch** dit à Folie quels projecteurs sont branchés, de quel type, et à quelle
adresse DMX. Chaque projecteur patché devient une **fixture**, avec un numéro (1, 2,
11, 101…) qui sert ensuite partout : `Fixture 11`.

![La fenêtre Patch du show de démonstration : trads, lyres, PAR LED et une barre de LED sur l'univers 2.](captures/patch.png){width=85%}

### Ajouter des fixtures

Dans le cadre **Ajouter des fixtures** :

| Champ | Rôle |
|---|---|
| **Type** | le modèle de projecteur, dans la bibliothèque ; un champ **Chercher** filtre la liste |
| **Mode** | le mode DMX choisi sur le projecteur (nombre de canaux) ; il doit être le même que celui réglé sur l'appareil |
| **Quantité** | combien d'appareils identiques |
| **Fixture n°** | le numéro de la première ; les suivantes se suivent |
| **Univers** | l'univers DMX (1 à 64) |
| **Adresse** | l'adresse DMX de la première ; *auto* prend la première place libre |

La liste **Type** compte plusieurs centaines d'appareils. Dès qu'elle s'ouvre, tapez
quelques mots : un constructeur, un modèle, un nombre de canaux, dans n'importe quel ordre
et sans se soucier des accents ni des majuscules. « martin 14 » montre les appareils
Martin qui ont un mode à 14 canaux, « rgbw » les projecteurs RGBW, « 12ch » tous ceux qui
ont un mode à 12 canaux. **Entrée** choisit le premier de la liste. À droite de chaque
appareil, ses nombres de canaux ; au survol, ses modes et l'origine de sa fiche.

Folie calcule le nombre de canaux occupés et vérifie qu'il n'y a pas de conflit (numéro
déjà pris, adresses qui se chevauchent, dépassement des 512 canaux) : le conflit
s'affiche en rouge, et **Patcher** reste grisé tant qu'il n'est pas résolu. Les appareils
d'une même quantité sont adressés à la suite. Après **Patcher**, les nouvelles fixtures
sont sélectionnées.

### La carte des univers

Sous le formulaire, une barre par univers montre les canaux occupés. Un clic sur un bloc
sélectionne la fixture ; Cmd-clic / Ctrl-clic en ajoute une à la sélection.

### Le tableau du patch

Une ligne par fixture : numéro, nom, type, mode, univers, adresse et nombre de canaux.

- **Clic** sur une ligne : sélectionne la fixture ; **Maj-clic** : une plage ; **Cmd-clic / Ctrl-clic** :
  ajoute ou retire.
- **Clic droit** sur une ligne, ou **Changer l'adresse…** : donne une nouvelle adresse de
  départ. Plusieurs fixtures sélectionnées sont réadressées à la suite.
- **Montage…** : pour un projecteur asservi accroché tête en bas ou sur le côté, inverse
  le pan, le tilt, ou les échange. Le réglage vaut pour toutes les fixtures asservies
  sélectionnées, et se lit dans le tableau à côté du nom (« pan inv. », « tilt inv. »,
  « P/T éch. »). La correction se fait à la sortie : le programmer, les presets, les
  effets et les cues gardent les valeurs d'un appareil posé droit, si bien qu'une même
  position vaut pour des lyres montées différemment.
- Une fixture parquée (`Park`) porte la marque « park » à côté de son nom.
- **Supprimer (n)** retire les fixtures sélectionnées du patch.

Comme toute modification du patch, ces opérations s'annulent avec **Oops** (Cmd Z / Ctrl Z).

### Projecteurs à plusieurs cellules

Une barre de LED ou une matrice a plusieurs **cellules**, qu'on pilote ensemble ou une à
une. Dans Folie, la fixture 31 entière est `Fixture 31`, et sa troisième cellule
`Fixture 31.3`. Dans la fenêtre Fixtures, le bouton **Afficher les sous-fixtures** déplie
les cellules.

## La bibliothèque de fiches

Une **fiche** décrit un modèle de projecteur : ses modes, ses canaux et ce que fait chaque
plage de valeurs. Folie lit le format libre d'**Open Fixture Library** (OFL).

Quatre sources s'additionnent, de la moins prioritaire à la plus prioritaire :

- **QLC+** : 1631 fiches de Q Light Controller Plus, converties, pour les appareils absents
  d'Open Fixture Library. Les cellules des barres de LED n'y sont pas reprises : pour
  piloter une barre cellule par cellule, préférez une fiche OFL ou GDTF si elle existe ;
- **Open Fixture Library**, livrée en entier avec Folie : 651 appareils de plus de cent
  constructeurs, dans leur version du 26 novembre 2026 ;
- **les fiches de Folie** : les **fiches génériques** (ci-dessous) et quelques appareils
  essayés sur matériel (Martin Rush MH 2 et MH 6 Wash, Robe LEDBeam 350, Starway
  SupraKolor HD et ServoColor 4K, Showtec Sunstrip). Elles remplacent la fiche OFL du même
  appareil ;
- **votre bibliothèque personnelle**, dans le dossier de données de Folie
  (`library/` à côté des réglages). Vos fiches portent la mention *(ma fiche)* dans le
  Patch.

Une fiche personnelle qui porte la même clé qu'une fiche livrée la **remplace** : c'est
ainsi qu'on corrige une fiche.

Sous le formulaire d'ajout, Folie indique le nombre de fiches et la date de la copie
d'OFL utilisée ; au survol, le détail par origine. Dans la liste **Type**, le survol d'un
appareil dit aussi d'où vient sa fiche.

### Les fiches génériques

Le constructeur **Générique**, en tête de liste, regroupe des fiches écrites pour Folie,
utiles quand un appareil n'est pas dans la bibliothèque, ou pour patcher vite :

| Fiche | Modes |
|---|---|
| Gradateur 8 bits | 1 canal : intensité (trads, halogènes, rubans blancs) |
| Gradateur 16 bits | 2 canaux : intensité et intensité fine |
| LED RGB, RGBW, RGBA, RGBWA+UV | couleurs seules ; Dimmer + couleurs ; couleurs + Dimmer ; Dimmer + couleurs + Strobe ; couleurs + Dimmer + Strobe |
| Changeur CMY | CMY ; Dimmer CMY ; CMY Dimmer |
| Lyre spot | 10 canaux (8 bits) ou 12 (pan et tilt en 16 bits) : pan, tilt, vitesse, dimmer, shutter, roue de couleurs, gobos, rotation, prisme, focus |
| Lyre wash | 10 canaux (8 bits) ou 12 (16 bits) : pan, tilt, vitesse, dimmer, shutter, RGBW, zoom |

Choisissez le mode dont l'ordre des canaux est celui du manuel de l'appareil. Si aucun ne
convient, faites-en une copie dans l'éditeur de fiches et réordonnez les canaux.

### Mettre à jour la bibliothèque

**Patch → Mettre à jour la bibliothèque** télécharge la dernière version d'Open Fixture
Library (quelques Mo) depuis <https://open-fixture-library.org>, la fait passer par le
lecteur de Folie et la range dans votre bibliothèque personnelle. Vos fiches importées ou
modifiées ne sont pas touchées et restent prioritaires. Si une version plus récente de
Folie livre une copie d'OFL plus récente que la vôtre, c'est elle qui sert.

Les fiches utilisées sont **embarquées dans le show** : un show s'ouvre sur une autre
machine même si sa bibliothèque ne les a pas.

### Rechercher en ligne

**Patch → Rechercher en ligne…** cherche un appareil dans Open Fixture Library
(<https://open-fixture-library.org>) : tapez un nom (« Robin 600 », « SupraKolor »), puis
choisissez l'appareil dans la liste. Sa fiche est importée avec son constructeur et rangée
dans votre bibliothèque. Il faut une connexion Internet.

### Importer un fichier

**Patch → Importer un fichier…** range dans votre bibliothèque :

- une fiche **OFL** (`.json`) ;
- une fiche **GDTF** (`.gdtf`), le format proposé par beaucoup de fabricants. Elle est
  convertie : modes, canaux fins (16 bits), valeurs par défaut, plages nommées, roues de
  couleurs et de gobos, cellules répétées. Ce que Folie ne sait pas encore traduire est
  signalé ;
- une fiche **QLC+** (`.qxf`), le format de Q Light Controller Plus. Elle est convertie :
  modes, canaux fins, plages et leurs fonctions (shutter, couleurs des macros, gobos…).
  Les cellules (`Head`) ne sont pas reprises : chaque canal reste un paramètre de la
  fixture.

Une boîte de dialogue montre la fiche et demande le **constructeur** et le **modèle**
sous lesquels la ranger.

### L'éditeur de fiches

**Patch → Modifier la fiche…** ouvre la fiche du type choisi ; **Nouvelle fiche…** part
d'une fiche vide. L'éditeur est aussi dans le menu Fenêtres.

![L'éditeur de fiches, sur la fiche du gradateur de la démonstration.](captures/editeur-fiches.png){width=100%}

En haut : le constructeur, le modèle (le nom du fichier : le garder pour corriger la
fiche, le changer pour en faire une autre), le nom affiché et les catégories. Puis trois
onglets :

- **Canaux** : pour chaque canal, son nom, sa résolution (8, 16 ou 24 bits : un canal fin
  suit alors le canal principal, pour un réglage précis du pan ou du dimmer), sa valeur
  par défaut (valeur DMX, ou pourcentage « 100% »), et ses **plages** : de quelle valeur
  à quelle valeur, et pour quoi faire (intensité, couleur d'émetteur, couleur fixe,
  shutter, angle de pan ou de tilt, emplacement de roue…). **Ajouter une plage** coupe la
  dernière en deux.
- **Modes** : l'ordre des canaux dans chaque mode, avec des cases vides si l'appareil en
  a, et la duplication d'un mode.
- **Cellules** : pour les barres et les matrices, des canaux modèles répétés pour chaque
  cellule.

La fiche est vérifiée pendant qu'on la modifie (« Fiche valide », ou l'erreur à
corriger). **Enregistrer** la range dans votre bibliothèque.

## La fenêtre Fixtures

La fenêtre **Fixtures** (Cmd F / Ctrl F) montre toutes les fixtures et leurs valeurs du moment :
intensité, couleur, pan, tilt, zoom…, en direct.

![La fenêtre Fixtures, lyres et PAR LED sélectionnés.](captures/fixtures.png){width=100%}

- **Type** et **Groupe** filtrent la liste.
- On sélectionne d'un **clic**, en **glissant** sur plusieurs lignes, par **Maj-clic** (une
  plage) ou **Cmd-clic / Ctrl-clic** (ajouter, retirer). L'ordre de sélection est gardé et compte pour
  les effets.
- **Tout sélectionner** et **Aucune** font ce qu'ils disent.

## La fenêtre Scène

La fenêtre **Scène** (Cmd 9 / Ctrl 9) dessine les projecteurs en trois dimensions, avec leur
faisceau, leur couleur et leur intensité du moment. Elle aide à vérifier une position sans
être dans la salle.

![La fenêtre Scène : les trads sur la perche de face, les lyres en fond, les PAR au sol.](captures/scene.png){width=90%}

- **Face**, **Dessus**, **3/4** : les points de vue ; **glisser** fait tourner la vue, la
  **molette** zoome, un **clic** sélectionne un projecteur.
- **Placer** : on déplace les projecteurs à la souris. Le cadre **Position** règle la place
  exacte, et si l'appareil est **Suspendu** (faisceau vers le bas) ou **Au sol**
  (faisceau vers le haut). **Replacer sur la perche** rend les projecteurs sélectionnés à
  leur place par défaut.

Les places sont enregistrées dans le show.
