//! The split-pane layout tree: which panes exist, how they are split, and how big each one is.
//!
//! Generic over the pane handle `P`, so it knows nothing about tabs, projects, or rendering.
//! The `workspace` crate draws it; tests drive it directly.
//!
//! Layout invariants (hold after every public operation):
//! - a split never has fewer than two children (removing down to one collapses it);
//! - `flexes` always has one entry per child and sums to the child count (1.0 each = equal);
//! - `bounding_boxes` is rebuilt by the renderer on every paint, so between a structural change
//!   and the next paint it is stale (geometry queries are only meaningful after a paint).
//!
//! `flexes` and `bounding_boxes` sit behind `Arc<Mutex>` because the renderer writes them while
//! painting and while the user drags a divider; the tree only reads them between frames.

use anyhow::Result;
use gpui::{Along, Axis, Bounds, Pixels, Point, px};
use parking_lot::Mutex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Distance past a pane's edge at which directional focus looks for a neighbour.
pub const HANDLE_HITBOX_SIZE: f32 = 4.0;
pub const HORIZONTAL_MIN_SIZE: f32 = 80.;
pub const VERTICAL_MIN_SIZE: f32 = 100.;

/// The whole layout of one window's center area.
#[derive(Clone)]
pub struct PaneGroup<P> {
    pub root: Member<P>,
}

#[derive(Debug, Clone)]
pub enum Member<P> {
    Axis(PaneAxis<P>),
    Pane(P),
}

/// Two or more members laid out along one axis.
#[derive(Debug, Clone)]
pub struct PaneAxis<P> {
    pub axis: Axis,
    pub members: Vec<Member<P>>,
    /// Relative sizes, e.g. `[1.33, 1.0, 0.67]`.
    pub flexes: Arc<Mutex<Vec<f32>>>,
    /// Last painted bounds of each member; `None` until first paint.
    pub bounding_boxes: Arc<Mutex<Vec<Option<Bounds<Pixels>>>>>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    Up,
    Down,
    Left,
    Right,
}

/// A serializable picture of the layout (the equivalent of Bonsplit's `treeSnapshot`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TreeSnapshot<Id> {
    Pane {
        id: Id,
    },
    Split {
        axis: Axis,
        flexes: Vec<f32>,
        children: Vec<TreeSnapshot<Id>>,
    },
}

impl<P: Clone + PartialEq> PaneGroup<P> {
    pub fn new(pane: P) -> Self {
        Self {
            root: Member::Pane(pane),
        }
    }

    pub fn with_root(root: Member<P>) -> Self {
        Self { root }
    }

    /// Splits `old_pane`, placing `new_pane` on the `direction` side of it.
    /// If `old_pane` isn't in the tree, the first pane is split instead.
    pub fn split(&mut self, old_pane: &P, new_pane: &P, direction: SplitDirection) {
        let found = match &mut self.root {
            Member::Pane(pane) => {
                if pane == old_pane {
                    self.root = Member::new_axis(old_pane.clone(), new_pane.clone(), direction);
                    true
                } else {
                    false
                }
            }
            Member::Axis(axis) => axis.split(old_pane, new_pane, direction),
        };

        if !found {
            let first_pane = self.root.first_pane();
            match &mut self.root {
                Member::Pane(_) => {
                    self.root = Member::new_axis(first_pane, new_pane.clone(), direction);
                }
                Member::Axis(axis) => {
                    let _ = axis.split(&first_pane, new_pane, direction);
                }
            }
        }
    }

    /// Returns:
    /// - Ok(true) if it found and removed a pane
    /// - Ok(false) if it found but did not remove the pane (it is the only pane)
    /// - Err(_) if it did not find the pane
    pub fn remove(&mut self, pane: &P) -> Result<bool> {
        match &mut self.root {
            Member::Pane(_) => Ok(false),
            Member::Axis(axis) => {
                if let Some(last_pane) = axis.remove(pane)? {
                    self.root = last_pane;
                }
                Ok(true)
            }
        }
    }

