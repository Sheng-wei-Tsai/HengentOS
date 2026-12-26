//! Reads the small Mermaid subset used by concept cards and lays it out as boxes.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub labels: Vec<String>,
    /// Indices into `labels`.
    pub edges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeBox {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub const MAX_NODES: usize = 8;

/// Parses flowcharts and sequence diagrams. Returns `None` if there is nothing to draw.
pub fn parse_mermaid(src: &str) -> Option<Graph> {
    let mut lines = src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));
    let header = lines.next()?.split_whitespace().next()?.to_string();
    let mut b = Builder::default();
    match header.trim_end_matches(';') {
        "flowchart" | "graph" => {
            for statement in lines.flat_map(split_statements) {
                parse_flow_statement(&statement, &mut b);
            }
        }
        "sequenceDiagram" => lines.for_each(|l| parse_message(l, &mut b)),
        _ => return None,
    }
    (b.graph.labels.len() >= 2).then_some(b.graph)
}

/// Places nodes left to right inside the given area, without overlaps.
pub fn layout(graph: &Graph, x: f64, y: f64, w: f64, h: f64) -> Vec<NodeBox> {
    let n = graph.labels.len();
    let ranks = rank_nodes(graph);
    let cols = ranks.iter().max().map_or(0, |r| r + 1);
    let rows = (0..cols)
        .map(|c| ranks.iter().filter(|r| **r == c).count())
        .max()
        .unwrap_or(0);

    // (column, row, rows in that column) per node.
    let mut cells = vec![(0, 0, 1); n];
    let (cols, rows) = if cols <= 5 && rows <= 4 {
        for c in 0..cols {
            let members: Vec<usize> = (0..n).filter(|i| ranks[*i] == c).collect();
            for (row, i) in members.iter().enumerate() {
                cells[*i] = (c, row, members.len());
            }
        }
        (cols, rows)
    } else {
        // Too deep or too wide for columns: read it like text, four per row.
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|i| ranks[*i]);
        let rows = n.div_ceil(4);
        for (at, i) in order.into_iter().enumerate() {
            cells[i] = (at % 4, at / 4, rows);
        }
        (4, rows)
    };

    let gap_x = if cols <= 3 { 90.0 } else { 50.0 };
    let gap_y = if rows <= 2 { 56.0 } else { 22.0 };
    let (c, r) = (cols as f64, rows as f64);
    let bw = ((w - (c - 1.0) * gap_x) / c).min(250.0);
    let bh = ((h - (r - 1.0) * gap_y) / r).min(110.0);
    let left = x + (w - c * bw - (c - 1.0) * gap_x) / 2.0;
    cells
        .iter()
        .zip(&graph.labels)
        .map(|((col, row, in_col), label)| {
            let used = *in_col as f64 * (bh + gap_y) - gap_y;
            NodeBox {
                label: label.clone(),
                x: left + *col as f64 * (bw + gap_x),
                y: y + (h - used) / 2.0 + *row as f64 * (bh + gap_y),
                w: bw,
                h: bh,
            }
        })
        .collect()
}

#[derive(Default)]
struct Builder {
    ids: Vec<String>,
    graph: Graph,
}

impl Builder {
    /// Index of a node, adding it if there is room.
    fn node(&mut self, id: &str, label: Option<String>) -> Option<usize> {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        let label = label.filter(|l| !l.is_empty());
        if let Some(i) = self.ids.iter().position(|known| known == id) {
            if let Some(label) = label {
                self.graph.labels[i] = label;
            }
            return Some(i);
        }
        if self.ids.len() == MAX_NODES {
            return None;
        }
        self.ids.push(id.to_string());
        self.graph
            .labels
            .push(label.unwrap_or_else(|| id.to_string()));
        Some(self.ids.len() - 1)
    }

    fn edge(&mut self, from: Option<usize>, to: Option<usize>) {
        if let (Some(from), Some(to)) = (from, to)
            && from != to
            && !self.graph.edges.contains(&(from, to))
        {
            self.graph.edges.push((from, to));
        }
    }
}

/// Splits on `;` outside quotes.
fn split_statements(line: &str) -> Vec<String> {
    let mut quoted = false;
    line.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    })
    .map(|s| s.trim().to_string())
    .collect()
}

