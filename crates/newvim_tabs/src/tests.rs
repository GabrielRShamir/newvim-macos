use super::*;
use std::{cell::RefCell, rc::Rc};

type Memory = MemoryBackend<u64>;
type Controller = TabsController<Memory>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    ShouldCreate(u64, usize),
    Create(u64, usize),
    ShouldCloseTab(u64, usize),
    CloseTab(u64, usize),
    Select(u64, usize),
    Move(u64, usize, usize, usize),
    ShouldSplit(usize, SplitDirection),
    Split(usize, usize, SplitDirection),
    ShouldClosePane(usize),
    ClosePane(usize),
    Focus(usize),
}

#[derive(Default, Clone)]
struct Recorder {
    events: Rc<RefCell<Vec<Event>>>,
    veto: Option<Event>,
}

impl Recorder {
    fn record(&self, event: Event) -> bool {
        self.events.borrow_mut().push(event);
        self.veto != Some(event)
    }

    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

impl Delegate<Memory> for Recorder {
    fn should_create_tab(&mut self, tab: u64, pane: usize) -> bool {
        self.record(Event::ShouldCreate(tab, pane))
    }
    fn did_create_tab(&mut self, tab: u64, pane: usize) {
        self.record(Event::Create(tab, pane));
    }
    fn should_close_tab(&mut self, tab: u64, pane: usize) -> bool {
        self.record(Event::ShouldCloseTab(tab, pane))
    }
    fn did_close_tab(&mut self, tab: u64, pane: usize) {
        self.record(Event::CloseTab(tab, pane));
    }
    fn did_select_tab(&mut self, tab: u64, pane: usize) {
        self.record(Event::Select(tab, pane));
    }
    fn did_move_tab(&mut self, tab: u64, from: usize, to: usize, index: usize) {
        self.record(Event::Move(tab, from, to, index));
    }
    fn should_split_pane(&mut self, pane: usize, direction: SplitDirection) -> bool {
        self.record(Event::ShouldSplit(pane, direction))
    }
    fn did_split_pane(&mut self, pane: usize, new: usize, direction: SplitDirection) {
        self.record(Event::Split(pane, new, direction));
    }
    fn should_close_pane(&mut self, pane: usize) -> bool {
        self.record(Event::ShouldClosePane(pane))
    }
    fn did_close_pane(&mut self, pane: usize) {
        self.record(Event::ClosePane(pane));
    }
    fn did_focus_pane(&mut self, pane: usize) {
        self.record(Event::Focus(pane));
    }
}

#[test]
fn hooks_report_all_commands_in_order_with_actual_ids() {
    use Event::*;
    use SplitDirection::Right;
    let mut tabs = Controller::new(Memory::default(), Config::default());
    let log = Recorder::default();
    tabs.set_delegate(log.clone());

    assert!(tabs.create_tab(10, None));
    assert!(tabs.create_tab(20, None));
    let right = tabs.split_pane(None, Right).unwrap();
    assert!(tabs.select_tab(10));
    assert!(tabs.move_tab(20, right, Some(0)));
    assert!(tabs.close_tab(20));
    assert_eq!(tabs.all_pane_ids(), [0]);
    assert_eq!(tabs.tabs(0), [10]);
    assert_eq!(tabs.selected_tab(0), Some(10));
    assert_eq!(tabs.focused_pane_id(), Some(0));
    assert_eq!(
        log.take(),
        [
            ShouldCreate(10, 0),
            Create(10, 0),
            ShouldCreate(20, 0),
            Create(20, 0),
            ShouldSplit(0, Right),
            Split(0, right, Right),
            Focus(right),
            Select(10, 0),
            Focus(0),
            Move(20, 0, right, 0),
            Focus(right),
            ShouldCloseTab(20, right),
            ShouldClosePane(right),
            CloseTab(20, right),
            ClosePane(right),
            Focus(0),
        ]
    );
}

#[test]
fn vetoes_leave_layout_tabs_selection_focus_and_id_generation_untouched() {
    use Event::*;
    use SplitDirection::Right;
    let mut tabs = Controller::new(Memory::default(), Config::default());
    assert!(tabs.create_tab(10, None));
    let right = tabs.split_pane(None, Right).unwrap();
    assert!(tabs.create_tab(20, None));
    for (i, (veto, command)) in [
        (
            ShouldCreate(30, right),
            (|c: &mut Controller| c.create_tab(30, None)) as fn(&mut Controller) -> bool,
        ),
        (ShouldSplit(right, Right), |c| {
            c.split_pane(None, Right).is_some()
        }),
        (ShouldCloseTab(20, right), |c| c.close_tab(20)),
        (ShouldClosePane(right), |c| c.close_pane(1)),
        (ShouldClosePane(right), |c| c.close_tab(20)),
        (ShouldClosePane(right), |c| c.move_tab(20, 0, None)),
    ]
    .into_iter()
    .enumerate()
    {
        let log = Recorder {
            veto: Some(veto),
            ..Recorder::default()
        };
        tabs.set_delegate(log.clone());
        assert!(!command(&mut tabs), "{veto:?}");
        if i == 4 {
            assert_eq!(log.take(), [ShouldCloseTab(20, right), veto]);
        } else {
            assert_eq!(log.take(), [veto]);
        }
        assert_eq!(tabs.all_pane_ids(), [0, right]);
        assert_eq!(tabs.tabs(0), [10]);
        assert_eq!(tabs.tabs(right), [20]);
        assert_eq!(tabs.selected_tab(0), Some(10));
        assert_eq!(tabs.selected_tab(right), Some(20));
        assert_eq!(tabs.focused_pane_id(), Some(right));
    }
    tabs.set_delegate(());
    assert_eq!(tabs.split_pane(None, Right), Some(right + 1));
}

#[test]
fn config_presets_match_bonsplit_and_block_before_delegation() {
    assert_eq!(
        Config::default(),
        Config {
            allow_splits: true,
            allow_close_tabs: true,
            allow_close_last_pane: false,
            allow_tab_reordering: true,
            allow_cross_pane_tab_move: true,
            auto_close_empty_panes: true,
            new_tab_position: NewTabPosition::Current,
        }
    );
    let single = Config::single_pane();
    assert_eq!(
        single,
        Config {
            allow_splits: false,
            ..Config::default()
        }
    );
    let mut tabs = Controller::new(Memory::default(), single);
    let log = Recorder::default();
    tabs.set_delegate(log.clone());
    assert_eq!(tabs.split_pane(None, SplitDirection::Left), None);
    assert!(!tabs.close_pane(0));
    assert_eq!(log.take(), []);
    assert!(tabs.create_tab(1, None));
    assert!(tabs.close_tab(1));
    assert_eq!(tabs.all_pane_ids(), [0]);

    let read_only = Config::read_only();
    assert_eq!(
        read_only,
        Config {
            allow_close_tabs: false,
            allow_tab_reordering: false,
            allow_cross_pane_tab_move: false,
            ..single
        }
    );
    let mut backend = Memory::default();
    let right = backend.split_pane(0, SplitDirection::Right);
    backend.insert_tab(0, 0, 1);
    backend.insert_tab(0, 1, 2);
    let mut tabs = Controller::new(backend, read_only);
    let log = Recorder::default();
    tabs.set_delegate(log.clone());
    assert!(!tabs.close_tab(2));
    assert!(!tabs.close_pane(0));
    assert!(!tabs.move_tab(1, 0, Some(1)));
    assert!(!tabs.move_tab(1, right, None));
    assert_eq!(log.take(), []);
    assert_eq!(tabs.tabs(0), [1, 2]);
    assert!(tabs.create_tab(3, Some(right)));
}

#[test]
fn config_can_close_last_pane_but_never_auto_closes_it() {
    let config = Config {
        allow_close_last_pane: true,
        ..Config::default()
    };
    let mut tabs = Controller::new(Memory::default(), config);
    assert!(tabs.create_tab(10, None));
    assert!(tabs.close_tab(10));
    assert_eq!(tabs.all_pane_ids(), [0]);
    assert_eq!(tabs.focused_pane_id(), Some(0));
    assert!(tabs.close_pane(0));
    assert!(tabs.all_pane_ids().is_empty());
    assert_eq!(tabs.focused_pane_id(), None);
    assert!(!tabs.create_tab(10, None));
    assert_eq!(tabs.split_pane(None, SplitDirection::Up), None);
}

#[test]
fn move_switches_are_independent_and_empty_panes_can_be_kept() {
    for allow_reorder in [true, false] {
        let config = Config {
            allow_tab_reordering: allow_reorder,
            allow_cross_pane_tab_move: !allow_reorder,
            auto_close_empty_panes: false,
            ..Config::default()
        };
        let mut tabs = Controller::new(Memory::default(), config);
        assert!(tabs.create_tab(10, None));
        assert!(tabs.create_tab(20, None));
        let right = tabs.split_pane(None, SplitDirection::Right).unwrap();
        assert_eq!(tabs.move_tab(10, 0, Some(1)), allow_reorder);
        assert_eq!(tabs.selected_tab(0), Some(20));
        assert_eq!(
            tabs.tabs(0),
            if allow_reorder { [20, 10] } else { [10, 20] }
        );
        assert_eq!(tabs.move_tab(10, right, None), !allow_reorder);
        if !allow_reorder {
            assert_eq!(tabs.selected_tab(right), Some(10));
            assert!(tabs.move_tab(20, right, Some(0)));
            assert_eq!(tabs.tabs(right), [20, 10]);
            assert_eq!(tabs.selected_tab(0), None);
            assert_eq!(tabs.selected_tab(right), Some(20));
        } else {
            tabs.close_tab(10);
            tabs.close_tab(20);
        }
        assert!(tabs.tabs(0).is_empty());
        assert_eq!(tabs.all_pane_ids(), [0, right]);
    }
}

#[test]
fn moving_final_tab_notifies_before_source_close_then_focus() {
    use Event::*;
    let mut tabs = Controller::new(Memory::default(), Config::default());
    assert!(tabs.create_tab(10, None));
    let right = tabs.split_pane(None, SplitDirection::Right).unwrap();
    assert!(tabs.focus_pane(0));
    let log = Recorder::default();
    tabs.set_delegate(log.clone());
    assert!(tabs.move_tab(10, right, None));
    assert_eq!(tabs.all_pane_ids(), [right]);
    assert_eq!(tabs.tabs(right), [10]);
    assert_eq!(tabs.selected_tab(right), Some(10));
    assert_eq!(
        log.take(),
        [
            ShouldClosePane(0),
            Move(10, 0, right, 0),
            ClosePane(0),
            Focus(right)
        ]
    );
}

#[test]
fn new_tab_position_and_close_selection_follow_tab_order() {
    for new_tab_position in [NewTabPosition::Current, NewTabPosition::End] {
        let config = Config {
            new_tab_position,
            ..Config::default()
        };
        let mut tabs = Controller::new(Memory::default(), config);
        assert!(tabs.create_tab(1, None));
        assert!(tabs.create_tab(2, None));
        assert!(tabs.select_tab(1));
        assert!(tabs.create_tab(3, None));
        assert_eq!(
            tabs.tabs(0),
            if new_tab_position == NewTabPosition::Current {
                [1, 3, 2]
            } else {
                [1, 2, 3]
            }
        );
        assert_eq!(tabs.selected_tab(0), Some(3));
        assert!(tabs.close_tab(3));
        assert_eq!(tabs.selected_tab(0), Some(2));
    }
}

#[test]
fn directional_focus_follows_nested_layout_and_stops_at_edges() {
    use SplitDirection::*;
    let mut tabs = Controller::new(Memory::default(), Config::default());
    let right = tabs.split_pane(None, Right).unwrap();
    let lower_right = tabs.split_pane(None, Down).unwrap();
    let upper_left = tabs.split_pane(Some(0), Up).unwrap();
    let log = Recorder::default();
    tabs.set_delegate(log.clone());
    assert_eq!(tabs.all_pane_ids(), [upper_left, 0, right, lower_right]);
    assert!(tabs.navigate_focus(Right));
    assert_eq!(tabs.focused_pane_id(), Some(right));
    assert!(tabs.navigate_focus(Down));
    assert_eq!(tabs.focused_pane_id(), Some(lower_right));
    assert!(!tabs.navigate_focus(Down));
    assert!(!tabs.navigate_focus(Right));
    assert!(tabs.navigate_focus(Left));
    assert_eq!(tabs.focused_pane_id(), Some(0));
    assert!(tabs.navigate_focus(Up));
    assert_eq!(tabs.focused_pane_id(), Some(upper_left));
    assert!(!tabs.focus_pane(upper_left));
    assert_eq!(
        log.take(),
        [
            Event::Focus(right),
            Event::Focus(lower_right),
            Event::Focus(0),
            Event::Focus(upper_left)
        ]
    );
}

#[test]
fn invalid_commands_leave_state_unchanged_and_emit_no_hooks() {
    let mut tabs = Controller::new(Memory::default(), Config::default());
    assert!(tabs.create_tab(10, None));
    let log = Recorder::default();
    tabs.set_delegate(log.clone());
    assert!(!tabs.create_tab(10, None));
    assert!(!tabs.create_tab(20, Some(9)));
    assert!(!tabs.select_tab(20));
    assert!(!tabs.close_tab(20));
    assert!(!tabs.move_tab(10, 9, None));
    assert!(!tabs.move_tab(10, 0, Some(1)));
    assert!(!tabs.move_tab(10, 0, Some(0)));
    assert!(!tabs.focus_pane(9));
    assert!(!tabs.close_pane(9));
    assert_eq!(tabs.split_pane(Some(9), SplitDirection::Down), None);
    assert_eq!(tabs.tabs(0), [10]);
    assert_eq!(tabs.selected_tab(0), Some(10));
    assert_eq!(log.take(), []);
}
