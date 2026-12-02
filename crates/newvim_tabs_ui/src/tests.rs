use super::*;
use gpui::{AppContext as _, BorrowAppContext, TestAppContext, VisualTestContext};
use project::{FakeFs, Project};
use settings::SettingsStore;
use workspace::{
    item::test::TestItem,
    pane::{CloseActiveItem, SplitMode},
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    ShouldClose(EntityId),
    Create(EntityId),
    Close(EntityId),
    Select(EntityId),
    ShouldSplit(EntityId, SplitDirection),
    Split(EntityId, EntityId, SplitDirection),
}

#[derive(Clone, Default)]
struct Recorder {
    events: Rc<RefCell<Vec<Event>>>,
    veto_close: bool,
}

impl Recorder {
    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }
}

impl<'a> Delegate<WorkspaceBackend<'a>> for Recorder {
    fn should_close_tab(&mut self, tab: EntityId, _: EntityId) -> bool {
        self.push(Event::ShouldClose(tab));
        !self.veto_close
    }
    fn did_create_tab(&mut self, tab: EntityId, _: EntityId) {
        self.push(Event::Create(tab));
    }
    fn did_close_tab(&mut self, tab: EntityId, _: EntityId) {
        self.push(Event::Close(tab));
    }
    fn did_select_tab(&mut self, tab: EntityId, _: EntityId) {
        self.push(Event::Select(tab));
    }
    fn should_split_pane(&mut self, pane: EntityId, direction: SplitDirection) -> bool {
        self.push(Event::ShouldSplit(pane, direction));
        true
    }
    fn did_split_pane(&mut self, pane: EntityId, new: EntityId, direction: SplitDirection) {
        self.push(Event::Split(pane, new, direction));
    }
}

async fn setup(
    cx: &mut TestAppContext,
    preset: TabsPreset,
    recorder: Recorder,
) -> (Entity<Workspace>, Entity<Pane>, &mut VisualTestContext) {
    cx.update(|cx| {
        let store = SettingsStore::test(cx);
        cx.set_global(store);
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        super::init(cx);
        cx.update_global(|store: &mut SettingsStore, cx| {
            store.update_user_settings(cx, |settings| {
                settings.tabs.get_or_insert_default().preset = Some(preset);
            });
        });
    });
    let project = Project::test(FakeFs::new(cx.executor()), [], cx).await;
    let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::test_new(project, window, cx));
    cx.update(|_, cx| assert!(set_delegate(&workspace, recorder, cx)));
    let pane = workspace.read_with(cx, |workspace, _| workspace.active_pane().clone());
    (workspace, pane, cx)
}

fn add_item(pane: &Entity<Pane>, cx: &mut VisualTestContext) -> EntityId {
    let item = cx.new(|cx| TestItem::new(cx).with_label("a"));
    pane.update_in(cx, |pane, window, cx| {
        pane.add_item(Box::new(item.clone()), true, true, None, window, cx)
    });
    cx.run_until_parked();
    item.entity_id()
}

async fn close_active(pane: &Entity<Pane>, cx: &mut VisualTestContext) {
    pane.update_in(cx, |pane, window, cx| {
        pane.close_active_item(&CloseActiveItem::default(), window, cx)
    })
    .await
    .unwrap();
    cx.run_until_parked();
}

fn split(pane: &Entity<Pane>, cx: &mut VisualTestContext) {
    pane.update_in(cx, |pane, window, cx| {
        pane.split(SplitDirection::Right, SplitMode::EmptyPane, window, cx)
    });
    cx.run_until_parked();
}

fn pane_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, _| workspace.panes().len())
}

