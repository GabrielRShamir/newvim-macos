//! Bonsplit-style tab and pane commands with synchronous policy hooks.

mod memory;
#[cfg(test)]
mod tests;

pub use memory::MemoryBackend;
/// Where to place a new pane relative to its source, or where to navigate.
pub use newvim_panes::SplitDirection;

/// How a new tab is positioned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewTabPosition {
    /// Insert after the selected tab, or append when none is selected.
    Current,
    /// Append to the end of the pane.
    End,
}

/// Policy applied before any delegate is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Allow splitting a pane.
    pub allow_splits: bool,
    /// Allow closing tabs, including by explicitly closing their pane.
    pub allow_close_tabs: bool,
    /// Allow closing the sole remaining pane.
    pub allow_close_last_pane: bool,
    /// Allow reordering tabs inside a pane.
    pub allow_tab_reordering: bool,
    /// Allow moving tabs across panes.
    pub allow_cross_pane_tab_move: bool,
    /// Close a non-last pane when removing or moving its final tab.
    pub auto_close_empty_panes: bool,
    /// Insertion policy for newly created tabs.
    pub new_tab_position: NewTabPosition,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            allow_splits: true,
            allow_close_tabs: true,
            allow_close_last_pane: false,
            allow_tab_reordering: true,
            allow_cross_pane_tab_move: true,
            auto_close_empty_panes: true,
            new_tab_position: NewTabPosition::Current,
        }
    }
}

impl Config {
    /// The Bonsplit single-pane preset.
    pub fn single_pane() -> Self {
        Self {
            allow_splits: false,
            ..Self::default()
        }
    }

    /// The Bonsplit read-only preset. The host can still populate tabs.
    pub fn read_only() -> Self {
        Self {
            allow_close_tabs: false,
            allow_tab_reordering: false,
            allow_cross_pane_tab_move: false,
            ..Self::single_pane()
        }
    }
}

/// Synchronous pane and tab storage used by a controller.
///
/// Handles are stable and unique in a backend. Controller mutations pass live IDs
/// and in-bounds indices. The backend must complete those mutations synchronously,
/// keep selections valid, and keep focus on a live pane whenever one exists.
pub trait Backend {
    /// Stable pane identifier.
    type PaneId: Copy + Eq;
    /// Stable tab identifier supplied by the host.
    type TabId: Copy + Eq;

    /// Panes in layout order.
    fn all_pane_ids(&self) -> Vec<Self::PaneId>;
    /// Tabs in display order. Unknown panes have no tabs.
    fn tabs(&self, pane: Self::PaneId) -> Vec<Self::TabId>;
    /// Selection in a pane, if any.
    fn selected_tab(&self, pane: Self::PaneId) -> Option<Self::TabId>;
    /// Focused pane, if any.
    fn focused_pane_id(&self) -> Option<Self::PaneId>;
    /// Neighbor of a pane in the requested direction.
    fn neighbor(&self, pane: Self::PaneId, direction: SplitDirection) -> Option<Self::PaneId>;

    /// Insert and select a new tab without changing pane focus.
    fn insert_tab(&mut self, pane: Self::PaneId, index: usize, tab: Self::TabId);
    /// Remove a tab, retaining a valid selection.
    fn remove_tab(&mut self, pane: Self::PaneId, tab: Self::TabId);
    /// Move a tab to its final zero-based index. Select it on cross-pane moves.
    fn move_tab(&mut self, tab: Self::TabId, from: Self::PaneId, to: Self::PaneId, index: usize);
    /// Select a live tab without changing pane focus.
    fn select_tab(&mut self, pane: Self::PaneId, tab: Self::TabId);
    /// Add an empty pane on the given side of the source.
    fn split_pane(&mut self, pane: Self::PaneId, direction: SplitDirection) -> Self::PaneId;
    /// Remove a pane and its tabs, choosing fallback focus if needed.
    fn close_pane(&mut self, pane: Self::PaneId);
    /// Change focus to a live pane.
    fn focus_pane(&mut self, pane: Self::PaneId);
}

