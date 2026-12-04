//! The settings page (ctrl-,): every setting of settings.toml, edited in
//! place with gpui-kit's settings view. Each change is written into
//! settings.toml, comments kept, and applied at once: the file stays the
//! only source of truth, so editing it by hand or here is the same.

use crate::i18n::{t, tf};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
        setting::{NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, Settings as SettingsView},
    },
    *,
};

use crate::{
    config::{self, ConfigErrors, Settings, Themes},
    workspace::Workspace,
};

pub struct SettingsPanel {
    focus_handle: FocusHandle,
    /// The action waiting for its new keys, with its keymap.toml section.
    recording: Option<(SharedString, &'static str)>,
    _interceptor: Option<Subscription>,
}

impl SettingsPanel {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self { focus_handle: cx.focus_handle(), recording: None, _interceptor: None })
    }

    /// "Modifier": the next key pressed (anywhere) becomes the action's
    /// shortcut; it is caught before any binding, so it triggers nothing.
    pub fn start_recording(&mut self, action: SharedString, section: &'static str, cx: &mut Context<Self>) {
        self.recording = Some((action, section));
        let this = cx.entity().downgrade();
        self._interceptor = Some(cx.intercept_keystrokes(move |event, _, cx| {
            let Some(panel) = this.upgrade() else { return };
            if panel.read(cx).recording.is_none() || event.keystroke.is_modifier_key() {
                return;
            }
            cx.stop_propagation();
            let keystroke = event.keystroke.clone();
            panel.update(cx, |p, cx| p.finish_recording(keystroke, cx));
        }));
        cx.notify();
    }

    fn finish_recording(&mut self, keystroke: Keystroke, cx: &mut Context<Self>) {
        let Some((action, section)) = self.recording.take() else { return };
        let plain_escape = keystroke.key == "escape" && !keystroke.modifiers.modified();
        if !plain_escape {
            let keys = keystroke.unparse(config::host_os());
            if let Err(e) = config::rebind(&action, section, &keys, cx) {
                cx.global_mut::<ConfigErrors>().keymap = Some(format!("keymap.toml : {e}"));
            }
        }
        // Dropped after this keystroke is done being intercepted.
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            this.update(cx, |p, _| p._interceptor = None).ok();
        });
        cx.notify();
    }
}

/// Writes one setting; a refused value (it should not happen from the
/// page) shows in the status bar like a mistake in the file.
fn set(keys: &'static [&'static str], value: toml_edit::Item, cx: &mut App) {
    if let Err(e) = config::set_setting(keys, value, cx) {
        cx.global_mut::<ConfigErrors>().settings = Some(format!("settings.toml : {e}"));
    }
}

fn settings(cx: &App) -> &Settings {
    cx.global::<Settings>()
}

fn number(min: f64, max: f64, step: f64) -> NumberFieldOptions {
    NumberFieldOptions { min, max, step }
}

fn font_family(keys: &'static [&'static str], read: fn(&Settings) -> &String) -> SettingField<SharedString> {
    SettingField::input(
        move |cx| read(settings(cx)).clone().into(),
        move |value: SharedString, cx| set(keys, toml_edit::value(value.as_ref()), cx),
    )
}

