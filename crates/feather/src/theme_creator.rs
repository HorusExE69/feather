//! The theme creator tab: a color picker (with a palette) for each color of
//! the interface, the editor, the syntax and the terminal, the theme's mode,
//! and the settings that go with the look (smoothness, opacity). It starts
//! from the current theme and saves `themes/<name>.toml` as you go, so the
//! window shows the theme while you make it.

use crate::i18n::{t, tf};
use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        dock::{BasePanel, Panel, PanelEvent},
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::config;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Interface,
    Editor,
    Syntax,
    Terminal,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Interface => "Interface",
            Section::Editor => "Éditeur",
            Section::Syntax => "Coloration du code",
            Section::Terminal => "Terminal",
        }
    }
}

/// (section, key in the theme file, what it colors)
const COLORS: &[(Section, &str, &str)] = &[
    (Section::Interface, "background", "Fond"),
    (Section::Interface, "foreground", "Texte"),
    (Section::Interface, "border", "Bordures"),
    (Section::Interface, "primary.background", "Couleur principale"),
    (Section::Interface, "accent.background", "Ligne choisie (palette, menus)"),
    (Section::Interface, "selection.background", "Sélection"),
    (Section::Interface, "caret", "Curseur"),
    (Section::Interface, "muted.foreground", "Texte discret"),
    (Section::Interface, "popover.background", "Menus et palette"),
    (Section::Interface, "sidebar.background", "Liste de fichiers"),
    (Section::Interface, "tab_bar.background", "Barre d'onglets"),
    (Section::Interface, "tab.active.background", "Onglet actif"),
    (Section::Interface, "status_bar.background", "Barre d'état"),
    (Section::Interface, "list.active.background", "Fichier choisi"),
    (Section::Interface, "danger.background", "Erreurs"),
    (Section::Interface, "warning.background", "Avertissements"),
    (Section::Interface, "success.background", "Succès, lignes ajoutées"),
    (Section::Interface, "info.background", "Informations, lignes modifiées"),
    (Section::Editor, "editor.background", "Fond du code"),
    (Section::Editor, "editor.foreground", "Texte du code"),
    (Section::Editor, "editor.active_line.background", "Ligne du curseur"),
    (Section::Editor, "editor.line_number", "Numéros de ligne"),
    (Section::Editor, "editor.active_line_number", "Numéro de la ligne du curseur"),
    (Section::Syntax, "keyword", "Mots-clés (if, def, return…)"),
    (Section::Syntax, "string", "Chaînes"),
    (Section::Syntax, "comment", "Commentaires"),
    (Section::Syntax, "function", "Fonctions"),
    (Section::Syntax, "type", "Types"),
    (Section::Syntax, "number", "Nombres"),
    (Section::Syntax, "constant", "Constantes"),
    (Section::Syntax, "variable", "Variables"),
    (Section::Syntax, "property", "Champs, propriétés"),
    (Section::Syntax, "operator", "Opérateurs"),
    (Section::Syntax, "punctuation", "Ponctuation"),
    (Section::Syntax, "attribute", "Attributs, décorateurs"),
    (Section::Terminal, "base.red", "Rouge"),
    (Section::Terminal, "base.green", "Vert"),
    (Section::Terminal, "base.yellow", "Jaune"),
    (Section::Terminal, "base.blue", "Bleu"),
    (Section::Terminal, "base.magenta", "Magenta"),
    (Section::Terminal, "base.cyan", "Cyan"),
];

/// The palette offered by every picker: pastels, vivid tones, greys.
const PALETTE: &[u32] = &[
    0xf2a7c3, 0xa8dcc5, 0xb9a7e8, 0xa8d8e8, 0xf5d6a5, 0xd9a0d5, 0x9fd8d0, 0xe58aa8, //
    0xff5370, 0xc3e88d, 0x82aaff, 0xffcb6b, 0xc792ea, 0x89ddff, 0xf78c6c, 0x7fdbca, //
    0x0d0b10, 0x1b1720, 0x252029, 0x3a3240, 0x6b6375, 0x9b91a5, 0xd8cde0, 0xf5f5f5,
];

