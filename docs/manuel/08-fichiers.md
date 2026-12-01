# Fichiers et sauvegardes

## Le show

Un **show** est un fichier `.folie` : tout ce qui concerne le spectacle, à savoir le patch
(avec les fiches des projecteurs utilisés), les groupes, les presets, les séquences et
leurs cues, les executors et leurs options, les pages, le tempo, les effets du pool, les
places sur scène, les macros, les destinations OSC, les réactions au son et les sons.

![Le menu Fichier.](captures/menu-fichier.png){width=40%}

| Menu Fichier | Mac | Windows |
|---|---|---|
| Nouveau | Cmd N | Ctrl N |
| Ouvrir… | Cmd O | Ctrl O |
| Copies de secours | | |
| Enregistrer | Cmd S | Ctrl S |
| Enregistrer sous… | Cmd Maj S | Ctrl Maj S |
| Aide des commandes | F1 | F1 |
| À propos de Folie-DMX | | |

Le nom du show s'affiche en haut à gauche. Tant qu'il a changé depuis le dernier
enregistrement, « Non enregistré » s'affiche dessous, en ambre : un clic l'enregistre.
Avant de fermer, d'ouvrir un autre show ou d'en commencer un nouveau, Folie propose
d'enregistrer les modifications. Au lancement, Folie rouvre le dernier show.

Le fichier est du JSON lisible, écrit de façon sûre : un enregistrement interrompu ne
détruit pas la version précédente. Les fiches des projecteurs étant embarquées, un show
s'ouvre sur une autre machine telle qu'elle est. Les sons sont copiés dans un dossier à
côté du show (`concert-sons` pour `concert.folie`) : copiez les deux ensemble.

### Ce qui n'est pas dans le show

Certains réglages appartiennent à l'**ordinateur** : l'interface DMX et le type choisi
pour chaque port, l'Art-Net et le sACN, la télécommande et l'OSC, le MIDI, les cartes
son, le Grand Master, les fenêtres et les dispositions. Un show ouvert sur une autre
machine utilise donc les sorties de cette machine.

Ils sont gardés dans le **dossier de données** de Folie :

- Mac : `~/Library/Application Support/Folie-DMX/` ;
- Windows : `%APPDATA%\Folie-DMX\` (c'est-à-dire `C:\Users\<vous>\AppData\Roaming\Folie-DMX\`) ;
- Linux : `~/.local/share/Folie-DMX/` (ou `$XDG_DATA_HOME/Folie-DMX/` si cette variable est définie).

On y trouve aussi votre bibliothèque de fiches (`library/`), la sauvegarde automatique
et les copies de secours.

## Sauvegarde automatique

Toutes les **30 secondes**, si le show a changé, Folie en écrit une copie dans son dossier
de données. Elle ne sert qu'en cas d'arrêt brutal (plantage, coupure de courant) : au
lancement suivant, Folie propose de **Récupérer** la session non enregistrée, ou de
l'**Ignorer** (elle est alors supprimée). Un enregistrement normal l'efface.

## Copies de secours

À chaque enregistrement (Cmd S / Ctrl S), Folie garde une **copie datée** du show dans son
dossier de données, dans `copies/<nom du show>/`. Il en garde les **10 plus récentes**.

![Fichier → Copies de secours : les versions précédentes du show, par date et heure.](captures/copies-de-secours.png){width=50%}

**Fichier → Copies de secours** les liste par date et heure ; en choisir une la rouvre à la
place du show. Elle reste à enregistrer : Cmd S / Ctrl S remplace alors le show par cette version
(et en fait une nouvelle copie). Dans ces copies, les sons gardent leur chemin complet.

Les copies de secours protègent d'une mauvaise manipulation enregistrée par erreur ;
la sauvegarde automatique, d'un arrêt brutal. Ni l'une ni l'autre ne remplace une copie
du show sur une clé USB avant de partir en tournée.