fn appearance_page(cx: &App) -> SettingPage {
    let mut options: Vec<(SharedString, SharedString)> =
        vec![("dark".into(), t("Sombre").into()), ("light".into(), t("Clair").into()), ("system".into(), t("Comme le système").into())];
    // The built-in and themes-folder themes, by name.
    for name in cx.try_global::<Themes>().map(|t| t.names()).unwrap_or_default() {
        options.push((name.clone(), name));
    }
    let theme = SettingField::scrollable_dropdown(
        options,
        |cx| settings(cx).theme.clone().into(),
        |value: SharedString, cx| set(&["theme"], toml_edit::value(value.as_ref()), cx),
    );
    let ui_size = SettingField::number_input(
        number(10., 28., 1.),
        |cx| {
            // Without a size of our own, the theme's original one.
            settings(cx).ui.font_size.unwrap_or(config::ui_default_font_size(cx)) as f64
        },
        |value, cx| set(&["ui", "font_size"], toml_edit::value(value), cx),
    );
    let zoom = SettingField::number_input(
        number(-6., 20., 1.),
        |cx| settings(cx).ui.zoom as f64,
        |value, cx| set(&["ui", "zoom"], toml_edit::value(value as i64), cx),
    );
    let opacity = SettingField::number_input(
        number(0.2, 1., 0.05),
        |cx| settings(cx).ui.opacity.unwrap_or(1.) as f64,
        |value, cx| set(&["ui", "opacity"], toml_edit::value((value * 100.).round() / 100.), cx),
    );
    let animations = SettingField::switch(
        |cx| settings(cx).ui.animations(),
        |on, cx| set(&["ui", "animations"], toml_edit::value(on), cx),
    );
    // Each language in its own words, so that it can be found in any.
    let language = SettingField::dropdown(
        vec![("fr".into(), "Français".into()), ("en".into(), "English".into()), ("system".into(), t("Comme le système").into())],
        |cx| settings(cx).ui.language.clone().unwrap_or_else(|| "fr".into()).into(),
        |value: SharedString, cx| set(&["ui", "language"], toml_edit::value(value.as_ref()), cx),
    );
    SettingPage::new(t("Apparence")).group(
        SettingGroup::new()
            .item(SettingItem::new(t("Langue"), language).description(t("La langue de l'interface. Les fenêtres déjà ouvertes gardent certains noms jusqu'à leur réouverture.")))
            .item(SettingItem::new(t("Thème"), theme).description(t("Sombre, clair, comme le système, ou un thème (Verdant, ou les tiens dans themes/).")))
            .item(SettingItem::new(t("Taille du texte de l'interface"), ui_size).description(t("Onglets, explorateur, palette.")))
            .item(SettingItem::new(t("Opacité de la fenêtre"), opacity).description(t("1 : opaque. En dessous, on voit à travers ; les menus et la palette restent opaques.")))
            .item(SettingItem::new(t("Animations"), animations).description(t("Curseur, ouverture des régions et défilement fluides ; transitions des menus.")))
            .item(SettingItem::new(t("Zoom du code"), zoom).description(t("Agrandit le texte de l'éditeur de 1 px par cran (ctrl-= / ctrl-- / ctrl-0)."))),
    )
}

