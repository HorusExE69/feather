//! The Extensions tab (ctrl-shift-x): every extension, what it does, its
//! commands and keys, its error if it has one, and a button to turn it on
//! or off. A tab of its own, like a file, not a page of the settings.

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelEvent},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    config,
    extensions::{Extensions, Origin},
};

pub struct ExtensionsPanel {
    focus_handle: FocusHandle,
}

impl ExtensionsPanel {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self { focus_handle: cx.focus_handle() })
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

/// Turns an extension on or off in settings.toml ([extensions] disabled).
pub(crate) fn toggle(name: &str, cx: &mut App) {
    let mut disabled = cx.global::<config::Settings>().extensions.disabled.clone();
    if disabled.iter().any(|n| n == name) {
        disabled.retain(|n| n != name);
    } else {
        disabled.push(name.to_string());
    }
    let array: toml_edit::Array = disabled.iter().map(|n| n.as_str()).collect();
    if let Err(e) = config::set_setting(&["extensions", "disabled"], toml_edit::value(array), cx) {
        cx.global_mut::<config::ConfigErrors>().settings = Some(e);
    }
}

impl Render for ExtensionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, border, success) = (theme.muted_foreground, theme.danger, theme.border, theme.success);
        let infos: Vec<_> = cx.try_global::<Extensions>().map(|e| e.infos().cloned().collect()).unwrap_or_default();
        let folder = config::loaded_dir(cx).map(|d| d.join("extensions").display().to_string()).unwrap_or_default();
        let this = cx.entity().downgrade();
        div()
            .id("extensions")
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_xl().child("Extensions"))
            .child(div().text_sm().text_color(muted).child(format!(
                "Les tiennes vont dans {folder} : nom.lua, ou nom/init.lua avec ses thèmes dans nom/themes/. \
                 Rechargées dès que tu les enregistres. L'API est dans le README."
            )))
            .children(infos.into_iter().map(|info| {
                let origin = match &info.origin {
                    Origin::BuiltIn => "fournie avec Feather".to_string(),
                    Origin::User(path) => path.display().to_string(),
                };
                let name = info.name.clone();
                let this = this.clone();
                div()
                    .w_full()
                    .max_w(px(820.))
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(info.name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if info.enabled { success } else { muted })
                                            .child(if info.enabled { "activée" } else { "coupée" }),
                                    ),
                            )
                            .when(!info.description.is_empty(), |d| d.child(div().text_sm().child(info.description.clone())))
                            .children(info.commands.iter().map(|c| {
                                let key = c.key.clone().map(|k| format!("  ·  {k}")).unwrap_or_default();
                                div().text_sm().text_color(muted).child(format!("▸ {}{key}", c.title))
                            }))
                            .child(div().text_xs().text_color(muted).child(origin))
                            .children(info.error.clone().map(|e| div().text_sm().text_color(danger).child(e))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("toggle-{}", info.name)))
                            .label(if info.enabled { "Désactiver" } else { "Activer" })
                            .small()
                            .ghost()
                            .on_click(move |_, _, cx| {
                                toggle(&name, cx);
                                this.update(cx, |_, cx| cx.notify()).ok();
                            }),
                    )
            }))
    }
}
