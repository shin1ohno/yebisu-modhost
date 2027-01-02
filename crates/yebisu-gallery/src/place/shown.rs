//! Layouts that already show a mod: where it stands there.

use serde_json::Value;

use super::{
    json::{list, text},
    layout::{
        Part, Spot, Step, Way, content, float_part, header_part, is_block_id, is_swap, keep,
        leaves, node_px, shown_mod, walk,
    },
    names::{by_id, shipped_piece},
    text::patterns,
};

patterns! {
    SIDE_ID = r"side-?bar|sidebar|^side";
    TOP_ID = r"tab|top|title";
}

fn same(one: &Value, other: &Value) -> bool {
    std::ptr::eq(one, other)
}

/// What is known about the layout around a block.
struct Around<'v> {
    /// The way to the block with the terminals.
    tab: Option<Way<'v>>,
    /// The pieces the other blocks are; `None` stands for one that says nothing.
    others: Vec<Option<Spot>>,
    name: &'v str,
    /// What the mod is, if that is known otherwise.
    piece: Option<Spot>,
}

/// Every copy of the mod in a layout, or in a piece of one.
pub fn tree_parts(layout: &Value, name: &str, piece: Option<Spot>) -> Vec<Part> {
    let mut out = Vec::new();
    if text(layout, "toast") == Some(name) {
        out.push(Part::at("toast"));
    }
    if text(layout, "terminal_menu") == Some(name) {
        out.push(Part::at("menu"));
    }
    let handlers = list(layout, "link_handlers");
    if handlers
        .iter()
        .any(|handler| handler.as_str() == Some(name))
    {
        out.push(Part::at("link"));
    }
    let ways = walk(layout);
    let nodes = || {
        ways.iter()
            .filter_map(|way| Some((way, way.last().map(|step| step.node)?)))
    };
    let around = Around {
        tab: nodes()
            .find(|(_, node)| has_tab(node))
            .map(|(way, _)| way.clone()),
        others: nodes()
            .filter(|(_, node)| shown_mod(node).is_some_and(|other| other != name))
            .map(|(_, node)| shipped_piece(node))
            .collect(),
        name,
        piece,
    };
    for (way, node) in nodes() {
        if let Some(header) = content(node).pointer("/pane/header")
            && shown_mod(header) == Some(name)
        {
            out.push(header_part(header));
        }
        for float in list(node, "floating") {
            if shown_mod(float) == Some(name) {
                out.push(float_part(float));
            }
        }
        if shown_mod(node) == Some(name) {
            out.extend(block_part(node, way, &around));
        }
    }
    out
}

fn has_tab(node: &Value) -> bool {
    super::json::is_true(content(node).get("tab"))
}

fn block_part(node: &Value, way: &[Step<'_>], around: &Around<'_>) -> Option<Part> {
    let mut part = block_spot(node, way, around)?;
    if ["right", "left", "panel", "bottom", "side-extra", "top"].contains(&part.at) {
        part.around = way[..way.len() - 1]
            .iter()
            .filter(|step| !leaves(step.node).into_iter().any(has_tab))
            .filter_map(|step| text(step.node, "id"))
            .filter(|id| is_block_id(id))
            .map(str::to_owned)
            .collect();
    }
    Some(part)
}

fn first_px(sizes: &[Option<f64>]) -> Option<f64> {
    sizes.iter().copied().flatten().find(|px| *px != 0.0)
}

/// The side of the terminals it stands on, and how many steps of the way both
/// have in common.
fn side_of_tab(way: &[Step<'_>], tab: &[Step<'_>]) -> (Option<Spot>, usize) {
    let common = way
        .iter()
        .zip(tab)
        .take_while(|(mine, other)| same(mine.node, other.node))
        .count();
    let Some(last) = common.checked_sub(1) else {
        return (None, 0);
    };
    let side = match (way[last].child, tab[last].child) {
        (Some(mine), Some(other)) => match text(way[last].node, "type") {
            Some("row") => Some(if mine < other { "left" } else { "right" }),
            Some("column") => Some(if mine < other { "top" } else { "bottom" }),
            Some("stack") => Some("stack"),
            _ => None,
        },
        _ => None,
    };
    (side, common)
}

/// A block with what decides its spot.
struct Block<'v, 'a> {
    node: &'v Value,
    /// Its safe fields.
    base: Part,
    size: Option<f64>,
    id_piece: Option<Spot>,
    mine: Option<Spot>,
    /// The steps below what it has in common with the terminals.
    inner: &'a [Step<'v>],
    /// The highest node that is not around the terminals too.
    whole: &'v Value,
    near: Vec<&'v Value>,
    roles: Vec<Option<Spot>>,
    row: Option<&'v Value>,
    /// Sizes of the nodes on the way in the direction that counts here.
    deep: Vec<Option<f64>>,
    around: &'a Around<'v>,
}