    /// Moves `active_pane` to span the entire border in `direction`
    /// (like Vim's ctrl-w shift-[hjkl]).
    ///
    /// Returns Ok(true) if moved, Ok(false) if already there or it is the only pane,
    /// Err(_) if not found.
    pub fn move_to_border(&mut self, active_pane: &P, direction: SplitDirection) -> Result<bool> {
        if let Some(pane) = self.find_pane_at_border(direction)
            && pane == active_pane
        {
            return Ok(false);
        }

        if !self.remove(active_pane)? {
            return Ok(false);
        }

        if let Member::Axis(root) = &mut self.root
            && direction.axis() == root.axis
        {
            let idx = if direction.increasing() {
                root.members.len()
            } else {
                0
            };
            root.insert_pane(idx, active_pane);
            return Ok(true);
        }

        let members = if direction.increasing() {
            vec![self.root.clone(), Member::Pane(active_pane.clone())]
        } else {
            vec![Member::Pane(active_pane.clone()), self.root.clone()]
        };
        self.root = Member::Axis(PaneAxis::new(direction.axis(), members));
        Ok(true)
    }

    fn find_pane_at_border(&self, direction: SplitDirection) -> Option<&P> {
        match &self.root {
            Member::Pane(pane) => Some(pane),
            Member::Axis(axis) => axis.find_pane_at_border(direction),
        }
    }

    /// Grows (positive `amount`) or shrinks `pane` along `axis`, taking space from its neighbour.
    /// `bounds` is the container size to use when nothing has been painted yet.
    pub fn resize(&mut self, pane: &P, axis: Axis, amount: Pixels, bounds: &Bounds<Pixels>) {
        if let Member::Axis(root) = &mut self.root {
            let _ = root.resize(pane, axis, amount, bounds);
        }
    }

    pub fn reset_pane_sizes(&mut self) {
        if let Member::Axis(axis) = &mut self.root {
            axis.reset_pane_sizes();
        }
    }

    /// Exchanges the positions of two panes.
    pub fn swap(&mut self, from: &P, to: &P) {
        if let Member::Axis(axis) = &mut self.root {
            axis.swap(from, to);
        }
    }

    pub fn bounding_box_for_pane(&self, pane: &P) -> Option<Bounds<Pixels>> {
        match &self.root {
            Member::Pane(_) => None,
            Member::Axis(axis) => axis.bounding_box_for_pane(pane),
        }
    }

    pub fn pane_at_pixel_position(&self, coordinate: Point<Pixels>) -> Option<&P> {
        match &self.root {
            Member::Pane(pane) => Some(pane),
            Member::Axis(axis) => axis.pane_at_pixel_position(coordinate),
        }
    }

    /// The pane adjacent to `active_pane` in `direction`, using last painted bounds.
    /// `cursor` (if inside the active pane) picks the neighbour on the cursor's row/column.
    pub fn find_pane_in_direction(
        &self,
        active_pane: &P,
        direction: SplitDirection,
        cursor: Option<Point<Pixels>>,
    ) -> Option<&P> {
        let bounding_box = self.bounding_box_for_pane(active_pane)?;
        let center = match cursor {
            Some(cursor) if bounding_box.contains(&cursor) => cursor,
            _ => bounding_box.center(),
        };
        let gap = px(HANDLE_HITBOX_SIZE);
        let target = match direction {
            SplitDirection::Left => Point::new(bounding_box.left() - gap, center.y),
            SplitDirection::Right => Point::new(bounding_box.right() + gap, center.y),
            SplitDirection::Up => Point::new(center.x, bounding_box.top() - gap),
            SplitDirection::Down => Point::new(center.x, bounding_box.bottom() + gap),
        };
        self.pane_at_pixel_position(target)
    }

    /// All panes, in reading order (left-to-right, top-to-bottom).
    pub fn panes(&self) -> Vec<&P> {
        let mut panes = Vec::new();
        self.root.collect_panes(&mut panes);
        panes
    }

