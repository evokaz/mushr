//! Recursive pane layout management.
//!
//! `LayoutNode::Split` stores a proportion rather than terminal coordinates,
//! which lets a saved layout survive terminal resizes. A horizontal split
//! places children above and below one another. A vertical split places them
//! side by side.

use serde::{Deserialize, Serialize};
use std::fmt;

pub type PaneId = String;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SplitSide {
    First,
    Second,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayoutNode {
    Pane(PaneId),
    Split {
        direction: SplitDirection,
        /// Fraction allocated to the first child, clamped to 0.05..0.95.
        ratio: f32,
        first: Box<LayoutNode>,
        second: Box<LayoutNode>,
    },
}

impl LayoutNode {
    pub fn pane(id: impl Into<PaneId>) -> Self {
        Self::Pane(id.into())
    }

    pub fn split(
        direction: SplitDirection,
        ratio: f32,
        first: LayoutNode,
        second: LayoutNode,
    ) -> Result<Self, LayoutError> {
        Ok(Self::Split {
            direction,
            ratio: checked_ratio(ratio)?,
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    pub fn contains(&self, pane: &str) -> bool {
        match self {
            Self::Pane(id) => id == pane,
            Self::Split { first, second, .. } => first.contains(pane) || second.contains(pane),
        }
    }

    pub fn pane_ids(&self) -> impl Iterator<Item = &str> {
        let mut ids = Vec::new();
        collect_ids(self, &mut ids);
        ids.into_iter()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneRect {
    pub pane: PaneId,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    root: Option<LayoutNode>,
    #[serde(default = "default_min_width")]
    min_width: u16,
    #[serde(default = "default_min_height")]
    min_height: u16,
}

impl Default for Layout {
    fn default() -> Self {
        Self::empty()
    }
}

impl Layout {
    pub fn empty() -> Self {
        Self {
            root: None,
            min_width: default_min_width(),
            min_height: default_min_height(),
        }
    }

    pub fn single(id: impl Into<PaneId>) -> Self {
        Self {
            root: Some(LayoutNode::Pane(id.into())),
            ..Self::empty()
        }
    }

    pub fn from_node(root: LayoutNode) -> Result<Self, LayoutError> {
        let layout = Self {
            root: Some(root),
            ..Self::empty()
        };
        ensure_unique_panes(layout.root.as_ref().unwrap())?;
        Ok(layout)
    }

    pub fn root(&self) -> Option<&LayoutNode> {
        self.root.as_ref()
    }
    pub fn root_mut(&mut self) -> Option<&mut LayoutNode> {
        self.root.as_mut()
    }
    pub fn min_width(&self) -> u16 {
        self.min_width
    }
    pub fn min_height(&self) -> u16 {
        self.min_height
    }

    pub fn set_minimums(&mut self, width: u16, height: u16) {
        self.min_width = width;
        self.min_height = height;
    }

    pub fn pane_ids(&self) -> impl Iterator<Item = &str> {
        self.root
            .as_ref()
            .into_iter()
            .flat_map(LayoutNode::pane_ids)
    }

    pub fn contains(&self, pane: &str) -> bool {
        self.root.as_ref().is_some_and(|root| root.contains(pane))
    }

    /// Split the pane in place. The existing pane remains the first child and
    /// `new_pane` becomes the second child.
    pub fn split(
        &mut self,
        target: &str,
        direction: SplitDirection,
        new_pane: impl Into<PaneId>,
        ratio: f32,
    ) -> Result<(), LayoutError> {
        let new_pane = new_pane.into();
        if self.contains(&new_pane) {
            return Err(LayoutError::DuplicatePane(new_pane));
        }
        let ratio = checked_ratio(ratio)?;
        let Some(root) = self.root.take() else {
            return Err(LayoutError::PaneNotFound(target.to_owned()));
        };
        let (root, found) = split_node(root, target, direction, new_pane, ratio, SplitSide::Second);
        self.root = Some(root);
        if found {
            Ok(())
        } else {
            Err(LayoutError::PaneNotFound(target.to_owned()))
        }
    }

    /// Move an existing pane next to an anchor. First means left or above,
    /// and second means right or below. Failed moves leave the layout intact.
    pub fn reposition(
        &mut self,
        pane: &str,
        anchor: &str,
        direction: SplitDirection,
        side: SplitSide,
    ) -> Result<(), LayoutError> {
        if !self.contains(pane) {
            return Err(LayoutError::PaneNotFound(pane.to_owned()));
        }
        if !self.contains(anchor) {
            return Err(LayoutError::PaneNotFound(anchor.to_owned()));
        }
        if pane == anchor {
            return Ok(());
        }
        let mut candidate = self.clone();
        candidate.remove(pane)?;
        let root = candidate.root.take().ok_or(LayoutError::Empty)?;
        // Horizontal docking adds panes side by side to the existing edge row.
        let mut root = root;
        if direction == SplitDirection::Horizontal && dock_into_row(&mut root, anchor, pane, side) {
            candidate.root = Some(root);
            *self = candidate;
            return Ok(());
        }
        let ratio = match side {
            SplitSide::First => 0.3,
            SplitSide::Second => 0.7,
        };
        let (root, found) = split_node(root, anchor, direction, pane.to_owned(), ratio, side);
        if !found {
            return Err(LayoutError::PaneNotFound(anchor.to_owned()));
        }
        candidate.root = Some(root);
        *self = candidate;
        Ok(())
    }

    /// Remove a pane, collapsing its parent split. Removing the last pane
    /// leaves an empty layout.
    pub fn remove(&mut self, pane: &str) -> Result<(), LayoutError> {
        let Some(root) = self.root.take() else {
            return Err(LayoutError::PaneNotFound(pane.to_owned()));
        };
        let (root, found) = remove_node(root, pane);
        self.root = root;
        if found {
            Ok(())
        } else {
            Err(LayoutError::PaneNotFound(pane.to_owned()))
        }
    }

    /// Resize the deepest split containing `pane`. This is convenient for a
    /// focused pane, while `set_ratio` gives callers exact tree-path control.
    pub fn resize_split(&mut self, pane: &str, ratio: f32) -> Result<(), LayoutError> {
        let ratio = checked_ratio(ratio)?;
        let Some(root) = self.root.as_mut() else {
            return Err(LayoutError::PaneNotFound(pane.to_owned()));
        };
        if resize_deepest(root, pane, ratio) {
            Ok(())
        } else {
            Err(LayoutError::PaneNotFound(pane.to_owned()))
        }
    }

    /// Set a split's ratio by walking from the root with `First`/`Second`
    /// child selections. An empty path refers to the root split.
    pub fn set_ratio(&mut self, path: &[SplitSide], ratio: f32) -> Result<(), LayoutError> {
        let ratio = checked_ratio(ratio)?;
        let Some(root) = self.root.as_mut() else {
            return Err(LayoutError::Empty);
        };
        let node = node_at_path_mut(root, path)?;
        match node {
            LayoutNode::Split { ratio: current, .. } => {
                *current = ratio;
                Ok(())
            }
            LayoutNode::Pane(_) => Err(LayoutError::NotSplit),
        }
    }

    /// Compute pane rectangles for a terminal area, honoring minimum sizes
    /// whenever the available extent can fit both minimums.
    pub fn rectangles(&self, area: Rect) -> Vec<PaneRect> {
        let mut result = Vec::new();
        if let Some(root) = &self.root {
            layout_node(root, area, self.min_width, self.min_height, &mut result);
        }
        result
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutError {
    DuplicatePane(PaneId),
    PaneNotFound(PaneId),
    InvalidRatio(f32),
    InvalidPath,
    NotSplit,
    Empty,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePane(id) => write!(f, "pane already exists: {id}"),
            Self::PaneNotFound(id) => write!(f, "pane not found: {id}"),
            Self::InvalidRatio(ratio) => write!(
                f,
                "split ratio must be finite and between 0.05 and 0.95, got {ratio}"
            ),
            Self::InvalidPath => f.write_str("layout path does not identify a node"),
            Self::NotSplit => f.write_str("layout path identifies a pane, not a split"),
            Self::Empty => f.write_str("layout is empty"),
        }
    }
}
impl std::error::Error for LayoutError {}

fn default_min_width() -> u16 {
    10
}
fn default_min_height() -> u16 {
    3
}

fn checked_ratio(ratio: f32) -> Result<f32, LayoutError> {
    if ratio.is_finite() && (0.05..=0.95).contains(&ratio) {
        Ok(ratio)
    } else {
        Err(LayoutError::InvalidRatio(ratio))
    }
}

fn collect_ids<'a>(node: &'a LayoutNode, ids: &mut Vec<&'a str>) {
    match node {
        LayoutNode::Pane(id) => ids.push(id),
        LayoutNode::Split { first, second, .. } => {
            collect_ids(first, ids);
            collect_ids(second, ids);
        }
    }
}

fn ensure_unique_panes(node: &LayoutNode) -> Result<(), LayoutError> {
    let mut ids = Vec::new();
    collect_ids(node, &mut ids);
    for (index, id) in ids.iter().enumerate() {
        if ids[index + 1..].contains(id) {
            return Err(LayoutError::DuplicatePane((*id).to_owned()));
        }
    }
    Ok(())
}

// Find the closest horizontal split on the path to the anchor. Its
// opposite child is the row at the requested edge.
fn dock_into_row(node: &mut LayoutNode, anchor: &str, pane: &str, side: SplitSide) -> bool {
    let LayoutNode::Split {
        direction,
        first,
        second,
        ..
    } = node
    else {
        return false;
    };
    let anchor_in_first = first.contains(anchor);
    if !anchor_in_first && !second.contains(anchor) {
        return false;
    }
    let anchor_child = if anchor_in_first {
        &mut **first
    } else {
        &mut **second
    };
    if dock_into_row(anchor_child, anchor, pane, side) {
        return true;
    }
    let matching_edge = *direction == SplitDirection::Horizontal
        && ((side == SplitSide::First && !anchor_in_first)
            || (side == SplitSide::Second && anchor_in_first));
    if !matching_edge {
        return false;
    }
    let row = if side == SplitSide::First {
        first
    } else {
        second
    };
    let mut panes = Vec::new();
    collect_row((**row).clone(), &mut panes);
    panes.push(LayoutNode::pane(pane));
    **row = build_row(&panes);
    true
}

fn collect_row(node: LayoutNode, panes: &mut Vec<LayoutNode>) {
    match node {
        LayoutNode::Split {
            direction: SplitDirection::Vertical,
            first,
            second,
            ..
        } => {
            collect_row(*first, panes);
            collect_row(*second, panes);
        }
        other => panes.push(other),
    }
}

fn build_row(panes: &[LayoutNode]) -> LayoutNode {
    if panes.len() == 1 {
        return panes[0].clone();
    }
    let middle = panes.len() / 2;
    LayoutNode::Split {
        direction: SplitDirection::Vertical,
        ratio: middle as f32 / panes.len() as f32,
        first: Box::new(build_row(&panes[..middle])),
        second: Box::new(build_row(&panes[middle..])),
    }
}

fn split_node(
    node: LayoutNode,
    target: &str,
    new_direction: SplitDirection,
    new_pane: PaneId,
    ratio: f32,
    side: SplitSide,
) -> (LayoutNode, bool) {
    match node {
        LayoutNode::Pane(id) if id == target => {
            let (first, second) = match side {
                SplitSide::First => (new_pane, id),
                SplitSide::Second => (id, new_pane),
            };
            (
                LayoutNode::Split {
                    direction: new_direction,
                    ratio,
                    first: Box::new(LayoutNode::Pane(first)),
                    second: Box::new(LayoutNode::Pane(second)),
                },
                true,
            )
        }
        LayoutNode::Pane(id) => (LayoutNode::Pane(id), false),
        LayoutNode::Split {
            direction: parent_direction,
            ratio: current,
            first,
            second,
        } => {
            let (first, found) =
                split_node(*first, target, new_direction, new_pane.clone(), ratio, side);
            if found {
                return (
                    LayoutNode::Split {
                        direction: parent_direction,
                        ratio: current,
                        first: Box::new(first),
                        second,
                    },
                    true,
                );
            }
            let (second, found) = split_node(*second, target, new_direction, new_pane, ratio, side);
            (
                LayoutNode::Split {
                    direction: parent_direction,
                    ratio: current,
                    first: Box::new(first),
                    second: Box::new(second),
                },
                found,
            )
        }
    }
}

fn remove_node(node: LayoutNode, target: &str) -> (Option<LayoutNode>, bool) {
    match node {
        LayoutNode::Pane(id) => {
            let found = id == target;
            if found {
                (None, true)
            } else {
                (Some(LayoutNode::Pane(id)), false)
            }
        }
        LayoutNode::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let (first, found) = remove_node(*first, target);
            if found {
                let replacement = match first {
                    Some(first) => LayoutNode::Split {
                        direction,
                        ratio,
                        first: Box::new(first),
                        second,
                    },
                    None => *second,
                };
                return (Some(replacement), true);
            }
            let first = Box::new(first.expect("unmatched pane must remain in the tree"));
            let (second, found) = remove_node(*second, target);
            if found {
                let replacement = match second {
                    Some(second) => LayoutNode::Split {
                        direction,
                        ratio,
                        first,
                        second: Box::new(second),
                    },
                    None => *first,
                };
                return (Some(replacement), true);
            }
            let second = Box::new(second.expect("unmatched pane must remain in the tree"));
            (
                Some(LayoutNode::Split {
                    direction,
                    ratio,
                    first,
                    second,
                }),
                false,
            )
        }
    }
}

fn resize_deepest(node: &mut LayoutNode, pane: &str, ratio: f32) -> bool {
    let LayoutNode::Split {
        first,
        second,
        ratio: current,
        ..
    } = node
    else {
        return false;
    };
    if first.contains(pane) && resize_deepest(first, pane, ratio) {
        return true;
    }
    if second.contains(pane) && resize_deepest(second, pane, ratio) {
        return true;
    }
    if first.contains(pane) || second.contains(pane) {
        *current = ratio;
        true
    } else {
        false
    }
}

fn node_at_path_mut<'a>(
    node: &'a mut LayoutNode,
    path: &[SplitSide],
) -> Result<&'a mut LayoutNode, LayoutError> {
    if path.is_empty() {
        return Ok(node);
    }
    match node {
        LayoutNode::Pane(_) => Err(LayoutError::InvalidPath),
        LayoutNode::Split { first, second, .. } => match path[0] {
            SplitSide::First => node_at_path_mut(first, &path[1..]),
            SplitSide::Second => node_at_path_mut(second, &path[1..]),
        },
    }
}

fn layout_node(
    node: &LayoutNode,
    area: Rect,
    min_width: u16,
    min_height: u16,
    output: &mut Vec<PaneRect>,
) {
    match node {
        LayoutNode::Pane(pane) => output.push(PaneRect {
            pane: pane.clone(),
            rect: area,
        }),
        LayoutNode::Split {
            direction,
            ratio,
            first,
            second,
        } => match direction {
            SplitDirection::Vertical => {
                let first_width = split_extent(area.width, *ratio, min_width);
                let second_width = area.width.saturating_sub(first_width);
                layout_node(
                    first,
                    Rect {
                        width: first_width,
                        ..area
                    },
                    min_width,
                    min_height,
                    output,
                );
                layout_node(
                    second,
                    Rect {
                        x: area.x.saturating_add(first_width),
                        width: second_width,
                        ..area
                    },
                    min_width,
                    min_height,
                    output,
                );
            }
            SplitDirection::Horizontal => {
                let first_height = split_extent(area.height, *ratio, min_height);
                let second_height = area.height.saturating_sub(first_height);
                layout_node(
                    first,
                    Rect {
                        height: first_height,
                        ..area
                    },
                    min_width,
                    min_height,
                    output,
                );
                layout_node(
                    second,
                    Rect {
                        y: area.y.saturating_add(first_height),
                        height: second_height,
                        ..area
                    },
                    min_width,
                    min_height,
                    output,
                );
            }
        },
    }
}

fn split_extent(total: u16, ratio: f32, minimum: u16) -> u16 {
    if total == 0 {
        return 0;
    }
    if minimum > 0 && total >= minimum.saturating_mul(2) {
        let preferred = ((total as f32) * ratio).round() as u16;
        preferred.clamp(minimum, total - minimum)
    } else {
        (total / 2).max(1).min(total.saturating_sub(1).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reposition_places_pane_on_each_side_of_anchor() {
        for (direction, side, expected) in [
            (
                SplitDirection::Vertical,
                SplitSide::First,
                Rect {
                    x: 0,
                    y: 0,
                    width: 24,
                    height: 24,
                },
            ),
            (
                SplitDirection::Vertical,
                SplitSide::Second,
                Rect {
                    x: 56,
                    y: 0,
                    width: 24,
                    height: 24,
                },
            ),
            (
                SplitDirection::Horizontal,
                SplitSide::First,
                Rect {
                    x: 0,
                    y: 0,
                    width: 80,
                    height: 7,
                },
            ),
            (
                SplitDirection::Horizontal,
                SplitSide::Second,
                Rect {
                    x: 0,
                    y: 17,
                    width: 80,
                    height: 7,
                },
            ),
        ] {
            let mut layout = Layout::single("main");
            layout
                .split("main", SplitDirection::Vertical, "pages", 0.7)
                .unwrap();
            layout.reposition("pages", "main", direction, side).unwrap();
            let rects = layout.rectangles(Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 24,
            });
            assert_eq!(
                rects.iter().find(|r| r.pane == "pages").unwrap().rect,
                expected
            );
        }
    }

    #[test]
    fn reposition_preserves_other_panes_and_is_atomic_on_error() {
        let mut layout = Layout::single("main");
        layout
            .split("main", SplitDirection::Vertical, "pages", 0.7)
            .unwrap();
        layout
            .split("pages", SplitDirection::Horizontal, "chat", 0.4)
            .unwrap();
        let before = layout.clone();
        assert!(
            layout
                .reposition(
                    "pages",
                    "missing",
                    SplitDirection::Vertical,
                    SplitSide::First
                )
                .is_err()
        );
        assert_eq!(layout, before);
        assert!(
            layout
                .reposition(
                    "missing",
                    "main",
                    SplitDirection::Vertical,
                    SplitSide::First
                )
                .is_err()
        );
        assert_eq!(layout, before);
        layout
            .reposition(
                "pages",
                "main",
                SplitDirection::Horizontal,
                SplitSide::First,
            )
            .unwrap();
        let ids: Vec<_> = layout.pane_ids().collect();
        assert_eq!(ids, vec!["pages", "main", "chat"]);
    }

    #[test]
    fn docking_multiple_panes_shares_each_edge_row() {
        let mut layout = Layout::single("main");
        for pane in ["a", "b", "c", "d", "right"] {
            layout
                .split("main", SplitDirection::Vertical, pane, 0.7)
                .unwrap();
        }
        layout
            .reposition("right", "main", SplitDirection::Vertical, SplitSide::Second)
            .unwrap();
        for pane in ["a", "b"] {
            layout
                .reposition(pane, "main", SplitDirection::Horizontal, SplitSide::First)
                .unwrap();
        }
        for pane in ["c", "d"] {
            layout
                .reposition(pane, "main", SplitDirection::Horizontal, SplitSide::Second)
                .unwrap();
        }
        let area = Rect {
            x: 0,
            y: 0,
            width: 120,
            height: 40,
        };
        let rects = layout.rectangles(area);
        let rect = |name| rects.iter().find(|r| r.pane == name).unwrap().rect;
        let (a, b, c, d, main, right) = (
            rect("a"),
            rect("b"),
            rect("c"),
            rect("d"),
            rect("main"),
            rect("right"),
        );
        assert_eq!(a.y, b.y);
        assert_eq!(a.height, b.height);
        assert!(a.x < b.x);
        assert!(a.y < main.y && main.y < c.y);
        assert_eq!(c.y, d.y);
        assert_eq!(c.height, d.height);
        assert!(c.x < d.x);
        assert!(right.x > main.x);
        layout
            .reposition("b", "main", SplitDirection::Horizontal, SplitSide::Second)
            .unwrap();
        let rects = layout.rectangles(area);
        let rect = |name| rects.iter().find(|r| r.pane == name).unwrap().rect;
        assert_eq!(rect("b").y, rect("c").y);
        assert_eq!(rect("b").y, rect("d").y);
        assert!(rect("a").y < rect("main").y);
        assert_eq!(
            Layout::from_json(&layout.to_json().unwrap()).unwrap(),
            layout
        );
    }

    #[test]
    fn nested_splits_produce_rectangles_with_minimums() {
        let mut layout = Layout::single("main");
        layout
            .split("main", SplitDirection::Vertical, "pages", 0.7)
            .unwrap();
        layout
            .split("main", SplitDirection::Horizontal, "history", 0.5)
            .unwrap();
        layout.set_minimums(10, 3);
        let rects = layout.rectangles(Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        });
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].pane, "main");
        assert_eq!(rects[0].rect.width, 56);
        assert_eq!(rects[0].rect.height, 12);
        assert_eq!(rects[1].rect.y, 12);
        assert_eq!(rects[2].rect.x, 56);
        assert!(
            rects
                .iter()
                .all(|p| p.rect.width >= 10 && p.rect.height >= 3)
        );
    }

    #[test]
    fn resize_and_remove_collapse_parent_splits() {
        let mut layout = Layout::single("main");
        layout
            .split("main", SplitDirection::Vertical, "pages", 0.5)
            .unwrap();
        layout
            .split("pages", SplitDirection::Horizontal, "ooc", 0.5)
            .unwrap();
        layout.resize_split("ooc", 0.25).unwrap();
        assert_eq!(
            layout.rectangles(Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 20
            })[2]
                .rect
                .height,
            15
        );
        layout.remove("pages").unwrap();
        let panes: Vec<_> = layout.pane_ids().collect();
        assert_eq!(panes, vec!["main", "ooc"]);
        layout.remove("main").unwrap();
        assert_eq!(layout.pane_ids().count(), 1);
        layout.remove("ooc").unwrap();
        assert!(layout.root().is_none());
    }

    #[test]
    fn save_load_and_tree_path_resize_round_trip() {
        let mut layout = Layout::single("main");
        layout
            .split("main", SplitDirection::Vertical, "pages", 0.5)
            .unwrap();
        layout
            .split("pages", SplitDirection::Horizontal, "ooc", 0.5)
            .unwrap();
        layout.set_ratio(&[SplitSide::Second], 0.75).unwrap();
        let json = layout.to_json().unwrap();
        let loaded = Layout::from_json(&json).unwrap();
        assert_eq!(loaded, layout);
        assert!(
            Layout::from_node(LayoutNode::Split {
                direction: SplitDirection::Vertical,
                ratio: 0.5,
                first: Box::new(LayoutNode::pane("x")),
                second: Box::new(LayoutNode::pane("x"))
            })
            .is_err()
        );
    }
}
