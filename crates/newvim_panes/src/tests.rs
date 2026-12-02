use super::*;
use SplitDirection::*;
use gpui::{Axis::*, bounds, point, size};

type Group = PaneGroup<&'static str>;
type Snap = TreeSnapshot<&'static str>;

fn snap(group: &Group) -> Snap {
    group.snapshot(|p| *p)
}

fn pane(id: &'static str) -> Snap {
    Snap::Pane { id }
}

fn split(axis: Axis, children: Vec<Snap>) -> Snap {
    let flexes = vec![1.0; children.len()];
    Snap::Split {
        axis,
        flexes,
        children,
    }
}

/// Lays out every axis evenly inside `area`, the way the renderer does on paint.
fn paint(group: &Group, area: Bounds<Pixels>) {
    fn paint_member(member: &Member<&'static str>, area: Bounds<Pixels>) {
        let Member::Axis(axis) = member else { return };
        let n = axis.members.len() as f32;
        let step = area.size.along(axis.axis) / n;
        let mut boxes = axis.bounding_boxes.lock();
        boxes.clear();
        for (i, child) in axis.members.iter().enumerate() {
            let child_area = match axis.axis {
                Horizontal => bounds(
                    point(area.origin.x + step * i as f32, area.origin.y),
                    size(step, area.size.height),
                ),
                Vertical => bounds(
                    point(area.origin.x, area.origin.y + step * i as f32),
                    size(area.size.width, step),
                ),
            };
            boxes.push(Some(child_area));
            paint_member(child, child_area);
        }
    }
    paint_member(&group.root, area);
}

fn window() -> Bounds<Pixels> {
    bounds(point(px(0.), px(0.)), size(px(1000.), px(800.)))
}

#[test]
fn split_places_new_pane_on_requested_side() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    assert_eq!(snap(&g), split(Horizontal, vec![pane("a"), pane("b")]));

    let mut g = Group::new("a");
    g.split(&"a", &"b", Up);
    assert_eq!(snap(&g), split(Vertical, vec![pane("b"), pane("a")]));
}

#[test]
fn split_along_same_axis_adds_sibling_and_cross_axis_nests() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"a", &"c", Right);
    assert_eq!(
        snap(&g),
        split(Horizontal, vec![pane("a"), pane("c"), pane("b")])
    );

    g.split(&"c", &"d", Down);
    assert_eq!(
        snap(&g),
        split(
            Horizontal,
            vec![
                pane("a"),
                split(Vertical, vec![pane("c"), pane("d")]),
                pane("b")
            ]
        )
    );
    assert_eq!(g.panes(), vec![&"a", &"c", &"d", &"b"]);
}

#[test]
fn split_of_unknown_pane_splits_first_pane() {
    let mut g = Group::new("a");
    g.split(&"missing", &"b", Right);
    assert_eq!(snap(&g), split(Horizontal, vec![pane("a"), pane("b")]));
}

#[test]
fn remove_collapses_single_child_splits() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Down);

    assert!(g.remove(&"c").unwrap());
    assert_eq!(snap(&g), split(Horizontal, vec![pane("a"), pane("b")]));
    assert!(g.remove(&"a").unwrap());
    assert_eq!(snap(&g), pane("b"));

    assert!(!g.remove(&"b").unwrap(), "the last pane is never removed");
    assert!(Group::new("a").remove(&"a").is_ok());
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    assert!(g.remove(&"zzz").is_err());
}

#[test]
fn remove_resets_sizes_of_the_shrunk_split() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Right);
    let Member::Axis(root) = &g.root else {
        panic!()
    };
    *root.flexes.lock() = vec![1.5, 1.0, 0.5];
    g.remove(&"c").unwrap();
    assert_eq!(snap(&g), split(Horizontal, vec![pane("a"), pane("b")]));
}

#[test]
fn move_to_border_spans_the_edge() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Down);

    assert!(g.move_to_border(&"c", Down).unwrap());
    assert_eq!(
        snap(&g),
        split(
            Vertical,
            vec![split(Horizontal, vec![pane("a"), pane("b")]), pane("c")]
        )
    );
    assert!(
        !g.move_to_border(&"c", Down).unwrap(),
        "already at that border"
    );
    assert!(g.move_to_border(&"c", Left).unwrap());
    assert_eq!(
        snap(&g),
        split(Horizontal, vec![pane("c"), pane("a"), pane("b")])
    );
}