/// Optional vetoes and notifications around controller commands.
///
/// All vetoes precede backend mutation. Each `did_*` observes the completed
/// command. When a command also closes a pane or changes focus, its primary
/// notification comes first, then pane closure, then the new focus.
pub trait Delegate<B: Backend> {
    /// Approve a tab insertion.
    fn should_create_tab(&mut self, _tab: B::TabId, _pane: B::PaneId) -> bool {
        true
    }
    /// Observe a tab insertion.
    fn did_create_tab(&mut self, _tab: B::TabId, _pane: B::PaneId) {}
    /// Approve a tab closure.
    fn should_close_tab(&mut self, _tab: B::TabId, _pane: B::PaneId) -> bool {
        true
    }
    /// Observe a tab closure.
    fn did_close_tab(&mut self, _tab: B::TabId, _pane: B::PaneId) {}
    /// Observe explicit tab selection.
    fn did_select_tab(&mut self, _tab: B::TabId, _pane: B::PaneId) {}
    /// Observe a tab reorder or cross-pane move.
    fn did_move_tab(&mut self, _tab: B::TabId, _from: B::PaneId, _to: B::PaneId, _index: usize) {}
    /// Approve a pane split.
    fn should_split_pane(&mut self, _pane: B::PaneId, _direction: SplitDirection) -> bool {
        true
    }
    /// Observe a pane split.
    fn did_split_pane(
        &mut self,
        _pane: B::PaneId,
        _new_pane: B::PaneId,
        _direction: SplitDirection,
    ) {
    }
    /// Approve an explicit or automatic pane closure.
    fn should_close_pane(&mut self, _pane: B::PaneId) -> bool {
        true
    }
    /// Observe a pane closure.
    fn did_close_pane(&mut self, _pane: B::PaneId) {}
    /// Observe focus changing to a live pane.
    fn did_focus_pane(&mut self, _pane: B::PaneId) {}
}

impl<B: Backend> Delegate<B> for () {}

/// Single entry point for tab and pane operations.
pub struct TabsController<B: Backend> {
    backend: B,
    config: Config,
    delegate: Box<dyn Delegate<B>>,
}

impl<B: Backend> TabsController<B> {
    /// Wrap existing backend state with the given policy.
    pub fn new(backend: B, config: Config) -> Self {
        Self {
            backend,
            config,
            delegate: Box::new(()),
        }
    }

    /// Replace the delegate for subsequent commands.
    pub fn set_delegate(&mut self, delegate: impl Delegate<B> + 'static) {
        self.delegate = Box::new(delegate);
    }

    /// The backend, for host operations the controller does not cover.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Return pane IDs in layout order.
    pub fn all_pane_ids(&self) -> Vec<B::PaneId> {
        self.backend.all_pane_ids()
    }

    /// Return the tabs in display order.
    pub fn tabs(&self, pane: B::PaneId) -> Vec<B::TabId> {
        self.backend.tabs(pane)
    }

    /// Return the selected tab in a pane.
    pub fn selected_tab(&self, pane: B::PaneId) -> Option<B::TabId> {
        self.backend.selected_tab(pane)
    }

    /// Return the currently focused pane.
    pub fn focused_pane_id(&self) -> Option<B::PaneId> {
        self.backend.focused_pane_id()
    }

    /// Create a tab in the requested pane, or the focused pane when omitted.
    pub fn create_tab(&mut self, tab: B::TabId, pane: Option<B::PaneId>) -> bool {
        let Some(pane) = self.target(pane) else {
            return false;
        };
        if self.tab_pane(tab).is_some() || !self.delegate.should_create_tab(tab, pane) {
            return false;
        }
        let tabs = self.tabs(pane);
        let index = match self.config.new_tab_position {
            NewTabPosition::Current => self
                .selected_tab(pane)
                .and_then(|selected| tabs.iter().position(|&id| id == selected))
                .map_or(tabs.len(), |index| index + 1),
            NewTabPosition::End => tabs.len(),
        };
        self.backend.insert_tab(pane, index, tab);
        self.delegate.did_create_tab(tab, pane);
        true
    }

    /// Close a tab. A veto of an automatic pane closure also vetoes this command.
    pub fn close_tab(&mut self, tab: B::TabId) -> bool {
        if !self.config.allow_close_tabs {
            return false;
        }
        let Some(pane) = self.tab_pane(tab) else {
            return false;
        };
        let auto_close = self.should_auto_close(pane);
        if !self.delegate.should_close_tab(tab, pane)
            || (auto_close && !self.delegate.should_close_pane(pane))
        {
            return false;
        }
        let focus = self.focused_pane_id();
        self.backend.remove_tab(pane, tab);
        if auto_close {
            self.backend.close_pane(pane);
        }
        self.delegate.did_close_tab(tab, pane);
        if auto_close {
            self.delegate.did_close_pane(pane);
        }
        self.notify_focus(focus);
        true
    }

