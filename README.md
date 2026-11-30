# Horus

Un éditeur de code rapide, minimaliste et entièrement personnalisable, pour Linux, macOS et Windows.

> **État : étape 0 sur 6.** Pour l'instant, Horus n'est qu'une fenêtre vide qui sert à vérifier la compilation sur les trois systèmes. La conception complète et la feuille de route sont dans [docs/DESIGN.md](docs/DESIGN.md).

## Compiler Horus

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

`/goinfre` ne sert que de cache de compilation. Le Horus installé n'en dépendra pas.

## Licence

[MIT](LICENSE)
