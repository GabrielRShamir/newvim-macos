//! `newvim_tabs` policies over the real workspace (docs/adr/0008).
//!
//! Vetoes go through two hooks in `workspace` (`Pane::set_can_close_item` and
//! `Workspace::set_can_split`) and the pane's drag-and-drop predicates. Notifications come
//! from pane and workspace events, so a tab closed with the mouse, `cmd-w` or a controller
//! command is reported the same way.

#[cfg(test)]
mod tests;

use collections::{HashMap, HashSet};
use gpui::{App, Context, Entity, EntityId, Focusable, Global, TaskExt, Window};
use newvim_module::Module;
use newvim_tabs::{Backend, Config, Delegate, SplitDirection, TabsController};
use settings::{RegisterSetting, Settings, TabsPreset};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use workspace::{
    CloseAllItems, DraggedTab, ItemHandle, Pane, SaveIntent, Workspace, pane::Event as PaneEvent,
};

pub const MODULE: Module = Module::new(
    "tabs",
    "Tab and pane policies chosen by the tabs.preset setting",
    init,
);

/// The `tabs.preset` setting.
#[derive(RegisterSetting)]
pub struct TabsSettings {
    pub preset: TabsPreset,
}

impl Settings for TabsSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        Self {
            preset: content.tabs.as_ref().unwrap().preset.unwrap(),
        }
    }
}

/// The policy of the current `tabs.preset`. Read at every check, so a settings reload applies at once.
pub fn config(cx: &App) -> Config {
    match TabsSettings::get_global(cx).preset {
        TabsPreset::Default => Config::default(),
        TabsPreset::SinglePane => Config::single_pane(),
        TabsPreset::ReadOnly => Config::read_only(),
    }
}

/// What a workspace delegate implements: `impl<'a> Delegate<WorkspaceBackend<'a>> for MyDelegate`.
pub type WorkspaceDelegate = dyn for<'a> Delegate<WorkspaceBackend<'a>>;

struct Adapter {
    delegate: RefCell<Box<WorkspaceDelegate>>,
    /// A controller command is running and has already asked the delegate.
    in_command: Cell<bool>,
    /// An approved split waiting for its new pane.
    // shortcut: one slot, so two splits inside one controller command report only the second;
    // a queue would misreport every later split if an approved one never adds a pane.
    pending_split: Cell<Option<(EntityId, SplitDirection)>>,
    /// Items whose removal was reported as a move, so their arrival is not a creation.
    moved: RefCell<HashSet<EntityId>>,
}

#[derive(Default)]
struct Adapters(HashMap<EntityId, Rc<Adapter>>);

impl Global for Adapters {}

fn adapter(workspace: &Entity<Workspace>, cx: &App) -> Option<Rc<Adapter>> {
    cx.try_global::<Adapters>()?
        .0
        .get(&workspace.entity_id())
        .cloned()
}

/// Replace the delegate whose hooks govern this workspace. Returns false if the module is not installed.
pub fn set_delegate(
    workspace: &Entity<Workspace>,
    delegate: impl for<'a> Delegate<WorkspaceBackend<'a>> + 'static,
    cx: &App,
) -> bool {
    let Some(adapter) = adapter(workspace, cx) else {
        return false;
    };
    *adapter.delegate.borrow_mut() = Box::new(delegate);
    true
}

/// Run controller commands against the workspace under the current preset and delegate.
///
/// The delegate's `should_*` hooks answer for the commands. Its `did_*` hooks hear about
/// them from workspace events once the command's effects flush, as for the same edit in the UI.
pub fn with_controller<R>(
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut TabsController<WorkspaceBackend<'_>>) -> R,
) -> R {
    let config = config(cx);
    let adapter = adapter(workspace, cx);
    let mut controller =
        TabsController::new(WorkspaceBackend::new(workspace.clone(), window, cx), config);
    if let Some(adapter) = &adapter {
        controller.set_delegate(Vetoes(adapter.clone()));
        adapter.in_command.set(true);
    }
    let result = f(&mut controller);
    if let Some(adapter) = adapter {
        adapter.in_command.set(false);
    }
    result
}

