//! Selection, placement and compound edits on the local node draft.
use super::*;
use crate::actions::ids;
use bae_motion::node_graph::Fragment;

const GAP: f32 = 76.0;
const ROW_GAP: f32 = 36.0;

pub(super) struct Clipboard {
    fragment: Fragment,
    rect: Rect,
}

impl GraphPanel {
    pub(super) fn choose(&mut self, i: usize, toggle: bool) {
        if !toggle {
            self.selected = vec![i];
        } else if self.selected.contains(&i) {
            self.selected.retain(|&j| j != i);
        } else {
            self.selected.push(i);
        }
    }

    pub(super) fn removable(&self) -> Vec<usize> {
        self.selected
            .iter()
            .copied()
            .filter(|&i| self.graph.nodes[i].operation.kind != "color_output")
            .collect()
    }

    fn copy_selection(&self, indices: &[usize]) -> Result<Clipboard, GraphError> {
        let fragment = self.graph.copy_nodes(indices)?;
        let rect = indices
            .iter()
            .map(|&i| bounds(&self.graph.nodes[i], true, false))
            .fold(Rect::NOTHING, Rect::union);
        Ok(Clipboard { fragment, rect })
    }

    fn paste(&mut self, duplicate: Option<Clipboard>) {
        let Some(clip) = duplicate.as_ref().or(self.clipboard.as_ref()) else {
            return;
        };
        let mut block = clip.rect.translate(vec2(0.0, clip.rect.height() + ROW_GAP));
        let mut existing: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|n| bounds(n, true, false))
            .collect();
        existing.sort_by(|a, b| a.top().total_cmp(&b.top()));
        for rect in existing {
            if block.expand(8.0).intersects(rect) {
                block = block.translate(vec2(0.0, rect.bottom() + ROW_GAP - block.top()));
            }
        }
        let start = self.graph.nodes.len();
        self.edit(
            self.graph
                .paste_nodes(&clip.fragment, (block.min - clip.rect.min).into()),
        );
        if self.error.is_none() {
            self.selected = (start..self.graph.nodes.len()).collect();
            for n in &self.graph.nodes[start..] {
                self.folded.remove(&n.id);
            }
            self.view = None;
        }
    }

    /// The focused panel gets these before the shell can act on a selected layer.
    pub(super) fn graph_action(&mut self, id: &str) -> bool {
        if !matches!(
            id,
            ids::COPY
                | ids::CUT
                | ids::PASTE
                | ids::DUPLICATE
                | ids::DELETE
                | ids::SELECT_ALL
                | ids::DESELECT_ALL
                | "edit.undo"
                | "edit.redo"
        ) {
            return false;
        }
        if !self.graph.editable() || self.drag.is_some() {
            return true;
        }
        self.editing_gradient = false;
        match id {
            ids::SELECT_ALL => self.selected = (0..self.graph.nodes.len()).collect(),
            ids::DESELECT_ALL => self.selected.clear(),
            "edit.undo" if !self.undo.is_empty() => self.history(false),
            "edit.redo" if !self.redo.is_empty() => self.history(true),
            "edit.undo" | "edit.redo" => return false,
            ids::PASTE => self.paste(None),
            _ => {
                let indices = self.removable();
                if indices.is_empty() {
                    return true;
                }
                if id != ids::DELETE {
                    let clip = match self.copy_selection(&indices) {
                        Ok(clip) => clip,
                        Err(e) => {
                            self.error = Some(e);
                            return true;
                        }
                    };
                    if id == ids::DUPLICATE {
                        self.paste(Some(clip));
                        return true;
                    }
                    self.clipboard = Some(clip);
                }
                if id != ids::COPY {
                    self.edit(self.graph.remove_nodes(&indices));
                    if self.error.is_none() {
                        self.selected.clear();
                    }
                }
            }
        }
        true
    }

    pub(super) fn arrange(&mut self) {
        let positions = layout(&self.graph);
        if positions
            .iter()
            .any(|&(i, pos)| self.graph.nodes[i].position != pos)
        {
            self.edit(self.graph.position_nodes(&positions));
        }
        self.view = None;
    }

    pub(super) fn move_selection(&mut self, delta: Vec2) {
        let moved: Vec<_> = self
            .selected
            .iter()
            .map(|&i| {
                let pos = Pos2::from(self.graph.nodes[i].position) + delta;
                (i, pos.into())
            })
            .collect();
        self.edit(self.graph.position_nodes(&moved));
    }

    /// Split a wire only for an isolated, type-compatible node. Leave all
    /// established connections intact until both new edges have been checked.
    pub(super) fn splice(&mut self, i: usize, (a, b): (Socket, Socket)) {
        let expanded = has_gradient(&self.graph);
        let left = bounds(&self.graph.nodes[a.node], expanded, false);
        let right = bounds(&self.graph.nodes[b.node], expanded, false);
        let mut positions = Vec::new();
        let mut pos = left.right_top() + vec2(GAP, 0.0);
        if right.left() >= left.right() {
            let shift = (pos.x + WIDTH + GAP - right.left()).max(0.0);
            pos.x = (left.right() + right.left() + shift - WIDTH) * 0.5;
            pos.y = (left.top() + right.top()) * 0.5;
            if shift > 0.0 {
                for (j, n) in self.graph.nodes.iter().enumerate() {
                    if j != i && n.position[0] >= right.left() {
                        positions.push((j, [n.position[0] + shift, n.position[1]]));
                    }
                }
            }
        } else {
            pos.y = (left.bottom() + right.top()) * 0.5;
        }
        // Avoid neighbours on branches outside the split path.
        let size = bounds(&self.graph.nodes[i], expanded, false).size();
        let mut occupied: Vec<_> = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(j, n)| {
                let r = bounds(n, expanded, false);
                positions
                    .iter()
                    .find(|(k, _)| *k == j)
                    .map_or(r, |(_, p)| Rect::from_min_size((*p).into(), r.size()))
            })
            .collect();
        occupied.sort_by(|a, b| a.top().total_cmp(&b.top()));
        for r in occupied {
            if r.expand(8.0).intersects(Rect::from_min_size(pos, size)) {
                pos.y = r.bottom() + ROW_GAP;
            }
        }
        positions.push((i, pos.into()));
        let mid = Socket { node: i, row: 0 };
        let result = self
            .graph
            .connect(a, mid)
            .and_then(|g| g.connect(mid, b))
            .and_then(|g| g.position_nodes(&positions));
        self.edit(result);
        if self.error.is_none() {
            self.view = None;
        }
    }
}

