//! Nested canvas markers (table of contents) tree, search, and hierarchy operations.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const MARKER_COLORS: &[(&str, &str)] = &[
    ("#484f86", "Indygo"),
    ("#285d8f", "Kobalt"),
    ("#356e4d", "Las"),
    ("#754c91", "Śliwka"),
    ("#366879", "Morski"),
    ("#6c655f", "Grafit"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub order: usize,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_marker_x")]
    pub x: f64,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub done: bool,
}

fn default_marker_x() -> f64 {
    24.0
}

#[derive(Clone, Debug)]
pub struct MarkerNode {
    pub marker: Marker,
    pub depth: usize,
    pub breadcrumb: String,
    pub effective_color: String,
    pub children: Vec<MarkerNode>,
    pub stats_total: usize,
    pub stats_done: usize,
}

#[derive(Clone, Debug)]
pub struct VisibleMarkerRow {
    pub node: MarkerNode,
    pub matched: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MarkerTree {
    pub roots: Vec<MarkerNode>,
    pub by_id: HashMap<String, MarkerNode>,
    pub ordered_flat: Vec<MarkerNode>,
}

/// Diacritic-insensitive folding (matching `core/src/queries.rs`, including `ł -> l`).
pub fn fold_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        for lc in ch.to_lowercase() {
            match lc {
                'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ă' => out.push('a'),
                'ć' | 'ç' | 'č' | 'ĉ' => out.push('c'),
                'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => out.push('e'),
                'í' | 'ì' | 'î' | 'ï' => out.push('i'),
                'ł' => out.push('l'),
                'ń' | 'ñ' | 'ň' => out.push('n'),
                'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => out.push('o'),
                'ś' | 'š' | 'ş' => out.push('s'),
                'ß' => out.push_str("ss"),
                'ú' | 'ù' | 'û' | 'ü' | 'ů' => out.push('u'),
                'ý' | 'ÿ' => out.push('y'),
                'ź' | 'ż' | 'ž' => out.push('z'),
                other => out.push(other),
            }
        }
    }
    out
}

fn is_valid_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_hex_rgb(hex: &str) -> u32 {
    u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x484f86)
}

fn marker_display_color(hex: &str) -> &str {
    if hex.eq_ignore_ascii_case("#b44635") {
        MARKER_COLORS[0].0
    } else if hex.eq_ignore_ascii_case("#c48a28") {
        "#366879"
    } else {
        hex
    }
}

pub fn normalize_markers(raw: &[Marker]) -> Vec<Marker> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for (i, m) in raw.iter().enumerate() {
        let id = m.id.trim();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        let title: String = m.title.chars().take(200).collect();
        let parent_id = m
            .parent_id
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty() && *p != id)
            .map(str::to_owned);
        let y = if m.y.is_finite() { m.y.max(0.0) } else { 0.0 };
        let x = if m.x.is_finite() { m.x } else { 24.0 };
        let color = m
            .color
            .as_deref()
            .filter(|c| is_valid_hex_color(c))
            .map(str::to_owned);
        out.push(Marker {
            id: id.to_owned(),
            title: if title.trim().is_empty() {
                "Bez nazwy".into()
            } else {
                title
            },
            parent_id,
            order: if m.order == usize::MAX { i } else { m.order },
            y,
            x,
            color,
            done: m.done,
        });
    }

    let valid_ids: HashSet<String> = out.iter().map(|m| m.id.clone()).collect();
    let parent_lookup: HashMap<String, Option<String>> = out
        .iter()
        .map(|m| (m.id.clone(), m.parent_id.clone()))
        .collect();

    for m in &mut out {
        if let Some(pid) = &m.parent_id {
            if !valid_ids.contains(pid) {
                m.parent_id = None;
                continue;
            }
            let mut visited = HashSet::from([m.id.clone()]);
            let mut cur = Some(pid.clone());
            while let Some(c) = cur {
                if !visited.insert(c.clone()) {
                    m.parent_id = None;
                    break;
                }
                cur = parent_lookup.get(&c).and_then(|p| p.clone());
            }
        }
    }
    out
}