#[gpui::test]
async fn veto_keeps_the_tab_open_when_closed_by_the_action(cx: &mut TestAppContext) {
    let recorder = Recorder {
        veto_close: true,
        ..Recorder::default()
    };
    let (_, pane, cx) = setup(cx, TabsPreset::Default, recorder.clone()).await;
    let item = add_item(&pane, cx);
    recorder.take();

    // `cmd-w`: dispatched to the focused item, handled by its pane.
    cx.dispatch_action(CloseActiveItem::default());
    cx.run_until_parked();
    assert_eq!(recorder.take(), [Event::ShouldClose(item)]);
    assert_eq!(pane.read_with(cx, |pane, _| pane.items_len()), 1);
}

#[gpui::test]
async fn ui_edits_notify_the_delegate(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    let (workspace, pane, cx) = setup(cx, TabsPreset::Default, recorder.clone()).await;

    let item = add_item(&pane, cx);
    // Zed activates a new item before it reports the addition.
    assert_eq!(recorder.take(), [Event::Select(item), Event::Create(item)]);

    split(&pane, cx);
    let new = workspace.read_with(cx, |workspace, _| workspace.panes()[1].entity_id());
    let right = SplitDirection::Right;
    assert_eq!(
        recorder.take(),
        [
            Event::ShouldSplit(pane.entity_id(), right),
            Event::Split(pane.entity_id(), new, right)
        ]
    );

    close_active(&pane, cx).await;
    assert_eq!(
        recorder.take(),
        [Event::ShouldClose(item), Event::Close(item)]
    );
}

#[gpui::test]
async fn single_pane_blocks_splits(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    let (workspace, pane, cx) = setup(cx, TabsPreset::SinglePane, recorder.clone()).await;
    add_item(&pane, cx);
    split(&pane, cx);
    let same = workspace.update_in(cx, |workspace, window, cx| {
        workspace.split_pane(pane.clone(), SplitDirection::Down, window, cx)
    });
    assert_eq!(same, pane);
    assert_eq!(pane_count(&workspace, cx), 1);
    assert!(
        !recorder
            .take()
            .iter()
            .any(|event| matches!(event, Event::ShouldSplit(..)))
    );
}

#[gpui::test]
async fn read_only_blocks_closing(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    let (_, pane, cx) = setup(cx, TabsPreset::ReadOnly, recorder.clone()).await;
    add_item(&pane, cx);
    recorder.take();
    close_active(&pane, cx).await;
    assert_eq!(pane.read_with(cx, |pane, _| pane.items_len()), 1);
    assert_eq!(recorder.take(), []);
}

#[gpui::test]
async fn settings_reload_reapplies_the_preset(cx: &mut TestAppContext) {
    let (workspace, pane, cx) = setup(cx, TabsPreset::SinglePane, Recorder::default()).await;
    split(&pane, cx);
    assert_eq!(pane_count(&workspace, cx), 1);
    cx.update(|_, cx| {
        cx.update_global(|store: &mut SettingsStore, cx| {
            store.update_user_settings(cx, |settings| {
                settings.tabs.get_or_insert_default().preset = Some(TabsPreset::Default);
            });
        });
    });
    split(&pane, cx);
    assert_eq!(pane_count(&workspace, cx), 2);
}

#[gpui::test]
async fn controller_commands_drive_the_workspace(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    let (workspace, pane, cx) = setup(cx, TabsPreset::Default, recorder.clone()).await;
    let item = cx.new(|cx| TestItem::new(cx).with_label("a"));

    let new = cx.update(|window, cx| {
        with_controller(&workspace, window, cx, |tabs| {
            let tab = tabs.backend_mut().offer(Box::new(item.clone()));
            assert!(tabs.create_tab(tab, None));
            assert_eq!(tabs.tabs(pane.entity_id()), [tab]);
            tabs.split_pane(None, SplitDirection::Right).unwrap()
        })
    });
    cx.run_until_parked();
    assert_eq!(pane_count(&workspace, cx), 2);
    let events = recorder.take();
    assert!(events.contains(&Event::Create(item.entity_id())));
    assert!(events.contains(&Event::Split(pane.entity_id(), new, SplitDirection::Right)));
    // The controller asked once; the pane hook did not ask again.
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::ShouldSplit(..)))
            .count(),
        1
    );
}