impl Block<'_, '_> {
    fn has_role(&self, spots: &[Spot]) -> bool {
        self.roles.iter().flatten().any(|role| spots.contains(role))
    }

    fn row_is(&self, kind: &str) -> bool {
        self.row.is_some_and(|row| text(row, "type") == Some(kind))
    }

    fn is_mine(&self, spots: &[Spot]) -> bool {
        self.mine.is_some_and(|mine| spots.contains(&mine))
    }

    fn has_other(&self, spot: Spot) -> bool {
        self.around.others.contains(&Some(spot))
    }

    /// The pieces of the column in their order, and the place of this block.
    fn order(&self) -> (Vec<Option<Spot>>, usize) {
        let order = leaves(self.whole);
        let place = order.iter().position(|leaf| same(leaf, self.node));
        let pieces = order.into_iter().map(shipped_piece).collect();
        (pieces, place.unwrap_or_default())
    }

    fn put(&self, at: Spot, px: impl Into<Option<f64>>) -> Option<Part> {
        Some(self.base.clone().with(at, px))
    }

    fn put_plain(&self, at: Spot) -> Option<Part> {
        self.put(at, None)
    }
}

fn block_spot(node: &Value, way: &[Step<'_>], around: &Around<'_>) -> Option<Part> {
    let (base, size) = (keep(node), node_px(node));
    if size.is_some_and(|px| px <= 2.0) {
        return Some(base.with("watch", size));
    }
    // An id that only repeats the mod's name proves nothing.
    let id = text(node, "id").filter(|id| *id != around.name);
    let id_piece = id.and_then(by_id);
    let (side, common) = match &around.tab {
        Some(tab) => side_of_tab(way, tab),
        None if way.len() == 1 => (None, 0),
        None => (fragment_side(way), 0),
    };
    let inner = way.get(common..).unwrap_or_default();
    let whole = inner.first().map_or(node, |step| step.node);
    let near: Vec<_> = leaves(whole)
        .into_iter()
        .filter(|leaf| !same(leaf, node))
        .collect();
    // A px is a width in a row and a height in a column.
    let axis = if ["top", "bottom"].contains(&side.unwrap_or_default()) {
        "column"
    } else {
        "row"
    };
    let runs_along = |at: usize| match at.checked_sub(1) {
        Some(above) => text(way[above].node, "type") == Some(axis),
        None => axis == "row",
    };
    let mut block = Block {
        node,
        base,
        size,
        id_piece,
        mine: id_piece.or(around.piece),
        inner,
        whole,
        roles: near.iter().map(|leaf| shipped_piece(leaf)).collect(),
        near,
        row: way.len().checked_sub(2).map(|above| way[above].node),
        deep: (common..way.len())
            .filter(|at| runs_along(*at))
            .map(|at| node_px(way[at].node))
            .collect(),
        around,
    };
    if side == Some("left") && id_piece == Some("rail") {
        return block.put("rail", size.filter(|px| *px != 0.0).unwrap_or(44.0));
    }
    let beside_lists = block.has_role(&["spaces", "agents"]);
    if side == Some("right") && !beside_lists && !block.is_mine(&["files", "changes"]) {
        block.mine = id_piece;
    }
    let sidebar = ["spaces", "agents", "sidebar", "side-top", "side-foot"];
    if side == Some("left") || side == Some("right") && (beside_lists || block.is_mine(&sidebar)) {
        return in_sidebar(&block, side);
    }
    if block.is_mine(&["files", "changes"]) && matches!(side, Some("right") | None) {
        return block.put(block.mine.unwrap_or_default(), first_px(&block.deep));
    }
    match side {
        Some("right") => on_the_right(&block),
        Some("top") => above(&block),
        Some("bottom") => below(&block),
        Some("stack") => block.put("right", 520.0),
        _ => alone(&block, way),
    }
}

fn in_sidebar(block: &Block<'_, '_>, side: Option<Spot>) -> Option<Part> {
    let wide = first_px(&block.deep);
    let named = ["spaces", "agents", "side-top", "side-foot"];
    let above = block.inner.len().saturating_sub(1);
    let in_stack = block.inner[..above]
        .iter()
        .any(|step| text(step.node, "type") == Some("stack"));
    if in_stack && !block.id_piece.is_some_and(|id| named.contains(&id)) {
        let is_panel = |mine: &Spot| ["files", "changes"].contains(mine);
        let at = block.mine.filter(is_panel).unwrap_or("left");
        return block.put(at, wide.unwrap_or(300.0).max(240.0));
    }
    if block.is_mine(&["side-top", "side-foot"]) {
        return block.put(block.mine.unwrap_or_default(), block.size);
    }
    let is_column_alone = block.near.is_empty() && side == Some("left");
    if block.is_mine(&["spaces", "agents"]) && !is_column_alone {
        return block.put_plain(block.mine.unwrap_or_default());
    }
    let is_own = |leaf: &&Value| shown_mod(leaf) == Some(block.around.name);
    if block.near.iter().all(is_own) {
        return as_column(block, wide);
    }
    if block.mine == Some("lists") {
        return block.put_plain("lists");
    }
    if block.mine == Some("sidebar") {
        let free = ["spaces", "agents"]
            .into_iter()
            .find(|spot| !block.has_role(&[spot]));
        return block.put(free.unwrap_or("side-extra"), block.size);
    }
    among_lists(block)
}

/// It is the whole column.
fn as_column(block: &Block<'_, '_>, wide: Option<f64>) -> Option<Part> {
    if wide.is_some_and(|px| px <= 120.0) {
        return block.put("rail", wide);
    }
    let there = |spot| block.has_other(spot) || block.mine == Some(spot);
    match block.mine {
        Some(mine @ ("spaces" | "agents")) if there("agents") && there("spaces") => {
            block.put_plain(mine)
        }
        // Herdr's own top and foot stay.
        Some("spaces" | "agents" | "lists") => block.put_plain("lists"),
        Some("sidebar") => block.put("sidebar", wide),
        _ => block.put("left", wide.unwrap_or(268.0)),
    }
}

fn among_lists(block: &Block<'_, '_>) -> Option<Part> {
    let (order, place) = block.order();
    if let (None, Some(px)) = (block.mine, block.size)
        && px <= 80.0
    {
        if px >= 30.0 && place == 0 && !block.has_role(&["side-top"]) {
            return block.put("side-top", px);
        }
        if place + 1 == order.len() && !block.has_role(&["side-foot"]) {
            return block.put("side-foot", px);
        }
    }
    let is_list = |piece: &&Option<Spot>| matches!(piece, Some("spaces" | "agents"));
    let name = |piece: Option<&Option<Spot>>| piece.copied().flatten().map(str::to_owned);
    let after = name(order[..place].iter().rev().find(is_list));
    let before = match after {
        Some(_) => None,
        None => name(order.iter().skip(place + 1).find(is_list)),
    };
    let part = block.put("side-extra", block.size)?;
    Some(Part {
        after,
        before,
        ..part
    })
}

fn on_the_right(block: &Block<'_, '_>) -> Option<Part> {
    let is_small = block.size.is_some_and(|px| px != 0.0 && px <= 60.0);
    if !block.near.is_empty() && is_small && block.row_is("column") {
        // The small head or foot of a panel.
        return None;
    }
    let wide = first_px(&block.deep);
    let in_stack = block
        .inner
        .iter()
        .any(|step| text(step.node, "type") == Some("stack"));
    if in_stack || block.has_role(&["files", "changes"]) {
        return block.put("panel", wide.filter(|px| *px > 120.0));
    }
    block.put("right", wide.unwrap_or(368.0))
}

fn above(block: &Block<'_, '_>) -> Option<Part> {
    let tall = first_px(&block.deep);
    // Whatever the id: it is this window's tab bar.
    let is_tabs = block.mine == Some("tabs")
        || block.around.piece == Some("tabs") && !block.has_other("tabs");
    if is_tabs {
        let px = if block.inner.len() == 1 {
            tall
        } else {
            node_px(block.whole)
        };
        return block.put("tabs", px);
    }
    let in_row = block.row_is("row") && block.inner.len() > 1;
    if in_row && block.has_role(&["tabs"]) {
        let (order, place) = block.order();
        let tabs = order
            .iter()
            .enumerate()
            .find(|(at, piece)| *at != place && **piece == Some("tabs"));
        let part = block.put("tabs-beside", block.size)?;
        return Some(Part {
            first: tabs.is_some_and(|(at, _)| place < at),
            ..part
        });
    }
    if tall.is_some_and(|px| px >= 140.0) {
        return block.put("top", tall);
    }
    if tall.is_none() && block.row.is_some() {
        // A page over the terminals.
        return block.put("right", 480.0);
    }
    if in_row && block.size.is_some_and(|px| px != 0.0) {
        // A button in the bar over the terminals.
        return block.put("tabs-beside", block.size);
    }
    block.put("top-bar", tall)
}

fn below(block: &Block<'_, '_>) -> Option<Part> {
    let beside = block.row_is("row") && block.inner.len() > 1;
    let tall = if beside {
        node_px(block.whole).filter(|px| *px != 0.0)
    } else {
        first_px(&block.deep)
    };
    let part = block.put("bottom", tall.unwrap_or(220.0))?;
    Some(Part {
        wide: block.size.filter(|px| beside && *px != 0.0),
        ..part
    })
}

fn alone(block: &Block<'_, '_>, way: &[Step<'_>]) -> Option<Part> {
    if block.around.tab.is_some() {
        return None;
    }
    match block.mine {
        Some(mine) if is_swap(mine) => return block.put(mine, block.size),
        Some("status") => {
            let px = block.size.filter(|px| *px != 0.0).unwrap_or(28.0);
            return block.put("bottom", px);
        }
        _ => {}
    }
    // A single block: its words decide.
    if way.len() > 1 && leaves(way[0].node).len() == 1 {
        return block.put_plain("whole");
    }
    None
}

/// A piece of a layout without the terminals: neighbours and ids tell the side.
fn fragment_side(way: &[Step<'_>]) -> Option<Spot> {
    let ids: Vec<String> = way[..way.len() - 1]
        .iter()
        .map(|step| text(step.node, "id").unwrap_or_default().to_lowercase())
        .collect();
    let near: Vec<Spot> = leaves(way[0].node)
        .into_iter()
        .filter_map(shipped_piece)
        .collect();
    let is_near = |spots: &[Spot]| near.iter().any(|spot| spots.contains(spot));
    let has_id = |test: &dyn Fn(&str) -> bool| ids.iter().any(|id| test(id));
    if has_id(&|id| id.contains("panel") && !id.contains("side")) || is_near(&["files", "changes"])
    {
        return Some("right");
    }
    if has_id(&|id| SIDE_ID.is_in(id)) || is_near(&["spaces", "agents", "side-top", "side-foot"]) {
        return Some("left");
    }
    let is_foot = |id: &str| {
        ["status", "bottom", "footer"]
            .iter()
            .any(|word| id.contains(word))
    };
    if has_id(&is_foot) || is_near(&["status"]) {
        return Some("bottom");
    }
    (has_id(&|id| TOP_ID.is_in(id)) || is_near(&["tabs"])).then_some("top")
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod tests;
