//! Feather's dock skin: gpui-kit's, delegated to for everything, except the
//! tab bar of the code's tab groups in two tab modes:
//! - collapsed: no tab bar (the open files are listed in a strip on the side
//!   instead, see the workspace);
//! - compact: the active file's tab in full, every other one a thin sliver
//!   whose name shows over the bar while the mouse is on it. The slivers
//!   never move, so sliding the mouse along them reads every name in turn.

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    base::ResizeHandleContext,
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{
            DockAreaRenderer, DockContext, DockPlacement, DockSkin, DragPanel, DropIndicator, NodeId,
            PanelHandle, PanelState, TabGroupContext, TabGroupRenderer,
        },
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::config::TabMode;

/// gpui-kit's tab bar height, kept so that switching modes moves nothing.
const BAR_HEIGHT: Pixels = px(32.);
/// A hidden tab's width in compact mode: easy to aim at, small enough for
/// dozens of files.
const SLIVER_WIDTH: Pixels = px(10.);

pub struct FeatherSkin {
    inner: Rc<DockSkin>,
    groups: Rc<FeatherTabGroups>,
}

struct FeatherTabGroups {
    inner: Rc<dyn TabGroupRenderer>,
    mode: Rc<Cell<TabMode>>,
    /// The compact mode's sliver under the mouse: its group and tab index.
    hovered: Rc<Cell<Option<(NodeId, usize)>>>,
}

impl FeatherSkin {
    /// `mode` is shared with the workspace, which sets it from the settings.
    pub fn new(inner: Rc<DockSkin>, mode: Rc<Cell<TabMode>>) -> Rc<Self> {
        let groups =
            Rc::new(FeatherTabGroups { inner: inner.tab_group_renderer(), mode, hovered: Rc::default() });
        Rc::new(Self { inner, groups })
    }
}

/// A group of code: no terminal nor file list in it.
fn is_code_group(group: &TabGroupContext, cx: &App) -> bool {
    group.panels().iter().all(|p| !matches!(p.panel_name(cx), "Terminal" | "Explorer"))
}

impl DockAreaRenderer for FeatherSkin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(window, cx)
    }

    fn split_frame(&self, node: NodeId, axis: Axis, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.split_frame(node, axis, window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_split_handle(handle, window, cx)
    }

    fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
        self.inner.closed_dock_extent(placement)
    }

    fn render_dock(&self, dock: &DockContext, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
        self.inner.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn gpui_kit::component::dock::BasePanelView>> {
        self.inner.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        self.groups.clone()
    }
}

impl FeatherTabGroups {
    /// The compact mode's tab bar.
    fn render_compact_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = cx.theme();
        let (bar_bg, active_bg, fg, active_fg, border, dirty_mark, drop_bg) = (
            theme.tab_bar,
            theme.tab_active,
            theme.tab_foreground,
            theme.tab_active_foreground,
            theme.border,
            theme.primary,
            theme.drop_target,
        );
        let node = group.node();
        let displayed = group.active_panel().map(|p| p.panel_id(cx));
        let hovered = self.hovered.get().filter(|(n, _)| *n == node).map(|(_, ix)| ix);

        let mut bar = div()
            .flex()
            .id(SharedString::from(format!("compact-tabs-{}", node.as_u64())))
            .h(BAR_HEIGHT)
            .flex_none()
            .w_full()
            .overflow_hidden()
            .bg(bar_bg)
            .text_sm();
        if group.is_droppable() {
            let target = group.clone();
            bar = bar
                .drag_over::<DragPanel>(move |s, _, _, _| s.bg(drop_bg))
                .on_drop(move |drag: &DragPanel, window, cx| target.drop_panel(drag.clone(), None, true, window, cx));
        }

