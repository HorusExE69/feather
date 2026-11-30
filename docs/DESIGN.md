# Horus : décisions de conception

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
| Terminal | `alacritty_terminal`, dessiné par Horus |
| Extensions | Lua via `mlua`, rechargées à chaud |
| Plateformes | Linux, macOS (arm64 et Intel) et Windows, y compris tous les postes de 42 |
| Distribution | Binaires compilés par GitHub Actions. Personne ne compile pour utiliser Horus |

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
- **Synchronisation :** un repo git privé, configuré dans `[sync] repo = "…"`. Horus récupère la config au lancement et envoie les changements 30 secondes après une modification. Les serveurs LSP et la disposition restent propres à chaque machine.
- **Raccourcis par défaut :** ceux de VSCode, plus ceux qui déplacent les panneaux :
  - `mod-alt-flèche` : envoyer le panneau actif sur un bord
  - `mod-k` puis une flèche : passer le focus au panneau voisin
  - `mod-k z` : mode zen
- **Priorité :** une extension Lua peut déclarer des raccourcis, mais `keymap.toml` a toujours le dernier mot.

## Langages (LSP)

| Langage | Serveur |
|---|---|
| C / C++ | clangd |
| Python | basedpyright |
| Shell | bash-language-server + shellcheck |
| Lua (pour écrire les extensions) | lua-language-server, avec les définitions de l'API `horus.*` |
| HTML / CSS (optionnel) | vscode-langservers-extracted |

Les serveurs **s'installent automatiquement, sans sudo**, au premier fichier ouvert dans un langage donné. Ils vont dans le dossier de données de Horus. Les serveurs écrits en Node utilisent un Node privé, propre à Horus.

Un panneau « Serveurs de langage » permet d'installer, mettre à jour ou supprimer un serveur. Avec `lsp.auto_install = "ask"`, Horus demande avant chaque téléchargement.

Chaque serveur installable est décrit par une recette `github`, `npm` ou `pip`. Ajouter un serveur demande quelques lignes, pas de Rust.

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
- commande `horus .` / `horus fichier:ligne`
- extensions 42 fournies : norminette, header 42, compteur de lignes par fonction

**Plus tard :** Copilot (désactivé par défaut), mode Vim, multi-curseur (si l'éditeur de gpui-kit ne le gère pas déjà), références et renommage, formatage.

**Pas prévu :** débogueur pas à pas, interface git complète, minimap, fil d'Ariane, éditeur de réglages graphique, boutique d'extensions, aperçu Markdown.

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
- **Le SKILL `horus`** (dans `.claude/skills/horus/`) : `SKILL.md`, plus `references/` (API Lua, format des thèmes, actions) et `examples/`.
  - Les références sont générées par `horus --dump-api`, donc elles suivent le code.
  - `horus --check <fichier>` valide une extension ou un thème sans lancer l'éditeur.
  - `install.sh` crée un lien du SKILL vers `~/.claude/skills/horus`.

## Étapes

Il n'y a pas de date. Chaque étape se termine par quelque chose de testable et par une mesure des performances.

| # | Étape | Fin de l'étape |
|---|---|---|
| 0 | Mise en place : outils de compilation, compilation pour les 3 systèmes dans la CI | une fenêtre vide compile partout |
| 1 | Prototype, avec feu vert ou arrêt : fenêtre, éditeur, terminal, panneaux déplaçables | objectifs de performance mesurés |
| 2 | Le cœur : explorateur, onglets, `mod-p`, palette, config rechargée à chaud, thèmes, reprise de session, `horus .` | utilisable sans autocomplétion |
| 3 | LSP : installation automatique, autocomplétion, erreurs, survol, définition | on remplace VSCode |
| 4 | Extensions Lua : API, rechargement à chaud, extensions 42, `--check`, `--dump-api` | écrire ses propres extensions |
| 5 | Finitions : animations, transparence, Verdant, git, recherche, découpage, mode zen, icône | — |
| 6 | Distribution : versions automatiques, `install.sh`, installeur Windows, synchronisation, README et SKILL | installation en une commande |

## Développer sur un poste 42

Pas de sudo, et un home d'environ 15 Go (un disque réseau qui suit l'utilisateur d'un poste à l'autre). Rust, le cache de compilation et quelques en-têtes X11 vont dans `/goinfre`, qui n'est qu'un cache jetable :

```sh
sh tools/setup-42.sh     # une fois par poste, ou après un vidage de /goinfre
. tools/env-42.sh        # dans chaque nouveau terminal
cargo run
```

Horus installé ne dépend jamais de `/goinfre`.

## Risques connus

1. **gpui et gpui-kit sont en version 0.x et changent souvent** (gpui-kit sort une version par semaine). On fige les versions et on met à jour volontairement.
2. **Le support Windows de gpui est le plus récent.** La CI compile pour les 3 systèmes depuis l'étape 0.
3. **Le terminal est dessiné par Horus.** Le tenir à 60 images/s en 4K demande du travail.
4. **Un changement de l'API Lua casse les extensions.** L'API a donc un numéro de version dès le départ.
5. **La taille du projet.** Aucune finition avant l'étape 3.
6. **Pas de signature payante :** macOS et Windows affichent un avertissement au premier lancement.
