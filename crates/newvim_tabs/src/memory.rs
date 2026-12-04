use crate::{Backend, SplitDirection};
use newvim_panes::{PaneGroup, TreeSnapshot};
use std::collections::HashMap;

struct Pane<T> {
    tabs: Vec<T>,
    selected: Option<T>,
}

impl<T> Default for Pane<T> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            selected: None,
        }
    }
}

/// A headless backend with tab storage and a `newvim_panes` layout.
pub struct MemoryBackend<T = u64> {
    layout: Option<PaneGroup<usize>>,
    panes: HashMap<usize, Pane<T>>,
    focus: Option<usize>,
    next_pane: usize,
}

impl<T> Default for MemoryBackend<T> {
    fn default() -> Self {
        Self {
            layout: Some(PaneGroup::new(0)),
            panes: HashMap::from([(0, Pane::default())]),
            focus: Some(0),
            next_pane: 1,
        }
    }
}

impl<T: Copy + Eq> Backend for MemoryBackend<T> {
    type PaneId = usize;
    type TabId = T;

    fn all_pane_ids(&self) -> Vec<usize> {
        self.layout.as_ref().map_or_else(Vec::new, |layout| {
            layout.panes().into_iter().copied().collect()
        })
    }

    fn tabs(&self, pane: usize) -> Vec<T> {
        self.panes
            .get(&pane)
            .map_or_else(Vec::new, |pane| pane.tabs.clone())
    }

    fn selected_tab(&self, pane: usize) -> Option<T> {
        self.panes.get(&pane)?.selected
    }

    fn focused_pane_id(&self) -> Option<usize> {
        self.focus
    }

    fn neighbor(&self, pane: usize, direction: SplitDirection) -> Option<usize> {
        let mut bounds = Vec::new();
        let layout = self.layout.as_ref()?.snapshot(|id| *id);
        collect_bounds(&layout, [[0.0, 1.0]; 2], &mut bounds);
        let &(_, source) = bounds.iter().find(|(id, _)| *id == pane)?;
        let axis = usize::from(direction.axis() != SplitDirection::Right.axis());
        let cross = 1 - axis;
        bounds
            .into_iter()
            .filter_map(|(id, target)| {
                let gap = if direction.increasing() {
                    target[axis][0] - source[axis][1]
                } else {
                    source[axis][0] - target[axis][1]
                };
                let overlap =
                    target[cross][1].min(source[cross][1]) - target[cross][0].max(source[cross][0]);
                (id != pane && gap >= -f64::EPSILON && overlap > 0.0).then_some((
                    id,
                    gap.abs(),
                    overlap,
                ))
            })
            .min_by(|left, right| {
                left.1
                    .total_cmp(&right.1)
                    .then_with(|| right.2.total_cmp(&left.2))
            })
            .map(|(id, _, _)| id)
    }

    fn insert_tab(&mut self, pane: usize, index: usize, tab: T) {
        let pane = self.panes.get_mut(&pane).unwrap();
        pane.tabs.insert(index, tab);
        pane.selected = Some(tab);
    }

    fn remove_tab(&mut self, pane: usize, tab: T) {
        let pane = self.panes.get_mut(&pane).unwrap();
        let index = pane.tabs.iter().position(|&id| id == tab).unwrap();
        pane.tabs.remove(index);
        if pane.selected == Some(tab) {
            pane.selected = pane.tabs.get(index).or_else(|| pane.tabs.last()).copied();
        }
    }

    fn move_tab(&mut self, tab: T, from: usize, to: usize, index: usize) {
        if from == to {
            let tabs = &mut self.panes.get_mut(&from).unwrap().tabs;
            let old = tabs.iter().position(|&id| id == tab).unwrap();
            tabs.remove(old);
            tabs.insert(index, tab);
        } else {
            self.remove_tab(from, tab);
            self.insert_tab(to, index, tab);
        }
    }

    fn select_tab(&mut self, pane: usize, tab: T) {
        self.panes.get_mut(&pane).unwrap().selected = Some(tab);
    }

    fn split_pane(&mut self, pane: usize, direction: SplitDirection) -> usize {
        let new = self.next_pane;
        self.next_pane += 1;
        self.layout.as_mut().unwrap().split(&pane, &new, direction);
        self.panes.insert(new, Pane::default());
        new
    }

    fn close_pane(&mut self, pane: usize) {
        if !self.layout.as_mut().unwrap().remove(&pane).unwrap() {
            self.layout = None;
        }
        self.panes.remove(&pane);
        if self.focus == Some(pane) {
            self.focus = self.layout.as_ref().map(PaneGroup::first_pane);
        }
    }

    fn focus_pane(&mut self, pane: usize) {
        self.focus = Some(pane);
    }
}

type Bounds = [[f64; 2]; 2];

fn collect_bounds(tree: &TreeSnapshot<usize>, bounds: Bounds, panes: &mut Vec<(usize, Bounds)>) {
    match tree {
        TreeSnapshot::Pane { id } => panes.push((*id, bounds)),
        TreeSnapshot::Split {
            axis,
            flexes,
            children,
        } => {
            let axis = usize::from(*axis != SplitDirection::Right.axis());
            let [start, end] = bounds[axis];
            let sum = flexes.iter().map(|&flex| f64::from(flex)).sum::<f64>();
            let mut position = start;
            for (index, (child, &flex)) in children.iter().zip(flexes).enumerate() {
                let next = if index + 1 == children.len() {
                    end
                } else {
                    position + (end - start) * f64::from(flex) / sum
                };
                let mut child_bounds = bounds;
                child_bounds[axis] = [position, next];
                collect_bounds(child, child_bounds, panes);
                position = next;
            }
        }
    }
}
