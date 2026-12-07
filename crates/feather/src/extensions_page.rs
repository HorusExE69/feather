//! The Extensions tab (ctrl-shift-x): every extension, what it does and a
//! button to turn it on or off; a click on one opens its page (description,
//! guide, commands and keys, where it comes from, its error if any). A tab
//! of its own, like a file, not a page of the settings.

use crate::i18n::t;
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    config,
    extensions::{Extensions, Info, OptionInfo, Origin},
};

pub struct ExtensionsPanel {
    focus_handle: FocusHandle,
    /// The extension whose page is open, if one is.
    pub(crate) selected: Option<String>,
    /// The fields of the open page's options, by option name, with the
    /// value they were last filled with.
    fields: Vec<(String, Entity<InputState>, String)>,
    /// The extension the fields are for.
    fields_for: Option<String>,
    _fields: Vec<Subscription>,
}

impl ExtensionsPanel {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self { focus_handle: cx.focus_handle(), selected: None, fields: Vec::new(), fields_for: None, _fields: Vec::new() })
    }

    /// One field per option of `info`, made once per page, refilled when
    /// the value changed elsewhere (settings.toml edited) and it is not
    /// being typed in.
    fn sync_fields(&mut self, info: &Info, window: &mut Window, cx: &mut Context<Self>) {
        if self.fields_for.as_deref() != Some(info.name.as_str())
            || self.fields.iter().map(|(k, ..)| k.as_str()).ne(info.options.iter().map(|o| o.key.as_str()))
        {
            self.fields.clear();
            self._fields.clear();
            for option in &info.options {
                let shown = option.value.shown();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(shown.clone()));
                let (extension, key) = (info.name.clone(), option.key.clone());
                self._fields.push(cx.subscribe_in(&input, window, move |this: &mut Self, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        let text = input.read(cx).value().to_string();
                        this.save_option(&extension, &key, &text, window, cx);
                    }
                }));
                self.fields.push((option.key.clone(), input, shown));
            }
            self.fields_for = Some(info.name.clone());
            return;
        }
        for (option, (_, input, last)) in info.options.iter().zip(self.fields.iter_mut()) {
            let shown = option.value.shown();
            if *last != shown && !input.focus_handle(cx).is_focused(window) {
                input.update(cx, |i, cx| i.set_value(shown.clone(), window, cx));
                *last = shown;
            }
        }
    }

    /// Writes an option to settings.toml ([extensions.options.<name>]); a
    /// value not of its type is put back as it was. Its default removes it.
    fn save_option(&mut self, extension: &str, key: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(option) = cx
            .try_global::<Extensions>()
            .and_then(|x| x.infos().find(|i| i.name == extension).and_then(|i| i.options.iter().find(|o| o.key == key)).cloned())
        else {
            return;
        };
        let Some(value) = option.value.parse_like(text) else {
            if let Some((_, input, _)) = self.fields.iter().find(|(k, ..)| k == key) {
                input.update(cx, |i, cx| i.set_value(option.value.shown(), window, cx));
            }
            return;
        };
        if value == option.value {
            return;
        }
        if let Err(e) = config::set_setting(&["extensions", "options", extension, key], value.to_toml(), cx) {
            cx.global_mut::<config::ConfigErrors>().settings = Some(e);
        }
        cx.notify();
    }

    fn render_option(&self, option: &OptionInfo, cx: &App) -> Option<Div> {
        let (_, input, _) = self.fields.iter().find(|(k, ..)| *k == option.key)?;
        let muted = cx.theme().muted_foreground;
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .text_sm()
                .child(div().w(px(120.)).flex_none().child(option.key.clone()))
                .child(div().w(px(220.)).flex_none().child(Input::new(input).small()))
                .child(div().text_xs().text_color(muted).child(crate::i18n::tf("par défaut : {}", &[&option.default.shown()]))),
        )
    }
}

impl BasePanel for ExtensionsPanel {
    fn panel_name(&self) -> &'static str {
        "Extensions"
    }
}

impl Panel for ExtensionsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Extensions".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Extensions"
    }
}

impl EventEmitter<PanelEvent> for ExtensionsPanel {}