#[test]
fn swap_exchanges_positions() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Down);
    g.swap(&"a", &"c");
    assert_eq!(
        snap(&g),
        split(
            Horizontal,
            vec![pane("c"), split(Vertical, vec![pane("b"), pane("a")])]
        )
    );
}

#[test]
fn geometry_queries_between_a_split_and_the_next_paint_do_not_panic() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    paint(&g, window());
    g.split(&"b", &"c", Right); // three panes, two painted boxes
    assert_eq!(g.find_pane_in_direction(&"c", Left, None), None);
    assert_eq!(
        g.pane_at_pixel_position(point(px(999.), px(1.))),
        Some(&"b")
    );
}

#[test]
fn find_pane_in_direction_uses_painted_geometry() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Down);
    assert_eq!(
        g.find_pane_in_direction(&"a", Right, None),
        None,
        "nothing painted yet"
    );

    paint(&g, window());
    assert_eq!(g.find_pane_in_direction(&"b", Down, None), Some(&"c"));
    assert_eq!(g.find_pane_in_direction(&"c", Left, None), Some(&"a"));
    assert_eq!(g.find_pane_in_direction(&"a", Left, None), None);
    // From "a", right goes to whichever of b/c is on the cursor's row.
    assert_eq!(
        g.find_pane_in_direction(&"a", Right, None),
        Some(&"c"),
        "center is in lower half"
    );
    let upper = point(px(100.), px(100.));
    assert_eq!(
        g.find_pane_in_direction(&"a", Right, Some(upper)),
        Some(&"b")
    );
}

#[test]
fn resize_moves_space_between_neighbours_and_keeps_total() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Right);
    paint(&g, window());

    let Member::Axis(root) = &g.root else {
        panic!()
    };
    let root_flexes = root.flexes.clone();
    let root = || root_flexes.lock().clone();

    g.resize(&"a", Horizontal, px(100.), &window());
    let flexes = root();
    assert!(
        flexes[0] > 1.0 && flexes[1] < 1.0 && flexes[2] == 1.0,
        "{flexes:?}"
    );
    assert!((flexes.iter().sum::<f32>() - 3.0).abs() < 1e-4);

    // Wrong axis: nothing to resize vertically in a horizontal-only layout.
    g.resize(&"a", Vertical, px(100.), &window());
    assert_eq!(root(), flexes);

    // Last pane grows by shrinking the one before it.
    g.resize(&"c", Horizontal, px(50.), &window());
    let after = root();
    assert!(after[2] > 1.0 && after[1] < flexes[1], "{after:?}");

    g.reset_pane_sizes();
    assert_eq!(root(), vec![1.0; 3]);
}

#[test]
fn load_rejects_flexes_that_do_not_match() {
    let members = vec![Member::Pane("a"), Member::Pane("b")];
    let axis = PaneAxis::load(Horizontal, members.clone(), Some(vec![1.5, 0.5]));
    assert_eq!(*axis.flexes.lock(), vec![1.5, 0.5]);
    let axis = PaneAxis::load(Horizontal, members.clone(), Some(vec![3.0, 3.0]));
    assert_eq!(*axis.flexes.lock(), vec![1.0, 1.0]);
    let axis = PaneAxis::load(Horizontal, members, Some(vec![2.0]));
    assert_eq!(*axis.flexes.lock(), vec![1.0, 1.0]);
}

#[test]
fn invert_and_column_count() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    g.split(&"b", &"c", Down);
    assert_eq!(g.full_height_column_count(), 2);
    g.invert_axies();
    assert_eq!(
        snap(&g),
        split(
            Vertical,
            vec![pane("a"), split(Horizontal, vec![pane("b"), pane("c")])]
        )
    );
    assert_eq!(g.full_height_column_count(), 2);
    assert_eq!((g.first_pane(), g.last_pane()), ("a", "c"));
}

#[test]
fn snapshot_serializes_as_tagged_json() {
    let mut g = Group::new("a");
    g.split(&"a", &"b", Right);
    let json = serde_json::to_value(snap(&g)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "type": "split", "axis": "Horizontal", "flexes": [1.0, 1.0],
            "children": [{"type": "pane", "id": "a"}, {"type": "pane", "id": "b"}]
        })
    );
}