fn parse_flow_statement(statement: &str, b: &mut Builder) {
    let keyword = statement.split_whitespace().next().unwrap_or_default();
    if matches!(
        keyword,
        "style" | "classDef" | "class" | "linkStyle" | "click" | "subgraph" | "end" | "direction"
    ) {
        return;
    }
    let mut rest = statement;
    let mut previous: Vec<Option<usize>> = Vec::new();
    loop {
        let mut group = Vec::new();
        loop {
            let Some((node, after)) = parse_node(rest, b) else {
                return;
            };
            group.push(node);
            rest = after.trim_start();
            match rest.strip_prefix('&') {
                Some(after) => rest = after,
                None => break,
            }
        }
        for from in &previous {
            for to in &group {
                b.edge(*from, *to);
            }
        }
        previous = group;
        match skip_link(rest) {
            Some(after) => rest = after,
            None => return,
        }
    }
}

/// Parses `id`, `id[label]`, `id("label")`, `id{label}`, ... and returns the rest.
fn parse_node<'a>(text: &'a str, b: &mut Builder) -> Option<(Option<usize>, &'a str)> {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(text.len());
    let (id, mut rest) = text.split_at(end);
    if id.is_empty() {
        return None;
    }
    let mut label = None;
    if rest.starts_with(['[', '(', '{']) {
        let inner = rest.trim_start_matches(['[', '(', '{', '/', '\\']);
        let quoted = inner.trim_start().strip_prefix('"');
        let (raw, after) = match quoted {
            Some(inner) => inner.split_once('"')?,
            None => inner.split_at(inner.find([']', ')', '}'])?),
        };
        label = Some(
            raw.replace("<br/>", " ")
                .replace("<br>", " ")
                .trim()
                .to_string(),
        );
        rest = after.trim_start_matches([' ', ']', ')', '}', '/', '\\']);
    }
    if let Some(class) = rest.strip_prefix(":::") {
        rest = class.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
    }
    Some((b.node(id, label), rest))
}

/// Skips an arrow with its optional label (`-->|yes|` or `-- yes -->`).
fn skip_link(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let mut rest = text.trim_start_matches(['-', '=', '.', '<', '>']);
    let arrow = &text[..text.len() - rest.len()];
    if arrow.len() < 2 {
        return None;
    }
    if matches!(arrow, "--" | "==" | "-.") {
        let end = ["-->", "---", "==>", "===", ".->"]
            .iter()
            .filter_map(|a| rest.find(a).map(|i| i + a.len()))
            .min()?;
        rest = &rest[end..];
    }
    if let Some(label) = rest.trim_start().strip_prefix('|') {
        rest = label.split_once('|')?.1;
    }
    Some(rest)
}

fn parse_message(line: &str, b: &mut Builder) {
    for keyword in ["participant ", "actor "] {
        if let Some(rest) = line.strip_prefix(keyword) {
            let (id, label) = match rest.split_once(" as ") {
                Some((id, label)) => (id, Some(label.trim().to_string())),
                None => (rest, None),
            };
            b.node(id, label);
            return;
        }
    }
    let route = line.split(':').next().unwrap_or_default();
    if route.len() == line.len() || line.starts_with("Note ") {
        return;
    }
    for arrow in ["-->>", "->>", "-->", "->", "--x", "-x", "--)", "-)"] {
        if let Some((from, to)) = route.split_once(arrow) {
            let from = b.node(from, None);
            let to = b.node(to.trim_start_matches(['+', '-']), None);
            b.edge(from, to);
            return;
        }
    }
}