    /// Select the tab and focus its pane.
    pub fn select_tab(&mut self, tab: B::TabId) -> bool {
        let Some(pane) = self.tab_pane(tab) else {
            return false;
        };
        let focus = self.focused_pane_id();
        self.backend.select_tab(pane, tab);
        self.backend.focus_pane(pane);
        self.delegate.did_select_tab(tab, pane);
        self.notify_focus(focus);
        true
    }

    /// Move a tab to a final zero-based position. An omitted index appends.
    ///
    /// A cross-pane move selects the tab and focuses its destination. A veto of
    /// an automatic source pane closure also vetoes the move.
    pub fn move_tab(&mut self, tab: B::TabId, pane: B::PaneId, index: Option<usize>) -> bool {
        let Some(from) = self.tab_pane(tab) else {
            return false;
        };
        let cross = from != pane;
        if (cross && !self.config.allow_cross_pane_tab_move)
            || (!cross && !self.config.allow_tab_reordering)
            || !self.all_pane_ids().contains(&pane)
        {
            return false;
        }
        let tabs = self.tabs(pane);
        let last = tabs.len() - usize::from(!cross);
        let index = index.unwrap_or(last);
        if index > last || (!cross && tabs[index] == tab) {
            return false;
        }
        let auto_close = cross && self.should_auto_close(from);
        if auto_close && !self.delegate.should_close_pane(from) {
            return false;
        }
        let focus = self.focused_pane_id();
        self.backend.move_tab(tab, from, pane, index);
        if cross {
            self.backend.focus_pane(pane);
        }
        if auto_close {
            self.backend.close_pane(from);
        }
        self.delegate.did_move_tab(tab, from, pane, index);
        if auto_close {
            self.delegate.did_close_pane(from);
        }
        self.notify_focus(focus);
        true
    }

    /// Split the given pane, or the focused pane when omitted, and focus the new pane.
    pub fn split_pane(
        &mut self,
        pane: Option<B::PaneId>,
        direction: SplitDirection,
    ) -> Option<B::PaneId> {
        if !self.config.allow_splits {
            return None;
        }
        let pane = self.target(pane)?;
        if !self.delegate.should_split_pane(pane, direction) {
            return None;
        }
        let focus = self.focused_pane_id();
        let new = self.backend.split_pane(pane, direction);
        self.backend.focus_pane(new);
        self.delegate.did_split_pane(pane, new, direction);
        self.notify_focus(focus);
        Some(new)
    }

    /// Close a pane. The pane hook approves the entire closure, including its tabs.
    pub fn close_pane(&mut self, pane: B::PaneId) -> bool {
        let panes = self.all_pane_ids();
        if (!self.config.allow_close_last_pane && panes.len() == 1)
            || !panes.contains(&pane)
            || (!self.config.allow_close_tabs && !self.tabs(pane).is_empty())
            || !self.delegate.should_close_pane(pane)
        {
            return false;
        }
        let focus = self.focused_pane_id();
        self.backend.close_pane(pane);
        self.delegate.did_close_pane(pane);
        self.notify_focus(focus);
        true
    }

    /// Focus a pane, reporting whether focus changed.
    pub fn focus_pane(&mut self, pane: B::PaneId) -> bool {
        let focus = self.focused_pane_id();
        if focus == Some(pane) || !self.all_pane_ids().contains(&pane) {
            return false;
        }
        self.backend.focus_pane(pane);
        self.notify_focus(focus);
        true
    }

    /// Focus the neighbor in this direction without wrapping.
    pub fn navigate_focus(&mut self, direction: SplitDirection) -> bool {
        self.focused_pane_id()
            .and_then(|pane| self.backend.neighbor(pane, direction))
            .is_some_and(|pane| self.focus_pane(pane))
    }

    fn target(&self, pane: Option<B::PaneId>) -> Option<B::PaneId> {
        let pane = pane.or_else(|| self.focused_pane_id())?;
        self.all_pane_ids().contains(&pane).then_some(pane)
    }

    fn tab_pane(&self, tab: B::TabId) -> Option<B::PaneId> {
        self.all_pane_ids()
            .into_iter()
            .find(|&pane| self.tabs(pane).contains(&tab))
    }

    fn should_auto_close(&self, pane: B::PaneId) -> bool {
        self.config.auto_close_empty_panes
            && self.tabs(pane).len() == 1
            && self.all_pane_ids().len() > 1
    }

    fn notify_focus(&mut self, previous: Option<B::PaneId>) {
        if let Some(pane) = self
            .focused_pane_id()
            .filter(|&pane| Some(pane) != previous)
        {
            self.delegate.did_focus_pane(pane);
        }
    }
}
