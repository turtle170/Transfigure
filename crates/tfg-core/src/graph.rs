//! The conversion graph: formats are nodes, converter capabilities are weighted edges.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use serde::Serialize;

use crate::format::Format;

/// One direct conversion a backend can perform.
#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    pub from: &'static str,
    pub to: &'static str,
    /// Lower is better. Roughly: 1–10 lossless and cheap, 20+ slow, 30+ lossy.
    pub cost: u32,
    /// Whether this step can throw information away.
    pub lossy: bool,
    /// Name of the backend that performs it, e.g. `"images"`.
    pub backend: &'static str,
    /// Short caveat shown to the user, e.g. `"animated GIFs keep only the first frame"`.
    pub note: Option<&'static str>,
    /// Index of the converter in the engine.
    #[serde(skip)]
    pub converter: usize,
}

/// A chosen path from one format to another.
#[derive(Debug, Clone, Serialize)]
pub struct Route {
    pub from: &'static str,
    pub to: &'static str,
    pub steps: Vec<Edge>,
    pub cost: u32,
}

impl Route {
    pub fn lossy_steps(&self) -> impl Iterator<Item = &Edge> {
        self.steps.iter().filter(|e| e.lossy)
    }

    pub fn is_lossy(&self) -> bool {
        self.steps.iter().any(|e| e.lossy)
    }

    /// `png → jpeg → pdf`
    pub fn describe(&self) -> String {
        let mut s = String::from(self.from);
        for e in &self.steps {
            s.push_str(" → ");
            s.push_str(e.to);
        }
        s
    }
}

#[derive(Debug, Default)]
pub struct Graph {
    edges: Vec<Edge>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, edge: Edge) {
        // Keep only the cheapest edge for each (from, to) pair.
        if let Some(existing) = self
            .edges
            .iter_mut()
            .find(|e| e.from == edge.from && e.to == edge.to)
        {
            if edge.cost < existing.cost {
                *existing = edge;
            }
            return;
        }
        self.edges.push(edge);
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn can_read(&self, id: &str) -> bool {
        self.edges.iter().any(|e| e.from == id)
    }

    pub fn can_write(&self, id: &str) -> bool {
        self.edges.iter().any(|e| e.to == id)
    }

    /// Cheapest route from `from` to `to` (Dijkstra). `None` if unreachable or the same format.
    pub fn route(&self, from: &Format, to: &Format) -> Option<Route> {
        if from.id == to.id {
            return None;
        }
        let mut dist: HashMap<&str, u32> = HashMap::new();
        let mut prev: HashMap<&str, usize> = HashMap::new();
        let mut heap = BinaryHeap::new();
        dist.insert(from.id, 0);
        heap.push(Reverse((0u32, from.id)));

        while let Some(Reverse((d, node))) = heap.pop() {
            if node == to.id {
                break;
            }
            if d > *dist.get(node).unwrap_or(&u32::MAX) {
                continue;
            }
            for (i, e) in self
                .edges
                .iter()
                .enumerate()
                .filter(|(_, e)| e.from == node)
            {
                let nd = d + e.cost;
                if nd < *dist.get(e.to).unwrap_or(&u32::MAX) {
                    dist.insert(e.to, nd);
                    prev.insert(e.to, i);
                    heap.push(Reverse((nd, e.to)));
                }
            }
        }

        let cost = *dist.get(to.id)?;
        let mut steps = Vec::new();
        let mut cur = to.id;
        while cur != from.id {
            let e = &self.edges[*prev.get(cur)?];
            steps.push(e.clone());
            cur = e.from;
        }
        steps.reverse();
        Some(Route {
            from: from.id,
            to: to.id,
            steps,
            cost,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: &'static str, to: &'static str, cost: u32, lossy: bool) -> Edge {
        Edge {
            from,
            to,
            cost,
            lossy,
            backend: "test",
            note: None,
            converter: 0,
        }
    }

    fn f(id: &str) -> &'static Format {
        Format::by_id(id)
    }

    fn graph() -> Graph {
        let mut g = Graph::new();
        g.add(edge("heic", "png", 10, false));
        g.add(edge("png", "jpeg", 30, true));
        g.add(edge("png", "webp", 10, false));
        g.add(edge("webp", "jpeg", 30, true));
        g.add(edge("jpeg", "pdf", 10, false));
        g.add(edge("png", "pdf", 50, false));
        g
    }

    #[test]
    fn direct_route() {
        let r = graph().route(f("png"), f("webp")).unwrap();
        assert_eq!(r.describe(), "png → webp");
        assert_eq!(r.cost, 10);
        assert!(!r.is_lossy());
    }

    #[test]
    fn multi_hop_picks_cheapest() {
        let r = graph().route(f("heic"), f("pdf")).unwrap();
        // heic→png→jpeg→pdf costs 50; heic→png→pdf costs 60.
        assert_eq!(r.describe(), "heic → png → jpeg → pdf");
        assert_eq!(r.cost, 50);
        assert_eq!(r.lossy_steps().count(), 1);
    }

    #[test]
    fn unreachable_and_same_format() {
        let g = graph();
        assert!(g.route(f("pdf"), f("png")).is_none());
        assert!(g.route(f("png"), f("png")).is_none());
    }

    #[test]
    fn duplicate_edges_keep_cheapest() {
        let mut g = Graph::new();
        g.add(edge("png", "webp", 20, false));
        g.add(edge("png", "webp", 5, false));
        g.add(edge("png", "webp", 9, false));
        assert_eq!(g.edges().len(), 1);
        assert_eq!(g.edges()[0].cost, 5);
    }
}