        let first_visible = group.panels().iter().position(|p| p.visible(cx)).unwrap_or(0);
        for (ix, panel) in group.panels().iter().enumerate() {
            if !panel.visible(cx) {
                continue;
            }
            let handle = PanelHandle::of(panel);
            let id = panel.panel_id(cx);
            let first = ix == first_visible;
            let tab = if Some(id) == displayed {
                let closable = group.is_panel_closable(id, cx);
                let title = match handle {
                    Some(handle) => handle.title(window, cx),
                    None => SharedString::from(panel.panel_name(cx)).into_any_element(),
                };
                div()
                    .id(("compact-tab", ix))
                    .h_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .pl_3()
                    // Without a close button, as much room on the right as on
                    // the left: the name is centered.
                    .map(|d| if closable { d.pr_1() } else { d.pr_3() })
                    .bg(active_bg)
                    .text_color(active_fg)
                    // First in the bar, the panel's edge is already its border.
                    .when(!first, |d| d.border_l_1())
                    .border_r_1()
                    .border_color(border)
                    .whitespace_nowrap()
                    .child(title)
                    .when(closable, |d| {
                        let group = group.clone();
                        d.child(
                            Button::new(("compact-close", ix))
                                .icon(IconName::Close)
                                .xsmall()
                                .ghost()
                                .tab_stop(false)
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    group.close(id, window, cx);
                                }),
                        )
                    })
            } else {
                let name = handle.and_then(|h| h.tab_name(cx)).unwrap_or_else(|| panel.panel_name(cx).into());
                let dirty = name.ends_with('●');
                let is_hovered = hovered == Some(ix);
                let mark = if is_hovered {
                    active_fg
                } else if dirty {
                    dirty_mark
                } else {
                    border
                };
                let hover_state = self.hovered.clone();
                let select = group.clone();
                div()
                    .id(("compact-tab", ix))
                    .h_full()
                    .w(SLIVER_WIDTH)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_b_1()
                    .border_color(border)
                    .cursor_pointer()
                    .debug_selector(move || format!("compact-tab-{ix}"))
                    .child(div().w(px(2.)).h(px(14.)).rounded_sm().bg(mark))
                    .when(is_hovered, |d| {
                        // Drawn over the slivers on its right, without
                        // taking their place: they stay where the mouse
                        // expects them. Pinned to the sliver's left edge
                        // (the sliver centers its children).
                        d.child(div().absolute().top_0().left_0().child(
                            deferred(
                                anchored().child(
                                    div()
                                        .debug_selector(|| "compact-label".into())
                                        .h(BAR_HEIGHT)
                                        .flex()
                                        .items_center()
                                        .px_3()
                                        .whitespace_nowrap()
                                        .text_sm()
                                        .bg(active_bg)
                                        .text_color(fg)
                                        .border_l_1()
                                        .border_r_1()
                                        .border_b_1()
                                        .border_color(border)
                                        .shadow_md()
                                        .child(name),
                                ),
                            )
                            .with_priority(1),
                        ))
                    })
                    .on_hover(move |on: &bool, window, _| {
                        let current = hover_state.get();
                        if *on {
                            hover_state.set(Some((node, ix)));
                        } else if current == Some((node, ix)) {
                            hover_state.set(None);
                        } else {
                            return;
                        }
                        window.refresh();
                    })
                    .on_click(move |_, window, cx| select.select_tab(ix, window, cx))
            };
            let tab = match group.drag_panel(ix, cx).filter(|_| group.is_draggable()) {
                Some(drag) => tab.on_drag(drag, |drag: &DragPanel, offset, _, cx| {
                    drag.set_drag_offset(offset);
                    cx.new(|_| drag.clone())
                }),
                None => tab,
            };
            bar = bar.child(tab);
        }
        // The rest of the bar, so its bottom line runs to the edge.
        bar.child(div().flex_1().h_full().border_b_1().border_color(border)).into_any_element()
    }
}

impl TabGroupRenderer for FeatherTabGroups {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(group, window, cx)
    }

    fn content_frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.content_frame(group, window, cx)
    }

    fn render_tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        if group.panels().is_empty() || !is_code_group(group, cx) {
            return self.inner.render_tab_bar(group, window, cx);
        }
        match self.mode.get() {
            TabMode::Collapsed => div().into_any_element(),
            TabMode::Compact => self.render_compact_bar(group, window, cx),
            TabMode::Normal | TabMode::Preview => self.inner.render_tab_bar(group, window, cx),
        }
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_active_panel(panel, group, window, cx)
    }

    fn render_drop_indicator(&self, indicator: DropIndicator, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.inner.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.inner.render_empty(group, window, cx)
    }
}