struct Row {
    section: Section,
    key: &'static str,
    label: &'static str,
    picker: Entity<ColorPickerState>,
}

pub struct ThemeCreator {
    focus_handle: FocusHandle,
    name: Entity<InputState>,
    dark: bool,
    rows: Vec<Row>,
    /// The file last written, so a renamed theme does not leave its old one.
    written: Option<PathBuf>,
    saving: Option<Task<()>>,
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ThemeCreator {
    pub fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let seed = Seed::current(cx);
            let start_name = tf("{} (perso)", &[&seed.name]);
            let name = cx.new(|cx| InputState::new(window, cx).default_value(start_name));
            let mut subscriptions = vec![cx.subscribe(&name, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_save(cx);
                }
            })];
            let mut rows = Vec::new();
            for (section, key, label) in COLORS {
                let value = seed.color(*section, key, cx);
                let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(value));
                subscriptions.push(cx.subscribe(&picker, |this: &mut Self, _, _: &ColorPickerEvent, cx| this.schedule_save(cx)));
                rows.push(Row { section: *section, key, label, picker });
            }
            Self {
                focus_handle: cx.focus_handle(),
                name,
                dark: seed.dark,
                rows,
                written: None,
                saving: None,
                message: None,
                _subscriptions: subscriptions,
            }
        })
    }

    fn theme_name(&self, cx: &App) -> String {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() { t("Mon thème").into() } else { name }
    }

    /// The theme file's text.
    pub(crate) fn to_toml(&self, cx: &App) -> String {
        let mut colors = String::new();
        let mut editor = String::new();
        let mut syntax = String::new();
        for row in &self.rows {
            let Some(color) = row.picker.read(cx).value() else { continue };
            let hex = hex(color);
            match row.section {
                Section::Interface | Section::Terminal => colors.push_str(&format!("{:?} = \"{hex}\"\n", row.key)),
                Section::Editor => editor.push_str(&format!("{:?} = \"{hex}\"\n", row.key)),
                Section::Syntax => syntax.push_str(&format!("{:?} = {{ color = \"{hex}\" }}\n", row.key)),
            }
        }
        // The terminal's bright colors: a little lighter.
        for row in self.rows.iter().filter(|r| r.section == Section::Terminal) {
            if let Some(color) = row.picker.read(cx).value() {
                let light = Hsla { l: (color.l + 0.08).min(0.95), ..color };
                colors.push_str(&format!("\"{}.light\" = \"{}\"\n", row.key, hex(light)));
            }
        }
        format!(
            "# Made with Feather's theme creator (palette: \"Créer un thème\").\n\
             name = {:?}\nmode = \"{}\"\n\n[colors]\n{colors}\n[highlight]\n{editor}\n[highlight.syntax]\n{syntax}",
            self.theme_name(cx),
            if self.dark { "dark" } else { "light" },
        )
    }

    /// Saves 300 ms after the last change, and shows the theme.
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            this.update(cx, |this, cx| this.save(cx)).ok();
        }));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = config::loaded_dir(cx) else { return };
        let name = self.theme_name(cx);
        let path = dir.join("themes").join(format!("{}.toml", file_name(&name)));
        let written = std::fs::create_dir_all(dir.join("themes")).and_then(|_| std::fs::write(&path, self.to_toml(cx)));
        if let Err(e) = written {
            self.message = Some(tf("Impossible d'écrire {} : {}", &[&path.display().to_string(), &e.to_string()]));
            cx.notify();
            return;
        }
        if let Some(old) = self.written.replace(path.clone()).filter(|old| *old != path) {
            let _ = std::fs::remove_file(old);
        }
        config::reload_themes(cx);
        if cx.global::<config::Settings>().theme != name {
            if let Err(e) = config::set_setting(&["theme"], toml_edit::value(name.as_str()), cx) {
                self.message = Some(e);
            }
        }
        self.message = Some(tf("Enregistré dans {}", &[&path.display().to_string()]));
        cx.notify();
    }
}

/// `#rrggbb`, or `#rrggbbaa` when see-through.
fn hex(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let (r, g, b, a) = (byte(c.r), byte(c.g), byte(c.b), byte(c.a));
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

pub(crate) fn parse_hex(text: &str) -> Option<Hsla> {
    let digits = text.trim().trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(rgb(value).into()),
        8 => Some(rgba(value).into()),
        _ => None,
    }
}

