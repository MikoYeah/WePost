use crate::theme::{AppTheme, FONT_MONO, shadow_sm};
use gpui::{AnyElement, ElementId, FontWeight, Hsla, PathBuilder, div, point, prelude::*, px};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeShape {
    Rect,
    Rounded,
    Stadium,
    Diamond,
    Circle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowNode {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub dashed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowDir {
    TopDown,
    LeftRight,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowchartGraph {
    pub dir: FlowDir,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeqMessage {
    pub from: String,
    pub to: String,
    pub label: String,
    pub dashed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceDiagram {
    pub participants: Vec<(String, String)>, // (id, display_label)
    pub messages: Vec<SeqMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MermaidDiagram {
    Flowchart(FlowchartGraph),
    Sequence(SequenceDiagram),
}

fn estimate_label_px(s: &str, font_size: f32) -> f32 {
    let mut w = 0.0_f32;
    for ch in s.chars() {
        if ch.is_ascii() {
            w += font_size * 0.58;
        } else {
            w += font_size * 1.02;
        }
    }
    w
}

/// Adaptively wraps long Mermaid node labels into balanced multi-line rows so text
/// never overflows rectangles, pills, or diamond decision shapes.
fn wrap_mermaid_label(label: &str, max_px: f32, font_size: f32) -> Vec<String> {
    let normalized = label
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n");
    let mut out = Vec::new();
    for raw_seg in normalized.split('\n') {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        let total_w = estimate_label_px(seg, font_size);
        if total_w <= max_px {
            out.push(seg.to_string());
            continue;
        }
        // Balance 2-line wraps so the second line isn't a tiny orphan
        let target_w = if total_w <= max_px * 1.92 {
            (total_w * 0.54).min(max_px)
        } else {
            max_px
        };

        let chars: Vec<char> = seg.chars().collect();
        let mut start = 0usize;
        while start < chars.len() {
            while start < chars.len() && chars[start].is_whitespace() {
                start += 1;
            }
            if start >= chars.len() {
                break;
            }
            let rem_str: String = chars[start..].iter().collect();
            if estimate_label_px(&rem_str, font_size) <= max_px {
                let t = rem_str.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                break;
            }

            let mut cur_w = 0.0_f32;
            let mut last_good_break: Option<usize> = None;
            let mut split_idx = start + 1;
            for (offset, &ch) in chars[start..].iter().enumerate() {
                let cw = if ch.is_ascii() {
                    font_size * 0.58
                } else {
                    font_size * 1.02
                };
                if cur_w + cw > target_w && offset > 0 {
                    split_idx = last_good_break.unwrap_or(start + offset);
                    break;
                }
                cur_w += cw;
                split_idx = start + offset + 1;
                if ch.is_whitespace()
                    || matches!(ch, '/' | '+' | '、' | '，' | ',' | '|' | '：' | ':')
                {
                    last_good_break = Some(start + offset + 1);
                } else if !ch.is_ascii() {
                    // CJK character boundary is always a clean break point
                    last_good_break = Some(start + offset + 1);
                }
            }
            if split_idx <= start {
                split_idx = (start + 1).min(chars.len());
            }
            let line: String = chars[start..split_idx].iter().collect();
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            start = split_idx;
        }
    }
    if out.is_empty() {
        out.push(label.to_string());
    }
    out
}

/// Parses a single node token like `A[收到请求]`, `B{code 是否为空?}`, `C([结束])`, `D((圆))`, or bare `A`.
fn parse_node_token(raw: &str) -> Option<(String, Option<(String, NodeShape)>)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Find first shape delimiter
    let delims: &[(&str, &str, NodeShape)] = &[
        ("([", "])", NodeShape::Stadium),
        ("((", "))", NodeShape::Circle),
        ("[(", ")]", NodeShape::Rounded),
        ("[", "]", NodeShape::Rect),
        ("{", "}", NodeShape::Diamond),
        ("(", ")", NodeShape::Rounded),
    ];
    for &(open, close, shape) in delims {
        if let Some(pos) = s.find(open)
            && pos > 0
            && s.ends_with(close)
            && s.len() >= pos + open.len() + close.len()
        {
            let id = s[..pos].trim().to_string();
            let inner = s[pos + open.len()..s.len() - close.len()]
                .trim()
                .trim_matches('"')
                .to_string();
            if !id.is_empty() {
                return Some((id, Some((inner, shape))));
            }
        }
    }
    // Bare node id (alphanumeric / underscore / hyphen)
    let id = s.trim_matches('"').to_string();
    if id.is_empty() {
        None
    } else {
        Some((id, None))
    }
}

/// Splits a flowchart statement like `A[开始] -->|是| B{判断} -.-> C[结束]` into segments.
fn split_chain_edges(line: &str) -> Vec<(String, Option<(Option<String>, bool)>)> {
    // Returns list of (node_expr, outgoing_edge_to_next: Option<(label, dashed)>)
    let mut out: Vec<(String, Option<(Option<String>, bool)>)> = Vec::new();
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    let mut bracket_depth = 0i32;

    while i < n {
        match bytes[i] {
            b'[' | b'(' | b'{' => {
                bracket_depth += 1;
                i += 1;
                continue;
            }
            b']' | b')' | b'}' => {
                bracket_depth = (bracket_depth - 1).max(0);
                i += 1;
                continue;
            }
            _ => {}
        }
        if bracket_depth == 0 {
            let rest = &line[i..];
            // Check arrows: `-->|lbl|`, `-.->|lbl|`, `==>|lbl|`, `-- lbl -->`, `-. lbl .->`, `-->`, `-.->`, `==>`
            if let Some((arrow_len, label, dashed)) = match_arrow_at(rest) {
                let node_part = line[seg_start..i].trim().to_string();
                out.push((node_part, Some((label, dashed))));
                i += arrow_len;
                seg_start = i;
                continue;
            }
        }
        i += 1;
    }
    let tail = line[seg_start..].trim().to_string();
    if !tail.is_empty() {
        out.push((tail, None));
    }
    out
}

fn match_arrow_at(rest: &str) -> Option<(usize, Option<String>, bool)> {
    // Pattern 1: `-.->`, `-->`, `==>`, `---` optionally followed by `|label|`
    for &(pat, dashed) in &[
        ("-.->", true),
        ("-->", false),
        ("==>", false),
        ("---", false),
    ] {
        if let Some(after) = rest.strip_prefix(pat) {
            let after_ws = after.trim_start();
            let ws_len = after.len() - after_ws.len();
            if let Some(pipe_rest) = after_ws.strip_prefix('|')
                && let Some(end_pipe) = pipe_rest.find('|')
            {
                let lbl = pipe_rest[..end_pipe].trim().to_string();
                let total = pat.len() + ws_len + 1 + end_pipe + 1;
                return Some((total, (!lbl.is_empty()).then_some(lbl), dashed));
            }
            return Some((pat.len(), None, dashed));
        }
    }
    // Pattern 2: `-- label -->`
    if let Some(after) = rest.strip_prefix("-- ")
        && let Some(end_arr) = after.find("-->")
    {
        let lbl = after[..end_arr].trim().to_string();
        if !lbl.contains('\n') && lbl.len() <= 60 {
            return Some((3 + end_arr + 3, (!lbl.is_empty()).then_some(lbl), false));
        }
    }
    // Pattern 3: `-. label .->`
    if let Some(after) = rest.strip_prefix("-. ")
        && let Some(end_arr) = after.find(".->")
    {
        let lbl = after[..end_arr].trim().to_string();
        if !lbl.contains('\n') && lbl.len() <= 60 {
            return Some((3 + end_arr + 3, (!lbl.is_empty()).then_some(lbl), true));
        }
    }
    None
}

pub fn parse_mermaid(source: &str) -> Option<MermaidDiagram> {
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    let first = *lines.first()?;
    let first_low = first.to_ascii_lowercase();

    if first_low.starts_with("sequencediagram") {
        return parse_sequence(&lines[1..]).map(MermaidDiagram::Sequence);
    }

    if first_low.starts_with("flowchart") || first_low.starts_with("graph") {
        let dir = if first_low.contains(" lr") || first_low.contains(" rl") {
            FlowDir::LeftRight
        } else {
            FlowDir::TopDown
        };
        return parse_flowchart(dir, &lines[1..]).map(MermaidDiagram::Flowchart);
    }

    None
}

fn parse_flowchart(dir: FlowDir, lines: &[&str]) -> Option<FlowchartGraph> {
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut node_idx: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();

    let mut upsert_node = |id: String, spec: Option<(String, NodeShape)>| -> String {
        if let Some(&idx) = node_idx.get(&id) {
            if let Some((lbl, shape)) = spec {
                nodes[idx].label = lbl;
                nodes[idx].shape = shape;
            }
        } else {
            let (label, shape) = spec.unwrap_or_else(|| (id.clone(), NodeShape::Rect));
            let idx = nodes.len();
            node_idx.insert(id.clone(), idx);
            nodes.push(FlowNode {
                id: id.clone(),
                label,
                shape,
            });
        }
        id
    };

    for &raw_line in lines {
        let line = raw_line.trim_end_matches(';').trim();
        let low = line.to_ascii_lowercase();
        if line.is_empty()
            || low.starts_with("subgraph ")
            || low == "end"
            || low.starts_with("classdef ")
            || low.starts_with("class ")
            || low.starts_with("style ")
            || low.starts_with("linkstyle ")
        {
            continue;
        }
        let segs = split_chain_edges(line);
        if segs.is_empty() {
            continue;
        }
        let mut prev_id: Option<(String, Option<String>, bool)> = None;
        for (node_expr, out_edge) in segs {
            if let Some((id, spec)) = parse_node_token(&node_expr) {
                let cur_id = upsert_node(id, spec);
                if let Some((from_id, lbl, dashed)) = prev_id.take() {
                    edges.push(FlowEdge {
                        from: from_id,
                        to: cur_id.clone(),
                        label: lbl,
                        dashed,
                    });
                }
                if let Some((lbl, dashed)) = out_edge {
                    prev_id = Some((cur_id, lbl, dashed));
                }
            }
        }
    }

    if nodes.is_empty() {
        return None;
    }
    Some(FlowchartGraph { dir, nodes, edges })
}

fn parse_sequence(lines: &[&str]) -> Option<SequenceDiagram> {
    let mut participants: Vec<(String, String)> = Vec::new();
    let mut p_set: HashSet<String> = HashSet::new();
    let mut messages: Vec<SeqMessage> = Vec::new();

    let mut ensure_participant = |id: &str, alias: Option<&str>| {
        if p_set.insert(id.to_string()) {
            participants.push((id.to_string(), alias.unwrap_or(id).to_string()));
        } else if let Some(al) = alias
            && let Some(p) = participants.iter_mut().find(|(pid, _)| pid == id)
        {
            p.1 = al.to_string();
        }
    };

    for &line in lines {
        let low = line.to_ascii_lowercase();
        if let Some(rest) = line
            .strip_prefix("participant ")
            .or_else(|| line.strip_prefix("actor "))
        {
            if let Some((id, alias)) = rest.split_once(" as ") {
                ensure_participant(id.trim(), Some(alias.trim()));
            } else {
                ensure_participant(rest.trim(), None);
            }
            continue;
        }
        if low.starts_with("note ")
            || low.starts_with("loop ")
            || low.starts_with("alt ")
            || low.starts_with("else")
            || low == "end"
            || low == "autonumber"
        {
            continue;
        }
        // Match arrows: `-->>`, `->>`, `-->`, `->`
        for &(arrow, dashed) in &[("-->>", true), ("->>", false), ("-->", true), ("->", false)] {
            if let Some((lhs, rhs)) = line.split_once(arrow) {
                let from = lhs.trim();
                let (to, label) = match rhs.split_once(':') {
                    Some((t, l)) => (t.trim(), l.trim().to_string()),
                    None => (rhs.trim(), String::new()),
                };
                if !from.is_empty() && !to.is_empty() {
                    ensure_participant(from, None);
                    ensure_participant(to, None);
                    messages.push(SeqMessage {
                        from: from.to_string(),
                        to: to.to_string(),
                        label,
                        dashed,
                    });
                }
                break;
            }
        }
    }

    if participants.is_empty() && messages.is_empty() {
        return None;
    }
    Some(SequenceDiagram {
        participants,
        messages,
    })
}

#[derive(Debug, Clone)]
struct LayoutNode {
    node: FlowNode,
    lines: Vec<String>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Renders a parsed `MermaidDiagram` using 100% native GPUI text + vector `PathBuilder` canvas
/// (crisp Retina Chinese typography, automatic theme adaptation, zero external dependencies).
/// When `animated` is true (Reading/Preview mode), paints gentle flowing direction pulses along edges.
pub fn render_mermaid_diagram(
    diagram: &MermaidDiagram,
    theme: &AppTheme,
    max_width: Option<f32>,
    animated: bool,
    flow_speed: f32,
) -> AnyElement {
    match diagram {
        MermaidDiagram::Flowchart(g) => render_flowchart(g, theme, max_width, animated, flow_speed),
        MermaidDiagram::Sequence(s) => render_sequence(s, theme, max_width),
    }
}

fn render_flowchart(
    graph: &FlowchartGraph,
    theme: &AppTheme,
    max_width: Option<f32>,
    animated: bool,
    flow_speed: f32,
) -> AnyElement {
    let n = graph.nodes.len();
    let id_to_idx: HashMap<&str, usize> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, nd)| (nd.id.as_str(), i))
        .collect();

    // Compute layers via BFS / longest-path relaxation (cycle-safe)
    let mut in_deg = vec![0usize; n];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for e in &graph.edges {
        if let (Some(&u), Some(&v)) = (id_to_idx.get(e.from.as_str()), id_to_idx.get(e.to.as_str()))
            && u != v
        {
            adj[u].push(v);
            in_deg[v] += 1;
        }
    }

    let mut layer = vec![0usize; n];
    let mut q: VecDeque<usize> = VecDeque::new();
    for (i, &deg) in in_deg.iter().enumerate() {
        if deg == 0 {
            q.push_back(i);
        }
    }
    if q.is_empty() && n > 0 {
        q.push_back(0);
    }
    let mut visited_count = 0usize;
    let max_visits = n.saturating_mul(n).max(64);
    while let Some(u) = q.pop_front() {
        visited_count += 1;
        if visited_count > max_visits {
            break;
        }
        for &v in &adj[u] {
            if layer[v] < layer[u] + 1 && layer[u] + 1 < n {
                layer[v] = layer[u] + 1;
                q.push_back(v);
            }
        }
    }

    let max_layer = layer.iter().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (i, &l) in layer.iter().enumerate() {
        layers[l].push(i);
    }

    // Adaptively wrap long labels and size nodes with generous breathing room
    let node_wrapped: Vec<Vec<String>> = graph
        .nodes
        .iter()
        .map(|nd| {
            let max_inner = match nd.shape {
                NodeShape::Diamond => 148.0,
                NodeShape::Circle => 86.0,
                NodeShape::Stadium => 194.0,
                _ => 204.0,
            };
            wrap_mermaid_label(&nd.label, max_inner, 11.8)
        })
        .collect();

    let node_dims: Vec<(f32, f32)> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(idx, nd)| {
            let lines = &node_wrapped[idx];
            let max_lw = lines
                .iter()
                .map(|l| estimate_label_px(l, 11.8))
                .fold(0.0_f32, f32::max);
            let n_lines = lines.len().max(1) as f32;
            match nd.shape {
                NodeShape::Diamond => {
                    let w = (max_lw + 74.0).clamp(132.0, 260.0);
                    let h = if lines.len() <= 1 {
                        54.0
                    } else {
                        40.0 + n_lines * 18.0
                    };
                    (w, h)
                }
                NodeShape::Circle => {
                    let d = (max_lw.max(n_lines * 17.5) + 28.0).clamp(52.0, 128.0);
                    (d, d)
                }
                NodeShape::Stadium => {
                    let w = (max_lw + 38.0).clamp(96.0, 250.0);
                    let h = (16.0 + n_lines * 17.5).max(36.0);
                    (w, h)
                }
                _ => {
                    let w = (max_lw + 32.0).clamp(96.0, 250.0);
                    let h = (16.0 + n_lines * 17.5).max(36.0);
                    (w, h)
                }
            }
        })
        .collect();

    let side_gutter = 32.0_f32;
    let pad_y = 22.0_f32;
    let h_gap = 28.0_f32;
    let v_gap = 48.0_f32;

    let mut placed: Vec<Option<LayoutNode>> = vec![None; n];
    let (canvas_w, canvas_h, content_left, content_right) = match graph.dir {
        FlowDir::TopDown => {
            let row_widths: Vec<f32> = layers
                .iter()
                .map(|row| {
                    let sum_w: f32 = row.iter().map(|&i| node_dims[i].0).sum();
                    sum_w + (row.len().saturating_sub(1) as f32) * h_gap
                })
                .collect();
            let max_w = row_widths.iter().copied().fold(240.0_f32, f32::max);
            let mut cur_y = pad_y;
            for (li, row) in layers.iter().enumerate() {
                let row_h = row.iter().map(|&i| node_dims[i].1).fold(38.0_f32, f32::max);
                let mut cur_x = side_gutter + (max_w - row_widths[li]) * 0.5;
                for &idx in row {
                    let (w, h) = node_dims[idx];
                    placed[idx] = Some(LayoutNode {
                        node: graph.nodes[idx].clone(),
                        lines: node_wrapped[idx].clone(),
                        x: cur_x,
                        y: cur_y + (row_h - h) * 0.5,
                        w,
                        h,
                    });
                    cur_x += w + h_gap;
                }
                cur_y += row_h + v_gap;
            }
            (
                max_w + side_gutter * 2.0,
                (cur_y - v_gap + pad_y).max(110.0),
                side_gutter,
                side_gutter + max_w,
            )
        }
        FlowDir::LeftRight => {
            let col_heights: Vec<f32> = layers
                .iter()
                .map(|col| {
                    let sum_h: f32 = col.iter().map(|&i| node_dims[i].1).sum();
                    sum_h + (col.len().saturating_sub(1) as f32) * 28.0
                })
                .collect();
            let max_h = col_heights.iter().copied().fold(104.0_f32, f32::max);
            let mut cur_x = 24.0_f32;
            for (li, col) in layers.iter().enumerate() {
                let col_w = col.iter().map(|&i| node_dims[i].0).fold(96.0_f32, f32::max);
                let mut cur_y = pad_y + (max_h - col_heights[li]) * 0.5;
                for &idx in col {
                    let (w, h) = node_dims[idx];
                    placed[idx] = Some(LayoutNode {
                        node: graph.nodes[idx].clone(),
                        lines: node_wrapped[idx].clone(),
                        x: cur_x + (col_w - w) * 0.5,
                        y: cur_y,
                        w,
                        h,
                    });
                    cur_y += h + 28.0;
                }
                cur_x += col_w + 56.0;
            }
            (
                (cur_x - 56.0 + 24.0).max(240.0),
                max_h + pad_y * 2.0,
                24.0,
                (cur_x - 56.0).max(216.0),
            )
        }
    };

    let layout_nodes: Vec<LayoutNode> = placed.into_iter().flatten().collect();
    let placed_by_id: HashMap<&str, &LayoutNode> = layout_nodes
        .iter()
        .map(|ln| (ln.node.id.as_str(), ln))
        .collect();

    fn is_negative_label(lbl: &str) -> bool {
        let low = lbl.trim().to_ascii_lowercase();
        matches!(
            low.as_str(),
            "否" | "no" | "false" | "失败" | "异常" | "错误" | "拒绝"
        ) || lbl.contains("失败")
            || lbl.contains("错误")
            || lbl.contains("否")
    }

    fn is_error_node_label(lbl: &str) -> bool {
        let low = lbl.to_ascii_lowercase();
        lbl.contains("失败")
            || lbl.contains("错误")
            || lbl.contains("异常")
            || lbl.contains("拒绝")
            || low.contains("400")
            || low.contains("401")
            || low.contains("403")
            || low.contains("404")
            || low.contains("422")
            || low.contains("500")
            || low.contains("error")
            || low.contains("fail")
    }

    // Check if a vertical segment at x between y1..y2 collides with any intermediate node
    let collides_vertical = |x: f32, y1: f32, y2: f32, skip_a: &str, skip_b: &str| -> bool {
        let lo = y1.min(y2) + 4.0;
        let hi = y1.max(y2) - 4.0;
        layout_nodes.iter().any(|ln| {
            ln.node.id != skip_a
                && ln.node.id != skip_b
                && x >= ln.x - 10.0
                && x <= ln.x + ln.w + 10.0
                && ln.y + ln.h >= lo
                && ln.y <= hi
        })
    };

    // Check if a horizontal segment at y between x1..x2 collides with any sibling node
    let collides_horizontal = |x1: f32, x2: f32, y: f32, skip_a: &str, skip_b: &str| -> bool {
        let lo = x1.min(x2) + 4.0;
        let hi = x1.max(x2) - 4.0;
        layout_nodes.iter().any(|ln| {
            ln.node.id != skip_a
                && ln.node.id != skip_b
                && y >= ln.y - 8.0
                && y <= ln.y + ln.h + 8.0
                && ln.x + ln.w >= lo
                && ln.x <= hi
        })
    };

    // Route edges as crisp Figma-style orthogonal rounded polylines with outer-gutter obstacle avoidance
    #[derive(Clone)]
    struct RoutedEdge {
        pts: Vec<(f32, f32)>,
        dashed: bool,
        color: Hsla,
        is_err: bool,
    }

    let mut routed_edges: Vec<RoutedEdge> = Vec::new();
    let mut edge_labels: Vec<(f32, f32, String, bool)> = Vec::new();
    let mut left_lane = 0usize;
    let mut right_lane = 0usize;

    let mut err_stroke = theme.status_err;
    err_stroke.a = 0.58;
    let mut default_stroke = theme.text_muted;
    default_stroke.a = if theme.is_dark { 0.72 } else { 0.65 };
    let canvas_mid_x = canvas_w * 0.5;

    for e in &graph.edges {
        if let (Some(src), Some(dst)) = (
            placed_by_id.get(e.from.as_str()),
            placed_by_id.get(e.to.as_str()),
        ) {
            let neg = e.label.as_deref().is_some_and(is_negative_label);
            let dst_is_err = is_error_node_label(&dst.node.label);
            let edge_color = if dst_is_err {
                err_stroke
            } else {
                default_stroke
            };
            let src_cx = src.x + src.w * 0.5;
            let src_cy = src.y + src.h * 0.5;
            let dst_cx = dst.x + dst.w * 0.5;
            let dst_cy = dst.y + dst.h * 0.5;
            let src_l = id_to_idx
                .get(e.from.as_str())
                .map(|&i| layer[i])
                .unwrap_or(0);
            let dst_l = id_to_idx.get(e.to.as_str()).map(|&i| layer[i]).unwrap_or(0);

            let (pts, label_pos): (Vec<(f32, f32)>, (f32, f32)) = match graph.dir {
                FlowDir::TopDown => {
                    let spans_multi = dst_l > src_l + 1;
                    let drop_y = dst.y - 18.0;
                    let src_drop_clear =
                        !collides_vertical(src_cx, src.y + src.h, drop_y, &e.from, &e.to);

                    if spans_multi && !src_drop_clear {
                        let go_left = if src_cx > canvas_mid_x + 12.0 {
                            false
                        } else if src_cx < canvas_mid_x - 12.0 {
                            true
                        } else {
                            neg || dst_cx <= src_cx
                        };
                        if go_left {
                            let gx = (content_left - 14.0 - (left_lane as f32) * 10.0).max(8.0);
                            left_lane += 1;
                            let start_pt = (src.x, src_cy);
                            let pts = vec![
                                start_pt,
                                (gx, start_pt.1),
                                (gx, drop_y),
                                (dst_cx, drop_y),
                                (dst_cx, dst.y),
                            ];
                            let lp = (gx, (start_pt.1 + drop_y) * 0.5);
                            (pts, lp)
                        } else {
                            let gx = (content_right + 14.0 + (right_lane as f32) * 10.0)
                                .min(canvas_w - 8.0);
                            right_lane += 1;
                            let start_pt = (src.x + src.w, src_cy);
                            let pts = vec![
                                start_pt,
                                (gx, start_pt.1),
                                (gx, drop_y),
                                (dst_cx, drop_y),
                                (dst_cx, dst.y),
                            ];
                            let lp = (gx, (start_pt.1 + drop_y) * 0.5);
                            (pts, lp)
                        }
                    } else if spans_multi && src_drop_clear {
                        let pts = if (src_cx - dst_cx).abs() <= 2.0 {
                            vec![(src_cx, src.y + src.h), (dst_cx, dst.y)]
                        } else {
                            vec![
                                (src_cx, src.y + src.h),
                                (src_cx, drop_y),
                                (dst_cx, drop_y),
                                (dst_cx, dst.y),
                            ]
                        };
                        let lp = (src_cx, (src.y + src.h + drop_y) * 0.5);
                        (pts, lp)
                    } else if src.node.shape == NodeShape::Diamond
                        && dst_cx <= src.x - 10.0
                        && !collides_horizontal(dst_cx, src.x, src_cy, &e.from, &e.to)
                    {
                        let start_pt = (src.x, src_cy);
                        let pts = vec![start_pt, (dst_cx, src_cy), (dst_cx, dst.y)];
                        let horiz_span = (start_pt.0 - dst_cx).abs();
                        let lp = if horiz_span >= 46.0 {
                            ((start_pt.0 + dst_cx) * 0.5, src_cy)
                        } else {
                            (dst_cx, (src_cy + dst.y) * 0.5)
                        };
                        (pts, lp)
                    } else if src.node.shape == NodeShape::Diamond
                        && dst_cx >= src.x + src.w + 10.0
                        && !collides_horizontal(src.x + src.w, dst_cx, src_cy, &e.from, &e.to)
                    {
                        let start_pt = (src.x + src.w, src_cy);
                        let pts = vec![start_pt, (dst_cx, src_cy), (dst_cx, dst.y)];
                        let horiz_span = (dst_cx - start_pt.0).abs();
                        let lp = if horiz_span >= 46.0 {
                            ((start_pt.0 + dst_cx) * 0.5, src_cy)
                        } else {
                            (dst_cx, (src_cy + dst.y) * 0.5)
                        };
                        (pts, lp)
                    } else if (dst_cx - src_cx).abs() <= 2.0 {
                        let pts = vec![(src_cx, src.y + src.h), (dst_cx, dst.y)];
                        let lp = (src_cx, (src.y + src.h + dst.y) * 0.5);
                        (pts, lp)
                    } else {
                        let gap_h = (dst.y - (src.y + src.h)).max(16.0);
                        let mid_y = if src.node.shape == NodeShape::Diamond {
                            src.y + src.h + gap_h * 0.34
                        } else {
                            src.y + src.h + gap_h * 0.5
                        };
                        let pts = vec![
                            (src_cx, src.y + src.h),
                            (src_cx, mid_y),
                            (dst_cx, mid_y),
                            (dst_cx, dst.y),
                        ];
                        let lp = if src.node.shape == NodeShape::Diamond {
                            (dst_cx, (mid_y + dst.y) * 0.5)
                        } else {
                            ((src_cx + dst_cx) * 0.5, mid_y)
                        };
                        (pts, lp)
                    }
                }
                FlowDir::LeftRight => {
                    let mid_x = (src.x + src.w + dst.x) * 0.5;
                    let pts = vec![
                        (src.x + src.w, src_cy),
                        (mid_x, src_cy),
                        (mid_x, dst_cy),
                        (dst.x, dst_cy),
                    ];
                    let lp = (mid_x, (src_cy + dst_cy) * 0.5);
                    (pts, lp)
                }
            };

            routed_edges.push(RoutedEdge {
                pts,
                dashed: e.dashed,
                color: edge_color,
                is_err: dst_is_err,
            });
            if let Some(ref lbl) = e.label {
                edge_labels.push((label_pos.0, label_pos.1, lbl.clone(), dst_is_err));
            }
        }
    }

    // Responsive auto-fit scale for narrow split panes so left/right edges are NEVER clipped!
    let s = max_width
        .filter(|&mw| mw > 120.0 && canvas_w > mw)
        .map(|mw| (mw / canvas_w).clamp(0.68, 1.0))
        .unwrap_or(1.0);
    let scaled_w = canvas_w * s;
    let scaled_h = canvas_h * s;
    let node_font_sz = (11.5 * s).clamp(9.5, 11.5);
    let lbl_font_sz = (10.0 * s).clamp(8.5, 10.0);

    // Collect diamonds for crisp vector polygon drawing
    let diamonds: Vec<(f32, f32, f32, f32)> = layout_nodes
        .iter()
        .filter(|ln| ln.node.shape == NodeShape::Diamond)
        .map(|ln| (ln.x * s, ln.y * s, ln.w * s, ln.h * s))
        .collect();
    let scaled_edges: Vec<RoutedEdge> = routed_edges
        .into_iter()
        .map(|mut e| {
            for p in &mut e.pts {
                p.0 *= s;
                p.1 *= s;
            }
            e
        })
        .collect();

    #[derive(Clone)]
    struct PulseEdge {
        pts: Vec<(f32, f32)>,
        seg_lens: Vec<f32>,
        total_len: f32,
        color: Hsla,
        phase: f32,
    }
    let pulse_edges_opt = if animated && !crate::motion::is_reduce_motion() {
        let mut pe = Vec::with_capacity(scaled_edges.len());
        let h_denom = scaled_h.max(1.0);
        for edge in &scaled_edges {
            if edge.pts.len() < 2 {
                continue;
            }
            let mut seg_lens = Vec::with_capacity(edge.pts.len() - 1);
            let mut total_len = 0.0_f32;
            for w in edge.pts.windows(2) {
                let l = ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).max(0.001);
                seg_lens.push(l);
                total_len += l;
            }
            if total_len < 12.0 {
                continue;
            }
            let src_y = edge.pts[0].1;
            let phase = (1.0 - (src_y / h_denom) * 0.55).rem_euclid(1.0);
            let pulse_color = if edge.is_err {
                theme.status_err
            } else {
                theme.accent
            };
            pe.push(PulseEdge {
                pts: edge.pts.clone(),
                seg_lens,
                total_len,
                color: pulse_color,
                phase,
            });
        }
        Some(Arc::new(pe))
    } else {
        None
    };

    let diamond_fill = if theme.is_dark {
        theme.bg_elevated
    } else {
        let mut c = theme.accent_soft;
        c.a = 0.24;
        c
    };
    let diamond_stroke = if theme.is_dark {
        theme.border_subtle
    } else {
        let mut c = theme.accent;
        c.a = 0.56;
        c
    };

    let vector_canvas = gpui::canvas(
        |bounds, _, _| bounds,
        move |_bounds, origin_bounds, window, _| {
            let ox: f32 = origin_bounds.origin.x.into();
            let oy: f32 = origin_bounds.origin.y.into();

            // 1. Draw orthogonal rounded-corner edges + arrowheads
            for edge in &scaled_edges {
                if edge.pts.len() < 2 {
                    continue;
                }
                let mut pb = if edge.dashed {
                    PathBuilder::stroke(px(1.4)).dash_array(&[px(4.0), px(3.0)])
                } else {
                    PathBuilder::stroke(px(1.5))
                };
                let p0 = edge.pts[0];
                pb.move_to(point(px(ox + p0.0), px(oy + p0.1)));
                let r_max = 9.0_f32;
                for idx in 1..edge.pts.len() - 1 {
                    let prev = edge.pts[idx - 1];
                    let curr = edge.pts[idx];
                    let next = edge.pts[idx + 1];
                    let v1x = prev.0 - curr.0;
                    let v1y = prev.1 - curr.1;
                    let v2x = next.0 - curr.0;
                    let v2y = next.1 - curr.1;
                    let l1 = (v1x * v1x + v1y * v1y).sqrt();
                    let l2 = (v2x * v2x + v2y * v2y).sqrt();
                    let r = r_max.min(l1 * 0.45).min(l2 * 0.45);
                    if r > 1.0 && l1 > 0.1 && l2 > 0.1 {
                        let a = (curr.0 + v1x / l1 * r, curr.1 + v1y / l1 * r);
                        let b = (curr.0 + v2x / l2 * r, curr.1 + v2y / l2 * r);
                        pb.line_to(point(px(ox + a.0), px(oy + a.1)));
                        pb.curve_to(
                            point(px(ox + b.0), px(oy + b.1)),
                            point(px(ox + curr.0), px(oy + curr.1)),
                        );
                    } else {
                        pb.line_to(point(px(ox + curr.0), px(oy + curr.1)));
                    }
                }
                let last = *edge.pts.last().unwrap();
                let prev = edge.pts[edge.pts.len() - 2];
                pb.line_to(point(px(ox + last.0), px(oy + last.1)));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, edge.color);
                }

                // Crisp filled arrowhead aligned with final segment
                let vx = last.0 - prev.0;
                let vy = last.1 - prev.1;
                let len = (vx * vx + vy * vy).sqrt().max(1.0);
                let dx = vx / len;
                let dy = vy / len;
                let arrow_len = 7.5_f32;
                let arrow_w = 4.2_f32;
                let tip = point(px(ox + last.0), px(oy + last.1));
                let bx = ox + last.0 - dx * arrow_len;
                let by = oy + last.1 - dy * arrow_len;
                let mut head = PathBuilder::fill();
                head.move_to(tip);
                head.line_to(point(px(bx - dy * arrow_w), px(by + dx * arrow_w)));
                head.line_to(point(px(bx + dy * arrow_w), px(by - dx * arrow_w)));
                head.close();
                if let Ok(path) = head.build() {
                    window.paint_path(path, edge.color);
                }
            }

            // 2. Draw diamond decision nodes above edges
            for &(x, y, w, h) in &diamonds {
                let top = point(px(ox + x + w * 0.5), px(oy + y));
                let right = point(px(ox + x + w), px(oy + y + h * 0.5));
                let bottom = point(px(ox + x + w * 0.5), px(oy + y + h));
                let left = point(px(ox + x), px(oy + y + h * 0.5));

                let mut fill_pb = PathBuilder::fill();
                fill_pb.move_to(top);
                fill_pb.line_to(right);
                fill_pb.line_to(bottom);
                fill_pb.line_to(left);
                fill_pb.close();
                if let Ok(path) = fill_pb.build() {
                    window.paint_path(path, diamond_fill);
                }

                let mut stroke_pb = PathBuilder::stroke(px(1.5));
                stroke_pb.move_to(top);
                stroke_pb.line_to(right);
                stroke_pb.line_to(bottom);
                stroke_pb.line_to(left);
                stroke_pb.close();
                if let Ok(path) = stroke_pb.build() {
                    window.paint_path(path, diamond_stroke);
                }
            }
        },
    );

    let mut stage = div()
        .relative()
        .w(px(scaled_w))
        .h(px(scaled_h))
        .mx_auto()
        .flex_shrink_0()
        .child(div().absolute().inset_0().child(vector_canvas.size_full()));

    // Reading-mode flowing direction pulses along edges.
    // Uses a single monotonic wall-clock epoch + direct `window.request_animation_frame()`
    // instead of a max_fps-throttled `AnimationElement` timer so trackpad scrolling never
    // reschedules/stalls the flow pulse.
    if let Some(pulse_edges) = pulse_edges_opt {
        static MERMAID_FLOW_EPOCH: OnceLock<Instant> = OnceLock::new();
        let epoch = *MERMAID_FLOW_EPOCH.get_or_init(Instant::now);
        let pulse_scale = s;
        let speed = flow_speed.clamp(0.3, 3.0);
        let dur_ms = (2600.0 / speed).round().clamp(600.0, 9000.0) as f64;
        stage = stage.child(
            div().absolute().inset_0().child(
                gpui::canvas(
                    |bounds, _, _| bounds,
                    move |_bounds, origin_bounds, window, cx| {
                        let mask = window.content_mask().bounds;
                        let ox: f32 = origin_bounds.origin.x.into();
                        let oy: f32 = origin_bounds.origin.y.into();
                        let mask_l: f32 = mask.origin.x.into();
                        let mask_t: f32 = mask.origin.y.into();
                        let mask_r: f32 = mask_l + f32::from(mask.size.width);
                        let mask_b: f32 = mask_t + f32::from(mask.size.height);
                        if ox + scaled_w < mask_l
                            || ox > mask_r
                            || oy + scaled_h < mask_t
                            || oy > mask_b
                        {
                            return;
                        }
                        if !cx.reduce_motion() && !crate::motion::is_reduce_motion() {
                            window.request_animation_frame();
                        }
                        let elapsed_ms = epoch.elapsed().as_secs_f64() * 1000.0;
                        let t = ((elapsed_ms / dur_ms).fract()) as f32;
                        let trail_len = 24.0 * pulse_scale;

                        let sample_at =
                            |pts: &[(f32, f32)], seg_lens: &[f32], mut dist: f32| -> (f32, f32) {
                                for (i, &sl) in seg_lens.iter().enumerate() {
                                    if dist <= sl || i + 1 == seg_lens.len() {
                                        let f = (dist / sl).clamp(0.0, 1.0);
                                        let a = pts[i];
                                        let b = pts[i + 1];
                                        return (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                                    }
                                    dist -= sl;
                                }
                                *pts.last().unwrap_or(&(0.0, 0.0))
                            };

                        for edge in pulse_edges.iter() {
                            let count = if edge.total_len > 150.0 * pulse_scale {
                                2
                            } else {
                                1
                            };
                            for k in 0..count {
                                let p = (t + edge.phase + (k as f32) * 0.5).rem_euclid(1.0);
                                let fade = if p < 0.12 {
                                    p / 0.12
                                } else if p > 0.86 {
                                    (1.0 - p) / 0.14
                                } else {
                                    1.0
                                };
                                if fade <= 0.02 {
                                    continue;
                                }
                                let head_d = p * edge.total_len;
                                let tail_d = (head_d - trail_len).max(0.0);
                                if head_d - tail_d > 2.0 {
                                    let mut pb = PathBuilder::stroke(px(2.4 * pulse_scale));
                                    let steps = 6usize;
                                    for si in 0..=steps {
                                        let d =
                                            tail_d + (head_d - tail_d) * (si as f32 / steps as f32);
                                        let pt = sample_at(&edge.pts, &edge.seg_lens, d);
                                        let gp = point(px(ox + pt.0), px(oy + pt.1));
                                        if si == 0 {
                                            pb.move_to(gp);
                                        } else {
                                            pb.line_to(gp);
                                        }
                                    }
                                    if let Ok(path) = pb.build() {
                                        let mut c = edge.color;
                                        c.a = 0.58 * fade;
                                        window.paint_path(path, c);
                                    }
                                }
                                // Crisp luminous droplet at pulse head
                                let (hx, hy) = sample_at(&edge.pts, &edge.seg_lens, head_d);
                                let r = (3.0 * pulse_scale).max(2.2);
                                let mut dot = PathBuilder::fill();
                                dot.move_to(point(px(ox + hx), px(oy + hy - r)));
                                dot.line_to(point(px(ox + hx + r), px(oy + hy)));
                                dot.line_to(point(px(ox + hx), px(oy + hy + r)));
                                dot.line_to(point(px(ox + hx - r), px(oy + hy)));
                                dot.close();
                                if let Ok(path) = dot.build() {
                                    let mut c = edge.color;
                                    c.a = 0.92 * fade;
                                    window.paint_path(path, c);
                                }
                            }
                        }
                    },
                )
                .size_full(),
            ),
        );
    }

    // Render native GPUI node cards with adaptive multi-line wrapping & semantic styling
    let node_line_h = (15.5 * s).clamp(12.5, 16.0);
    for ln in layout_nodes {
        let is_err = is_error_node_label(&ln.node.label);
        let mut err_bg = theme.status_err;
        err_bg.a = if theme.is_dark { 0.16 } else { 0.10 };
        let mut err_border = theme.status_err;
        err_border.a = 0.65;
        let nx = ln.x * s;
        let ny = ln.y * s;
        let nw = ln.w * s;
        let nh = ln.h * s;
        let label_stack = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(1.0 * s))
            .children(ln.lines.into_iter().map(|line_str| {
                div()
                    .line_height(px(node_line_h))
                    .whitespace_nowrap()
                    .child(line_str)
            }));

        let stadium_bg = if theme.is_dark {
            theme.bg_elevated
        } else {
            let mut c = theme.accent_soft;
            c.a = 0.36;
            c
        };
        let stadium_border = if theme.is_dark {
            let mut c = theme.text_muted;
            c.a = 0.55;
            c
        } else {
            let mut c = theme.accent;
            c.a = 0.62;
            c
        };

        let node_el = match ln.node.shape {
            NodeShape::Diamond => div()
                .absolute()
                .left(px(nx))
                .top(px(ny))
                .w(px(nw))
                .h(px(nh))
                .px(px(16.0 * s))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(node_font_sz))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(label_stack),
            NodeShape::Stadium | NodeShape::Circle => div()
                .absolute()
                .left(px(nx))
                .top(px(ny))
                .w(px(nw))
                .h(px(nh))
                .px(px(12.0 * s))
                .rounded_full()
                .bg(if is_err { err_bg } else { stadium_bg })
                .border_1()
                .border_color(if is_err { err_border } else { stadium_border })
                .shadow(shadow_sm(theme))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(node_font_sz))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if is_err {
                    theme.status_err
                } else {
                    theme.text_primary
                })
                .child(label_stack),
            NodeShape::Rounded => div()
                .absolute()
                .left(px(nx))
                .top(px(ny))
                .w(px(nw))
                .h(px(nh))
                .px(px(10.0 * s))
                .rounded(px(10.0 * s))
                .bg(if is_err { err_bg } else { theme.bg_surface })
                .border_1()
                .border_color(if is_err {
                    err_border
                } else {
                    theme.border_subtle
                })
                .shadow(shadow_sm(theme))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(node_font_sz))
                .text_color(if is_err {
                    theme.status_err
                } else {
                    theme.text_primary
                })
                .child(label_stack),
            NodeShape::Rect => div()
                .absolute()
                .left(px(nx))
                .top(px(ny))
                .w(px(nw))
                .h(px(nh))
                .px(px(10.0 * s))
                .rounded(px(8.0 * s))
                .bg(if is_err { err_bg } else { theme.bg_surface })
                .border_1()
                .border_color(if is_err {
                    err_border
                } else {
                    theme.border_subtle
                })
                .shadow(shadow_sm(theme))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(node_font_sz))
                .text_color(if is_err {
                    theme.status_err
                } else {
                    theme.text_primary
                })
                .child(label_stack),
        };
        stage = stage.child(node_el);
    }

    // Render semantic branch label pills
    for (mx, my, lbl, neg) in edge_labels {
        let lw = (estimate_label_px(&lbl, lbl_font_sz) + 12.0 * s).max(22.0 * s);
        let lh = (20.0 * s).max(16.0);
        let mut neg_bg = theme.status_err;
        neg_bg.a = if theme.is_dark { 0.20 } else { 0.10 };
        let mut neg_bd = theme.status_err;
        neg_bd.a = 0.45;
        stage = stage.child(
            div()
                .absolute()
                .left(px((mx * s - lw * 0.5).max(2.0)))
                .top(px((my * s - lh * 0.5).max(2.0)))
                .h(px(lh))
                .px(px(6.0 * s))
                .rounded_full()
                .bg(if neg { neg_bg } else { theme.bg_elevated })
                .border_1()
                .border_color(if neg { neg_bd } else { theme.border_subtle })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(lbl_font_sz))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if neg {
                    theme.status_err
                } else {
                    theme.text_secondary
                })
                .whitespace_nowrap()
                .child(lbl),
        );
    }

    let mut hasher = DefaultHasher::new();
    graph.nodes.len().hash(&mut hasher);
    graph.edges.len().hash(&mut hasher);
    for nd in graph.nodes.iter().take(6) {
        nd.id.hash(&mut hasher);
        nd.label.hash(&mut hasher);
    }
    let diagram_hash = hasher.finish();

    div()
        .id(ElementId::Name(
            format!("mermaid-flow-scroll-{diagram_hash:x}").into(),
        ))
        .w_full()
        .min_w_0()
        .py(px(10.0))
        .px(px(6.0))
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .child(stage)
        .into_any_element()
}