/// Longest distance from a start node, ignoring edges that close a cycle.
fn rank_nodes(graph: &Graph) -> Vec<usize> {
    fn visit(node: usize, graph: &Graph, state: &mut [u8], forward: &mut Vec<(usize, usize)>) {
        state[node] = 1;
        for &(from, to) in graph.edges.iter().filter(|e| e.0 == node) {
            if state[to] != 1 {
                forward.push((from, to));
            }
            if state[to] == 0 {
                visit(to, graph, state, forward);
            }
        }
        state[node] = 2;
    }

    let n = graph.labels.len();
    let mut state = vec![0; n];
    let mut forward = Vec::new();
    let has_input = |i: usize| graph.edges.iter().any(|e| e.1 == i);
    let starts = (0..n).filter(|i| !has_input(*i));
    for i in starts.chain(0..n) {
        if state[i] == 0 {
            visit(i, graph, &mut state, &mut forward);
        }
    }
    let mut ranks = vec![0; n];
    for _ in 0..n {
        for &(from, to) in &forward {
            ranks[to] = ranks[to].max(ranks[from] + 1);
        }
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "flowchart TD\n    A[\"Limited Dataset\"] --> B[\"Base Model\"]\n    B --> C[\"PEFT LoRA Layer\"]\n    C --> D[\"Regularization\"]\n    D --> E[\"Target Task Generalization\"]\n    style C fill:#115e59,color:#f0fdfa";
    const FANOUT: &str = "flowchart TD\nClient[\"Client Request\"]\nLB[\"Load Balancer\"]\nA[\"Node A\"]\nB[\"Node B\"]\nNet[\"Unreliable Network\"]\nClient --> LB\nLB --> Net\nNet --> A\nNet --> B\nstyle Net fill:#115e59";

    #[test]
    fn parses_live_flowcharts() {
        let g = parse_mermaid(CHAIN).unwrap();
        assert_eq!(
            g.labels,
            [
                "Limited Dataset",
                "Base Model",
                "PEFT LoRA Layer",
                "Regularization",
                "Target Task Generalization"
            ]
        );
        assert_eq!(g.edges, [(0, 1), (1, 2), (2, 3), (3, 4)]);
        let g = parse_mermaid(FANOUT).unwrap();
        assert_eq!(g.labels.len(), 5);
        assert_eq!(g.edges, [(0, 1), (1, 4), (4, 2), (4, 3)]);
    }

    #[test]
    fn parses_edge_labels_shapes_and_chains() {
        let g = parse_mermaid(
            "graph LR\nA(Start) -->|yes| B{Is ok?} -.-> C((End))\nB -- no --> A; C ==> D",
        )
        .unwrap();
        assert_eq!(g.labels, ["Start", "Is ok?", "End", "D"]);
        assert_eq!(g.edges, [(0, 1), (1, 2), (1, 0), (2, 3)]);
    }

    #[test]
    fn parses_sequence_diagrams() {
        let g = parse_mermaid("sequenceDiagram\nparticipant C as Client\nparticipant S as Server\nC->>S: request\nS-->>C: response\nS->>DB: query").unwrap();
        assert_eq!(g.labels, ["Client", "Server", "DB"]);
        assert_eq!(g.edges, [(0, 1), (1, 0), (1, 2)]);
    }

    #[test]
    fn rejects_empty_or_unknown_input() {
        assert!(parse_mermaid("").is_none());
        assert!(parse_mermaid("pie title Pets\n\"Dogs\" : 386").is_none());
    }

    #[test]
    fn layout_stays_inside_without_overlap() {
        let big = format!(
            "flowchart LR\n{}",
            (0..12)
                .map(|i| format!("N{i}[Node {i}] --> N{}\n", i + 1))
                .collect::<String>()
        );
        let cyclic = "flowchart LR\nA --> B\nB --> A\nA --> C".to_string();
        let wide = "flowchart TD\nR --> A\nR --> B\nR --> C\nR --> D\nR --> E\nR --> F".to_string();
        for src in [CHAIN.to_string(), FANOUT.to_string(), big, cyclic, wide] {
            let g = parse_mermaid(&src).unwrap();
            assert!(g.labels.len() <= MAX_NODES);
            assert!(
                g.edges
                    .iter()
                    .all(|(a, b)| *a < g.labels.len() && *b < g.labels.len())
            );
            let boxes = layout(&g, 80.0, 190.0, 1120.0, 330.0);
            assert_eq!(boxes.len(), g.labels.len());
            for (i, a) in boxes.iter().enumerate() {
                assert!(
                    a.x >= 80.0 && a.x + a.w <= 1200.1 && a.y >= 190.0 && a.y + a.h <= 520.1,
                    "{a:?}"
                );
                assert!(a.w >= 150.0 && a.h >= 60.0, "{a:?}");
                for b in &boxes[i + 1..] {
                    let apart = a.x + a.w <= b.x
                        || b.x + b.w <= a.x
                        || a.y + a.h <= b.y
                        || b.y + b.h <= a.y;
                    assert!(apart, "{a:?} overlaps {b:?}");
                }
            }
        }
    }

    #[test]
    fn layout_follows_edge_direction() {
        let g = parse_mermaid(FANOUT).unwrap();
        let b = layout(&g, 0.0, 0.0, 1120.0, 330.0);
        assert!(b[0].x < b[1].x && b[1].x < b[4].x && b[4].x < b[2].x);
        assert_eq!(b[2].x, b[3].x);
    }
}