/// A file name for a theme name: lowercase letters, digits and dashes.
fn file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "theme".into() } else { out }
}

/// Where the first colors come from: the current theme's file values when
/// it has one, else the colors on screen.
struct Seed {
    name: String,
    dark: bool,
    file: Option<toml::Value>,
}

impl Seed {
    fn current(cx: &App) -> Seed {
        let wanted = cx.global::<config::Settings>().theme.clone();
        let config = cx
            .try_global::<config::Themes>()
            .and_then(|themes| themes.0.iter().find(|t| t.name.as_ref() == wanted).cloned());
        let dark = cx.theme().mode.is_dark();
        match config {
            Some(config) => Seed {
                name: config.name.to_string(),
                dark,
                file: toml::Value::try_from(&*config).ok(),
            },
            None => Seed { name: if dark { t("Sombre").into() } else { t("Clair").into() }, dark, file: None },
        }
    }

    fn color(&self, section: Section, key: &str, cx: &App) -> Hsla {
        let from_file = self.file.as_ref().and_then(|file| {
            let text = match section {
                Section::Interface | Section::Terminal => file.get("colors")?.get(key)?.as_str()?,
                Section::Editor => file.get("highlight")?.get(key)?.as_str()?,
                Section::Syntax => file.get("highlight")?.get("syntax")?.get(key)?.get("color")?.as_str()?,
            };
            parse_hex(text)
        });
        from_file.unwrap_or_else(|| on_screen(section, key, cx))
    }
}

/// The color the window uses now for `key`.
fn on_screen(section: Section, key: &str, cx: &App) -> Hsla {
    let theme = cx.theme();
    let opaque = |c: Hsla| Hsla { a: 1., ..c };
    let highlight = &theme.highlight_theme;
    match section {
        Section::Syntax => highlight.style(key).and_then(|s| s.color).unwrap_or(theme.foreground),
        Section::Editor => {
            let style = &highlight.style;
            match key {
                "editor.background" => style.editor_background,
                "editor.foreground" => style.editor_foreground,
                "editor.active_line.background" => style.editor_active_line,
                "editor.line_number" => style.editor_line_number,
                "editor.active_line_number" => style.editor_active_line_number,
                _ => None,
            }
            .unwrap_or(theme.foreground)
        }
        _ => match key {
            // Transparency makes these see-through on screen: opaque here.
            "background" => opaque(theme.background),
            "foreground" => theme.foreground,
            "border" => theme.border,
            "primary.background" => theme.primary,
            "accent.background" => theme.accent,
            "selection.background" => theme.selection,
            "caret" => theme.caret,
            "muted.foreground" => theme.muted_foreground,
            "popover.background" => theme.popover,
            "sidebar.background" => opaque(theme.sidebar),
            "tab_bar.background" => opaque(theme.tab_bar),
            "tab.active.background" => opaque(theme.tab_active),
            "status_bar.background" => opaque(theme.status_bar),
            "list.active.background" => theme.list_active,
            "danger.background" => theme.danger,
            "warning.background" => theme.warning,
            "success.background" => theme.success,
            "info.background" => theme.info,
            "base.red" => theme.red,
            "base.green" => theme.green,
            "base.yellow" => theme.yellow,
            "base.blue" => theme.blue,
            "base.magenta" => theme.magenta,
            "base.cyan" => theme.cyan,
            _ => theme.foreground,
        },
    }
}

impl BasePanel for ThemeCreator {
    fn panel_name(&self) -> &'static str {
        "ThemeCreator"
    }
}

impl Panel for ThemeCreator {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(t("Créateur de thème").into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t("Créateur de thème")
    }
}

impl EventEmitter<PanelEvent> for ThemeCreator {}

impl Focusable for ThemeCreator {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ThemeCreator {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let palette: Vec<Hsla> = PALETTE.iter().map(|c| rgb(*c).into()).collect();
        let settings = cx.global::<config::Settings>();
        let (animations, opacity) = (settings.ui.animations(), settings.ui.opacity.unwrap_or(1.));