fn editor_page() -> SettingPage {
    let size = SettingField::number_input(
        number(8., 40., 1.),
        |cx| settings(cx).editor.font_size as f64,
        |value, cx| set(&["editor", "font_size"], toml_edit::value(value), cx),
    );
    let autosave = SettingField::switch(
        |cx| settings(cx).editor.autosave_delay_ms > 0,
        |on, cx| set(&["editor", "autosave_delay_ms"], toml_edit::value(if on { 1000 } else { 0 }), cx),
    );
    let arrows = SettingField::switch(
        |cx| settings(cx).editor.error_arrows,
        |on, cx| set(&["editor", "error_arrows"], toml_edit::value(on), cx),
    );
    let delay = SettingField::number_input(
        number(100., 10_000., 100.),
        |cx| settings(cx).editor.autosave_delay_ms.max(100) as f64,
        |value, cx| set(&["editor", "autosave_delay_ms"], toml_edit::value(value as i64), cx),
    );
    let tabs = SettingField::dropdown(
        vec![
            ("normal".into(), t("Un onglet par fichier").into()),
            ("preview".into(), t("Aperçu (comme VSCode)").into()),
            ("collapsed".into(), t("Repliés sur le côté").into()),
            ("compact".into(), t("Compacts en haut (nom au survol)").into()),
        ],
        |cx| {
            match settings(cx).tabs.mode {
                config::TabMode::Normal => "normal",
                config::TabMode::Preview => "preview",
                config::TabMode::Collapsed => "collapsed",
                config::TabMode::Compact => "compact",
            }
            .into()
        },
        |value: SharedString, cx| set(&["tabs", "mode"], toml_edit::value(value.as_ref()), cx),
    );
    let accept = SettingField::dropdown(
        vec![("tab".into(), "Tab".into()), ("enter".into(), t("Entrée").into()), ("both".into(), t("Tab ou Entrée").into())],
        |cx| {
            match settings(cx).editor.accept_completion {
                config::AcceptCompletion::Tab => "tab",
                config::AcceptCompletion::Enter => "enter",
                config::AcceptCompletion::Both => "both",
            }
            .into()
        },
        |value: SharedString, cx| set(&["editor", "accept_completion"], toml_edit::value(value.as_ref()), cx),
    );
    let whitespace = SettingField::dropdown(
        vec![
            ("selection".into(), t("Dans la sélection").into()),
            ("always".into(), t("Toujours").into()),
            ("never".into(), t("Jamais").into()),
        ],
        |cx| {
            match settings(cx).editor.whitespace {
                config::Whitespace::Selection => "selection",
                config::Whitespace::Always => "always",
                config::Whitespace::Never => "never",
            }
            .into()
        },
        |value: SharedString, cx| set(&["editor", "whitespace"], toml_edit::value(value.as_ref()), cx),
    );
    let python_formatter = SettingField::dropdown(
        vec![
            ("auto".into(), t("Automatique").into()),
            ("autopep8".into(), "autopep8".into()),
            ("ruff".into(), "ruff".into()),
            ("black".into(), "black".into()),
        ],
        |cx| {
            match settings(cx).editor.python_formatter {
                config::PythonFormatter::Auto => "auto",
                config::PythonFormatter::Autopep8 => "autopep8",
                config::PythonFormatter::Ruff => "ruff",
                config::PythonFormatter::Black => "black",
            }
            .into()
        },
        |value: SharedString, cx| set(&["editor", "python_formatter"], toml_edit::value(value.as_ref()), cx),
    );
    let breadcrumbs = SettingField::switch(
        |cx| settings(cx).editor.breadcrumbs,
        |on, cx| set(&["editor", "breadcrumbs"], toml_edit::value(on), cx),
    );
    let rounded = SettingField::switch(
        |cx| settings(cx).editor.rounded_selection,
        |on, cx| set(&["editor", "rounded_selection"], toml_edit::value(on), cx),
    );
    SettingPage::new(t("Éditeur")).group(
        SettingGroup::new()
            .item(SettingItem::new(t("Onglets"), tabs).description(
                t("Aperçu : un clic simple ouvre un aperçu remplacé par le suivant. Repliés : une bande sur le côté, au survol. Compacts : seul l'onglet actif montre son nom, les autres au survol."),
            ))
            .item(SettingItem::new("Police", font_family(&["editor", "font_family"], |s| &s.editor.font_family)))
            .item(SettingItem::new(t("Taille"), size))
            .item(SettingItem::new(t("Sauvegarde automatique"), autosave).description(t("Enregistre tout seul après la dernière frappe.")))
            .item(SettingItem::new(t("Délai de sauvegarde (ms)"), delay))
            .item(SettingItem::new(t("Barre de contexte"), breadcrumbs).description(t("Au-dessus du code : le fichier, puis la classe et la fonction où est le curseur.")))
            .item(SettingItem::new(t("Sélection arrondie"), rounded).description(t("Les coins de la sélection arrondis.")))
            .item(SettingItem::new(t("Espaces et tabulations visibles"), whitespace).description(t("Un point pour chaque espace, ⇥ pour chaque tabulation.")))
            .item(SettingItem::new(t("Formateur Python"), python_formatter).description(
                t("shift-alt-f. Automatique : le premier installé de autopep8 (PEP 8, ce que vérifie flake8), ruff et black."),
            ))
            .item(SettingItem::new(t("Flèches d'erreurs"), arrows).description(
                t("En haut et en bas du code, pour les erreurs hors de l'écran : plus à droite, plus loin."),
            ))
            .item(SettingItem::new(t("Prendre la complétion"), accept).description(
                t("Tab : Entrée va à la ligne. La touche de Tab se change dans Raccourcis (« Prendre la complétion »)."),
            )),
    )
}

fn terminal_page() -> SettingPage {
    let size = SettingField::number_input(
        number(8., 40., 1.),
        |cx| settings(cx).terminal.font_size as f64,
        |value, cx| set(&["terminal", "font_size"], toml_edit::value(value), cx),
    );
    SettingPage::new("Terminal").group(
        SettingGroup::new()
            .item(SettingItem::new("Police", font_family(&["terminal", "font_family"], |s| &s.terminal.font_family)))
            .item(SettingItem::new(t("Taille"), size)),
    )
}