/// Forwards a controller's vetoes to the workspace delegate; notifications come from events.
struct Vetoes(Rc<Adapter>);

impl<'a> Delegate<WorkspaceBackend<'a>> for Vetoes {
    fn should_create_tab(&mut self, tab: EntityId, pane: EntityId) -> bool {
        self.0.delegate.borrow_mut().should_create_tab(tab, pane)
    }
    fn should_close_tab(&mut self, tab: EntityId, pane: EntityId) -> bool {
        self.0.delegate.borrow_mut().should_close_tab(tab, pane)
    }
    fn should_split_pane(&mut self, pane: EntityId, direction: SplitDirection) -> bool {
        self.0
            .delegate
            .borrow_mut()
            .should_split_pane(pane, direction)
    }
    fn should_close_pane(&mut self, pane: EntityId) -> bool {
        self.0.delegate.borrow_mut().should_close_pane(pane)
    }
}

/// A `Backend` over one workspace, borrowing the window and app for one controller command.
/// Pane ids are pane entity ids; tab ids are item entity ids.
pub struct WorkspaceBackend<'a> {
    workspace: Entity<Workspace>,
    window: &'a mut Window,
    cx: &'a mut App,
    offered: Vec<Box<dyn ItemHandle>>,
    /// Focus set by this command; Zed makes the pane active when effects flush.
    focus: Option<Entity<Pane>>,
    /// A pane whose dirty tab is waiting on Zed's save prompt.
    prompting: Option<EntityId>,
}

impl<'a> WorkspaceBackend<'a> {
    pub fn new(workspace: Entity<Workspace>, window: &'a mut Window, cx: &'a mut App) -> Self {
        Self {
            workspace,
            window,
            cx,
            offered: Vec::new(),
            focus: None,
            prompting: None,
        }
    }

    /// Make an item available to `create_tab`, which takes its entity id as the tab id.
    pub fn offer(&mut self, item: Box<dyn ItemHandle>) -> EntityId {
        let id = item.item_id();
        self.offered.push(item);
        id
    }

    fn find(&self, pane: EntityId) -> Option<Entity<Pane>> {
        let workspace = self.workspace.read(self.cx);
        workspace
            .panes()
            .iter()
            .find(|candidate| candidate.entity_id() == pane)
            .cloned()
    }

    fn pane(&self, pane: EntityId) -> Entity<Pane> {
        self.find(pane).expect("controller passes live pane ids")
    }
}

