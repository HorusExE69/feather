# Les thèmes de Feather

Un thème est un fichier TOML (le format de thème de gpui-kit). Il va dans `themes/` de la config, ou dans `themes/` du dossier d'une extension. Toutes les clés sont facultatives : une couleur absente garde celle du thème sombre ou clair de base.

```toml
name = "Mon thème"      # le nom à mettre dans settings.toml : theme = "Mon thème"
mode = "dark"           # "dark" ou "light" : le thème de base pour ce qui manque

[colors]                # l'interface
background = "#1b1720"
foreground = "#f2e6ee"
border = "#2e2833"
caret = "#f2a7c3"
"selection.background" = "#b9a7e855"   # texte sélectionné (assez transparent pour lire dessous)
"accent.background" = "#4a3d5a"        # ligne surlignée de la palette et des menus
"tab_bar.background" = "#17141b"
"tab.active.background" = "#1b1720"
"status_bar.background" = "#17141b"
"danger.background" = "#e58aa8"        # erreurs (barre d'état, flèches d'erreurs)
"warning.background" = "#f5d6a5"       # avertissements
"base.red" = "#f2a7c3"                 # + base.green, yellow, blue, magenta, cyan,
"base.red.light" = "#ffbed3"           #   et leurs .light : les couleurs du terminal

[highlight]             # l'éditeur
"editor.background" = "#1b1720"
"editor.foreground" = "#f2e6ee"
"editor.active_line.background" = "#231e28"
"editor.line_number" = "#5e5566"
"editor.active_line_number" = "#d8cde0"

[highlight.syntax]      # la coloration
keyword = { color = "#f2a7c3" }
string = { color = "#a8dcc5" }
function = { color = "#b9a7e8" }
type = { color = "#a8d8e8" }
number = { color = "#f5d6a5" }
comment = { color = "#786c82", font_style = "italic" }
title = { color = "#f5d6a5", font_weight = 600 }
```

La liste complète des clés utilisées par Verdant est dans `crates/feather/themes/verdant.toml` (dans le dépôt de Feather) : c'est le meilleur point de départ. Couleurs en `#rrggbb` ou `#rrggbbaa`.

Pièges :
- Vérifier le contraste de `selection.background` et `accent.background` avec le fond : trop proches, la sélection et la ligne surlignée de la palette deviennent invisibles (c'est arrivé à Verdant).
- `feather --check mon-theme.toml` dit si le fichier se lit ; la barre d'état de Feather signale aussi un thème cassé.
