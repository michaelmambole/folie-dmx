# Manuel utilisateur

Sources du manuel de Folie-DMX, publié en PDF avec chaque release.

| Fichier | Contenu |
|---|---|
| `01-prise-en-main.md` … `08-fichiers.md`, `10-raccourcis.md` | les chapitres |
| `../commandes.md` | la référence des commandes, reprise telle quelle comme chapitre 9 (aussi affichée par F1 dans Folie) |
| `manuel.typ` | la mise en page (couverture, sommaire, styles), en Typst |
| `captures/` | les captures d'écran, produites automatiquement |

## Produire le PDF

Outils : [pandoc](https://pandoc.org) et [Typst](https://typst.app), libres
(`brew install pandoc typst`).

```bash
scripts/manuel.sh
```

Le script :

1. refait toutes les captures : le test `manual_captures` de `folie-app`
   (`crates/folie-app/src/app/manual.rs`) construit un show de démonstration (trads,
   lyres, PAR LED, barre de LED, groupes, presets, séquence avec Follow et Wait,
   chenillard, effet, son, macro), ouvre chaque fenêtre et l'enregistre en PNG. Tout est
   dessiné hors écran par egui_kittest, avec une sortie DMX virtuelle : l'écran et les
   interfaces branchées ne sont jamais touchés ;
2. convertit les chapitres en Typst avec pandoc ;
3. compose le PDF avec Typst, dans `dist/Folie-DMX-<version>-manuel.pdf`.

`scripts/manuel.sh --pdf-seul` refait seulement le PDF, avec les captures déjà présentes
(pour relire le texte plus vite).

Une capture qui change de fenêtre ou de libellé fait échouer le test : c'est voulu, le
manuel est alors à revoir.

## À chaque release

1. Relire les chapitres touchés par les nouveautés (le texte décrit l'interface : chaque
   fonction citée doit exister).
2. `scripts/manuel.sh`, puis relire le PDF.
3. Commiter les captures mises à jour avec le reste.
4. Joindre le PDF à la release, avec le DMG et le zip :

   ```bash
   gh release upload v<version> dist/Folie-DMX-<version>-manuel.pdf
   ```

   et le citer dans les notes de version (section *Télécharger*) :

   ```markdown
   | Manuel (PDF, français) | `Folie-DMX-<version>-manuel.pdf` |
   ```