impl Backend for WorkspaceBackend<'_> {
    type PaneId = EntityId;
    type TabId = EntityId;

    fn all_pane_ids(&self) -> Vec<EntityId> {
        let workspace = self.workspace.read(self.cx);
        workspace
            .center()
            .panes()
            .into_iter()
            .map(|pane| pane.entity_id())
            .collect()
    }

    fn tabs(&self, pane: EntityId) -> Vec<EntityId> {
        self.find(pane).map_or_else(Vec::new, |pane| {
            pane.read(self.cx)
                .items()
                .map(|item| item.item_id())
                .collect()
        })
    }

    fn selected_tab(&self, pane: EntityId) -> Option<EntityId> {
        let pane = self.find(pane)?;
        pane.read(self.cx).active_item().map(|item| item.item_id())
    }

    fn focused_pane_id(&self) -> Option<EntityId> {
        let focus = self
            .focus
            .clone()
            .unwrap_or_else(|| self.workspace.read(self.cx).active_pane().clone());
        Some(focus.entity_id())
    }

    fn neighbor(&self, pane: EntityId, direction: SplitDirection) -> Option<EntityId> {
        let pane = self.find(pane)?;
        let workspace = self.workspace.read(self.cx);
        // Uses the bounds of the last frame, like Zed's own pane navigation.
        workspace
            .center()
            .find_pane_in_direction(&pane, direction, self.cx)
            .map(|pane| pane.entity_id())
    }

    fn insert_tab(&mut self, pane: EntityId, index: usize, tab: EntityId) {
        let position = self
            .offered
            .iter()
            .position(|item| item.item_id() == tab)
            .expect("offer the item before create_tab");
        let item = self.offered.remove(position);
        let pane = self.pane(pane);
        let window = &mut *self.window;
        pane.update(self.cx, |pane, cx| {
            pane.add_item(item, false, false, Some(index), window, cx)
        });
    }

    fn remove_tab(&mut self, pane_id: EntityId, tab: EntityId) {
        let pane = self.pane(pane_id);
        let item = pane
            .read(self.cx)
            .items()
            .find(|item| item.item_id() == tab)
            .expect("controller passes live tab ids")
            .boxed_clone();
        let clean = Pane::skip_save_on_close(item.as_ref(), self.workspace.read(self.cx), self.cx);
        let window = &mut *self.window;
        pane.update(self.cx, |pane, cx| {
            if clean {
                pane.remove_item(tab, false, false, window, cx);
            } else {
                // shortcut: a dirty tab closes after Zed's save prompt, not within this command,
                // and Zed then closes its pane if empty; upgrade if a caller needs the outcome.
                pane.close_item_by_id(tab, SaveIntent::Close, window, cx)
                    .detach_and_log_err(cx);
            }
        });
        if !clean {
            self.prompting = Some(pane_id);
        }
    }

    fn move_tab(&mut self, tab: EntityId, from: EntityId, to: EntityId, index: usize) {
        let (from, to) = (self.pane(from), self.pane(to));
        workspace::move_item(&from, &to, tab, index, from != to, self.window, self.cx);
    }

    fn select_tab(&mut self, pane: EntityId, tab: EntityId) {
        let pane = self.pane(pane);
        let window = &mut *self.window;
        pane.update(self.cx, |pane, cx| {
            let index = pane.items().position(|item| item.item_id() == tab);
            if let Some(index) = index {
                pane.activate_item(index, false, false, window, cx);
            }
        });
    }

    fn split_pane(&mut self, pane: EntityId, direction: SplitDirection) -> EntityId {
        let pane = self.pane(pane);
        let window = &mut *self.window;
        let new = self.workspace.update(self.cx, |workspace, cx| {
            workspace.split_pane(pane, direction, window, cx)
        });
        new.entity_id()
    }

    fn close_pane(&mut self, pane: EntityId) {
        // Zed closes this pane itself once the prompt is answered; closing it here would ask twice.
        if self.prompting == Some(pane) {
            return;
        }
        let pane = self.pane(pane);
        let window = &mut *self.window;
        pane.update(self.cx, |pane, cx| {
            if pane.items_len() == 0 {
                // shortcut: the pane leaves the layout when effects flush, not within this command;
                // upgrade by making `Workspace::remove_pane` public if a command must see it gone.
                cx.emit(PaneEvent::Remove {
                    focus_on_pane: None,
                });
            } else {
                // Zed asks to save dirty items, then removes the emptied pane.
                pane.close_all_items(
                    &CloseAllItems {
                        save_intent: None,
                        close_pinned: true,
                    },
                    window,
                    cx,
                )
                .detach_and_log_err(cx);
            }
        });
        if self.focus.as_ref() == Some(&pane) {
            self.focus = None;
        }
    }

    fn focus_pane(&mut self, pane: EntityId) {
        let pane = self.pane(pane);
        // The pane passes focus on to its active item.
        let handle = pane.focus_handle(self.cx);
        self.window.focus(&handle, self.cx);
        self.focus = Some(pane);
    }
}

fn init(cx: &mut App) {
    cx.set_global(Adapters::default());
    cx.observe_new(|workspace: &mut Workspace, _, cx| install(workspace, cx))
        .detach();
}