    pub fn first_pane(&self) -> P {
        self.root.first_pane()
    }

    pub fn last_pane(&self) -> P {
        self.root.last_pane()
    }

    /// Number of columns that span the full height (used to size side docks).
    pub fn full_height_column_count(&self) -> usize {
        self.root.full_height_column_count()
    }

    /// Turns every horizontal split vertical and vice versa.
    pub fn invert_axies(&mut self) {
        self.root.invert_pane_axies();
    }

    pub fn snapshot<Id>(&self, id: impl Fn(&P) -> Id + Copy) -> TreeSnapshot<Id> {
        self.root.snapshot(id)
    }
}

impl<P: Clone + PartialEq> Member<P> {
    fn new_axis(old_pane: P, new_pane: P, direction: SplitDirection) -> Self {
        let members = if direction.increasing() {
            vec![Member::Pane(old_pane), Member::Pane(new_pane)]
        } else {
            vec![Member::Pane(new_pane), Member::Pane(old_pane)]
        };
        Member::Axis(PaneAxis::new(direction.axis(), members))
    }

    fn first_pane(&self) -> P {
        match self {
            Member::Axis(axis) => axis.members[0].first_pane(),
            Member::Pane(pane) => pane.clone(),
        }
    }

    fn last_pane(&self) -> P {
        match self {
            Member::Axis(axis) => axis.members.last().unwrap().last_pane(),
            Member::Pane(pane) => pane.clone(),
        }
    }

    pub fn contains_pane(&self, needle: &P) -> bool {
        match self {
            Member::Pane(pane) => pane == needle,
            Member::Axis(axis) => axis.members.iter().any(|m| m.contains_pane(needle)),
        }
    }

    fn collect_panes<'a>(&'a self, panes: &mut Vec<&'a P>) {
        match self {
            Member::Axis(axis) => axis.members.iter().for_each(|m| m.collect_panes(panes)),
            Member::Pane(pane) => panes.push(pane),
        }
    }

    fn invert_pane_axies(&mut self) {
        if let Self::Axis(axis) = self {
            axis.axis = axis.axis.invert();
            axis.members.iter_mut().for_each(Member::invert_pane_axies);
        }
    }

    fn full_height_column_count(&self) -> usize {
        match self {
            Member::Pane(_) => 1,
            Member::Axis(axis) => {
                let counts = axis.members.iter().map(Member::full_height_column_count);
                match axis.axis {
                    Axis::Horizontal => counts.sum::<usize>().max(1),
                    Axis::Vertical => counts.max().unwrap_or(1),
                }
            }
        }
    }

    fn snapshot<Id>(&self, id: impl Fn(&P) -> Id + Copy) -> TreeSnapshot<Id> {
        match self {
            Member::Pane(pane) => TreeSnapshot::Pane { id: id(pane) },
            Member::Axis(axis) => TreeSnapshot::Split {
                axis: axis.axis,
                flexes: axis.flexes.lock().clone(),
                children: axis.members.iter().map(|m| m.snapshot(id)).collect(),
            },
        }
    }
}

impl<P: Clone + PartialEq> PaneAxis<P> {
    pub fn new(axis: Axis, members: Vec<Member<P>>) -> Self {
        Self::load(axis, members, None)
    }

    /// Like `new`, restoring saved `flexes`; invalid ones fall back to equal sizes.
    pub fn load(axis: Axis, members: Vec<Member<P>>, flexes: Option<Vec<f32>>) -> Self {
        let mut flexes = flexes.unwrap_or_else(|| vec![1.; members.len()]);
        if flexes.len() != members.len()
            || (flexes.iter().copied().sum::<f32>() - flexes.len() as f32).abs() >= 0.001
        {
            flexes = vec![1.; members.len()];
        }
        let bounding_boxes = vec![None; members.len()];
        Self {
            axis,
            members,
            flexes: Arc::new(Mutex::new(flexes)),
            bounding_boxes: Arc::new(Mutex::new(bounding_boxes)),
        }
    }

