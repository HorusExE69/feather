# Feather : décisions de conception

Ce document fixe ce qui a été décidé avant d'écrire le code (session de cadrage du 30 novembre 2026). Toute nouvelle décision importante s'ajoute ici.

## Objectif

Un éditeur de code pour l'usage quotidien, dans l'esprit de VSCode, avec deux priorités :

1. **La vitesse.** Les objectifs chiffrés sont plus bas.
2. **La personnalisation complète.** Disposition, raccourcis, thèmes et tailles se règlent tous.

Avoir plus de fonctionnalités que VSCode n'est pas un objectif.

## Technique

| Sujet | Décision |
|---|---|
| Langage et interface | Rust natif avec [gpui](https://www.gpui.rs/), via [gpui-kit](https://crates.io/crates/gpui-kit), en version figée (`=0.11.0`) et mise à jour seulement quand on le décide |
| Panneaux | Le dock de gpui-kit : panneaux redimensionnables, déplaçables sur n'importe quel bord, découpages imbriqués, disposition enregistrée |
| Éditeur | L'éditeur de gpui-kit : coloration Tree-sitter, buffer en rope, LSP |
| Terminal | `alacritty_terminal`, dessiné par Feather |
| Extensions | Lua via `mlua`, rechargées à chaud |
| Plateformes | Linux, macOS (arm64 et Intel) et Windows, y compris tous les postes de 42 |
| Distribution | Binaires compilés par GitHub Actions. Personne ne compile pour utiliser Feather |

## Personnalisation

Le TOML porte les données, le Lua porte le comportement. Tous les fichiers sont rechargés dès qu'on les enregistre et vérifiés, avec des messages d'erreur clairs.

| Fichier | Rôle |
|---|---|
| `settings.toml` | Police, tailles, animations, transparence, sauvegarde automatique… |
| `keymap.toml` | Raccourcis. `mod` vaut Cmd sur macOS et Ctrl ailleurs |
| `themes/*.toml` | Thèmes (couleurs de l'interface et de la syntaxe, opacité, image de fond) |
| `languages.toml` | Associe chaque langage à son serveur LSP |
| `extensions/*.lua` | Extensions |

- **Disposition :** elle s'enregistre automatiquement sur chaque machine, ce n'est pas un réglage.
- **Synchronisation :** un repo git privé, configuré dans `[sync] repo = "…"`. Feather récupère la config au lancement et envoie les changements 30 secondes après une modification. Les serveurs LSP et la disposition restent propres à chaque machine.
- **Raccourcis par défaut :** ceux de VSCode, plus ceux qui déplacent les panneaux :
  - `ctrl-shift-flèche` (quand le terminal ou la liste de fichiers a le focus) : envoyer le panneau sur un bord (flèche du haut : au centre). Dans l'éditeur, la même combinaison sélectionne mot par mot. Pas `ctrl-alt-flèche` comme prévu au départ : GNOME s'en sert pour changer d'espace de travail. Et `ctrl-k` puis une flèche, essayé ensuite, était trop loin sous les doigts
  - `mod-k` puis `mod-flèche` : passer le focus au panneau voisin
  - ``mod-` `` : aller dans le terminal, ou le masquer s'il a déjà le focus ; `mod-1` : revenir au code ; `mod-shift-e` : aller dans la liste des fichiers
  - `mod-k z` : mode zen (accepte aussi `mod-k mod-z`, pour qui garde `mod` enfoncé)
- **Priorité :** une extension Lua peut déclarer des raccourcis, mais `keymap.toml` a toujours le dernier mot.

## Langages (LSP)

| Langage | Serveur |
|---|---|
| C / C++ | clangd |
| Python | basedpyright |
| Shell | bash-language-server + shellcheck |
| Lua (pour écrire les extensions) | lua-language-server, avec les définitions de l'API `feather.*` |
| HTML / CSS (optionnel) | vscode-langservers-extracted |

Les serveurs **s'installent automatiquement, sans sudo**, au premier fichier ouvert dans un langage donné. Ils vont dans le dossier de données de Feather. Les serveurs écrits en Node utilisent un Node privé, propre à Feather.

Un panneau « Serveurs de langage » permet d'installer, mettre à jour ou supprimer un serveur. Avec `lsp.auto_install = "ask"`, Feather demande avant chaque téléchargement.

Chaque serveur installable est décrit par une recette `github`, `npm` ou `pip`. Ajouter un serveur demande quelques lignes, pas de Rust.

**Client LSP (étape 3, fait le 1er décembre 2026) :** `src/lsp/`. `rpc.rs` : JSON-RPC sur l'entrée et la sortie standard du serveur (en-tête `Content-Length`), un fil qui lit, les réponses rendues aux requêtes en attente (futures), les notifications vers un canal, et une réponse immédiate aux requêtes du serveur (`workspace/configuration` : vide, progression et capacités acceptées). `servers.rs` : la table des serveurs (programme, arguments, langages, caractères déclencheurs) et leur recherche (`FEATHER_SERVERS_DIR` ou `<données locales>/feather/servers/bin`, puis le `PATH`). `mod.rs` : une entité gpui par serveur et par projet ; poignée de main avec `positionEncodings: ["utf-32", "utf-16"]` (l'éditeur de gpui-kit compte les colonnes en caractères ; conversion depuis l'UTF-16 sinon) ; chaque fichier ouvert est un document (`didOpen`, texte entier renvoyé 150 ms après la dernière frappe, `didClose` quand l'onglet se ferme) ; `publishDiagnostics` remplit l'ensemble de diagnostics de l'éditeur, que gpui-kit souligne ; les fournisseurs d'autocomplétion, de survol et de définition de gpui-kit posent la question au serveur, en lui envoyant d'abord le texte s'il n'est pas celui qu'il a (comparé au dernier envoyé, pas suivi par un drapeau : l'éditeur demande les complétions pendant la frappe, avant que son événement de modification nous parvienne ; avec un drapeau, clangd recevait une position absente de sa copie et ne répondait rien, bug vu par l'utilisateur le 1er décembre 2026). Pendant la frappe d'un nom, gpui-kit envoie le mot comme « caractère déclencheur » ; les serveurs n'acceptent là que leurs propres déclencheurs, donc un nom devient une demande ordinaire (`Invoked`). clangd est lancé avec `--header-insertion-decorators=false` : sinon ses libellés commencent par une espace ou un point. Aller à la définition dans un autre fichier passe par `show_document`, qui l'ouvre dans Feather à la bonne ligne. clangd : `--background-index=false` (pas de `.cache/clangd` dans le projet, qui pourrait finir dans un dépôt) et `--header-insertion=never` ; sans `compile_commands.json`, `fallbackFlags` = `-Wall -Wextra` et les dossiers d'en-têtes du projet. Le processus du serveur est tué avec Feather. Testé avec un faux clangd en Python (un vrai processus) : soulignement, renvoi après correction, autocomplétion.

**Installation des serveurs (faite le 1er décembre 2026) :** `src/lsp/install.rs`. Trois recettes : `GitHub` (dernière version d'un dépôt, l'archive `<préfixe><os>-….zip`, décompressée, le programme cherché dedans de préférence dans un `bin/` ; les anciennes versions supprimées), `Pip` (un environnement virtuel par serveur, `pip install --upgrade`), `Npm` (`npm install --prefix`, refusé avec un message clair si Node a moins de 18 : les postes 42 ont Node 12). Téléchargement par le `curl` du système, décompression par `unzip` (`tar` sous Windows) : pas de pile HTTP ni TLS dans Feather. Chaque serveur installé a un `feather.toml` (programme, version) dans `<données locales>/feather/servers/<nom>/` ; la recherche d'un serveur le lit d'abord, puis `servers/bin/`, puis le `PATH`. Au premier fichier sans serveur, avec `[lsp] auto_install = "always"`, l'installation part en tâche de fond ; les fichiers ouverts entre-temps attendent dans une liste et reçoivent le serveur à la fin. La barre d'état suit l'installation (en rouge si elle échoue, avec la dernière ligne d'erreur de l'outil). Réglages → Serveurs de langage : état de chaque serveur, Installer / Mettre à jour / Supprimer (la copie de Feather seulement). Mesuré avec clangd 23.1.0 sur un poste 42 : 118 Mo téléchargés, 225 Mo installés, 5 secondes ; `#include "ft.h"` résolu par le `-I…/includes` ajouté. Les tests n'installent jamais rien et ne regardent jamais le `PATH` : seulement le dossier de faux serveurs qu'ils fournissent.

**Moteur d'extensions (étape 4, fait le 2 décembre 2026) :** `src/extensions.rs`, Lua 5.4 par `mlua` (compilé avec Feather). Une Lua par extension ; extensions fournies dans le binaire (`BUILT_IN` : nom, source, thèmes) et celles du dossier `extensions/` de la config (`nom.lua` ou `nom/init.lua` + `nom/themes/*.toml`), qui remplacent une fournie du même nom. API v1 : `feather.api`, `feather.extension{description}`, `feather.command{id, title, key, run}`, `feather.on("save"|"open", f)`. Une commande ou un crochet reçoit un contexte (chemin, langage, texte, ligne, colonne) dont les méthodes **notent** des actions (`set_text`, `insert`, `notify`, `open`, `run`) que Feather applique après le retour de la fonction : pas d'accès à l'éditeur depuis Lua pendant qu'il est occupé, et `run` lance le programme en tâche de fond puis appelle `done` avec un nouveau contexte (norminette ne fige pas l'interface). Garde-fou : un crochet d'instructions arrête une fonction au-delà de 2 s. Les touches des commandes entrent dans le clavier entre celles de base et `keymap.toml` (qui gagne). Les thèmes des extensions activées remplacent les thèmes intégrés ; Verdant est une extension fournie (onglet Réglages → Extensions, `[extensions] disabled`), et la copie intacte que les versions précédentes mettaient dans `themes/` est supprimée au lancement (une copie modifiée reste, c'est un thème de l'utilisateur). Rechargement : le dossier `extensions/` est surveillé sur deux niveaux (`TreeWatch`), et changer `disabled` recharge aussi.

**Extensions 42 (faites le 2 décembre 2026) :** fournies dans le binaire, écrites en Lua avec l'API publique (`crates/feather/extensions/`) : `header42` (le stdheader de vim à l'identique : 80 colonnes, marge 5, l'art 42 ; `ctrl-alt-h`, pas `ctrl-alt-l` qui verrouille l'écran sous GNOME ; « Updated » mis à jour à l'enregistrement seulement si le texte hors de cette ligne a changé depuis la dernière fois, sinon la mise à jour relancerait la sauvegarde automatique sans fin), `norminette` (sortie lue sans ses codes couleur, colonnes converties : norminette compte une tabulation jusqu'au multiple de 4 suivant), `lines42` (fonctions repérées au style 42 : `{` et `}` en début de ligne). Les vérifications automatiques ne visent que les fichiers qui ont un header 42 (l'art `#+#    #+#`), pour ne pas couvrir d'erreurs un projet C qui n'est pas de 42 ; les commandes marchent partout. API : `ctx:diagnostics(source, liste)` ; les problèmes des extensions sont rangés par fichier et par source et affichés avec ceux du serveur de langage (chacun garde les siens, l'ensemble est recomposé quand l'un change).

**Onglet Extensions et typage Python (faits le 2 décembre 2026) :** les extensions ont leur onglet (`src/extensions_page.rs`, `mod-shift-x`, comme VSCode), sorti des réglages à la demande de l'utilisateur. Extension `pytypes` : autotyping (choisi parce qu'il ajoute des annotations sans exécuter le code ni se tromper sur les cas sûrs), installé comme un serveur (recette pip, `feather --install autotyping`, 3 Mo téléchargés, 30 Mo installés) ; `feather.find(nom)` donne son chemin à l'extension. Elle travaille sur une copie du texte de l'éditeur et abandonne le résultat si on a tapé entre-temps. `--safe` d'autotyping 24.9 ne couvre que `-> None` : la commande passe les options sûres une à une (retours `None` et simples, paramètres `bool`/`int`/`float`/`str`/`bytes`, méthodes magiques). Le passage à chaque enregistrement est coupé par défaut (avec la sauvegarde automatique, autotyping tournerait à chaque pause) et s'active par une commande, jusqu'à la fermeture (l'API n'a pas encore de réglages par extension).

**Fin de l'étape 4 (2 décembre 2026) :** l'onglet Extensions montre des cartes cliquables (boutons alignés : colonne de texte qui se rétrécit, bouton de largeur fixe) ; un clic ouvre la page de l'extension avec son guide (`feather.extension { guide = … }`, paragraphes et puces), ses commandes, son origine. `feather --check` vérifie une extension (fichier ou dossier) ou un thème sans lancer l'éditeur ; `feather --dump-api` écrit les définitions LuaCATS de l'API pour lua-language-server. Le SKILL `feather` est dans `.claude/skills/feather/` (SKILL.md, `references/` api, thèmes, actions, `examples/` vérifiés par un test qui les charge dans le moteur). **L'étape 4 est terminée.** Retour du 2 décembre 2026 (« ctrl-shift-p typer, ça type pas ») : la palette cherche les lettres dans l'ordre, et « typer » ne trouvait pas « ajouter les types » ; les titres disent maintenant « typer ». Et un nouvel exécutable copié dans /sgoinfre rejoignait le Feather encore ouvert, qui gardait l'ancien code : chaque demande porte maintenant l'identité de l'exécutable (taille et date), et un Feather d'un autre exécutable la refuse (« other-build ») ; le nouveau démarre à part et le dit dans le terminal.

**Étape 5, premier lot (3 décembre 2026) :** recherche dans le projet (`src/search.rs` pour la recherche pure, `src/search_panel.rs` pour l'onglet ; les fichiers de `ctrl-p`, fichiers binaires ou de plus de 2 Mo ignorés, casse « intelligente », 2000 lignes au plus, en tâche de fond 150 ms après la frappe ; un résultat ouvre le fichier avec l'occurrence sélectionnée) ; marques git dans la marge (`src/git_marks.rs` : `git diff -U0 HEAD` sur le fichier enregistré, découpé en lignes ajoutées, modifiées, supprimées, dessinées avec les décorations de marge de gpui-kit ; recalculées à l'ouverture, à l'enregistrement et quand `.git/index` change) ; mode zen (`mod-k z` et `mod-k mod-z` : les régions ouvertes sont fermées et retenues, la barre d'état masquée) ; transparence (`[ui] opacity` : la fenêtre est créée transparente si la valeur est sous 1, car sous X11 elle ne peut pas le devenir ensuite ; plusieurs couches de gpui-kit peignent la couleur de fond et, translucides, elles s'empilaient jusqu'à l'opaque : la couleur de fond du thème et des surfaces devient transparente et le workspace peint une seule couche, `WindowTint` ; il reste une couche commune non identifiée, si bien que 0.6 donne environ 0.73 à l'écran, mesuré à l'alpha des pixels de la fenêtre).

**Étape 5, deuxième lot (3 décembre 2026) :** ordre libre dans l'explorateur (glisser une ligne sur une autre du même dossier la place juste avant ; `Order` dans `src/explorer.rs`, gardé dans `order.json` du dossier d'état, un ordre par dossier ; les noms inconnus de l'ordre viennent après, dossiers d'abord ; rien ne bouge sur le disque, et un dépôt dans un autre dossier ne fait rien) ; icône (une plume verte sur une tuile prune, dessinée par `tools/gen-icon.py` : `assets/icon/feather.png` en 512 px pour le futur `.desktop`, et `feather-64.rgba` donné à la fenêtre, `_NET_WM_ICON` sous X11) ; défilement fluide à la molette (quatrième patch de gpui-base : 6 pas de 16 ms avec un ralenti à l'arrivée, les crans rapprochés s'additionnent, le pavé tactile inchangé) et `[ui] animations`, branché sur `reduce_motion` de gpui (coupe aussi les transitions de gpui-kit). Puis, à la demande (« des trucs smooth ») : curseur fluide (cinquième patch : le curseur seul glisse en 90 ms vers sa place, en coordonnées du contenu pour suivre le défilement sans retard ; pas pour un saut de plus des trois quarts de la vue ni avec plusieurs curseurs) et régions qui glissent (sixième patch : la taille d'une région du dock glisse en 180 ms à l'ouverture, à la fermeture et quand un panneau y entre ou en sort ; le contenu garde sa taille finale, accroché au bord qui bouge comme un tiroir, donc le terminal n'est pas redimensionné à chaque image ; une région qui s'ouvre depuis 0 reste dans l'arbre pour que son panneau garde le focus). Les deux passent par `motion::TransitionState` de gpui-base et s'arrêtent avec `[ui] animations = false`. Pas encore animé : un split de la zone de code (gpui-kit le redessine d'un coup). **L'étape 5 est terminée.**

**Étape 6, premier lot (3 décembre 2026) :** versions automatiques (le workflow publie une version GitHub pour chaque tag `v*` égal à la version de `Cargo.toml`, avec une archive par système : binaire, icônes, SKILL ; `install.sh` et `install.ps1` y sont joints) ; `install.sh` (Linux x86_64 et macOS, sans sudo : `~/.local/bin/feather` et le lien `fth`, `feather.desktop` avec l'icône et `StartupWMClass=feather`, ou `~/Applications/Feather.app` qui lance le binaire, lien du SKILL ; le binaire est remplacé par renommage, donc un Feather ouvert garde le sien ; `--uninstall`) ; `install.ps1` (Windows : `%LOCALAPPDATA%\Programs\Feather`, `fth.cmd`, PATH de l'utilisateur, raccourci du menu Démarrer avec `feather.ico`, copie du SKILL) ; la CI lance les deux installeurs sur l'archive qu'elle vient de construire. Feather est maintenant un programme fenêtré sous Windows (plus de console à côté) qui se rattache à la console du terminal qui l'a lancé. Synchronisation (`src/sync.rs`) : le dossier de config devient un dépôt git dont `origin` est `[sync] repo` ; une synchronisation = tout committer (au nom git de l'utilisateur, sinon « Feather »), `fetch`, `rebase` sur le dépôt, `push` ; au lancement, 30 s après la dernière modification, toutes les 5 minutes et depuis la palette ; un dépôt vide reçoit la config de la machine, un dépôt rempli remplace la config locale (gardée dans `config-backup-…` du dossier d'état) ; un conflit annule le rebase et défait le commit local, donc les fichiers restent tels que l'utilisateur les a écrits ; git ne demande jamais rien (`GIT_TERMINAL_PROMPT=0`, SSH en `BatchMode`, 60 s au plus par commande). Reste pour l'étape 6 : la première version publiée.

## Interface

- **Une seule barre fine en haut**, sans barre de titre système : nom du projet, onglets, boutons de fenêtre.
- **Pas de colonne d'icônes ni de menus.** Tout passe par la palette de commandes et les raccourcis.
- **Disposition par défaut :** l'explorateur à gauche (masqué quand on ouvre un seul fichier), le terminal en bas sur environ un quart de la hauteur, et une barre d'état de 22 px (branche, erreurs, langage, position).
- **Marge des numéros de ligne :** étroite, sa largeur suit le nombre de chiffres, et un trait la sépare du code.
- **Écran vide :** la plume, les projets récents et trois raccourcis.
- **Thèmes :** un sombre et un clair, sobres, qui suivent le mode clair ou sombre du système. Un thème « Verdant » (menthe, sakura, lavande, pêche) est fourni sans être activé par défaut.
- **Animations :** curseur et défilement fluides, activés par défaut et calés sur le rafraîchissement de l'écran. La transparence de la fenêtre est un réglage. Tout se coupe avec `ui.animations = false`.
- **Police :** JetBrains Mono Nerd Font, intégrée au binaire.
- **Icône :** une plume verte stylisée.

## Fonctionnalités

**v1 :**
- éditeur avec autocomplétion, erreurs soulignées et infos au survol
- aller à la définition et liste des erreurs (`mod-shift-m`)
- terminal en onglets
- palette de commandes et recherche de fichier (`mod-p`)
- explorateur, onglets
- recherche dans le projet, rechercher/remplacer, éditeur découpé
- marge git et branche dans la barre d'état
- mode zen, reprise de session, sauvegarde automatique
- commande `feather .` / `feather fichier:ligne`
- extensions 42 fournies : norminette, header 42, compteur de lignes par fonction

**Raccourcis d'édition à la VSCode (étape 2, faits, `src/edit.rs`) :** `mod-/` commenter ou décommenter (`//` en C, C++ et Rust, `#` en Python, shell, Makefile et TOML), `alt-↑` `alt-↓` déplacer la ligne, `mod-shift-d` dupliquer la ligne, `mod-shift-k` supprimer la ligne, `mod-l` sélectionner la ligne, `mod-d` sélectionner l'occurrence suivante. Le multi-curseur vient de l'éditeur de gpui-kit : `shift-alt-↑` `shift-alt-↓`, comme dans VSCode sous Linux. La duplication n'est pas sur `shift-alt` (pris par le multi-curseur) ni sur `ctrl-shift-alt-↑` comme dans VSCode Linux, car GNOME s'en sert pour déplacer une fenêtre d'espace de travail. Reste `mod-g` (aller à la ligne), qui viendra avec la palette.

**Plus tard :** Copilot (désactivé par défaut), mode Vim, références et renommage, formatage.

**Pas prévu :** débogueur pas à pas, interface git complète, minimap, fil d'Ariane, boutique d'extensions, aperçu Markdown. (L'éditeur de réglages graphique était dans cette liste ; décision changée le 1er décembre 2026, voir Configuration.)

## Configuration (étape 2, faite le 1er décembre 2026)

`settings.toml` et `keymap.toml` sont en place (`src/config.rs`) : créés commentés au premier lancement, relus deux fois par seconde, appliqués à chaud (thème, polices de l'éditeur et du terminal, taille de l'interface, délai de sauvegarde, indentation des fichiers ouverts, raccourcis). Les raccourcis enregistrés au démarrage (ceux de gpui-kit et de Feather) sont photographiés ; chaque rechargement repart de cette photo puis ajoute `keymap.toml`. Une erreur garde la dernière config valide et s'affiche dans la barre d'état. **Page Réglages (`mod-,`), ajoutée le 1er décembre 2026 à la demande de l'utilisateur :** toute la config se modifie aussi depuis l'interface (`src/settings_page.rs`, sur la page de réglages de gpui-kit) : Apparence (thème, taille de l'interface, zoom), Éditeur (police, taille, sauvegarde automatique et délai), Terminal (police, taille), Indentation (par langage), Raccourcis (« Modifier » enregistre la prochaine touche pressée, interceptée avant tout raccourci ; « Défaut » revient au raccourci d'origine). Chaque changement est écrit dans `settings.toml` ou `keymap.toml` avec `toml_edit`, qui garde les commentaires : le fichier reste la seule source de vérité.

**Zoom :** `mod-=` / `mod--` / `mod-0` règlent `[ui] zoom`, un nombre de crans qui ajoute 1 px au texte du code seulement (à la demande de l'utilisateur : ni l'interface, ni le terminal) et se garde d'un lancement à l'autre ; les tailles de base ne sont pas touchées. La taille d'origine de l'interface est mémorisée au démarrage : repartir de la taille courante faisait s'empiler les changements.

**Thèmes (faits) :** `themes/*.toml` utilise le format de thème de gpui-kit (`ThemeConfig`) écrit en TOML, toutes les clés facultatives : couleurs de l'interface (`[colors]`), de l'éditeur et de la syntaxe (`[highlight]`, `[highlight.syntax]`). `theme = "Nom"` dans `settings.toml` le choisit ; un nom inconnu est signalé et le sombre prend le relais. **Verdant** est livré dans le binaire (et copié dans `themes/` au premier lancement comme exemple) ; un fichier du même nom le remplace. Le dossier est surveillé et rechargé à chaud. Les 16 couleurs ANSI du terminal viennent des couleurs de base du thème (`base.red`, `base.red.light`, …).

**Modes d'onglets (faits) :** `[tabs] mode` = `normal`, `preview` (un clic simple ouvre un aperçu en italique, remplacé par le suivant ; double-clic, `Entrée`, `mod-p` ou une modification l'épinglent ; quitter ce mode épingle tous les aperçus) ou `collapsed` (notre habillage, `src/skin.rs`, enveloppe celui de gpui-kit et masque la barre d'onglets des groupes de code ; une bande à droite du code liste les fichiers, s'ouvre au survol et un instant après `mod-tab`) ou `compact` (même habillage : il dessine sa propre barre pour les groupes de code, l'onglet actif en entier, les autres en barres de 10 px ; le nom de la barre survolée s'affiche par-dessus les suivantes, dans un calque différé, sans changer la mise en page : les barres restent à leur place sous la souris, ce qui permet de les parcourir en glissant. Clic : on y va ; on peut aussi les glisser vers un autre groupe). `mod-tab` / `mod-shift-tab` (et `mod-pagedown` / `mod-pageup`) parcourent les fichiers ouverts dans tous les modes.

**Presets (faits le 1er décembre 2026) :** `presets/<nom>.toml` dans le dossier de config, au format de `settings.toml` mais partiel. `feather --<nom>` le pose par-dessus `settings.toml`, un niveau de profondeur : une clé d'une section remplace la même clé (une valeur de `[indent]` remplace la langue entière, sinon `{ tabs }` et `{ spaces }` se mélangeraient). La ligne de commande (`src/cli.rs`) liste `presets/` au démarrage : chaque fichier au nom valide (minuscules, chiffres, `-`, `_`, hors `RESERVED_FLAGS` : `version`, `bench`, `help`, `preset`, `check`, `dump-api`) est une option ; une option inconnue affiche l'aide et sort avec le code 2 ; un seul preset à la fois. Le preset actif est surveillé comme `settings.toml`, une erreur dedans est signalée avec son nom de fichier, et les changements faits depuis l'interface (réglages, zoom) y sont écrits plutôt que dans `settings.toml` (comme les profils de VSCode). La barre d'état affiche « preset <nom> », les pages de réglages le rappellent. La palette demande un nom (« Créer un preset », fichier commenté puis ouvert) ou en propose un (« Ouvrir un preset ») avec un mode « question » réutilisable (`Palette::ask`). Les raccourcis restent communs ; un `keymap` par preset viendra si le besoin se présente.

**Reprise de session (faite le 1er décembre 2026) :** `src/session.rs`. Une session par dossier de projet (chemin canonique, fichier `sessions/<empreinte FNV>.json` dans le dossier d'état : `FEATHER_STATE_DIR`, sinon `dirs::state_dir()`, sinon le dossier de données local). Elle contient l'arbre des zones de code (tabs avec fichiers, ligne du curseur et onglet affiché ; splits avec axe et tailles quand gpui-kit les connaît), le fichier actif, la place du terminal et de l'explorateur (région, ouverte ou non, taille) et la taille de la fenêtre. Enregistrée toutes les 2 secondes si elle a changé (comparaison du texte), à la fermeture de la fenêtre et en quittant ; écriture dans un `.part` puis renommage. Restaurée par `main` quand on ouvre un dossier (pas un fichier seul, ni `--bench`) : les fichiers disparus sont retirés de l'arbre (zone vide supprimée, split à une zone aplati) ; l'arbre est reconstruit en ouvrant d'abord le premier fichier de chaque zone côte à côte puis le reste de chacune, ce qui reproduit l'imbrication. Fenêtre : taille et plein écran seulement, centrée (sous Linux le gestionnaire de fenêtres place les fenêtres à sa façon et une position enregistrée dérivait d'un lancement à l'autre) ; l'ombre que Feather dessine autour de la fenêtre (`client_inset`) est retirée avant d'enregistrer, sinon la fenêtre grandissait de 40 px à chaque lancement. Un terminal ou un explorateur rangé au centre revient à sa région par défaut.

**Instance unique (faite le 1er décembre 2026) :** `src/instance.rs`. Au lancement (sauf `--bench`), Feather essaie de joindre un Feather déjà lancé par une socket Unix ; s'il répond, il lui passe le chemin absolu (une ligne JSON, réponse « ok ») et quitte (10 ms mesurées). Sinon il écoute lui-même sur cette socket (un fil dédié qui transmet les demandes au fil de l'interface). La socket est dans le dossier d'exécution de l'utilisateur (`$XDG_RUNTIME_DIR/feather/`, sinon `$TMPDIR/feather-<uid>/`, mis en 0700) et son nom est l'empreinte du dossier de config et du preset : un `--speed`, ou un Feather lancé avec une autre config (`FEATHER_CONFIG_DIR`, celle des essais), a la sienne, donc n'intercepte rien. Une demande va à la fenêtre du dossier (premier plan), ou pour un fichier à la fenêtre du projet le plus profond qui le contient (le fichier y est ouvert), sinon une nouvelle fenêtre s'ouvre dans le même processus, avec sa session. `-n` / `--new-window` (demandé le 1er décembre 2026) ouvre toujours une nouvelle fenêtre ; sur un dossier déjà ouvert, elle ne restaure ni n'enregistre de session (`forget_session`), sinon deux fenêtres écriraient le même fichier. Le champ `new_window` de la demande a une valeur par défaut, donc une demande d'un Feather plus ancien se lit encore. La socket est supprimée en quittant ; celle laissée par un plantage (ou un `kill`) est reconnue au lancement suivant (personne ne répond) et remplacée. Pas encore sous Windows (pas de socket Unix dans la bibliothèque standard de Rust).

**L'étape 2 est terminée le 1er décembre 2026.**

## Demandes du 2 décembre 2026

Faites : Tab pour prendre la complétion (action `editor::AcceptCompletion`, liée à `tab` dans `EditorPanel > Input` pour passer avant l'indentation de l'éditeur ; sans menu ouvert, elle laisse passer et Tab indente ; `[editor] accept_completion` = `tab` / `enter` / `both`, en mode `tab` Entrée ferme le menu et va à la ligne) ; les bulles de l'éditeur (survol, erreur, complétion) se ferment quand il perd le focus et à l'ouverture de la palette ou des réglages ; `--add` (racines multiples dans l'explorateur et `ctrl-p`, la fenêtre visée est celle activée en dernier, les dossiers ajoutés sont dans la session) ; un fichier ouvert seul ne liste que lui ; basedpyright en mode `standard` (Feather répond aux `workspace/configuration` des serveurs avec leurs réglages, section par section) : sur A-Maze-Ing, 11 avertissements de son mode `recommended` (`reportUnusedCallResult` sur `f.write`, `reportUnannotatedClassAttribute`, `reportImplicitStringConcatenation`) et aucune erreur réelle.

Faites ensuite (même jour) : une proposition d'autocomplétion qui ne dit pas ce qu'elle remplace remplace le nom en cours de frappe (`t` dans `self.t`), et non tout ce que l'éditeur a suivi depuis l'ouverture du menu (`self.t` devenait `test`) ; plus de bulle de survol ni d'erreur quand la souris est hors du texte (fin de ligne, blancs : gpui-base patché) ; en Python, `and`, `or`, `not`, `in`, `is` colorés comme des mots-clés (Python réenregistré dans le registre de gpui-kit avec la requête modifiée : pour tree-sitter ce sont des opérateurs, qu'aucun thème ne colore) ; remplacer passe à l'occurrence suivante au lieu de retomber sur le texte remplacé (gpui-base patché) ; `(`, `[`, `{`, guillemets et accent grave tapés sur une sélection l'entourent ; « Python : typer plus » annote aussi les variables dont la valeur littérale ne laisse pas de doute (str, int, float, bool, bytes, list[…], dict[…, …]), à leur première affectation dans une fonction.

Pour plus tard (demandes du 2 décembre 2026, suite) : une visionneuse PDF et une visionneuse Markdown dans un onglet ; les snippets (modèles de code à déplier). Et : l'interface en plusieurs langues (français, anglais…) ; Verdant livré comme une extension, avec un onglet « Extensions » à côté des réglages (étape 4). À ne pas oublier : l'extension de typage Python (étape 4). Le terminal WSL sous Windows est déjà fait (étape 2).

## Demandes du 3 décembre 2026

Faites : accueil (onglet « Accueil », sélecteur du système avec `ctrl-o` / `ctrl-k ctrl-o`, projets récents) ; visionneuse PDF (hayro, en Rust pur ; texte sélectionnable, les espaces retrouvés grâce à la largeur des glyphes) et aperçu Markdown ; snippets (préfixe + Tab, dans l'autocomplétion grâce à un crochet après l'insertion d'une proposition, gpui-base patché ; création depuis la sélection) ; créateur de thème ; interface en français et en anglais (le texte français est la clé, un test vérifie que chaque `t("…")` a son anglais) ; état git dans l'explorateur et onglet Git ; espaces et tabulations visibles (gpui-base patché pour la sélection) ; `%d` et `\n` colorés en C, préfixe `f` en Python ; `ctrl-k` + flèche vers le panneau voisin (chaque panneau note sa place en se dessinant).

Corrigés : `--add` avec un fichier ; le dossier en double dans la session (chemins relatifs) ; les flashs à l'enregistrement (le header 42 remplaçait tout le texte : seule la partie changée est remplacée, et pas tant que la bulle d'autocomplétion est ouverte) ; un plantage sur un emoji en début de chaîne Python ; la barre d'onglets compacte (hauteur, double trait, centrage) ; un serveur tout juste écrit « occupé » au lancement (relancé).

Reste : l'opacité réelle (0.6 donne à peu près 0.73 ; à mesurer devant un fond connu) ; l'animation à l'ouverture d'un split ; une image de fond pour les thèmes ; l'instance unique sous Windows ; renommer un symbole et formater (LSP) ; d'autres langages (Lua, shellcheck, HTML/CSS : leurs serveurs se téléchargent, à faire avec l'accord de l'utilisateur).

## Idées ajoutées le 1er décembre 2026

**Faites tout de suite :**
- **Nom :** Horus devient **Feather** (le repo GitHub est `HorusExE69/feather`). La commande courte sera `fth`, installée à côté de `feather` par `install.sh` (étape 6).
- **Windows :** le terminal ouvre WSL (sa distribution par défaut, dans le dossier du projet) quand il est installé, PowerShell sinon.
- **Explorateur :** une icône colorée par type de fichier (C, `.h`, C++, Python, Rust, Makefile, Markdown, shell, config, JSON, images), en glyphes Nerd Font.
- **Indentation par défaut :** 4 espaces en Python, une tabulation de largeur 4 partout ailleurs ; la barre d'état l'affiche. Réglable par langage avec `settings.toml`.
- **`alt-t` :** le terminal va dans le dossier du fichier ouvert (`ctrl-e` puis `ctrl-u` effacent la ligne en cours, puis ` cd '…'` précédé d'une espace, que les historiques d'oh-my-zsh et de bash sur Ubuntu ignorent) et prend le focus. Rien n'est tapé si un programme a le terminal (plein écran comme vim, ou non comme make : sous Unix, `tcgetpgrp` sur le maître du pty dit qui l'a) ; la barre d'état l'explique 4 secondes. Ni `alt-`` ` (GNOME s'en sert pour passer d'une fenêtre à l'autre d'une même application), ni `ctrl-alt-`` ` (impossible d'une main).

**Pour plus tard, à leur étape :**
- **Modes d'onglets : faits** (normal, aperçu, replié, et compact ajouté ensuite : la barre reste, seul l'onglet actif montre son nom, les autres au survol). Voir « Configuration ».
- **Presets : faits** (voir « Configuration »). La commande courte `fth` viendra avec `install.sh` (étape 6).
- **Flèches d'erreurs hors écran (faites, `src/problems.rs`) :** une flèche en haut de l'éditeur pour les erreurs au-dessus de la partie visible, une en bas pour celles en dessous. Position : `ln(1 + distance) / ln(1 + lignes du fichier)`, donc les erreurs proches s'étalent et une distance tombe toujours au même endroit ; 48 places par barre, les erreurs d'une même place partagent une flèche qui montre la plus grave. Survol : la ligne et son code ; `alt` : les messages ; clic : on y va. `F8` / `shift-F8` : erreur suivante / précédente. Activables (demandé le 2 décembre 2026) : `[editor] error_arrows`, interrupteur dans Réglages → Éditeur, commande de palette qui bascule. Les lignes visibles viennent de `visible_row_range()` de gpui-kit (lignes affichées : avec des plis, approximatif).
- **Extension Python qui ajoute les types (étape 4) :** ajoute automatiquement les annotations de type à un fichier Python, comme un formateur. Ce sera une extension Lua appuyée sur un outil existant (à choisir), et un bon exemple pour le SKILL.
- **Split (fait le 1er décembre 2026, avancé de l'étape 5) :** `mod-\` ouvre la recherche de fichier, et le fichier choisi va dans une nouvelle zone de code à droite de la zone actuelle (`mod-shift-\` : en dessous) ; déjà ouvert ailleurs, il y est déplacé, et seul dans sa zone, il reste où il est. `mod-1` à `mod-4` vont dans les zones (ordre de l'arbre : gauche à droite, haut en bas) ; dans une zone dont l'onglet affiché n'est pas un fichier (réglages, terminal), le focus va à son dernier fichier, donc `mod-1` reste « revenir au code ». `mod-2` quand il n'y a qu'une zone ouvre la recherche pour la créer. Un fichier ouvert va dans la zone en cours (celle de l'éditeur qui a le focus, sinon du dernier utilisé), `mod-tab` tourne dans cette zone, et `mod-w` laisse le dock donner le focus au fichier suivant de la même zone. Un fichier n'a qu'une vue : l'afficher dans deux zones demanderait deux vues sur un même texte, ce que l'éditeur de gpui-kit ne fait pas (à revoir si besoin).
- **Ordre libre dans l'explorateur (étape 5) :** glisser un fichier ou un dossier pour le ranger où l'on veut. L'ordre choisi est mémorisé par dossier.

## Objectifs de performance

| Mesure | Objectif |
|---|---|
| Lancement jusqu'à une fenêtre utilisable | < 300 ms |
| Mémoire au repos, projet ouvert (sans les serveurs LSP) | < 150 Mo |
| Délai entre une touche et son affichage | < 10 ms |
| Ouverture d'un fichier de 100 000 lignes | < 500 ms, défilement sans saccade |
| Animations | 60 images/s stables |
| Recherche dans le projet (taille d'un repo 42) | < 100 ms |

Si un objectif n'est pas tenu, on corrige avant d'ajouter des fonctionnalités.

## Livrables documentaires

- **`README.md` :** installation, raccourcis, personnalisation, extensions, dépannage, performances mesurées.
- **Le SKILL `feather`** (dans `.claude/skills/feather/`) : `SKILL.md`, plus `references/` (API Lua, format des thèmes, actions) et `examples/`.
  - Les références sont générées par `feather --dump-api`, donc elles suivent le code.
  - `feather --check <fichier>` valide une extension ou un thème sans lancer l'éditeur.
  - `install.sh` crée un lien du SKILL vers `~/.claude/skills/feather`.

## Étapes

Il n'y a pas de date. Chaque étape se termine par quelque chose de testable et par une mesure des performances.

| # | Étape | Fin de l'étape |
|---|---|---|
| 0 | Mise en place : outils de compilation, compilation pour les 3 systèmes dans la CI | une fenêtre vide compile partout |
| 1 | Prototype, avec feu vert ou arrêt : fenêtre, éditeur, terminal, panneaux déplaçables | objectifs de performance mesurés |
| 2 | Le cœur : explorateur, onglets, `mod-p`, palette, config rechargée à chaud, thèmes, **modes d'onglets**, **presets**, reprise de session, `feather .` (**terminée le 1er décembre 2026**, avec le split en plus) | utilisable sans autocomplétion |
| 3 | LSP : installation automatique, autocomplétion, erreurs, survol, définition, **flèches d'erreurs hors écran** (**terminée le 2 décembre 2026**) | on remplace VSCode |
| 4 | Extensions Lua : API, rechargement à chaud, extensions 42, **extension Python qui ajoute les types**, `--check`, `--dump-api` (**terminée le 2 décembre 2026**) | écrire ses propres extensions |
| 5 | Finitions : animations (dont le déplacement des panneaux), transparence, Verdant, git, recherche, mode zen, **ordre libre dans l'explorateur**, icône (**terminée le 3 décembre 2026**) | — |
| 6 | Distribution : versions automatiques, `install.sh`, installeur Windows, synchronisation, README et SKILL | installation en une commande |

## Développer sur un poste 42

Pas de sudo, et un home d'environ 15 Go (un disque réseau qui suit l'utilisateur d'un poste à l'autre). Rust, le cache de compilation et quelques en-têtes X11 vont dans `/goinfre`, qui n'est qu'un cache jetable :

```sh
sh tools/setup-42.sh     # une fois par poste, ou après un vidage de /goinfre
. tools/env-42.sh        # dans chaque nouveau terminal
cargo run
```

Feather installé ne dépend jamais de `/goinfre`.

## Mesures

### Étape 1 (prototype), 30 novembre 2026

Mesures prises sur un poste 42 Lyon (4 cœurs, Radeon RX 470, écran 4K à 60 Hz), en build release, avec `tools/bench.py` (médiane de 5 lancements). Le délai de frappe est mesuré depuis la modification du texte jusqu'à la fin du dessin de l'image : le traitement de l'événement clavier et l'affichage par le GPU s'y ajoutent.

| Mesure | Objectif | Fichier de 300 lignes | Fichier de 100 000 lignes |
|---|---|---|---|
| Lancement jusqu'à la première image | < 300 ms | **282 ms** ✅ | 301 ms ≈ |
| Mémoire | < 150 Mo | **127 Mo** ✅ | 188 Mo ❌ |
| Ouverture du fichier | < 500 ms | 0 ms ✅ | 4 ms ✅ |
| Frappe (médiane) | < 10 ms | **5,7 ms** ✅ | 9,7 ms ✅ |
| Frappe (99e centile) | < 10 ms | **8,7 ms** ✅ | 14,1 ms ❌ |
| Défilement | 60 images/s | 60, aucune en retard ✅ | 60, aucune en retard ✅ |
| Pire image en défilant | < 25 ms | 21 ms ✅ | 22 ms ✅ |

**Verdict : feu vert.** Sur des fichiers de taille normale, tous les objectifs sont tenus. Sur les fichiers géants (100 000 lignes), la mémoire et le 99e centile de frappe dépassent. Ce surcoût vient de la coloration Tree-sitter : sans coloration, la frappe reste sous 5,3 ms.

**Ce que la mesure a appris :**
- Le retour à la ligne automatique mesure chaque ligne à l'ouverture : 1,3 s de plus sur 100 000 lignes. Il est désactivé par défaut, comme dans VSCode.
- Au tout premier lancement sur une machine, le pilote graphique compile ses shaders, ce qui prend plusieurs secondes une seule fois (14 s mesurées ici). Les lancements suivants profitent du cache.
- La doc de l'éditeur de gpui-kit annonce un confort jusqu'à environ 50 000 lignes. Si les fichiers géants deviennent un vrai besoin, il faudra réduire le travail de coloration au-delà d'une certaine taille.

**Pas encore mesuré :** la recherche dans le projet, qui n'existe pas encore (étape 2).

### Étape 2 (explorateur, onglets, habillage), 30 novembre 2026

Mêmes conditions, fichier de 300 lignes, médiane de 5 lancements : lancement **258-266 ms** ✅, mémoire **126 Mo** ✅, frappe médiane **6 ms** ✅, frappe 99e centile **10,5 ms** (objectif 10 ms, contre 8,7 ms à l'étape 1). Un test A/B (retirer tour à tour la barre d'état, la barre de titre, le séparateur de marge, les décorations de fenêtre) ne désigne aucun coupable : chaque variante reste entre 10,2 et 10,9 ms. Ces mesures ont été prises pendant que la session de l'utilisateur tournait (autres fenêtres, dont une autre instance de Feather). À remesurer sur une machine au repos à l'étape 3 avant de chercher plus loin.

**Retours après le premier essai :**
- Les icônes (flèches de repli, menus) étaient invisibles : il fallait enregistrer la source d'icônes de gpui-kit au démarrage.
- gpui-kit interdit de glisser le seul panneau d'une zone, pour ne pas laisser de dock vide. Avec un panneau par zone, rien n'était glissable. On déplace donc avec `ctrl-shift-flèche`, et une zone vidée se referme toute seule. Un test automatique (`cargo test`) vérifie ce raccourci. Le glisser à la souris marche dès que deux panneaux partagent une zone. À revoir à l'étape 2 avec notre propre habillage.
- En thème clair, les couleurs pastel du prompt Verdant étaient presque illisibles. Le thème sombre est donc le défaut, en attendant le choix dans `settings.toml`.

### Étape 3 (LSP), 2 décembre 2026

Poste z3r5p6 (20 cœurs) au calme (charge 2 à 3,5), binaire release, config de test, médiane de 5 lancements (3 pour 100 000 lignes). La mémoire est celle de Feather seul, sans le processus du serveur.

| Mesure | 300 lignes, clangd actif | 300 lignes, sans serveur | 100 000 lignes, clangd actif | 100 000 lignes, sans serveur |
|---|---|---|---|---|
| Lancement | 127 ms ✅ | 132 ms ✅ | 140 ms ✅ | 141 ms ✅ |
| Mémoire | 128 Mo ✅ | 127 Mo ✅ | 193 Mo ❌ | 190 Mo ❌ |
| Ouverture du fichier | 0 ms ✅ | 0 ms ✅ | 3 ms ✅ | 3 ms ✅ |
| Frappe, médiane | 6,0 ms ✅ | 6,0 ms ✅ | 9,0 ms ✅ | 8,8 ms ✅ |
| Frappe, 99e centile | 8,3 ms ✅ | 8,0 ms ✅ | 12,4 ms ❌ | 12,6 ms ❌ |
| Défilement | 60 i/s, 0 en retard ✅ | 60 i/s ✅ | 60 i/s ✅ | 60 i/s ✅ |

Sur un fichier courant, le 99e centile de 10,5 ms mesuré à l'étape 2 venait de la machine chargée : au calme il est à 8 ms, et le client LSP n'y ajoute que 0,3 ms. Le fichier de 100 000 lignes dépasse toujours la mémoire et le 99e centile, comme à l'étape 1 ; clangd n'aggrave rien. C'est dans l'éditeur de gpui-kit (mise en page des lignes) qu'il faudrait chercher ; à décider avec l'utilisateur avant d'y passer du temps, ces fichiers étant rares.

**L'étape 3 est terminée le 2 décembre 2026.**

## Risques connus

1. **gpui et gpui-kit sont en version 0.x et changent souvent** (gpui-kit sort une version par semaine). On fige les versions et on met à jour volontairement.
2. **Le support Windows de gpui est le plus récent.** La CI compile pour les 3 systèmes depuis l'étape 0.
3. **Le terminal est dessiné par Feather.** Le tenir à 60 images/s en 4K demande du travail.
4. **Un changement de l'API Lua casse les extensions.** L'API a donc un numéro de version dès le départ.
5. **La taille du projet.** Aucune finition avant l'étape 3.
6. **Pas de signature payante :** macOS et Windows affichent un avertissement au premier lancement.
7. **Une dépendance patchée :** `vendor/gpui-base` est gpui-base 0.11.0 avec une ligne changée (pas de guide d'indentation en colonne 0). À refaire à chaque mise à jour de gpui-kit, procédure dans `vendor/PATCHES.md`.
8. **Les copies des thèmes intégrés.** `themes/verdant.toml` est copié dans le dossier de config et, portant le même nom, remplace le thème intégré. Une copie jamais modifiée d'une ancienne version est remise à jour au lancement (empreintes FNV-1a des anciennes versions dans `PREVIOUS_VERDANTS`, `src/config.rs`) : à chaque changement de Verdant, ajouter l'empreinte de l'ancien fichier. Une copie modifiée n'est jamais touchée.
9. **Fichier marqué modifié sans modification (vu une fois).** Le 1er décembre 2026, un fichier tout juste ouvert a affiché `●` puis a été réenregistré à l'identique, avec deux fenêtres Feather ouvertes en même temps sur les mêmes fichiers ; pas reproduit avec une seule fenêtre. Piste : un `InputEvent::Change` sans vraie modification (méthode de saisie au changement de focus ?). À vérifier à l'étape 3 ; au pire, ne rien écrire si le texte n'a pas changé.