fn install(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    let adapter = Rc::new(Adapter {
        delegate: RefCell::new(Box::new(())),
        in_command: Cell::new(false),
        pending_split: Cell::new(None),
        moved: RefCell::default(),
    });
    let id = cx.entity_id();
    cx.global_mut::<Adapters>().0.insert(id, adapter.clone());
    cx.on_release(move |_, cx| {
        cx.global_mut::<Adapters>().0.remove(&id);
    })
    .detach();

    workspace.set_can_split(Some(Rc::new({
        let adapter = adapter.clone();
        move |pane, direction, _, cx| {
            let allowed = adapter.in_command.get()
                || (config(cx).allow_splits
                    && adapter
                        .delegate
                        .borrow_mut()
                        .should_split_pane(pane.entity_id(), direction));
            if allowed {
                adapter
                    .pending_split
                    .set(Some((pane.entity_id(), direction)));
            }
            allowed
        }
    })));

    for pane in workspace.panes().to_vec() {
        install_pane(&pane, &adapter, cx);
    }
    cx.subscribe_self(move |_, event, cx| {
        if let workspace::Event::PaneAdded(pane) = event {
            install_pane(pane, &adapter, cx);
            if let Some((source, direction)) = adapter.pending_split.take() {
                adapter
                    .delegate
                    .borrow_mut()
                    .did_split_pane(source, pane.entity_id(), direction);
            }
        }
    })
    .detach();
}

fn install_pane(pane: &Entity<Pane>, adapter: &Rc<Adapter>, cx: &mut Context<Workspace>) {
    let pane_id = pane.entity_id();
    pane.update(cx, |pane, _| {
        let close = adapter.clone();
        pane.set_can_close_item(Some(Rc::new(move |item, _, cx| {
            close.in_command.get()
                || (config(cx).allow_close_tabs
                    && close.delegate.borrow_mut().should_close_tab(item, pane_id))
        })));
        // Drag-to-split targets; the drop itself is also vetoed by `Workspace::set_can_split`.
        pane.set_can_split(Some(Arc::new(|_, _, _, cx| config(cx).allow_splits)));
        pane.set_can_drop(Some(Arc::new(move |dragged, _, cx| {
            let config = config(cx);
            match dragged.downcast_ref::<DraggedTab>() {
                Some(tab) if tab.pane.entity_id() == pane_id => config.allow_tab_reordering,
                Some(_) => config.allow_cross_pane_tab_move,
                None => true,
            }
        })));
    });

    let adapter = adapter.clone();
    cx.subscribe(pane, move |workspace, pane, event, cx| {
        let mut delegate = adapter.delegate.borrow_mut();
        match event {
            PaneEvent::AddItem { item } => {
                if !adapter.moved.borrow_mut().remove(&item.item_id()) {
                    delegate.did_create_tab(item.item_id(), pane_id);
                }
            }
            PaneEvent::RemovedItem { item } => {
                // Events flush after the edit, so a moved item is already in its new pane.
                let destination = workspace.panes().iter().find_map(|other| {
                    let index = other.read(cx).index_for_item(item.as_ref())?;
                    (other != &pane).then(|| (other.entity_id(), index))
                });
                match destination {
                    Some((to, index)) => {
                        adapter.moved.borrow_mut().insert(item.item_id());
                        delegate.did_move_tab(item.item_id(), pane_id, to, index);
                    }
                    None => delegate.did_close_tab(item.item_id(), pane_id),
                }
            }
            PaneEvent::ActivateItem { .. } => {
                if let Some(item) = pane.read(cx).active_item() {
                    delegate.did_select_tab(item.item_id(), pane_id);
                }
            }
            PaneEvent::Focus => delegate.did_focus_pane(pane_id),
            // The workspace handled `Remove` first; it keeps the last pane.
            PaneEvent::Remove { .. } if !workspace.panes().contains(&pane) => {
                delegate.did_close_pane(pane_id)
            }
            _ => {}
        }
    })
    .detach();
}
