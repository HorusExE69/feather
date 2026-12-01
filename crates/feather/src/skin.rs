//! Feather's dock skin: gpui-kit's, delegated to for everything, except that
//! in collapsed tab mode the code's tab groups draw no tab bar (the open
//! files are listed in a strip on the side instead, see the workspace).

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    base::ResizeHandleContext,
    component::dock::{
        DockAreaRenderer, DockContext, DockPlacement, DockSkin, DropIndicator, NodeId,
        PanelState, TabGroupContext, TabGroupRenderer,
    },
    *,
};

pub struct FeatherSkin {
    inner: Rc<DockSkin>,
    groups: Rc<FeatherTabGroups>,
}

struct FeatherTabGroups {
    inner: Rc<dyn TabGroupRenderer>,
    collapsed: Rc<Cell<bool>>,
}

impl FeatherSkin {
    /// `collapsed` is shared with the workspace, which sets it from the
    /// settings' tab mode.
    pub fn new(inner: Rc<DockSkin>, collapsed: Rc<Cell<bool>>) -> Rc<Self> {
        let groups = Rc::new(FeatherTabGroups { inner: inner.tab_group_renderer(), collapsed });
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

impl TabGroupRenderer for FeatherTabGroups {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(group, window, cx)
    }

    fn content_frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.content_frame(group, window, cx)
    }

    fn render_tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        if self.collapsed.get() && is_code_group(group, cx) {
            return div().into_any_element();
        }
        self.inner.render_tab_bar(group, window, cx)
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
