# Actions et raccourcis

`keymap.toml` (dans la config) a quatre sections : `[global]`, `[editor]` (le code a le focus), `[terminal]`, `[explorer]`. Format : `"touches" = "action"`. `mod` vaut `cmd` sous macOS et `ctrl` ailleurs. Un raccourci en deux temps : `"ctrl-k z"`. Une action vide désactive le raccourci : `"ctrl-b" = ""`. Les lignes de `keymap.toml` passent avant les touches par défaut et celles des extensions.

## feather (n'importe où)

| Action | Touches par défaut |
|---|---|
| `feather::ToggleTerminal` | ctrl-` |
| `feather::TerminalToFileFolder` | alt-t |
| `feather::OpenFileFinder` | ctrl-p |
| `feather::OpenCommands` | ctrl-shift-p |
| `feather::GoToLine` | ctrl-g (éditeur) |
| `feather::OpenSettings` | ctrl-, |
| `feather::OpenExtensions` | ctrl-shift-x |
| `feather::ToggleExplorer` | ctrl-b |
| `feather::FocusExplorer` | ctrl-shift-e |
| `feather::FocusGroup1` … `FocusGroup4` | ctrl-1 … ctrl-4 |
| `feather::OpenBeside` / `OpenBelow` | ctrl-\ / ctrl-shift-\ |
| `feather::NextTab` / `PreviousTab` | ctrl-tab / ctrl-shift-tab (aussi ctrl-pagedown / ctrl-pageup) |
| `feather::CloseTab` | ctrl-w (éditeur) |
| `feather::ZoomIn` / `ZoomOut` / `ResetZoom` | ctrl-= / ctrl-- / ctrl-0 |
| `feather::MovePanelLeft` / `Right` / `Down` / `Center` | ctrl-shift-flèche (terminal, liste de fichiers) |
| `feather::Quit` | ctrl-q |
| `feather::OpenSettingsFile`, `OpenKeymap`, `CreatePreset`, `OpenPreset`, `InstallLanguageServer`, `ToggleErrorArrows`, `FocusEditor` | palette seulement |

## editor (le code a le focus)

| Action | Touches par défaut |
|---|---|
| `editor::Save` | ctrl-s |
| `editor::ToggleComment` | ctrl-/ |
| `editor::MoveLineUp` / `MoveLineDown` | alt-up / alt-down |
| `editor::DuplicateLine` | ctrl-shift-d |
| `editor::DeleteLine` | ctrl-shift-k |
| `editor::SelectLine` | ctrl-l |
| `editor::SelectNextOccurrence` | ctrl-d |
| `editor::AcceptCompletion` | tab (prend la proposition de l'autocomplétion) |
| `editor::NextProblem` / `PreviousProblem` | f8 / shift-f8 |

L'autocomplétion manuelle (`ctrl-space`) et aller à la définition (`f12`, ou ctrl-clic) sont des actions de l'éditeur de gpui-kit.

## explorer (la liste de fichiers a le focus)

| Action | Touches |
|---|---|
| `explorer::SelectPrevious` / `SelectNext` | up / down |
| `explorer::Expand` / `Collapse` | right / left |
| `explorer::Open` | enter |
