//! Incremental lane assignment.
//!
//! Each row is split into a top half (row top edge -> node) and a bottom half
//! (node -> row bottom edge). A line crossing a row boundary is the Bottom segment of
//! one row joined to the Top segment of the next, so each row can be drawn on its own.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub half: Half,
    /// Lane at the start of the segment (Top: row top edge, Bottom: the node).
    pub from_lane: u16,
    /// Lane at the end of the segment (Top: the node, Bottom: row bottom edge).
    pub to_lane: u16,
    pub color: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    pub node_lane: u16,
    pub node_color: u8,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone)]
struct Lane {
    /// Id of the commit this lane is waiting for.
    expect: String,
    color: u8,
}

#[derive(Default)]
pub struct Layout {
    lanes: Vec<Option<Lane>>,
    next_color: u8,
    /// Widest row seen so far, in lanes.
    max_lanes: usize,
}

/// Number of distinct lane colors; the UI maps `color` onto its palette modulo this.
pub const COLOR_COUNT: u8 = 8;

impl Layout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of lanes needed to draw every row pushed so far.
    pub fn max_lanes(&self) -> usize {
        self.max_lanes
    }

    fn new_color(&mut self) -> u8 {
        let c = self.next_color;
        self.next_color = (self.next_color + 1) % COLOR_COUNT;
        c
    }

    fn free_lane(&mut self) -> usize {
        match self.lanes.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.lanes.push(None);
                self.lanes.len() - 1
            }
        }
    }

    /// Lays out one commit. Commits must be pushed in log order (children before parents).
    pub fn push(&mut self, id: &str, parents: &[String]) -> GraphRow {
        let mut segments = Vec::new();

        // Lanes waiting for this commit; the leftmost becomes the node's lane.
        let waiting: Vec<usize> = (0..self.lanes.len())
            .filter(|&i| self.lanes[i].as_ref().is_some_and(|l| l.expect == id))
            .collect();

        // Top half: lanes through, plus lanes converging on the node.
        let (node, node_color) = match waiting.first() {
            Some(&first) => {
                let color = self.lanes[first].as_ref().unwrap().color;
                for (i, lane) in self.lanes.iter().enumerate() {
                    if let Some(l) = lane {
                        let to = if waiting.contains(&i) { first } else { i };
                        segments.push(Segment { half: Half::Top, from_lane: i as u16, to_lane: to as u16, color: l.color });
                    }
                }
                (first, color)
            }
            None => {
                // A branch tip: nothing above the node.
                for (i, lane) in self.lanes.iter().enumerate() {
                    if let Some(l) = lane {
                        segments.push(Segment { half: Half::Top, from_lane: i as u16, to_lane: i as u16, color: l.color });
                    }
                }
                let i = self.free_lane();
                (i, self.new_color())
            }
        };
        for &i in &waiting {
            self.lanes[i] = None;
        }
        // The node's own lane is occupied while parents are assigned.
        self.lanes[node] = Some(Lane { expect: id.to_string(), color: node_color });

        // Bottom half, lanes passing through (every lane except the node's).
        for (i, lane) in self.lanes.iter().enumerate() {
            if let (Some(l), true) = (lane, i != node) {
                segments.push(Segment { half: Half::Bottom, from_lane: i as u16, to_lane: i as u16, color: l.color });
            }
        }

        // Bottom half, lines from the node to its parents.
        self.lanes[node] = None;
        for (n, parent) in parents.iter().enumerate() {
            let existing = (0..self.lanes.len())
                .find(|&i| self.lanes[i].as_ref().is_some_and(|l| l.expect == *parent));
            let (target, color) = match existing {
                Some(i) => (i, if n == 0 { node_color } else { self.lanes[i].as_ref().unwrap().color }),
                None if n == 0 => {
                    // The first parent continues in the node's own lane and color.
                    (node, node_color)
                }
                None => {
                    let i = self.free_lane();
                    (i, self.new_color())
                }
            };
            if existing.is_none() {
                self.lanes[target] = Some(Lane { expect: parent.clone(), color });
            }
            segments.push(Segment { half: Half::Bottom, from_lane: node as u16, to_lane: target as u16, color });
        }

        while matches!(self.lanes.last(), Some(None)) {
            self.lanes.pop();
        }
        let width = segments
            .iter()
            .map(|s| s.from_lane.max(s.to_lane) as usize)
            .max()
            .unwrap_or(0)
            .max(node)
            + 1;
        self.max_lanes = self.max_lanes.max(width);

        GraphRow { node_lane: node as u16, node_color, segments }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn seg(half: Half, from: u16, to: u16, color: u8) -> Segment {
        Segment { half, from_lane: from, to_lane: to, color }
    }

    fn lanes_of(rows: &[GraphRow]) -> Vec<u16> {
        rows.iter().map(|r| r.node_lane).collect()
    }

    #[test]
    fn linear_history_stays_in_lane_zero() {
        let mut l = Layout::new();
        let rows = [l.push("c", &p(&["b"])), l.push("b", &p(&["a"])), l.push("a", &p(&[]))];
        assert_eq!(lanes_of(&rows), vec![0, 0, 0]);
        assert_eq!(rows[0].segments, vec![seg(Half::Bottom, 0, 0, 0)]);
        assert_eq!(rows[1].segments, vec![seg(Half::Top, 0, 0, 0), seg(Half::Bottom, 0, 0, 0)]);
        assert_eq!(rows[2].segments, vec![seg(Half::Top, 0, 0, 0)]);
        assert_eq!(l.max_lanes(), 1);
    }

    #[test]
    fn branch_and_merge() {
        // m(a, b) / a -> r / b -> r / r
        let mut l = Layout::new();
        let m = l.push("m", &p(&["a", "b"]));
        let a = l.push("a", &p(&["r"]));
        let b = l.push("b", &p(&["r"]));
        let r = l.push("r", &p(&[]));

        assert_eq!(m.node_lane, 0);
        assert_eq!(m.segments, vec![seg(Half::Bottom, 0, 0, 0), seg(Half::Bottom, 0, 1, 1)]);

        assert_eq!(a.node_lane, 0);
        assert!(a.segments.contains(&seg(Half::Top, 1, 1, 1)));
        assert!(a.segments.contains(&seg(Half::Bottom, 1, 1, 1)));

        // b lives in lane 1 and joins the lane waiting for r (lane 0).
        assert_eq!(b.node_lane, 1);
        assert!(b.segments.contains(&seg(Half::Bottom, 1, 0, 1)));
        assert!(b.segments.contains(&seg(Half::Bottom, 0, 0, 0)));

        assert_eq!(r.node_lane, 0);
        assert_eq!(r.segments, vec![seg(Half::Top, 0, 0, 0)]);
        assert_eq!(l.max_lanes(), 2);
    }

    #[test]
    fn multiple_tips_converge_on_a_common_parent() {
        let mut l = Layout::new();
        let t1 = l.push("t1", &p(&["r"]));
        let t2 = l.push("t2", &p(&["r"]));
        let r = l.push("r", &p(&[]));
        assert_eq!((t1.node_lane, t2.node_lane), (0, 1));
        assert_ne!(t1.node_color, t2.node_color);
        // r is already awaited by lane 0, so t2's line joins it within its own row.
        assert!(t2.segments.contains(&seg(Half::Bottom, 1, 0, t2.node_color)));
        assert_eq!(r.node_lane, 0);
        assert_eq!(r.segments, vec![seg(Half::Top, 0, 0, t1.node_color)]);
    }

    #[test]
    fn octopus_merge_uses_three_lanes() {
        let mut l = Layout::new();
        let m = l.push("m", &p(&["a", "b", "c"]));
        assert_eq!(m.segments.len(), 3);
        assert_eq!(
            m.segments.iter().map(|s| s.to_lane).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(l.max_lanes(), 3);
    }

    #[test]
    fn multiple_roots_reuse_the_freed_lane() {
        let mut l = Layout::new();
        let a = l.push("a", &p(&[]));
        let b = l.push("b", &p(&[]));
        assert_eq!((a.node_lane, b.node_lane), (0, 0));
        assert!(a.segments.is_empty() && b.segments.is_empty());
    }

    #[test]
    fn merge_parent_already_tracked_joins_existing_lane() {
        // m1(a, x) ; x is already waited for by lane 1 from an earlier tip t(x)
        let mut l = Layout::new();
        l.push("t", &p(&["x"])); // lane 0 waits x
        let m = l.push("m", &p(&["a", "x"])); // tip in lane 1, second parent x exists in lane 0
        assert_eq!(m.node_lane, 1);
        assert!(m.segments.contains(&seg(Half::Bottom, 1, 0, 0)));
    }

    #[test]
    fn pushing_in_two_batches_equals_one_batch() {
        let commits: Vec<(&str, Vec<String>)> = vec![
            ("m", p(&["a", "b"])),
            ("a", p(&["r"])),
            ("b", p(&["r"])),
            ("t", p(&["r"])),
            ("r", p(&[])),
        ];
        let mut one = Layout::new();
        let all: Vec<_> = commits.iter().map(|(id, ps)| one.push(id, ps)).collect();

        let mut two = Layout::new();
        let mut split: Vec<_> = commits[..2].iter().map(|(id, ps)| two.push(id, ps)).collect();
        split.extend(commits[2..].iter().map(|(id, ps)| two.push(id, ps)));
        assert_eq!(all, split);
        assert_eq!(one.max_lanes(), two.max_lanes());
    }
}