        let heading = |text: &'static str| div().pt_4().pb_1().text_lg().child(text);
        let mut body = div()
            .id("theme-creator")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xl().child(t("Créateur de thème")))
            .child(div().text_sm().text_color(muted).child(
                "Chaque changement est enregistré dans le dossier themes/ et appliqué tout de suite. \
                 Pour revenir en arrière, choisis un autre thème dans les réglages.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(200.)).child(t("Nom du thème")))
                    .child(div().w(px(320.)).child(Input::new(&self.name))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(200.)).child(t("Mode")))
                    .child(
                        Button::new("mode-dark").label(t("Sombre")).small().when(self.dark, |b| b.primary()).when(!self.dark, |b| b.ghost()).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.dark = true;
                                this.schedule_save(cx);
                            }),
                        ),
                    )
                    .child(
                        Button::new("mode-light").label(t("Clair")).small().when(!self.dark, |b| b.primary()).when(self.dark, |b| b.ghost()).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.dark = false;
                                this.schedule_save(cx);
                            }),
                        ),
                    ),
            );

        // The look's settings (settings.toml, they apply whatever the theme).
        body = body
            .child(heading(t("Effets")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(200.)).child(t("Fluidité")))
                    .child(Switch::new("theme-animations").checked(animations).on_click(|on, _, cx| {
                        let _ = config::set_setting(&["ui", "animations"], toml_edit::value(*on), cx);
                    }))
                    .child(div().text_sm().text_color(muted).child(t("curseur, défilement et panneaux qui glissent"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(200.)).child(t("Opacité de la fenêtre")))
                    .child(Button::new("opacity-down").label("−").small().ghost().on_click(move |_, _, cx| {
                        let value = ((opacity - 0.05).max(0.2) * 100.).round() / 100.;
                        let _ = config::set_setting(&["ui", "opacity"], toml_edit::value(value as f64), cx);
                    }))
                    .child(div().w(px(48.)).text_center().child(format!("{:.0} %", opacity * 100.)))
                    .child(Button::new("opacity-up").label("+").small().ghost().on_click(move |_, _, cx| {
                        let value = ((opacity + 0.05).min(1.) * 100.).round() / 100.;
                        let _ = config::set_setting(&["ui", "opacity"], toml_edit::value(value as f64), cx);
                    }))
                    .child(div().text_sm().text_color(muted).child(t("s'applique aux nouvelles fenêtres"))),
            );

        let mut section = None;
        for (ix, row) in self.rows.iter().enumerate() {
            if section != Some(row.section) {
                section = Some(row.section);
                body = body.child(heading(t(row.section.title())));
            }
            let value = row.picker.read(cx).value().map(hex).unwrap_or_default();
            body = body.child(
                div()
                    .id(("theme-row", ix))
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .child(div().w(px(260.)).child(t(row.label)))
                    // A thin frame: a swatch of the background's color would
                    // vanish into it.
                    .child(
                        div()
                            .p(px(1.))
                            .rounded_sm()
                            .border_1()
                            .border_color(muted)
                            .child(ColorPicker::new(&row.picker).featured_colors(palette.clone()).small()),
                    )
                    .child(div().text_sm().text_color(muted).child(value))
                    .child(div().text_xs().text_color(muted).child(row.key)),
            );
        }
        if let Some(message) = &self.message {
            body = body.child(div().pt_4().text_sm().text_color(muted).child(message.clone()));
        }
        body.track_focus(&self.focus_handle)
    }
}

#[cfg(test)]
mod tests {
    use super::{file_name, hex, parse_hex};

    #[test]
    fn colors_go_to_hex_and_back() {
        for text in ["#1b1720", "#f2a7c3", "#b9a7e855"] {
            assert_eq!(hex(parse_hex(text).unwrap()), text);
        }
        assert!(parse_hex("nope").is_none());
    }

    #[test]
    fn theme_names_become_file_names() {
        assert_eq!(file_name("Verdant (perso)"), "verdant-perso");
        assert_eq!(file_name("  "), "theme");
        assert_eq!(file_name("Nuit d'été"), "nuit-d-t");
    }
}
