# L'API Lua de Feather (version 1)

`feather.api` vaut `1`. Une extension tourne dans sa propre Lua 5.4, avec la bibliothèque standard (`string`, `table`, `io`, `os`…).

## `feather`

| Fonction | Rôle |
|---|---|
| `feather.extension { description = "…", guide = [[…]] }` | La description (une ligne) et le guide (onglet Extensions). |
| `feather.command { id = "nom.action", title = "Titre", key = "ctrl-alt-j", run = function(ctx) … end }` | Une commande : dans la palette (`ctrl-shift-p`) sous `title`, et sur `key` si elle en a une. `id` est unique, préfixé par le nom de l'extension. |
| `feather.on("save", function(ctx) … end)` | Après chaque enregistrement d'un fichier (manuel ou automatique). |
| `feather.on("open", function(ctx) … end)` | À l'ouverture d'un fichier (pas d'un « sans titre »). |
| `feather.on("type", function(ctx) … end)` | À chaque caractère tapé au clavier (sans ctrl ni alt). `ctx.typed` est ce qui vient d'être tapé ; `ctx.text` est vide, pour rester rapide. La fonction doit être courte : elle tourne à chaque touche. |
| `local opt = feather.options { size = 11, color = "primary" }` | Des réglages avec leur valeur par défaut (nombre, texte ou booléen). Renvoie leurs valeurs : celles de `settings.toml` (`[extensions.options.<nom>]`, modifiables sur la page de l'extension, `ctrl-shift-x`) quand elles sont du bon type, sinon les défauts. L'extension est rechargée quand elles changent. |
| `feather.find("autotyping")` | Le chemin d'un programme installé par Feather (`feather --install nom`) ou présent dans le `PATH`, sinon `nil`. |

## Le contexte `ctx`

| Champ | Contenu |
|---|---|
| `ctx.path` | Le chemin du fichier, ou `nil`. |
| `ctx.language` | `"c"`, `"cpp"`, `"python"`, `"rust"`, `"bash"`, `"make"`, `"markdown"`, `"toml"`, `"text"`. |
| `ctx.text` | Tout le texte, tel qu'il est dans l'éditeur (enregistré ou non). |
| `ctx.line`, `ctx.column` | Le curseur, à partir de 1. |
| `ctx.typed` | Avec `"type"` : le texte qui vient d'être tapé (`""` sinon). |

| Méthode | Effet (appliqué quand la fonction a fini) |
|---|---|
| `ctx:set_text(s)` | Remplace tout le texte, en une étape d'annulation (`ctrl-z`). Rien si `s` est identique. |
| `ctx:insert(s)` | Tape `s` au curseur (sur la sélection). |
| `ctx:notify(s)` | Un message dans la barre d'état (4 secondes). |
| `ctx:open(chemin, ligne)` | Ouvre un fichier, à une ligne si donnée. |
| `ctx:float { text = "a", size = 11, color = "primary", seconds = 1, rise = 40 }` | Un petit texte juste au-dessus du curseur, qui monte de `rise` pixels en s'effaçant et disparaît après `seconds`. `color` : `"#rrggbb"`, `"#rrggbbaa"`, ou une couleur du thème (`"primary"`, `"foreground"`, `"muted"`, `"keyword"`, `"string"`, `"function"`, `"type"`…). Voir l'extension `cascade`. |
| `ctx:run { "programme", "arg1", "arg2", cwd = "dossier", done = function(ctx, r) … end }` | Lance un programme en arrière-plan. `done` reçoit un contexte neuf (le même fichier, son texte actuel) et `r.code` (-1 s'il n'a pas pu démarrer), `r.stdout`, `r.stderr`. |
| `ctx:diagnostics("source", { { line = 3, column = 5, end_column = 9, message = "…", severity = "error" } })` | Les problèmes du fichier pour cette source (ils remplacent les précédents de la même source), soulignés avec ceux du serveur de langage ; ils alimentent aussi les flèches d'erreurs et `F8`. `column` vaut 1 par défaut ; sans `end_column`, jusqu'au bout de la ligne ; `severity` : `"error"`, `"warning"` (par défaut), `"info"`, `"hint"`. Une liste vide efface. |

## Modèles

Programme externe dont on souligne la sortie (comme norminette) :

```lua
feather.on("save", function(ctx)
  if not (ctx.path and ctx.path:match("%.c$")) then return end
  ctx:run { "gcc", "-fsyntax-only", "-Wall", "-Wextra", ctx.path, done = function(ctx, r)
    local problems = {}
    for line, col, kind, msg in r.stderr:gmatch(":(%d+):(%d+): (%a+): ([^\n]+)") do
      problems[#problems + 1] = { line = tonumber(line), column = tonumber(col), message = msg,
        severity = kind == "error" and "error" or "warning" }
    end
    ctx:diagnostics("gcc", problems)
  end }
end)
```

Modifier le texte à l'enregistrement sans boucle (la modification déclenche un nouvel enregistrement) : retenir le dernier texte traité et ne rien faire s'il n'a pas changé.

```lua
local done_for = {}
feather.on("save", function(ctx)
  if not ctx.path or done_for[ctx.path] == ctx.text then return end
  local fixed = ctx.text:gsub("[ \t]+\n", "\n")   -- espaces en fin de ligne
  done_for[ctx.path] = fixed
  ctx:set_text(fixed)
end)
```

Travailler sur le texte non enregistré avec un outil qui veut un fichier : l'écrire dans `os.tmpname()`, lancer l'outil dessus, relire dans `done`, et abandonner si `ctx.text` a changé entre-temps (voir `pytypes.lua` dans le dépôt).