/// Longest-path columns for each independent branch. Layout uses expanded
/// heights, so opening a folded card later cannot cover its neighbours.
fn layout(graph: &Graph) -> Vec<(usize, [f32; 2])> {
    let n = graph.nodes.len();
    let mut inputs = vec![0usize; n];
    let mut next = vec![Vec::new(); n];
    let mut adjacent = vec![Vec::new(); n];
    for &(a, b) in &graph.wires {
        inputs[b.node] += 1;
        next[a.node].push(b.node);
        adjacent[a.node].push(b.node);
        adjacent[b.node].push(a.node);
    }
    let mut depth = vec![0usize; n];
    let mut queue: VecDeque<_> = (0..n).filter(|&i| inputs[i] == 0).collect();
    while let Some(i) = queue.pop_front() {
        for &j in &next[i] {
            depth[j] = depth[j].max(depth[i] + 1);
            inputs[j] -= 1;
            if inputs[j] == 0 {
                queue.push_back(j);
            }
        }
    }
    let expanded = has_gradient(graph);
    let mut seen = vec![false; n];
    let mut result = Vec::with_capacity(n);
    let output = graph
        .nodes
        .iter()
        .position(|n| n.operation.kind == "color_output");
    let mut top = 0.0;
    let mut loose = Vec::new();
    for root in output.into_iter().chain(0..n) {
        if seen[root] {
            continue;
        }
        if adjacent[root].is_empty() && Some(root) != output {
            loose.push(root);
            continue;
        }
        let mut stack = vec![root];
        let mut group = Vec::new();
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            group.push(i);
            stack.extend(&adjacent[i]);
        }
        group.sort_by_key(|&i| (depth[i], i));
        let mut bottom = top;
        let mut y = top;
        let mut column = 0;
        for i in group {
            if column != depth[i] {
                y = top;
                column = depth[i];
            }
            result.push((i, [column as f32 * (WIDTH + GAP), y]));
            y += bounds(&graph.nodes[i], expanded, false).height() + ROW_GAP;
            bottom = bottom.max(y);
        }
        top = bottom + 12.0;
    }
    for row in loose.chunks(4) {
        let mut height = 0.0_f32;
        for (col, &i) in row.iter().enumerate() {
            result.push((i, [col as f32 * (WIDTH + GAP), top]));
            height = height.max(bounds(&graph.nodes[i], expanded, false).height());
        }
        top += height + ROW_GAP;
    }
    result
}