fn sync_page() -> SettingPage {
    let repo = SettingField::input(
        |cx| settings(cx).sync.repo.clone().unwrap_or_default().into(),
        |value: SharedString, cx| set(&["sync", "repo"], toml_edit::value(value.trim()), cx),
    );
    SettingPage::new(t("Synchronisation")).group(
        SettingGroup::new().item(SettingItem::new(t("Dépôt git privé"), repo).description(t(
            "Vide au départ, par exemple git@github.com:toi/feather-config.git. La config y part 30 s après chaque modification et revient au lancement ; sur une autre machine, celle du dépôt remplace la sienne (l'ancienne est gardée de côté). Vide : pas de synchronisation.",
        ))),
    )
}

/// Languages listed on the indentation page: their key in settings.toml and
/// their name.
const LANGUAGES: &[(&[&str; 2], &str)] = &[
    (&["indent", "default"], "Par défaut (les autres langages)"),
    (&["indent", "c"], "C"),
    (&["indent", "cpp"], "C++"),
    (&["indent", "python"], "Python"),
    (&["indent", "rust"], "Rust"),
    (&["indent", "bash"], "Shell"),
    (&["indent", "make"], "Makefile"),
    (&["indent", "markdown"], "Markdown"),
    (&["indent", "toml"], "TOML"),
];

/// The indentation choices: "tabs:4", "spaces:2"...
fn indent_options() -> Vec<(SharedString, SharedString)> {
    let mut options = Vec::new();
    for (kind, label) in [("tabs", t("Tabulation")), ("spaces", t("Espaces"))] {
        for width in [2, 4, 8] {
            options.push((format!("{kind}:{width}").into(), format!("{label} ({width})").into()));
        }
    }
    options
}

fn indentation_page() -> SettingPage {
    let mut group = SettingGroup::new();
    for &(keys, label) in LANGUAGES {
        let language = keys[1];
        let field = SettingField::dropdown(
            indent_options(),
            move |cx| {
                let indent = settings(cx).indent(language);
                let kind = if indent.hard_tabs { "tabs" } else { "spaces" };
                format!("{kind}:{}", indent.tab_size).into()
            },
            move |value: SharedString, cx| {
                let Some((kind, width)) = value.split_once(':') else { return };
                let Ok(width) = width.parse::<i64>() else { return };
                let mut table = toml_edit::InlineTable::new();
                table.insert(kind, width.into());
                set(keys, toml_edit::value(table), cx);
            },
        );
        group = group.item(SettingItem::new(t(label), field));
    }
    SettingPage::new(t("Indentation")).group(group)
}

/// One row per action: its name, its keys, "Modifier" and "Défaut".
/// The language servers: installing, updating, removing; whether they
/// install by themselves.
fn servers_page(this: WeakEntity<SettingsPanel>) -> SettingPage {
    let auto = SettingField::dropdown(
        vec![
            ("always".into(), t("Tout seul, au premier fichier").into()),
            ("ask".into(), t("Quand je le demande").into()),
            ("never".into(), t("Jamais").into()),
        ],
        |cx| {
            match settings(cx).lsp.auto_install {
                config::AutoInstall::Always => "always",
                config::AutoInstall::Ask => "ask",
                config::AutoInstall::Never => "never",
            }
            .into()
        },
        |value: SharedString, cx| set(&["lsp", "auto_install"], toml_edit::value(value.as_ref()), cx),
    );
    let mut group = SettingGroup::new().item(SettingItem::new(t("Installation"), auto).description(
        t("Sans sudo, dans le dossier de données de Feather. Les serveurs trouvés sur le système servent aussi."),
    ));
    for spec in crate::lsp::servers::SERVERS {
        let this = this.clone();
        group = group.item(SettingItem::render(move |_, _, cx| {
            let muted = cx.theme().muted_foreground;
            let status = crate::lsp::server_rows(cx)
                .into_iter()
                .find(|(s, _)| s.name == spec.name)
                .map(|(_, status)| status)
                .unwrap_or_default();
            let installed = status.starts_with(t("installé par Feather"));
            let running = status == t("installation…");
            let languages = if spec.languages.is_empty() { t("outil").to_string() } else { spec.languages.join(", ") };
            let (install_this, remove_this) = (this.clone(), this.clone());
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .py_1()
                .child(
                    div()
                        .flex_1()
                        .child(spec.name)
                        .child(div().text_sm().text_color(muted).child(format!("{languages} · {status}"))),
                )
                .children((!running).then(|| {
                    Button::new(SharedString::from(format!("install-{}", spec.name)))
                        .label(if installed { t("Mettre à jour").to_string() } else { tf("Installer ({})", &[spec.size]) })
                        .small()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            crate::lsp::install_server(spec.name, cx);
                            install_this.update(cx, |_, cx| cx.notify()).ok();
                        })
                }))
                .children((installed && !running).then(|| {
                    Button::new(SharedString::from(format!("remove-{}", spec.name)))
                        .label(t("Supprimer"))
                        .small()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            if let Err(e) = crate::lsp::remove_server(spec.name, cx) {
                                cx.global_mut::<ConfigErrors>().settings = Some(format!("{} : {e}", spec.name));
                            }
                            remove_this.update(cx, |_, cx| cx.notify()).ok();
                        })
                }))
        }));
    }
    SettingPage::new(t("Serveurs de langage")).group(group)
}