pub fn build_marker_tree(markers: &[Marker]) -> MarkerTree {
    let list = normalize_markers(markers);
    let mut children_map: HashMap<Option<String>, Vec<Marker>> = HashMap::new();
    children_map.insert(None, Vec::new());
    for m in &list {
        children_map.entry(Some(m.id.clone())).or_default();
    }
    for m in list {
        let pid = m
            .parent_id
            .as_ref()
            .filter(|p| children_map.contains_key(&Some((*p).clone())))
            .cloned();
        children_map.entry(pid).or_default().push(m);
    }
    for arr in children_map.values_mut() {
        arr.sort_by(|a, b| {
            a.order
                .cmp(&b.order)
                .then_with(|| a.y.total_cmp(&b.y))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    fn visit(
        marker: Marker,
        depth: usize,
        ancestors: &[String],
        inherited_color: Option<&str>,
        children_map: &HashMap<Option<String>, Vec<Marker>>,
        by_id: &mut HashMap<String, MarkerNode>,
        ordered_flat: &mut Vec<MarkerNode>,
    ) -> MarkerNode {
        let mut parts = ancestors.to_vec();
        parts.push(marker.title.clone());
        let effective_color = marker
            .color
            .as_deref()
            .map(marker_display_color)
            .or(inherited_color)
            .unwrap_or(MARKER_COLORS[0].0)
            .to_owned();
        let breadcrumb = parts.join(" › ");

        let kids = children_map
            .get(&Some(marker.id.clone()))
            .cloned()
            .unwrap_or_default();
        let mut children = Vec::with_capacity(kids.len());
        let mut stats_total = 0usize;
        let mut stats_done = 0usize;
        for child in kids {
            let child_node = visit(
                child,
                depth + 1,
                &parts,
                Some(&effective_color),
                children_map,
                by_id,
                ordered_flat,
            );
            stats_total += 1 + child_node.stats_total;
            stats_done += usize::from(child_node.marker.done) + child_node.stats_done;
            children.push(child_node);
        }

        let node = MarkerNode {
            marker,
            depth,
            breadcrumb,
            effective_color,
            children,
            stats_total,
            stats_done,
        };
        by_id.insert(node.marker.id.clone(), node.clone());
        // Insert in pre-order position after pushing? Wait: ordered_flat should be pre-order!
        // Since we visited children first, rebuild ordered_flat via pre-order traversal after tree construction.
        let _ = ordered_flat;
        node
    }

    fn collect_preorder(node: &MarkerNode, out: &mut Vec<MarkerNode>) {
        out.push(node.clone());
        for child in &node.children {
            collect_preorder(child, out);
        }
    }

    let mut by_id = HashMap::new();
    let mut ordered_flat = Vec::new();
    let root_markers = children_map.get(&None).cloned().unwrap_or_default();
    let roots: Vec<MarkerNode> = root_markers
        .into_iter()
        .map(|m| {
            visit(
                m,
                0,
                &[],
                None,
                &children_map,
                &mut by_id,
                &mut ordered_flat,
            )
        })
        .collect();

    for r in &roots {
        collect_preorder(r, &mut ordered_flat);
    }

    MarkerTree {
        roots,
        by_id,
        ordered_flat,
    }
}

pub fn matches_marker_query(node: &MarkerNode, raw_query: &str) -> bool {
    let q = fold_text(raw_query).trim().to_owned();
    if q.is_empty() {
        return true;
    }
    let hay_title = fold_text(&node.marker.title);
    let hay_crumb = fold_text(&node.breadcrumb);
    if hay_title.contains(&q) || hay_crumb.contains(&q) {
        return true;
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.len() > 1 && tokens.iter().all(|t| hay_crumb.contains(t)) {
        return true;
    }
    let mut q_chars = q.chars().peekable();
    for ch in hay_title.chars() {
        if q_chars.peek() == Some(&ch) {
            q_chars.next();
            if q_chars.peek().is_none() {
                return true;
            }
        }
    }
    q_chars.peek().is_none()
}

pub fn flatten_visible_tree(
    tree: &MarkerTree,
    collapsed_ids: &HashSet<String>,
    query: &str,
) -> Vec<VisibleMarkerRow> {
    let trimmed = query.trim();
    let mut rows = Vec::new();
    if trimmed.is_empty() {
        fn walk(
            nodes: &[MarkerNode],
            collapsed: &HashSet<String>,
            out: &mut Vec<VisibleMarkerRow>,
        ) {
            for n in nodes {
                out.push(VisibleMarkerRow {
                    node: n.clone(),
                    matched: true,
                });
                if !n.children.is_empty() && !collapsed.contains(&n.marker.id) {
                    walk(&n.children, collapsed, out);
                }
            }
        }
        walk(&tree.roots, collapsed_ids, &mut rows);
        return rows;
    }

    fn walk_filtered(nodes: &[MarkerNode], query: &str, out: &mut Vec<VisibleMarkerRow>) -> bool {
        let mut any = false;
        for n in nodes {
            let self_match = matches_marker_query(n, query);
            let start_len = out.len();
            out.push(VisibleMarkerRow {
                node: n.clone(),
                matched: self_match,
            });
            let child_match = walk_filtered(&n.children, query, out);
            if !self_match && !child_match {
                out.truncate(start_len);
            } else {
                any = true;
            }
        }
        any
    }
    walk_filtered(&tree.roots, trimmed, &mut rows);
    rows
}

pub fn ancestor_ids(markers: &[Marker], target_id: &str) -> HashSet<String> {
    let by_id: HashMap<&str, Option<&str>> = markers
        .iter()
        .map(|m| (m.id.as_str(), m.parent_id.as_deref()))
        .collect();
    let mut ids = HashSet::new();
    let mut cur = by_id.get(target_id).copied().flatten();
    while let Some(pid) = cur {
        if !ids.insert(pid.to_owned()) {
            break;
        }
        cur = by_id.get(pid).copied().flatten();
    }
    ids
}

fn reindex_siblings(markers: &mut [Marker], parent_id: Option<&str>) {
    let mut sibs: Vec<(usize, usize, f64)> = markers
        .iter()
        .enumerate()
        .filter(|(_, m)| m.parent_id.as_deref() == parent_id)
        .map(|(i, m)| (i, m.order, m.y))
        .collect();
    sibs.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));
    for (order, (idx, _, _)) in sibs.into_iter().enumerate() {
        markers[idx].order = order;
    }
}

pub fn create_marker(
    markers: &[Marker],
    title: &str,
    parent_id: Option<&str>,
    y: f64,
    x: f64,
    color: Option<&str>,
) -> (Marker, Vec<Marker>) {
    let normalized_parent = parent_id
        .filter(|pid| markers.iter().any(|m| m.id == *pid))
        .map(str::to_owned);
    let next_order = markers
        .iter()
        .filter(|m| m.parent_id == normalized_parent)
        .map(|m| m.order + 1)
        .max()
        .unwrap_or(0);
    let clean_title = title.trim();
    let marker = Marker {
        id: Uuid::new_v4().simple().to_string(),
        title: if clean_title.is_empty() {
            "Nowy znacznik".into()
        } else {
            clean_title.to_owned()
        },
        parent_id: normalized_parent,
        order: next_order,
        y: if y.is_finite() {
            y.max(0.0).round()
        } else {
            0.0
        },
        x: if x.is_finite() { x.round() } else { 24.0 },
        color: color.map(str::to_owned),
        done: false,
    };
    let mut next = markers.to_vec();
    next.push(marker.clone());
    (marker, next)
}

pub fn update_marker(markers: &[Marker], id: &str, patch: impl FnOnce(&mut Marker)) -> Vec<Marker> {
    let mut next = markers.to_vec();
    if let Some(m) = next.iter_mut().find(|m| m.id == id) {
        patch(m);
    }
    next
}

pub fn delete_marker(markers: &[Marker], id: &str, promote_children: bool) -> Vec<Marker> {
    let Some(target) = markers.iter().find(|m| m.id == id).cloned() else {
        return markers.to_vec();
    };
    if promote_children {
        let mut next: Vec<Marker> = markers
            .iter()
            .filter(|m| m.id != id)
            .cloned()
            .map(|mut m| {
                if m.parent_id.as_deref() == Some(id) {
                    m.parent_id = target.parent_id.clone();
                }
                m
            })
            .collect();
        reindex_siblings(&mut next, target.parent_id.as_deref());
        return next;
    }

    let mut drop = HashSet::from([id.to_owned()]);
    loop {
        let mut changed = false;
        for m in markers {
            if let Some(pid) = &m.parent_id
                && drop.contains(pid)
                && drop.insert(m.id.clone())
            {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut next: Vec<Marker> = markers
        .iter()
        .filter(|m| !drop.contains(&m.id))
        .cloned()
        .collect();
    reindex_siblings(&mut next, target.parent_id.as_deref());
    next
}

pub fn indent_marker(markers: &[Marker], id: &str) -> Vec<Marker> {
    let Some(target) = markers.iter().find(|m| m.id == id).cloned() else {
        return markers.to_vec();
    };
    let mut siblings: Vec<&Marker> = markers
        .iter()
        .filter(|m| m.parent_id == target.parent_id)
        .collect();
    siblings.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.y.total_cmp(&b.y)));
    let Some(idx) = siblings.iter().position(|m| m.id == id) else {
        return markers.to_vec();
    };
    if idx == 0 {
        return markers.to_vec();
    }
    let new_parent_id = siblings[idx - 1].id.clone();
    let next_order = markers
        .iter()
        .filter(|m| m.parent_id.as_deref() == Some(&new_parent_id))
        .map(|m| m.order + 1)
        .max()
        .unwrap_or(0);
    let mut next = markers.to_vec();
    if let Some(m) = next.iter_mut().find(|m| m.id == id) {
        m.parent_id = Some(new_parent_id.clone());
        m.order = next_order;
    }
    reindex_siblings(&mut next, target.parent_id.as_deref());
    reindex_siblings(&mut next, Some(&new_parent_id));
    next
}

pub fn outdent_marker(markers: &[Marker], id: &str) -> Vec<Marker> {
    let Some(target) = markers.iter().find(|m| m.id == id).cloned() else {
        return markers.to_vec();
    };
    let Some(old_parent_id) = target.parent_id.clone() else {
        return markers.to_vec();
    };
    let Some(parent) = markers.iter().find(|m| m.id == old_parent_id).cloned() else {
        return markers.to_vec();
    };
    let grandparent_id = parent.parent_id.clone();

    let mut gp_sibs: Vec<Marker> = markers
        .iter()
        .filter(|m| m.parent_id == grandparent_id && m.id != id)
        .cloned()
        .collect();
    gp_sibs.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.y.total_cmp(&b.y)));
    let insert_at = gp_sibs
        .iter()
        .position(|m| m.id == parent.id)
        .map_or(gp_sibs.len(), |i| i + 1);
    let mut moved = target;
    moved.parent_id = grandparent_id.clone();
    gp_sibs.insert(insert_at, moved);
    let order_map: HashMap<String, usize> = gp_sibs
        .iter()
        .enumerate()
        .map(|(i, m)| (m.id.clone(), i))
        .collect();

    let mut next = markers.to_vec();
    for m in &mut next {
        if m.id == id {
            m.parent_id = grandparent_id.clone();
        }
        if let Some(&ord) = order_map.get(&m.id) {
            m.order = ord;
        }
    }
    reindex_siblings(&mut next, Some(&old_parent_id));
    next
}

pub fn cycle_marker_color(markers: &[Marker], id: &str) -> Vec<Marker> {
    update_marker(markers, id, |m| {
        let cur = m
            .color
            .as_deref()
            .map(marker_display_color)
            .unwrap_or(MARKER_COLORS[0].0);
        let idx = MARKER_COLORS
            .iter()
            .position(|(hex, _)| hex.eq_ignore_ascii_case(cur))
            .unwrap_or(0);
        m.color = Some(MARKER_COLORS[(idx + 1) % MARKER_COLORS.len()].0.to_owned());
    })
}

pub fn find_active_marker_id(markers: &[Marker], scroll_y: f32) -> Option<String> {
    if markers.is_empty() {
        return None;
    }
    let view_top = f64::from(-scroll_y) + 90.0;
    let mut best: Option<&Marker> = None;
    for m in markers {
        if m.y <= view_top && best.is_none_or(|b| m.y >= b.y) {
            best = Some(m);
        }
    }
    if best.is_none() {
        best = markers.iter().min_by(|a, b| a.y.total_cmp(&b.y));
    }
    best.map(|m| m.id.clone())
}

/// Sorted vertical `y` boundaries used to partition formula variable scopes
/// strictly from marker to marker (empty when no markers exist).
pub fn sorted_marker_boundaries(markers: &[Marker]) -> Vec<f32> {
    let mut ys: Vec<f32> = markers
        .iter()
        .filter(|m| m.y.is_finite())
        .map(|m| (m.y as f32).max(0.0))
        .collect();
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    ys
}

/// Returns the scope section index for a scene `y` coordinate given sorted
/// `boundaries` (`0` = preamble above first marker or whole sheet when empty,
/// `k` = `[y_{k-1}, y_k)`).
pub fn marker_scope_index(boundaries: &[f32], y: f32) -> usize {
    boundaries.partition_point(|&my| my <= y + 0.5)
}

/// Returns the marker owning the vertical section containing `y`, if any.
pub fn marker_for_y(markers: &[Marker], y: f32) -> Option<&Marker> {
    let mut best: Option<&Marker> = None;
    for m in markers {
        if m.y.is_finite()
            && (m.y as f32) <= y + 0.5
            && best
                .is_none_or(|b| m.y > b.y + 0.5 || ((m.y - b.y).abs() <= 0.5 && m.order > b.order))
        {
            best = Some(m);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_tree_nesting_and_search() {
        let (m1, list) = create_marker(&[], "Dział 1: Wektory", None, 40.0, 24.0, Some("#b44635"));
        let (m2, list) = create_marker(&list, "Zadanie 1a", None, 180.0, 24.0, None);
        let list = indent_marker(&list, &m2.id);
        let tree = build_marker_tree(&list);
        assert_eq!(tree.roots.len(), 1);
        assert_eq!(tree.roots[0].children.len(), 1);
        assert_eq!(
            tree.by_id[&m2.id].breadcrumb,
            "Dział 1: Wektory › Zadanie 1a"
        );
        assert_eq!(tree.by_id[&m2.id].effective_color, "#484f86");

        let rows = flatten_visible_tree(&tree, &HashSet::new(), "wektory zad");
        assert_eq!(rows.len(), 2);
        assert!(rows[1].matched);

        let list_out = outdent_marker(&list, &m2.id);
        let tree2 = build_marker_tree(&list_out);
        assert_eq!(tree2.roots.len(), 2);
        let list_del = delete_marker(&list, &m1.id, true);
        let tree3 = build_marker_tree(&list_del);
        assert_eq!(tree3.roots.len(), 1);
        assert_eq!(tree3.roots[0].marker.id, m2.id);
    }

    #[test]
    fn marker_scope_partitions_sections_strictly() {
        // Empty markers -> single global scope 0 everywhere
        let empty = sorted_marker_boundaries(&[]);
        assert!(empty.is_empty());
        assert_eq!(marker_scope_index(&empty, 10.0), 0);
        assert_eq!(marker_scope_index(&empty, 900.0), 0);
        assert!(marker_for_y(&[], 200.0).is_none());

        // Markers at y=100, y=100.2 (co-located -> deduplicated), and child at y=300
        let (m1, list) = create_marker(&[], "Zadanie 1", None, 100.0, 24.0, Some("#b44635"));
        let (_, list) = create_marker(&list, "Duplikat y", None, 100.2, 24.0, None);
        let (m2, list) = create_marker(&list, "Podpunkt 1a", Some(&m1.id), 300.0, 24.0, None);
        let bounds = sorted_marker_boundaries(&list);
        assert_eq!(bounds.len(), 2);

        // Preamble above first marker gets scope 0 and no owning marker
        assert_eq!(marker_scope_index(&bounds, 50.0), 0);
        assert!(marker_for_y(&list, 50.0).is_none());

        // Exact marker y and inside [100, 300) get scope 1 owned by m1 (or co-located boundary)
        assert_eq!(marker_scope_index(&bounds, 100.0), 1);
        assert_eq!(marker_scope_index(&bounds, 250.0), 1);
        assert!(marker_for_y(&list, 250.0).is_some());

        // Child marker at y=300 starts scope 2 so sibling/child variables stay isolated
        assert_eq!(marker_scope_index(&bounds, 300.0), 2);
        assert_eq!(marker_scope_index(&bounds, 520.0), 2);
        assert_eq!(
            marker_for_y(&list, 520.0).map(|m| m.id.as_str()),
            Some(m2.id.as_str())
        );
    }
}