fn render_sequence(seq: &SequenceDiagram, theme: &AppTheme, _max_width: Option<f32>) -> AnyElement {
    let p_count = seq.participants.len().max(1);
    let col_w = 136.0_f32;
    let pad_x = 24.0_f32;
    let header_h = 32.0_f32;
    let row_h = 38.0_f32;
    let canvas_w = pad_x * 2.0 + (p_count as f32) * col_w;
    let canvas_h = 16.0 + header_h + 18.0 + (seq.messages.len().max(1) as f32) * row_h + 18.0;

    let col_x = |idx: usize| pad_x + (idx as f32) * col_w + col_w * 0.5;
    let p_idx: HashMap<&str, usize> = seq
        .participants
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (id.as_str(), i))
        .collect();

    let mut arrows: Vec<(f32, f32, f32, bool)> = Vec::new();
    let mut msg_labels: Vec<(f32, f32, String)> = Vec::new();
    for (mi, m) in seq.messages.iter().enumerate() {
        if let (Some(&fi), Some(&ti)) = (p_idx.get(m.from.as_str()), p_idx.get(m.to.as_str())) {
            let y = 16.0 + header_h + 26.0 + (mi as f32) * row_h;
            let x1 = col_x(fi);
            let x2 = col_x(ti);
            arrows.push((x1, x2, y, m.dashed));
            if !m.label.is_empty() {
                msg_labels.push(((x1 + x2) * 0.5, y - 16.0, m.label.clone()));
            }
        }
    }

    let lifeline_xs: Vec<f32> = (0..p_count).map(col_x).collect();
    let lifeline_top = 16.0 + header_h;
    let lifeline_bot = canvas_h - 14.0;
    let line_col = theme.border_subtle;
    let arrow_col = theme.accent;

    let vector_canvas = gpui::canvas(
        |bounds, _, _| bounds,
        move |_bounds, origin_bounds, window, _| {
            let ox = origin_bounds.origin.x;
            let oy = origin_bounds.origin.y;
            // Vertical lifelines
            for &lx in &lifeline_xs {
                let mut pb = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(4.0)]);
                pb.move_to(point(ox + px(lx), oy + px(lifeline_top)));
                pb.line_to(point(ox + px(lx), oy + px(lifeline_bot)));
                if let Ok(p) = pb.build() {
                    window.paint_path(p, line_col);
                }
            }
            // Horizontal message arrows
            for &(x1, x2, y, dashed) in &arrows {
                let mut pb = if dashed {
                    PathBuilder::stroke(px(1.4)).dash_array(&[px(4.0), px(3.0)])
                } else {
                    PathBuilder::stroke(px(1.5))
                };
                pb.move_to(point(ox + px(x1), oy + px(y)));
                pb.line_to(point(ox + px(x2), oy + px(y)));
                if let Ok(p) = pb.build() {
                    window.paint_path(p, arrow_col);
                }
                let dir = if x2 >= x1 { 1.0_f32 } else { -1.0_f32 };
                let tip = point(ox + px(x2), oy + px(y));
                let mut head = PathBuilder::fill();
                head.move_to(tip);
                head.line_to(point(ox + px(x2 - dir * 7.0), oy + px(y - 4.0)));
                head.line_to(point(ox + px(x2 - dir * 7.0), oy + px(y + 4.0)));
                head.close();
                if let Ok(p) = head.build() {
                    window.paint_path(p, arrow_col);
                }
            }
        },
    );

    let mut stage = div()
        .relative()
        .w(px(canvas_w))
        .h(px(canvas_h))
        .flex_shrink_0()
        .child(div().absolute().inset_0().child(vector_canvas));

    for (i, (_, label)) in seq.participants.iter().enumerate() {
        let bw = 112.0_f32;
        stage = stage.child(
            div()
                .absolute()
                .left(px(col_x(i) - bw * 0.5))
                .top(px(16.0))
                .w(px(bw))
                .h(px(header_h))
                .rounded(px(6.0))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.accent)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .truncate()
                .child(label.clone()),
        );
    }

    for (mx, my, lbl) in msg_labels {
        let lw = (estimate_label_px(&lbl, 10.5) + 12.0).max(28.0);
        stage = stage.child(
            div()
                .absolute()
                .left(px((mx - lw * 0.5).max(2.0)))
                .top(px(my))
                .px(px(5.0))
                .rounded(px(4.0))
                .bg(theme.bg_subtle)
                .font_family(FONT_MONO)
                .text_size(px(10.0))
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .child(lbl),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .py(px(8.0))
        .px(px(8.0))
        .flex()
        .justify_center()
        .overflow_hidden()
        .child(stage)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_if_else_flowchart_with_chinese_labels() {
        let src = r#"
flowchart TD
    A([收到请求]) --> B{code 是否为空?}
    B -->|是| C[按手机号查询用户]
    B -->|否| D[按 code 换取用户信息]
    C --> E([返回结果])
    D --> E
"#;
        let parsed = parse_mermaid(src).expect("should parse mermaid flowchart");
        let MermaidDiagram::Flowchart(g) = parsed else {
            panic!("expected flowchart");
        };
        assert_eq!(g.dir, FlowDir::TopDown);
        assert_eq!(g.nodes.len(), 5);
        assert_eq!(g.nodes[1].shape, NodeShape::Diamond);
        assert_eq!(g.nodes[1].label, "code 是否为空?");
        assert_eq!(g.edges.len(), 5);
        assert_eq!(g.edges[1].label.as_deref(), Some("是"));
        assert_eq!(g.edges[2].label.as_deref(), Some("否"));
    }

    #[test]
    fn parses_sequence_diagram() {
        let src = r#"
sequenceDiagram
    participant C as 客户端
    participant S as 认证中心
    C->>S: GET /getuserinfo
    S-->>C: 200 OK (UserId)
"#;
        let parsed = parse_mermaid(src).expect("should parse sequence diagram");
        let MermaidDiagram::Sequence(s) = parsed else {
            panic!("expected sequence diagram");
        };
        assert_eq!(s.participants.len(), 2);
        assert_eq!(s.participants[0].1, "客户端");
        assert_eq!(s.messages.len(), 2);
        assert!(s.messages[1].dashed);
    }

    #[test]
    fn wraps_long_mermaid_labels_cleanly() {
        let short = wrap_mermaid_label("返回结果", 180.0, 11.8);
        assert_eq!(short, vec!["返回结果"]);

        let long = wrap_mermaid_label(
            "组装 ObtLoginParam / loginType=3 进入 mobileUtil",
            190.0,
            11.8,
        );
        assert!(long.len() >= 2, "expected multi-line wrap, got {:?}", long);
        for line in &long {
            assert!(
                estimate_label_px(line, 11.8) <= 205.0,
                "wrapped line too wide: {line}"
            );
        }

        let explicit = wrap_mermaid_label("第一行<br/>第二行", 300.0, 11.8);
        assert_eq!(explicit, vec!["第一行", "第二行"]);
    }
}