    fn split(&mut self, old_pane: &P, new_pane: &P, direction: SplitDirection) -> bool {
        for idx in 0..self.members.len() {
            match &mut self.members[idx] {
                Member::Axis(axis) => {
                    if axis.split(old_pane, new_pane, direction) {
                        return true;
                    }
                }
                Member::Pane(pane) if pane == old_pane => {
                    if direction.axis() == self.axis {
                        self.insert_pane(idx + direction.increasing() as usize, new_pane);
                    } else {
                        self.members[idx] =
                            Member::new_axis(old_pane.clone(), new_pane.clone(), direction);
                    }
                    return true;
                }
                Member::Pane(_) => {}
            }
        }
        false
    }

    fn insert_pane(&mut self, idx: usize, new_pane: &P) {
        self.members.insert(idx, Member::Pane(new_pane.clone()));
        self.reset_own_sizes();
    }

    // Bounding boxes are left alone: the renderer resizes them on the next paint.
    fn reset_own_sizes(&self) {
        *self.flexes.lock() = vec![1.; self.members.len()];
    }

    fn find_pane_at_border(&self, direction: SplitDirection) -> Option<&P> {
        if self.axis != direction.axis() {
            return None;
        }
        let member = if direction.increasing() {
            self.members.last()
        } else {
            self.members.first()
        };
        match member? {
            Member::Pane(pane) => Some(pane),
            Member::Axis(_) => None,
        }
    }

    /// Ok(Some(member)) means this axis shrank to one member, which should replace it.
    fn remove(&mut self, pane_to_remove: &P) -> Result<Option<Member<P>>> {
        let mut found_pane = false;
        let mut remove_member = None;
        for (idx, member) in self.members.iter_mut().enumerate() {
            match member {
                Member::Axis(axis) => {
                    if let Ok(last_pane) = axis.remove(pane_to_remove) {
                        if let Some(last_pane) = last_pane {
                            *member = last_pane;
                        }
                        found_pane = true;
                        break;
                    }
                }
                Member::Pane(pane) => {
                    if pane == pane_to_remove {
                        found_pane = true;
                        remove_member = Some(idx);
                        break;
                    }
                }
            }
        }

        anyhow::ensure!(found_pane, "Pane not found");
        if let Some(idx) = remove_member {
            self.members.remove(idx);
            self.reset_own_sizes();
        }
        if self.members.len() == 1 {
            let result = self.members.pop();
            self.reset_own_sizes();
            Ok(result)
        } else {
            Ok(None)
        }
    }

    fn reset_pane_sizes(&self) {
        *self.flexes.lock() = vec![1.; self.members.len()];
        for member in &self.members {
            if let Member::Axis(axis) = member {
                axis.reset_pane_sizes();
            }
        }
    }