impl Focusable for ExtensionsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Turns an extension on or off in settings.toml ([extensions] disabled,
/// or enabled for one off by default).
pub(crate) fn toggle(name: &str, cx: &mut App) {
    let off_by_default = cx
        .try_global::<Extensions>()
        .and_then(|x| x.infos().find(|i| i.name == name).map(|i| i.off_by_default))
        .unwrap_or(false);
    let key = if off_by_default { "enabled" } else { "disabled" };
    let settings = &cx.global::<config::Settings>().extensions;
    let mut names = if off_by_default { settings.enabled.clone() } else { settings.disabled.clone() };
    if names.iter().any(|n| n == name) {
        names.retain(|n| n != name);
    } else {
        names.push(name.to_string());
    }
    let array: toml_edit::Array = names.iter().map(|n| n.as_str()).collect();
    if let Err(e) = config::set_setting(&["extensions", key], toml_edit::value(array), cx) {
        cx.global_mut::<config::ConfigErrors>().settings = Some(e);
    }
}

/// Where an extension comes from, in words.
fn origin(info: &Info) -> String {
    match &info.origin {
        Origin::BuiltIn => t("fournie avec Feather").to_string(),
        Origin::User(path) => path.display().to_string(),
    }
}

impl ExtensionsPanel {
    /// The on/off button, the same width everywhere so that they line up.
    fn toggle_button(&self, info: &Info, cx: &mut Context<Self>) -> impl IntoElement {
        let name = info.name.clone();
        div().flex_none().w(px(110.)).flex().justify_end().child(
            Button::new(SharedString::from(format!("toggle-{}", info.name)))
                .label(if info.enabled { t("Désactiver") } else { t("Activer") })
                .small()
                .ghost()
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    toggle(&name, cx);
                    cx.notify();
                })),
        )
    }

    fn state_word(info: &Info, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .text_xs()
            .text_color(if info.enabled { theme.success } else { theme.muted_foreground })
            .child(if info.enabled { t("activée") } else { t("coupée") })
    }

    fn render_list(&self, infos: Vec<Info>, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, danger, border, hover) = (theme.muted_foreground, theme.danger, theme.border, theme.accent);
        let folder = config::loaded_dir(cx).map(|d| d.join("extensions").display().to_string()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xl().child("Extensions"))
            .child(div().max_w(px(820.)).text_sm().text_color(muted).child(format!(
                "Clique sur une extension pour son guide. Les tiennes vont dans {folder} : nom.lua, ou nom/init.lua \
                 avec ses thèmes dans nom/themes/ ; rechargées dès que tu les enregistres."
            )))
            .children(infos.into_iter().map(|info| {
                let open = info.name.clone();
                div()
                    .id(SharedString::from(format!("extension-{}", info.name)))
                    .w_full()
                    .max_w(px(820.))
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        // min_w_0: the text wraps instead of pushing the
                        // button out of the card.
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(info.name.clone()))
                                    .child(Self::state_word(&info, cx)),
                            )
                            .when(!info.description.is_empty(), |d| d.child(div().text_sm().child(info.description.clone())))
                            .children(info.error.clone().map(|e| div().text_sm().text_color(danger).child(e))),
                    )
                    .child(self.toggle_button(&info, cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.selected = Some(open.clone());
                        cx.notify();
                    }))
            }))
    }

    fn render_page(&self, info: Info, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, danger, border) = (theme.muted_foreground, theme.danger, theme.border);
        let guide = if info.guide.trim().is_empty() {
            t("Pas de guide pour cette extension.").to_string()
        } else {
            info.guide.clone()
        };
        div()
            .max_w(px(820.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                // In a row of its own, so that it keeps its size, on the left.
                div().flex().child(
                    Button::new("extensions-back")
                        .label("← Extensions")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.selected = None;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().min_w_0().flex().items_center().gap_2().child(div().text_xl().child(info.name.clone())).child(Self::state_word(&info, cx)))
                    .child(self.toggle_button(&info, cx)),
            )
            .when(!info.description.is_empty(), |d| d.child(div().child(info.description.clone())))
            .children(info.error.clone().map(|e| div().text_sm().text_color(danger).child(e)))
            .child(div().pt_2().border_t_1().border_color(border).font_weight(FontWeight::SEMIBOLD).child(t("Guide")))
            .children(paragraphs(&guide))
            .when(!info.options.is_empty(), |d| {
                d.child(div().pt_2().border_t_1().border_color(border).font_weight(FontWeight::SEMIBOLD).child(t("Réglages")))
                    .child(div().text_xs().text_color(muted).child(t("Entrée ou un clic ailleurs pour valider ; dans settings.toml, sous [extensions.options.<nom>].")))
                    .children(info.options.iter().filter_map(|o| self.render_option(o, cx)))
            })
            .when(!info.commands.is_empty(), |d| {
                d.child(div().pt_2().border_t_1().border_color(border).font_weight(FontWeight::SEMIBOLD).child(t("Commandes")))
                    .children(info.commands.iter().map(|c| {
                        div()
                            .flex()
                            .gap_3()
                            .text_sm()
                            .child(div().flex_1().min_w_0().child(c.title.clone()))
                            .child(div().flex_none().text_color(muted).child(c.key.clone().unwrap_or_else(|| "palette".into())))
                    }))
            })
            .child(div().pt_2().text_xs().text_color(muted).child(format!("{} · API {}", origin(&info), crate::extensions::API_VERSION)))
    }
}

/// A guide's text: paragraphs split by blank lines, "- " lines as bullets.
fn paragraphs(text: &str) -> Vec<Div> {
    let mut blocks = Vec::new();
    for block in text.trim().split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        if lines.iter().all(|l| l.starts_with("- ")) {
            blocks.push(div().flex().flex_col().gap_1().text_sm().children(lines.iter().map(|l| {
                div().flex().gap_2().child(div().flex_none().child("•")).child(div().flex_1().min_w_0().child(l[2..].to_string()))
            })));
        } else {
            blocks.push(div().text_sm().child(lines.join(" ")));
        }
    }
    blocks
}

impl Render for ExtensionsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let infos: Vec<Info> = cx.try_global::<Extensions>().map(|e| e.infos().cloned().collect()).unwrap_or_default();
        let selected = self.selected.as_ref().and_then(|name| infos.iter().find(|i| &i.name == name).cloned());
        if let Some(info) = &selected {
            self.sync_fields(info, window, cx);
        }
        let content = match selected {
            Some(info) => self.render_page(info, cx),
            None => self.render_list(infos, cx),
        };
        div().id("extensions").track_focus(&self.focus_handle).size_full().overflow_y_scroll().p_6().child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::paragraphs;

    #[test]
    fn a_guide_splits_into_paragraphs_and_bullet_lists() {
        assert_eq!(paragraphs("Un.\nDeux.\n\n- a\n- b\n\n\nTrois.").len(), 3);
        assert!(paragraphs("  ").is_empty());
    }
}