fn shortcuts_page(this: WeakEntity<SettingsPanel>, recording: Option<SharedString>, cx: &App) -> SettingPage {
    let mut group = SettingGroup::new();
    for command in Workspace::shortcut_commands() {
        let action: SharedString = command.action.name().into();
        let section = config::default_binding(&action, cx).map(|(s, _)| s).unwrap_or("global");
        let label = command.label.clone();
        let is_recording = recording.as_ref() == Some(&action);
        let this = this.clone();
        group = group.item(SettingItem::render(move |_, _, cx| {
            let theme = cx.theme();
            let (muted, border) = (theme.muted_foreground, theme.border);
            let keys = config::current_keys(&action, section, cx);
            let rebound = config::is_rebound(&action, section, cx);
            let (edit_this, reset_this) = (this.clone(), this.clone());
            let (edit_action, reset_action) = (action.clone(), action.clone());
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .py_1()
                .child(div().flex_1().child(label.clone()))
                .child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .border_1()
                        .border_color(border)
                        .font_family("JetBrainsMono Nerd Font")
                        .text_sm()
                        .text_color(if keys.is_some() { theme.foreground } else { muted })
                        .child(match (is_recording, keys) {
                            (true, _) => SharedString::from(t("appuie sur une touche… (Échap : annuler)")),
                            (false, Some(keys)) => keys.into(),
                            (false, None) => t("aucun").into(),
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("edit-{edit_action}")))
                        .label(t("Modifier"))
                        .small()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            let action = edit_action.clone();
                            edit_this.update(cx, |p, cx| p.start_recording(action, section, cx)).ok();
                        }),
                )
                .children(rebound.then(|| {
                    Button::new(SharedString::from(format!("reset-{reset_action}")))
                        .label(t("Défaut"))
                        .small()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            if let Err(e) = config::reset_binding(&reset_action, section, cx) {
                                cx.global_mut::<ConfigErrors>().keymap = Some(format!("keymap.toml : {e}"));
                            }
                            reset_this.update(cx, |_, cx| cx.notify()).ok();
                        })
                }))
        }));
    }
    SettingPage::new(t("Raccourcis")).group(group)
}

impl BasePanel for SettingsPanel {
    fn panel_name(&self) -> &'static str {
        "Settings"
    }
}

impl Panel for SettingsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(t("Réglages").into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t("Réglages")
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for SettingsPanel {}

impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let recording = self.recording.as_ref().map(|(a, _)| a.clone());
        let mut pages =
            vec![appearance_page(cx), editor_page(), terminal_page(), indentation_page(), servers_page(this.clone()), sync_page()];
        // With a preset (feather --speed), say where the changes go.
        if let Some(name) = config::active_preset(cx) {
            let note: SharedString =
                tf("Preset --{} actif : les changements vont dans presets/{}.toml.", &[&name, &name]).into();
            pages = pages.into_iter().map(|page| page.description(note.clone())).collect();
        }
        pages.push(shortcuts_page(this, recording, cx));
        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .child(SettingsView::new("feather-settings").sidebar_width(px(200.)).pages(pages))
    }
}