    /// None: pane not under this axis. Some(true): handled. Some(false): found, but an
    /// ancestor along `axis` must do the resize.
    fn resize(
        &mut self,
        pane: &P,
        axis: Axis,
        amount: Pixels,
        bounds: &Bounds<Pixels>,
    ) -> Option<bool> {
        let container_size = self
            .bounding_boxes
            .lock()
            .iter()
            .filter_map(|e| *e)
            .reduce(|acc, e| acc.union(&e))
            .unwrap_or(*bounds)
            .size;

        let pane_ix = self
            .members
            .iter()
            .position(|member| matches!(member, Member::Pane(p) if p == pane));

        if pane_ix.is_some() && self.axis != axis {
            return Some(false);
        }
        let ix = match pane_ix {
            Some(ix) => ix,
            None => {
                let mut found_axis_index = None;
                for (i, member) in self.members.iter_mut().enumerate() {
                    if let Member::Axis(child) = member
                        && let Some(done) = child.resize(pane, axis, amount, bounds)
                    {
                        if done {
                            return Some(true);
                        } else if self.axis != axis {
                            return Some(false);
                        } else {
                            found_axis_index = Some(i);
                            break;
                        }
                    }
                }
                found_axis_index?
            }
        };

        let min_size = match axis {
            Axis::Horizontal => px(HORIZONTAL_MIN_SIZE),
            Axis::Vertical => px(VERTICAL_MIN_SIZE),
        };
        let mut flexes = self.flexes.lock();
        let size = move |ix, flexes: &[f32]| {
            container_size.along(axis) * (flexes[ix] / flexes.len() as f32)
        };

        // Don't allow resizing to less than the minimum size, if elements are already too small
        if min_size - px(1.) > size(ix, flexes.as_slice()) {
            return Some(true);
        }

        let apply_changes = |current_ix: usize, proposed_change: Pixels, flexes: &mut [f32]| {
            let next_target_size =
                Pixels::max(size(current_ix + 1, flexes) - proposed_change, min_size);
            let current_target_size = Pixels::max(
                size(current_ix, flexes) + size(current_ix + 1, flexes) - next_target_size,
                min_size,
            );
            let pixel_change = current_target_size - size(current_ix, flexes);
            let flex_change = flexes.len() as f32 * pixel_change / container_size.along(axis);
            flexes[current_ix] += flex_change;
            flexes[current_ix + 1] -= flex_change;
        };

        if ix + 1 == flexes.len() {
            apply_changes(ix - 1, -1.0 * amount, flexes.as_mut_slice());
        } else {
            apply_changes(ix, amount, flexes.as_mut_slice());
        }
        Some(true)
    }

    fn swap(&mut self, from: &P, to: &P) {
        for member in self.members.iter_mut() {
            match member {
                Member::Axis(axis) => axis.swap(from, to),
                Member::Pane(pane) => {
                    if pane == from {
                        *member = Member::Pane(to.clone());
                    } else if pane == to {
                        *member = Member::Pane(from.clone());
                    }
                }
            }
        }
    }

    fn bounding_box_for_pane(&self, pane: &P) -> Option<Bounds<Pixels>> {
        for (idx, member) in self.members.iter().enumerate() {
            match member {
                // `get`: a pane added since the last paint has no box yet.
                Member::Pane(found) if found == pane => {
                    return self.bounding_boxes.lock().get(idx).copied().flatten();
                }
                Member::Pane(_) => {}
                Member::Axis(axis) => {
                    if let Some(rect) = axis.bounding_box_for_pane(pane) {
                        return Some(rect);
                    }
                }
            }
        }
        None
    }

    fn pane_at_pixel_position(&self, coordinate: Point<Pixels>) -> Option<&P> {
        let bounding_boxes = self.bounding_boxes.lock();
        for (idx, member) in self.members.iter().enumerate() {
            if let Some(bounds) = bounding_boxes.get(idx).copied().flatten()
                && bounds.contains(&coordinate)
            {
                return match member {
                    Member::Pane(found) => Some(found),
                    Member::Axis(axis) => axis.pane_at_pixel_position(coordinate),
                };
            }
        }
        None
    }
}

impl std::fmt::Display for SplitDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SplitDirection::Up => "up",
            SplitDirection::Down => "down",
            SplitDirection::Left => "left",
            SplitDirection::Right => "right",
        })
    }
}

impl SplitDirection {
    pub fn all() -> [Self; 4] {
        [Self::Up, Self::Down, Self::Left, Self::Right]
    }

    pub fn edge(&self, rect: Bounds<Pixels>) -> Pixels {
        match self {
            Self::Up => rect.origin.y,
            Self::Down => rect.bottom_left().y,
            Self::Left => rect.bottom_left().x,
            Self::Right => rect.bottom_right().x,
        }
    }

    pub fn axis(&self) -> Axis {
        match self {
            Self::Up | Self::Down => Axis::Vertical,
            Self::Left | Self::Right => Axis::Horizontal,
        }
    }

    pub fn increasing(&self) -> bool {
        match self {
            Self::Left | Self::Up => false,
            Self::Down | Self::Right => true,
        }
    }

    pub fn opposite(&self) -> SplitDirection {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[cfg(test)]
mod tests;
