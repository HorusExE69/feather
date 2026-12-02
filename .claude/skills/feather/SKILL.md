---
name: feather
description: Créer ou modifier une extension Lua ou un thème pour l'éditeur Feather (commandes de palette, raccourcis, actions à l'enregistrement, erreurs soulignées, outils externes comme norminette, thèmes TOML). Utiliser quand on demande une extension, un plugin, un thème, une commande ou un raccourci pour Feather.
---

# Extensions et thèmes pour Feather

Feather charge ses extensions depuis le dossier `extensions/` de sa config (`~/.config/feather/extensions/` sous Linux, ou `$FEATHER_CONFIG_DIR/extensions/`) et ses thèmes depuis `themes/`. Tout est rechargé dès qu'un fichier est enregistré : pas besoin de relancer Feather.

## Écrire une extension

1. Choisir la forme :
   - un fichier : `extensions/nom.lua` ;
   - un dossier, s'il apporte des thèmes ou plusieurs fichiers : `extensions/nom/init.lua`, thèmes dans `extensions/nom/themes/*.toml`.
   Le nom (fichier ou dossier) identifie l'extension ; le même nom qu'une extension fournie la remplace.
2. Commencer par `feather.extension { description = "une ligne", guide = [[ … ]] }`. Le guide s'affiche dans l'onglet Extensions (`ctrl-shift-x`) : paragraphes séparés par une ligne vide, `- ` pour une puce. Dire ce que fait l'extension, comment s'en servir, ce qu'il lui faut.
3. Déclarer des commandes (`feather.command`) et des réactions (`feather.on("save" | "open", f)`). L'API complète, avec le contexte `ctx` et ses méthodes, est dans `references/api.md`.
4. Vérifier sans ouvrir l'éditeur : `feather --check extensions/nom.lua` (ou le dossier). La commande dit ce que l'extension déclare, ou son erreur avec la ligne ; code de sortie 0 ou 1.
5. Pour l'autocomplétion en écrivant : `feather --dump-api > feather-api.lua` à côté de l'extension (lua-language-server le lit).

Règles qui évitent les surprises :
- Les méthodes de `ctx` **notent** des actions ; Feather les applique quand la fonction a fini. Lire `ctx.text` après `ctx:set_text` donne donc l'ancien texte.
- Une fonction qui dure plus de 2 secondes est arrêtée. Un programme externe se lance avec `ctx:run { … , done = function(ctx, r) … end }` : il tourne en arrière-plan, et `done` reçoit un contexte neuf (le texte a pu changer entre-temps : le comparer avant de le remplacer).
- Une réaction à `"save"` qui modifie le texte relance la sauvegarde automatique : ne modifier que si quelque chose a vraiment changé (voir `header42` dans `references/api.md`).
- Une erreur dans une extension s'affiche dans la barre d'état et l'onglet Extensions sans rien casser d'autre.
- Les raccourcis de `keymap.toml` passent avant ceux des extensions. Vérifier qu'une touche n'est pas prise par GNOME (`gsettings list-recursively | grep -i '<Control><Alt>x'`) : `ctrl-alt-l` verrouille l'écran, `ctrl-alt-t` ouvre un terminal, `ctrl-alt-flèches` changent d'espace de travail.

Exemples complets : `examples/hello.lua` (commande, touche, insertion), `examples/todo42/` (dossier avec un thème, réaction à l'enregistrement, erreurs soulignées). Les extensions fournies avec Feather sont dans le dépôt, `crates/feather/extensions/*.lua` : norminette (programme externe, colonnes, erreurs), header42 (texte remplacé, mise à jour à l'enregistrement sans boucle), lines42, pytypes (outil installé par Feather, `feather.find`).

## Écrire un thème

1. Partir de `crates/feather/themes/verdant.toml` (dans le dépôt de Feather) : le copier dans `themes/` de la config ou dans le dossier d'une extension, changer `name`.
2. Toutes les clés sont facultatives : une couleur absente garde celle du thème sombre (ou clair, selon `mode`). Le format est détaillé dans `references/themes.md`.
3. Vérifier : `feather --check themes/mon-theme.toml`.
4. Le choisir : Réglages (`ctrl-,`) → Apparence → Thème, ou `theme = "Mon thème"` dans `settings.toml` (par son `name`, pas son nom de fichier).

## Raccourcis et réglages

Les actions de Feather et leurs touches par défaut sont dans `references/actions.md`. Un raccourci se change dans `keymap.toml` (format et sections dans la même référence) ou dans Réglages → Raccourcis.
