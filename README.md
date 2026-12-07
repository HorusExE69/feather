# Feather

Un éditeur de code rapide, minimaliste et entièrement personnalisable, pour Linux, macOS et Windows.

> **État : étapes 1 à 5 sur 6 terminées (LSP, extensions Lua, finitions : recherche, git, zen, transparence, animations) ; l'étape 6, la distribution, est en cours (installation en une commande, synchronisation de la config).** Feather contient un explorateur de fichiers, un éditeur en onglets avec coloration (C, C++, Python, Rust, shell, Makefile, Markdown, TOML) et sauvegarde automatique, un terminal, des panneaux déplaçables, le split, une palette de commandes, des réglages modifiables depuis l'interface, des presets et la reprise de session. La conception complète et la feuille de route sont dans [docs/DESIGN.md](docs/DESIGN.md).

## Installer

Linux (x86_64) et macOS, sans sudo :

```sh
curl -fsSL https://raw.githubusercontent.com/HorusExE69/feather/main/install.sh | sh
```

Windows (PowerShell, sans droits d'administrateur) :

```powershell
irm https://raw.githubusercontent.com/HorusExE69/feather/main/install.ps1 | iex
```

Le script télécharge la dernière version publiée, installe `feather` et sa commande courte `fth` (dans `~/.local/bin`, ou `%LOCALAPPDATA%\Programs\Feather` ajouté au PATH), ajoute Feather au menu des applications avec son icône (`Feather.app` dans `~/Applications` sur macOS, le menu Démarrer sur Windows), et le SKILL Claude dans `~/.claude/skills/feather`. Relancer la même commande met à jour ; un Feather ouvert garde sa version jusqu'à sa fermeture.

- Ailleurs que dans `~/.local` : `FEATHER_PREFIX=/goinfre/moi sh install.sh` (le binaire fait environ 60 Mo).
- Une version précise : `FEATHER_VERSION=v0.1.0`.
- Désinstaller : `sh install.sh --uninstall` (sur Windows : `$env:FEATHER_UNINSTALL = "1"` puis la commande d'installation). La config reste.

Si `~/.local/bin` n'est pas dans ton PATH, le script donne la ligne à ajouter à `~/.zshrc`.

## Essayer le prototype

```sh
feather mon-projet/    # un dossier, un fichier, ou rien pour le dossier courant
```

| Raccourci | Action |
|---|---|
| ``ctrl-` `` | aller dans le terminal (il s'ouvre s'il était masqué) ; s'il a déjà le focus, le masquer et revenir au code |
| `alt-t` | amener le terminal dans le dossier du fichier ouvert (seulement si le shell attend une commande : pendant vim, make ou un programme, rien n'est tapé et la barre d'état le dit) |
| `ctrl-1` | revenir au code (avec plusieurs zones de code : la zone 1) |
| `ctrl-\` | split : choisir un fichier, il s'ouvre dans une nouvelle zone à droite de la zone actuelle (déjà ouvert, il y est déplacé) |
| `ctrl-shift-\` | pareil, mais en dessous |
| `ctrl-2` `ctrl-3` `ctrl-4` | aller dans la zone de code 2, 3, 4 (de gauche à droite, puis de haut en bas) ; la zone qui suit la dernière n'existe pas encore : la recherche de fichier s'ouvre pour la créer à droite |
| `ctrl-shift-e` | aller dans la liste des fichiers ; rappuyer revient au code |
| `ctrl-b` | afficher ou masquer la liste des fichiers |
| `ctrl-shift-←` `→` `↓` | envoyer le panneau actif (terminal ou fichiers) à gauche, à droite, en bas |
| `ctrl-shift-↑` | envoyer le panneau actif au centre, en onglet à côté de l'éditeur |
| `ctrl-shift-v` | coller dans le terminal |
| `ctrl-shift-f` | chercher dans tout le projet : les lignes trouvées, fichier par fichier ; un clic ouvre le fichier sur l'occurrence sélectionnée. La casse compte seulement si la recherche a une majuscule ; le mot sélectionné est repris |
| `ctrl-k z` | mode zen : le code seul (ni liste de fichiers, ni terminal, ni barre d'état) ; rappuyer remet tout |
| `ctrl-k` + `←` `→` `↑` `↓` | aller au panneau visible de ce côté (zone de code voisine, fichiers, Git, terminal) |
| `ctrl-o` / `ctrl-k ctrl-o` | ouvrir un fichier / un dossier avec le sélecteur du système |
| `ctrl-n` | nouveau fichier |
| `ctrl-shift-g` | l'onglet Git, à côté des fichiers |
| `F2` | renommer le symbole sous le curseur dans tout le projet (serveur de langage ; un seul `ctrl-z` annule dans le fichier ouvert) |
| `shift-alt-f` | formater le fichier (Python : autopep8, ruff ou black ; un fichier avec un header 42 passe par `c_formatter_42` ; sinon le serveur de langage) |
| `ctrl-shift-v` (dans un `.md`) | l'aperçu du Markdown, à côté (aussi le bouton Aperçu en haut à droite) |
| `tab` | dans le terminal, la complétion du shell ; dans la palette (`ctrl-p`, `ctrl-shift-p`), résultat suivant (`shift-tab` : précédent) |
| `ctrl-tab` / `ctrl-shift-tab` | fichier ouvert suivant / précédent dans la zone de code actuelle (aussi `ctrl-pagedown` / `ctrl-pageup`) |
| `ctrl-w` | fermer l'onglet du fichier (enregistré avant fermeture ; dans le terminal, `ctrl-w` reste au shell) |
| `ctrl-s` | enregistrer (de toute façon, un fichier modifié s'enregistre tout seul une seconde après la dernière frappe) |
| `ctrl-q` | quitter |

Dans l'éditeur, les raccourcis d'édition de VSCode :

| Raccourci | Action |
|---|---|
| `ctrl-/` | commenter ou décommenter les lignes (`//` en C, C++, Rust ; `#` en Python, shell, Makefile, TOML) |
| `alt-↑` `alt-↓` | déplacer la ligne (ou les lignes sélectionnées) |
| `ctrl-shift-d` | dupliquer la ligne en dessous |
| `ctrl-shift-k` | supprimer la ligne |
| `ctrl-l` | sélectionner la ligne (rappuyer étend d'une ligne) |
| `ctrl-d` | sélectionner le mot, puis l'occurrence suivante (multi-curseur) |
| `shift-alt-↑` `shift-alt-↓` | ajouter un curseur au-dessus, en dessous |
| `ctrl-z` / `ctrl-shift-z` | annuler / rétablir (chaque commande ci-dessus s'annule d'un coup) |
| `(` `[` `{` `"` `'` sur une sélection | l'entoure (la sélection reste sur le texte) |

La fenêtre a une seule barre fine en haut (nom du projet et boutons de fenêtre, à la place de la barre du système) et une barre d'état en bas : branche git, langage du fichier, ligne et colonne du curseur.

Dans l'explorateur : un clic sur un dossier le déplie, un clic sur un fichier l'ouvre dans un onglet. Au clavier, `↑` `↓` pour se déplacer, `→` pour déplier, `←` pour replier ou remonter, `Entrée` pour ouvrir. Un `●` dans l'onglet signale un fichier pas encore enregistré. Pour ranger un dossier à ta façon, glisse un fichier ou un sous-dossier sur un autre du même dossier : il passe juste avant. L'ordre est retenu par dossier (dans le dossier d'état, `order.json`) ; les nouveaux fichiers viennent après, dans l'ordre habituel. Les fichiers ne bougent pas sur le disque.

**Marques git.** Dans la marge, un trait vert pour les lignes ajoutées depuis le dernier commit, bleu pour les lignes modifiées, rouge là où des lignes ont été supprimées. Mis à jour à l'ouverture, à chaque enregistrement (la sauvegarde automatique le rend presque immédiat) et après un commit ou un `git add`.

**Transparence.** `[ui] opacity` (Réglages → Apparence) : de 0.2 à 1 (opaque, par défaut). En dessous de 1, on voit à travers la fenêtre ; les menus et la palette restent opaques. La valeur s'applique à l'ouverture d'une fenêtre (une fenêtre opaque ne peut pas devenir transparente ensuite sous Linux) ; à l'écran, 0.6 donne à peu près 0.7.

**Animations.** Le curseur glisse vers sa nouvelle place (90 ms) au lieu de sauter ; un grand saut (page suivante, fin du fichier) reste instantané, et il suit le texte sans retard quand tu défiles. Les régions s'ouvrent et se ferment en glissant (180 ms) : le terminal envoyé à droite avec `ctrl-shift-→` y entre comme un tiroir pendant que le bas se referme, et pareil pour `ctrl-k z` ou le terminal affiché et masqué. À la molette, le code défile en glissant (environ 100 ms, avec un ralenti à l'arrivée) au lieu de sauter de trois lignes ; les crans rapprochés s'additionnent. Le pavé tactile ne change pas. `[ui] animations = false` (Réglages → Apparence) coupe tout, y compris les transitions des menus de gpui-kit.

**Split.** Chaque zone de code a ses onglets ; un fichier ouvert (`ctrl-p`, l'explorateur) va dans la zone où tu travailles. Fermer le dernier fichier d'une zone la ferme. Le trait entre deux zones se tire à la souris, et un onglet se glisse vers une autre zone ou vers le bord d'une zone pour en créer une. Un même fichier n'est affiché que dans une zone à la fois.

Clique dans le terminal ou la liste de fichiers pour lui donner le focus, puis utilise `ctrl-shift` et une flèche. Dans l'éditeur, `ctrl-shift-flèche` garde son rôle habituel : sélectionner mot par mot. Le glisser à la souris marche quand deux panneaux partagent la même zone : gpui-kit refuse de vider une zone en glissant son dernier panneau.

## Nouveautés de décembre 2026

**Accueil.** Sans fichier (lancé sans argument, ou après avoir tout fermé), l'onglet Accueil propose d'ouvrir un fichier, un dossier ou un projet récent ; taper directement commence un nouveau fichier.

**PDF et Markdown.** Un `.pdf` s'ouvre dans une visionneuse : zoom `−` `+`, texte sélectionnable à la souris, `ctrl-a` puis `ctrl-c` (ou le bouton Copier) pour le copier. Dans un fichier Markdown, le bouton Aperçu ou `ctrl-shift-v` ouvre le rendu à côté, qui suit la frappe ; son texte se sélectionne à la souris et se copie avec `ctrl-c` ; les images sont cherchées à côté du fichier.

**Git.** Dans la liste des fichiers, comme VSCode : `M` (modifié, pas commité, jaune), `U` (nouveau, pas ajouté, vert), `A` (ajouté, pas commité, vert), `↑` (commité, pas poussé, bleu), et un point sur les dossiers qui en contiennent. L'onglet Git (`ctrl-shift-g`) montre la branche et son avance ou son retard, les fichiers indexés et modifiés (`+` / `−` pour les ajouter ou les retirer, un clic ouvre le fichier), un message et Commit (ce qui est indexé, ou tout s'il n'y a rien d'indexé), Pull et Push. Git n'attend jamais de mot de passe : un push qui en demande un le dit dans la barre d'état.

**Snippets.** Un préfixe puis `Tab` déplie un modèle (`main`, `if`, `while`, `guard`, `make42`…), et `Tab` passe d'un champ au suivant. Ils sont aussi dans le menu d'autocomplétion (« snippet · … »). Les tiens vont dans `snippets/<langage>.toml` du dossier de config ; palette → « Créer un snippet (depuis la sélection)… » en ajoute un dont la sélection est le contenu.

**Renommer, formater.** `F2` sur un nom demande le nouveau, puis le serveur de langage (clangd en C) le change partout : dans les fichiers ouverts (un `ctrl-z` annule) et sur le disque pour les autres. `shift-alt-f` formate le fichier avec le serveur. Le Python passe par autopep8 (PEP 8, ce que vérifie flake8), ruff ou black : le premier installé, ou celui choisi dans Paramètres → Éditeur → Formateur Python (`[editor] python_formatter`) ; leur configuration (`setup.cfg`, `pyproject.toml`) est lue depuis le dossier du fichier. Le style de clangd casse la norme : un fichier qui a un header 42 passe par `c_formatter_42` (`pip install --user c-formatter-42`), et sans lui, n'est pas touché.

**Retirer du workspace.** Ce que `--add` a ajouté à la liste des fichiers en sort par la croix au survol, `Suppr` quand il est sélectionné, ou palette → « Retirer du workspace… ». Rien n'est supprimé du disque, et le projet lui-même reste.

**Lire le code.** Au-dessus du code, une barre montre le fichier puis la classe et la fonction où est le curseur (Python, C) ; un clic y va (`[editor] breadcrumbs`). Un nom sélectionné en entier éclaire ses autres apparitions dans le fichier. La sélection a des coins arrondis (`[editor] rounded_selection`). En Python, `self` et `cls`, les attributs après un point, les classes héritées et les types entre guillemets (`"Maze"`) ont leur couleur partout. `Backspace` dans une indentation d'espaces revient d'un cran entier.

**Espaces visibles.** `[editor] whitespace` (Réglages → Éditeur) : `selection` (défaut : un point par espace et `⇥` par tabulation, dans la sélection), `always` ou `never`.

**Couleurs.** Le `f` de `f"…"` en Python, les `%d`, `%s`, `\n`… des chaînes C ont leur propre couleur.

**Langue.** Réglages → Apparence → Langue : français, anglais, ou celle du système (`[ui] language`).

**Créateur de thème.** Palette → « Créer un thème » : une couleur par élément avec sa palette, le mode sombre ou clair, la fluidité, l'opacité ; enregistré dans `themes/`.

## Autocomplétion et erreurs (LSP)

Feather parle aux serveurs de langage : erreurs soulignées en direct, autocomplétion (elle s'ouvre en tapant, ou avec `ctrl-espace` ; `Tab` prend la proposition et `Entrée` va à la ligne, réglable dans `[editor] accept_completion`, et la touche se change dans Réglages → Raccourcis), survol d'un nom pour sa documentation, aller à la définition (`F12` ou `ctrl-clic`, y compris dans un autre fichier). Un serveur par langage et par projet, lancé au premier fichier de son langage :

| Langage | Serveur |
|---|---|
| C / C++ | `clangd` |
| Python | `basedpyright-langserver` |
| Shell | `bash-language-server` |

**Les serveurs s'installent tout seuls, sans sudo**, au premier fichier de leur langage : la barre d'état affiche « Installation de clangd… », puis le fichier en cours reçoit son serveur sans rien rouvrir. Ils vont dans `~/.local/share/feather/servers/` (clangd : 120 Mo téléchargés depuis ses versions GitHub, 225 Mo installés ; basedpyright : par pip, dans un environnement Python à lui, avec son propre Node ; bash-language-server : par npm, il faut Node 18 ou plus, or les postes 42 ont Node 12). Réglages → Serveurs de langage les installe, met à jour ou supprime, et `[lsp] auto_install` choisit : `"always"` (par défaut), `"ask"` (seulement quand tu le demandes : palette → « Installer un serveur de langage ») ou `"never"`. Un serveur déjà présent sur le système (dans le `PATH`) sert aussi. Depuis le terminal : `feather --install clangd` (ou `basedpyright`, `bash-language-server`, `autotyping`). Feather télécharge avec le `curl` du système et décompresse avec `unzip` (`tar` sous Windows). Pour clangd, sans `compile_commands.json`, Feather ajoute `-Wall -Wextra` et les dossiers `include/`, `includes/`, `inc/` du projet (aussi un niveau plus bas, comme `libft/includes`) ; il n'écrit pas d'index dans le projet et n'ajoute jamais d'`#include` tout seul. La sortie d'erreur de chaque serveur va dans `~/.local/state/feather/logs/`.

**Erreurs hors de l'écran.** Une flèche ▲ en haut de l'éditeur pour chaque erreur (rouge) ou avertissement (jaune) au-dessus de ce qui est affiché, ▼ en bas pour ceux en dessous ; plus elle est à droite, plus l'erreur est loin. Survol : la ligne ; en tenant `alt` : le message ; clic : on y va. `F8` / `shift-F8` vont à l'erreur suivante / précédente. Pour les masquer : palette → « Afficher ou masquer les flèches d'erreurs », Réglages → Éditeur, ou `[editor] error_arrows = false`.

Python : basedpyright est réglé au niveau « standard » (celui de pyright, proche de mypy) et non à son niveau le plus pointilleux, qui signalait par exemple le résultat inutilisé d'un `f.write(...)`. Un `pyrightconfig.json` ou une section `[tool.basedpyright]` du projet passe avant.

## Extensions (Lua)

Les extensions ont leur onglet, **Extensions** (`ctrl-shift-x`, ou la palette) : chacune avec sa description et un bouton pour la couper (`[extensions] disabled` dans `settings.toml`) ; un clic ouvre sa page, avec son guide, ses réglages (modifiables là, gardés sous `[extensions.options.<nom>]`), ses commandes et leurs touches, et son erreur éventuelle.

Fournies avec Feather :

| Extension | Ce qu'elle fait |
|---|---|
| `header42` | `ctrl-alt-h` ajoute le header 42 (ou le remet à jour) en C, C++, Python, shell et Makefile ; « Updated » se met à jour quand tu enregistres un fichier modifié. Login : `$USER`, mail : `$MAIL` (sinon `login@student.42.fr`). |
| `norminette` | Dans un `.c` ou un `.h` qui a un header 42, la norme vérifiée à l'ouverture et à chaque enregistrement, ses erreurs soulignées. Palette : « Norminette : vérifier le fichier » (sur n'importe quel fichier). Ne fait rien si norminette n'est pas installée. |
| `lines42` | Dans un fichier qui a un header 42, les fonctions de plus de 25 lignes signalées à leur nom. Palette : « Lignes par fonction » donne le compte de chacune. |
| `pytypes` | Python : palette, « typer » → « Python : typer le fichier » ajoute les annotations qui ne peuvent pas être fausses (`-> None`, les retours simples, `verbose: bool = False`…), « Python : typer plus » devine aussi d'après les noms et annote les variables dont la valeur ne laisse pas de doute (`coucou: str = "coucou"`, `tabbb: list[int] = [1, 4, 2]`) ; `ctrl-z` annule. « Python : typer à chaque enregistrement » le fait comme un formateur (coupé par défaut ; activé jusqu'à la fermeture). S'appuie sur autotyping : `feather --install autotyping` (3 Mo, 30 Mo installé). |
| `cascade` | Coupée au départ. Chaque caractère tapé apparaît en petit au-dessus du curseur et monte en s'effaçant : en tapant vite, une cascade. Réglages sur sa page : taille (`size`), couleur (`color`, `"#rrggbb"` ou une couleur du thème), temps avant de disparaître (`seconds`), hauteur de la montée (`rise`). |
| `verdant` | Le thème Verdant. |

Seuls les fichiers qui ont un header 42 sont vérifiés tout seuls : un projet C qui n'est pas de 42 n'est pas couvert d'erreurs de norme.

Une extension est un fichier Lua dans le dossier `extensions/` de la config : `extensions/nom.lua`, ou `extensions/nom/init.lua` (avec ses thèmes dans `extensions/nom/themes/*.toml`). Elle est rechargée dès que tu l'enregistres. L'onglet Extensions la montre. Le thème Verdant est la première extension fournie : coupée, il disparaît de la liste des thèmes.

```lua
feather.extension { description = "Tamponne le langage du fichier" }

-- Une commande : dans la palette (ctrl-shift-p), et sur une touche.
feather.command {
  id = "tampon.inserer", title = "Tampon : insérer", key = "ctrl-alt-j",
  run = function(ctx)
    ctx:insert("/* " .. ctx.language .. " */")
  end,
}

-- Un événement : "save" (après chaque enregistrement) ou "open".
feather.on("save", function(ctx)
  ctx:run { "wc", "-l", ctx.path, done = function(ctx, r)
    ctx:notify("lignes : " .. r.stdout)
  end }
end)
```

Une commande reçoit `ctx` : `ctx.path`, `ctx.language`, `ctx.text`, `ctx.line`, `ctx.column` (à partir de 1), et elle demande des choses à Feather, faites quand elle a fini : `ctx:set_text(s)` (remplace tout le texte, `ctrl-z` l'annule), `ctx:insert(s)` (au curseur), `ctx:notify(s)` (barre d'état), `ctx:open(chemin, ligne)`, `ctx:float { text = …, size = …, color = …, seconds = …, rise = … }` (un petit texte qui monte au-dessus du curseur), `ctx:run { "programme", "arg", cwd = …, done = function(ctx, r) … end }` (lancé en arrière-plan ; `r.code`, `r.stdout`, `r.stderr`), `ctx:diagnostics("source", { { line = 3, column = 5, end_column = 9, message = "…", severity = "error" }, … })` (soulignés avec les erreurs du serveur de langage ; une nouvelle liste de la même source remplace l'ancienne). Les extensions fournies (`crates/feather/extensions/*.lua`) sont de bons exemples. `feather.on("type", f)` tourne à chaque caractère tapé (`ctx.typed`), et `local opt = feather.options { size = 11 }` déclare des réglages modifiables sur la page de l'extension. `feather.extension { description = "…", guide = [[…]] }` donne le texte de sa page (paragraphes séparés par une ligne vide, `- ` pour une puce).

`feather --check extensions/nom.lua` (ou le dossier, ou un thème `.toml`) vérifie sans ouvrir l'éditeur et dit ce que l'extension déclare, ou son erreur. `feather --dump-api > feather-api.lua` écrit les définitions de l'API pour lua-language-server (autocomplétion en écrivant une extension).

**Le SKILL `feather`** (`.claude/skills/feather/`) apprend à un assistant comme Claude à écrire des extensions et des thèmes pour Feather : la démarche, l'API, le format des thèmes, les actions et raccourcis, et des exemples vérifiés par les tests. `feather.find("autotyping")` donne le chemin d'un programme installé par Feather ou présent dans le `PATH` (ou `nil`). `feather.api` vaut 1, la version de cette API. Une erreur dans une extension s'affiche dans la barre d'état et dans Réglages → Extensions, sans rien casser d'autre ; une fonction qui tourne plus de 2 secondes est arrêtée. Les raccourcis de `keymap.toml` passent avant ceux des extensions.

## Personnaliser

Au premier lancement, Feather crée deux fichiers commentés dans son dossier de config (`~/.config/feather` sous Linux, `~/Library/Application Support/feather` sous macOS, `%APPDATA%\feather` sous Windows). Ils sont rechargés dès que tu les enregistres, Feather ouvert. Une faute (clé inconnue, action inexistante) s'affiche en rouge dans la barre d'état, avec sa ligne, et la dernière config valide reste en place. La palette (`ctrl-shift-p`) les ouvre directement : « Ouvrir les réglages », « Ouvrir les raccourcis ».

La page **Réglages** (`ctrl-,`) permet de tout changer sans ouvrir ces fichiers : thème, tailles, zoom, polices, sauvegarde automatique, indentation par langage, et chaque raccourci (« Modifier », puis la touche voulue ; « Défaut » pour revenir en arrière). Elle écrit dans les fichiers en gardant leurs commentaires.

`ctrl-=` / `ctrl--` / `ctrl-0` zooment, dézooment et remettent le zoom à zéro. Seul le code zoome (pas l'explorateur, les onglets ni le terminal), et le zoom est gardé d'un lancement à l'autre.

- **`settings.toml`** : thème (`dark`, `light` ou `system`), police et taille de l'éditeur et du terminal, taille du texte de l'interface, délai de sauvegarde automatique (`0` la désactive), indentation par langage (`python = { spaces = 4 }`, `c = { tabs = 4 }`, `default = …` pour les autres).
- **`keymap.toml`** : tes raccourcis, par section (`[global]`, `[editor]`, `[terminal]`, `[explorer]`), au format `"touches" = "action"`. `mod` vaut Cmd sur macOS et Ctrl ailleurs ; une action vide (`""`) désactive le raccourci par défaut. Le fichier créé liste en commentaire tous les raccourcis actuels avec le nom de leur action.

**Une seule fenêtre par dossier.** Si Feather tourne déjà, `feather mon-projet/` (ou `feather .`) ne lance pas un second Feather : la fenêtre de ce dossier passe au premier plan, ou une nouvelle fenêtre s'ouvre dans le Feather déjà lancé (avec la session du dossier). `feather fichier.c` l'ouvre dans la fenêtre du projet qui le contient. La commande rend la main tout de suite. Un nouvel exécutable (une nouvelle version copiée par-dessus) ne passe pas la main à un Feather plus ancien encore ouvert : il démarre à part et le dit dans le terminal ; ferme l'ancien pour que les lancements suivants le rejoignent. Pour une fenêtre de plus quoi qu'il arrive : `feather -n mon-projet/` (ou `--new-window`) ; si le dossier est déjà ouvert, cette deuxième fenêtre part vide et n'enregistre pas de session, pour ne pas écraser celle de la première. `feather -a autre-dossier/` (ou `--add`) l'ajoute à la dernière fenêtre utilisée : la liste de fichiers montre alors chaque dossier en haut, et `ctrl-p` cherche dans tous ; la session s'en souvient. Ouvrir un fichier seul (`feather ~/Téléchargements/test.c`) ne liste que ce fichier, pas tout son dossier. Un Feather lancé avec un autre preset (ou une autre config) est indépendant. Sous Windows, chaque lancement ouvre encore son propre Feather.

**Reprise de session.** Rouvrir un dossier (`feather mon-projet/`, ou `feather` dedans) remet tout comme à la fermeture : les fichiers ouverts, les zones du split et leurs tailles, l'onglet affiché dans chaque zone, la ligne du curseur, le fichier qui avait le focus, la place et la taille du terminal et de la liste de fichiers, la taille de la fenêtre (ou son plein écran). Un fichier supprimé entre-temps est simplement oublié. La session s'enregistre toute seule pendant que tu travailles, dans `~/.local/state/feather/sessions/` sous Linux (le dossier de données local ailleurs) : ce n'est pas un réglage, donc pas dans le dossier de config. Ouvrir un fichier seul (`feather main.c`) n'utilise ni ne touche la session de son dossier.

**Presets.** Un preset est un jeu de réglages nommé, que tu choisis au lancement : `feather --speed mon-projet/`. Crée-le depuis la palette (`ctrl-shift-p` → « Créer un preset », puis son nom) : Feather écrit `presets/speed.toml` dans le dossier de config et l'ouvre. Il a le format de `settings.toml`, mais tu n'y mets que ce qui change (par exemple `theme = "light"` et `[tabs] mode = "compact"`) : le reste vient de `settings.toml`. Chaque fichier de `presets/` devient une option, sans rien d'autre à faire ; `feather --help` les liste. Avec un preset actif, la barre d'état l'affiche, et les réglages changés depuis l'interface (et le zoom) s'enregistrent dans le preset. « Ouvrir un preset » le rouvre. Un nom de preset s'écrit en minuscules, chiffres, `-` ou `_`. Les raccourcis ne dépendent pas du preset.

**Onglets.** `[tabs] mode` (ou Réglages → Éditeur → Onglets) : `"normal"`, un onglet par fichier ; `"preview"`, comme VSCode, un clic simple dans l'explorateur ouvre un aperçu (titre en italique) remplacé par le suivant, jusqu'à ce que tu modifies le fichier, que tu double-cliques dessus ou que tu l'ouvres avec `Entrée` ; `"collapsed"`, pas de barre d'onglets au-dessus du code, mais une fine bande sur le côté qui s'ouvre au survol (clic pour aller au fichier, `×` pour le fermer) et s'affiche un instant quand tu changes de fichier avec `ctrl-tab` ; `"compact"`, la barre d'onglets reste en haut mais seul l'onglet actif montre son nom : les autres sont de fines barres verticales, et passer la souris sur l'une affiche son nom par-dessus (les barres ne bougent pas, donc glisser la souris de gauche à droite les lit toutes), un clic ouvre le fichier.

**Thèmes.** `theme` vaut `"dark"`, `"light"`, `"system"` ou le nom d'un thème. **Verdant** est fourni (palette sakura, menthe, lavande sur fond prune). Tes thèmes vont dans le dossier `themes/` de la config, au format TOML ; ils sont rechargés dès que tu les enregistres. Au premier lancement, `themes/verdant.toml` y est copié pour servir d'exemple : copie-le, change `name` et les couleurs. Chaque clé est facultative, une couleur absente garde celle du thème sombre ou clair par défaut. Le terminal prend ses couleurs dans le thème.

`FEATHER_CONFIG_DIR=/un/dossier feather` utilise un autre dossier de config.

### Synchroniser la config entre tes machines

Crée un dépôt git **privé et vide** (sur GitHub par exemple), puis dans `settings.toml` :

```toml
[sync]
repo = "git@github.com:toi/feather-config.git"
```

Feather y envoie le dossier de config (réglages, raccourcis, presets, thèmes, extensions) 30 secondes après chaque modification, le récupère au lancement et toutes les 5 minutes ; la palette a aussi « Synchroniser la config maintenant ». Les serveurs de langage, les sessions et la disposition des panneaux restent propres à chaque machine. Sur une deuxième machine, la config du dépôt remplace la sienne (l'ancienne est gardée dans le dossier d'état, `config-backup-…`, et une notification le dit).

Feather utilise `git` et ta clé SSH (ou le gestionnaire d'identifiants de git), sans jamais rien demander : si git aurait besoin d'un mot de passe, la synchronisation échoue et la barre d'état le dit. Si deux machines ont modifié la même ligne, rien n'est écrasé : la barre d'état signale le conflit, à régler à la main dans le dossier de config (c'est un dépôt git ordinaire).

## Mesurer les performances

```sh
python3 tools/gen-bench-file.py /tmp/big.c 100000   # un fichier C de 100 000 lignes
python3 tools/bench.py ./target/release/feather /tmp/big.c
```

`feather --bench FICHIER` ouvre le fichier, le fait défiler, simule de la frappe, puis affiche chaque mesure à côté de son objectif. `tools/bench.py` le lance 5 fois et garde la médiane. Une fenêtre s'ouvre et se ferme toute seule : n'y touche pas pendant la mesure.

## Compiler Feather

Il faut un Rust récent ([rustup](https://rustup.rs)).

```sh
cargo run
```

Sous Linux, il faut aussi les bibliothèques de développement X11, Vulkan et fontconfig. La liste exacte est dans [.github/workflows/build.yml](.github/workflows/build.yml).

### Sur un poste 42 (sans sudo)

```sh
sh tools/setup-42.sh     # une fois par poste : Rust et en-têtes X11 dans /goinfre
. tools/env-42.sh        # dans chaque nouveau terminal
cargo run
```

`/goinfre` ne sert que de cache de compilation. Le Feather installé n'en dépendra pas.

## Licence

[MIT](LICENSE)
