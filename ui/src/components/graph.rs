//! The map: a canvas-2D force-directed graph over a live simulation.
//!
//! Deliberately not WebGL. Sigma.js renders nodes through WebGL, and in
//! WebKitGTK — which Tauri uses on Linux — that layer silently produced
//! nothing. Canvas 2D works wherever a webview does, and at the scale one
//! person's thinking reaches it draws well inside a frame.
//!
//! The layout runs continuously rather than being computed once. A settled
//! picture is easier to memorise, but a map you can push around and watch
//! settle tells you more about how strongly things are connected — and it
//! invites you to poke at it, which is the point of having one.
//!
//! `d3-force` is hand-rolled here, in this file, with no new dependency: the
//! same constants, the same tick order, the same alpha and velocity decay, so
//! the map settles exactly as it did. Two differences, both deliberate:
//!
//! - `forceManyBody` walks every pair instead of a Barnes–Hut quadtree. The
//!   per-pair maths is the same branch d3 takes for near nodes (`strength *
//!   alpha / distance²`, with the same clamp under one unit); the approximation
//!   it replaces only ever applied to clusters far apart, and at the size one
//!   person's map reaches the exact answer costs less than the tree.
//! - the jiggle applied to coincident points comes from a seeded generator
//!   rather than `Math.random`, so a layout can be repeated and tested.
//!
//! Was `Graph.tsx`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::components::deep::{ConversationFile, IdeaFile};
use crate::components::lists::{ContextMenu, MenuItem};
use crate::components::main_idea::{GatherSheet, SuggestSheet};
use crate::components::resolve::{Resolve, Side};
use crate::icons::{IconFit, IconZoomIn, IconZoomOut};
use crate::local::{listen_dom, now_ms, on_cleanup, store, stored};
use crate::on_bus;
use crate::shared::categories::{categories, CATEGORIES_CHANGED};
use crate::shared::chat::{delete_session, set_session_archived};
use crate::shared::graph::{load_graph, GraphData, GraphNode};
use crate::shared::hierarchy::{is_strong, toggle_selected, IdeaRef};
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{delete_idea, on_ideas_changed, reextract_session};
use crate::shared::labels::{label_color, label_colors, UNLABELLED};
use crate::shared::notes::{quality_score, OPEN_NOTE};
use crate::shared::settings::{
    get_settings, save_settings, FamilyRepulsion, Settings, MAP_FAMILY_REPULSIONS, MAP_SPREADS,
    SETTINGS_CHANGED,
};
use crate::tauri::listen_scoped;

// ---------------------------------------------------------------- the maths

const CONVERSATION_RADIUS: f64 = 18.0;
const IDEA_RADIUS: f64 = 8.5;

/// How far a packed category's disc stands clear of its neighbours.
const GROUP_GAP: f64 = 90.0;

/// What a category's disc is drawn past its furthest member: room for the
/// label a node wears. The one figure the paint pass, the separating force and
/// the packing all measure a group by.
const DISC_PAD: f64 = 30.0;

/// How many ideas one orbit around a conversation holds before they need a
/// second ring. Matches the map's own packing: nine labels to a circle.
const IDEAS_PER_RING: usize = 9;

/// The map is Obsidian's graph view: one spring length, one push, a pull to
/// the centre, and nodes that only keep off each other's discs. No room is
/// held for labels — Obsidian fades them out instead.
const OBSIDIAN_LINK: f64 = 110.0;
const OBSIDIAN_LINK_STRENGTH: f64 = 0.5;
const OBSIDIAN_CHARGE: f64 = -320.0;
const OBSIDIAN_CENTER: f64 = 0.06;
const OBSIDIAN_COLLIDE: f64 = 3.0;

/// The group a conversation with no category wears. Packed with the rest so it
/// still reserves its room, but never drawn — there is no colour to name it
/// by, and a ring around "everything else" says nothing.
const NONE_GROUP: &str = "\u{0}none";

/// How far in and out the map goes, and where it stops being a map of things
/// with names and becomes a shape.
const MIN_ZOOM: f64 = 0.15;
const MAX_ZOOM: f64 = 4.0;

/// How many categories the map's legend lists before "and N more".
const LEGEND_SHOWN: usize = 6;
/// One press of a zoom button. About four presses to double.
const ZOOM_STEP: f64 = 1.2;

/// How far a bridge's link springs, in world units. It sits between two ideas,
/// so the spring only ever pulls on them, not on the bridge itself.
const MOON_ORBIT: f64 = 46.0;
/// And how big a bridge is. Smaller than an idea, on purpose.
const MOON_RADIUS: f64 = 3.2;

/// One tick of the simulation, in milliseconds. The loop measures each frame's
/// step in these, so the map moves at the same speed on any display.
const SIM_STEP_MS: f64 = 1000.0 / 60.0;

/// A main idea and the ideas that sparked it. The link from a spark to its main
/// idea is short and stiff, so the sparks gather round it instead of being left
/// where their conversations put them; a main idea over main ideas then ends up
/// the hub of hubs without any rule for it.
const HOLDS_LINK: f64 = 56.0;
const HOLDS_LINK_STRENGTH: f64 = 0.9;
/// A main idea pushes harder than an idea and keeps more room, so its ring of
/// sparks does not collapse onto it.
const MAIN_CHARGE_FACTOR: f64 = 1.8;
const MAIN_COLLIDE: f64 = 6.0;
/// A main idea is drawn larger than an idea, and larger the more sparked it.
const MAIN_BASE_RADIUS: f64 = 9.0;
/// How many characters of a main idea's name the map keeps beside it all the
/// time; the whole of it shows when it is pointed at.
const MAIN_LABEL_CHARS: usize = 30;

/// A point in world units, or on screen once the view has been applied.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pt {
    x: f64,
    y: f64,
}

/// A node on the map, with the state the layout keeps for it.
///
/// The TSX also estimated each label's half-width here and never read it — the
/// collision radius is the node's own — so that estimate is not carried over.
#[derive(Clone, Debug)]
struct Node {
    data: GraphNode,
    r: f64,
    /// A main idea's name cut to what fits beside it all the time. Empty for
    /// everything else; made once here so the draw loop allocates nothing.
    short: String,
    color: String,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    fx: Option<f64>,
    fy: Option<f64>,
}

/// A link by index rather than by pointer: the simulation owns the nodes, and
/// two `Rc`s into them would be a cycle for every edge.
#[derive(Clone, Debug)]
struct Link {
    source: usize,
    target: usize,
    /// The stored relation, where there is one. Only these can be settled.
    id: Option<i64>,
    kind: String,
    /// Why these two relate, in the adjudicator's words.
    reasoning: Option<String>,
}

/// A bridge and the two ideas it stands between: a node with no place of its
/// own, placed against nodes that are still moving.
#[derive(Clone, Debug)]
struct Moon {
    node: usize,
    planet: usize,
    /// Bridges only: the claim on the other side. Put at the midpoint instead.
    other: Option<usize>,
    angle: f64,
    away: f64,
}

/// A node placed against other nodes rather than laid out with the rest.
fn tethered(n: &Node) -> bool {
    n.data.kind == "bridge"
}

/// Work out where every bridge sits relative to the two ideas it stands
/// between.
///
/// A bridge belongs to neither side, so it goes between them: it is what makes
/// both stand, and hanging it off one side would read as that side's footnote
/// rather than as the thing that resolved the pair. Which is a *relative*
/// position, so it is worked out once here and applied every frame while the
/// force layout is still settling.
fn moons_of(nodes: &[Node]) -> Vec<Moon> {
    let mut by_idea: HashMap<i64, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.data.kind == "idea" {
            if let Some(id) = n.data.idea_id {
                by_idea.insert(id, i);
            }
        }
    }
    let mut moons = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.data.kind != "bridge" {
            continue;
        }
        let Some((x, y)) = n.data.between else { continue };
        let (Some(&planet), Some(&other)) = (by_idea.get(&x), by_idea.get(&y)) else {
            continue;
        };
        moons.push(Moon { node: i, planet, other: Some(other), angle: 0.0, away: 0.0 });
    }
    moons
}

/// Put every bridge where it belongs, given where its two ideas are right now.
fn settle_moons(nodes: &mut [Node], moons: &[Moon], except: Option<usize>) {
    for m in moons {
        // The bridge being pointed at stands still: its overlay is anchored
        // where it was, and a bridge that kept moving read as the map drifting
        // away from its own highlight.
        if except == Some(m.node) {
            continue;
        }
        let planet = nodes[m.planet].x;
        let planet_y = nodes[m.planet].y;
        let (x, y) = match m.other {
            Some(other) => ((planet + nodes[other].x) / 2.0, (planet_y + nodes[other].y) / 2.0),
            None => (planet + m.angle.cos() * m.away, planet_y + m.angle.sin() * m.away),
        };
        let n = &mut nodes[m.node];
        n.x = x;
        n.y = y;
        // Pinned, so neither the simulation nor a drag pulls the bridge away
        // from the two claims it belongs to.
        n.fx = Some(x);
        n.fy = Some(y);
    }
}

/// Nodes are drawn smaller in a panel; at full size they crowd it out.
fn node_scale(width: f64) -> f64 {
    (if width < 560.0 { 0.62 } else { 1.0 }) * 0.85
}

/// A node's drawn radius, in screen pixels.
///
/// Exactly proportional to the zoom, like everything else on the map. Sizes
/// used to stop growing at a zoom of two while the distances between nodes kept
/// growing, and positions got a "breathing" factor that sizes did not — a map
/// whose things and gaps zoom at different rates cannot show spacing, so every
/// spacing setting looked the same once framed.
fn drawn_radius(base: f64, scale: f64, width: f64) -> f64 {
    base * scale * node_scale(width)
}

fn is_main(n: &Node) -> bool {
    n.data.kind == "main"
}

fn charge_of(n: &Node) -> f64 {
    if tethered(n) {
        0.0
    } else if is_main(n) {
        OBSIDIAN_CHARGE * MAIN_CHARGE_FACTOR
    } else {
        OBSIDIAN_CHARGE
    }
}

fn collide_of(n: &Node) -> f64 {
    if tethered(n) {
        n.r + 2.0
    } else if is_main(n) {
        n.r + OBSIDIAN_COLLIDE + MAIN_COLLIDE
    } else {
        n.r + OBSIDIAN_COLLIDE
    }
}

/// How far a link of this kind rests, in world units.
fn link_distance_of(kind: &str) -> f64 {
    match kind {
        "bridges" => MOON_ORBIT,
        "holds" => HOLDS_LINK,
        _ => OBSIDIAN_LINK,
    }
}

/// A main idea's radius: a base, and more for each idea that sparked it.
/// `weight` is its sparks plus one.
fn main_radius(weight: f64) -> f64 {
    MAIN_BASE_RADIUS + weight.max(1.0).sqrt() * 2.6
}

/// A name cut to `max` characters, between characters rather than inside one.
fn short_label(label: &str, max: usize) -> String {
    let label = label.trim();
    if label.chars().count() <= max {
        return label.to_string();
    }
    let head: String = label.chars().take(max).collect();
    format!("{}…", head.trim_end())
}

/// Where a main idea that has no place yet goes: the middle of the ideas that
/// sparked it, so it appears among them and the simulation only has to settle
/// it rather than carry it across the map. `fresh` marks the nodes with no
/// position from an earlier layout. A main idea whose sparks are themselves
/// main ideas waits for them to be placed first, so the order is found by
/// passes. One with no sparks keeps the position it was given.
fn seed_mains(nodes: &mut [Node], links: &[Link], fresh: &[bool]) {
    let mut placed: Vec<bool> = (0..nodes.len()).map(|i| !(is_main(&nodes[i]) && fresh[i])).collect();
    for _ in 0..nodes.len().min(16) {
        let mut progress = false;
        for i in 0..nodes.len() {
            if placed[i] {
                continue;
            }
            let (mut x, mut y, mut n) = (0.0, 0.0, 0.0);
            let mut waiting = false;
            for l in links.iter().filter(|l| l.kind == "holds" && l.target == i) {
                if !placed[l.source] {
                    waiting = true;
                    break;
                }
                let s = &nodes[l.source];
                if s.x.is_finite() && s.y.is_finite() {
                    x += s.x;
                    y += s.y;
                    n += 1.0;
                }
            }
            if waiting {
                continue;
            }
            placed[i] = true;
            progress = true;
            if n > 0.0 {
                nodes[i].x = x / n;
                nodes[i].y = y / n;
            }
        }
        if !progress {
            break;
        }
    }
}

/// Give each main idea the disc most of its sparks are in, so grouping by
/// category keeps the sparks and what they point at together. A main idea
/// over main ideas takes theirs once they have one, so this runs in passes.
fn adopt_mains(nodes: &[Node], links: &[Link], disc_of: &mut [Option<usize>]) {
    for _ in 0..nodes.len().min(16) {
        let mut votes: HashMap<usize, HashMap<usize, usize>> = HashMap::new();
        for l in links.iter().filter(|l| l.kind == "holds") {
            if disc_of[l.target].is_none() {
                if let Some(disc) = disc_of[l.source] {
                    *votes.entry(l.target).or_default().entry(disc).or_default() += 1;
                }
            }
        }
        if votes.is_empty() {
            break;
        }
        for (main, tally) in votes {
            // Most votes wins; the lower disc breaks a tie, so it is repeatable.
            let best = tally.into_iter().max_by_key(|(disc, count)| (*count, usize::MAX - *disc));
            disc_of[main] = best.map(|(disc, _)| disc);
        }
    }
}

/// The three corners of the small head drawn on a "holds" line, pointing at the
/// main idea: its tip stops `stop` short of the idea's centre, so it touches
/// the ring instead of sinking into it. `None` when the line is too short for a
/// head to be told from the nodes at either end.
fn arrow_points(from: Pt, to: Pt, stop: f64, size: f64) -> Option<[Pt; 3]> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len < stop + size * 2.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let tip = Pt { x: to.x - ux * stop, y: to.y - uy * stop };
    let base = Pt { x: tip.x - ux * size, y: tip.y - uy * size };
    let half = size * 0.45;
    Some([
        tip,
        Pt { x: base.x - uy * half, y: base.y + ux * half },
        Pt { x: base.x + uy * half, y: base.y - ux * half },
    ])
}

/// The ideas named by `ids`, by the label the map shows for each. One that is no
/// longer on the map is still named, so a selection never loses a member.
fn refs_of(nodes: &[Node], ids: &[i64]) -> Vec<IdeaRef> {
    ids.iter()
        .map(|id| IdeaRef {
            id: *id,
            title: nodes
                .iter()
                .find(|n| n.data.idea_id == Some(*id))
                .map_or_else(|| format!("Idea {id}"), |n| n.data.label.clone()),
        })
        .collect()
}

/// Every idea and main idea on the map, named: what a window looks titles up in.
fn idea_refs(nodes: &[Node]) -> Vec<IdeaRef> {
    nodes
        .iter()
        .filter(|n| matches!(n.data.kind.as_str(), "idea" | "main"))
        .filter_map(|n| n.data.idea_id.map(|id| IdeaRef { id, title: n.data.label.clone() }))
        .collect()
}

/// How much room a conversation needs: its own disc, the ideas that ring it,
/// and a little air. The packing measures every conversation by this, so the
/// group discs never overlap.
fn system_radius(conv_r: f64, ideas: usize) -> f64 {
    let rings = ideas.div_ceil(IDEAS_PER_RING).max(1);
    conv_r + OBSIDIAN_LINK + (rings - 1) as f64 * 62.0 + 24.0
}

/// One conversation, and the ideas that came out of it.
#[derive(Clone, Debug)]
struct GroupSpot {
    conv: usize,
    ideas: Vec<usize>,
}

/// A packed category's disc, in world units.
#[derive(Clone, Debug, PartialEq)]
struct Disc {
    key: String,
    x: f64,
    y: f64,
    r: f64,
}

/// Where the packing put everything.
#[derive(Clone, Debug, Default)]
struct Packed {
    /// Position of every conversation and every idea the packing placed.
    at: HashMap<usize, Pt>,
    discs: Vec<Disc>,
    reach: f64,
}

/// Where every conversation and idea stands when the map is grouped by
/// category.
///
/// One disc per category, packed around the centre largest first, each holding
/// that category's conversations with the ideas that came out of them. Inside a
/// disc the conversations are packed by the room their whole system needs —
/// placed largest first, each clear of every system already set down — so one
/// conversation's idea rings never lie over another's; the disc is measured to
/// the furthest of them plus its ideas' rings. Each conversation's ideas ring
/// it, evenly spaced, at the distances `system_radius` reserved.
///
/// The packing gives every disc a centre and every member a starting spot, so
/// the discs clear each other by `GROUP_GAP` before the simulation runs.
fn pack_group_targets(groups: &[(String, Vec<GroupSpot>)], radii: &[f64]) -> Packed {
    let mut laid: Vec<(String, f64, HashMap<usize, Pt>)> = Vec::new();
    for (key, members) in groups {
        let mut offs: HashMap<usize, Pt> = HashMap::new();
        // Conversations are placed by the room their whole system needs — the
        // conversation, the ideas ringing it, and a little air — not by one
        // fixed step. A fixed step laid one conversation's idea rings over
        // another's, so the two sets of ideas intermingled inside the same
        // disc.
        let mut systems: Vec<(usize, f64)> = members
            .iter()
            .map(|m| (m.conv, system_radius(radii[m.conv], m.ideas.len())))
            .collect();
        systems.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut here: Vec<(f64, f64, f64)> = Vec::new();
        for (conv, r) in systems {
            let mut cx = 0.0;
            let mut cy = 0.0;
            for step in 0..4000 {
                let d = step as f64 * (10.0f64).max(r * 0.4);
                let t = step as f64 * 2.399_963;
                cx = t.cos() * d;
                cy = t.sin() * d;
                let clash = here.iter().any(|p| {
                    ((cx - p.0).powi(2) + (cy - p.1).powi(2)).sqrt() < r + p.2
                });
                if !clash {
                    break;
                }
            }
            here.push((cx, cy, r));
            offs.insert(conv, Pt { x: cx, y: cy });
            // The ideas ring the conversation they came from, evenly spaced and
            // one ring per `IDEAS_PER_RING`, at the distances `system_radius`
            // reserved.
            let Some(spot) = members.iter().find(|m| m.conv == conv) else { continue };
            let rings = spot.ideas.len().div_ceil(IDEAS_PER_RING).max(1);
            for ring in 0..rings {
                let in_ring: Vec<usize> =
                    spot.ideas.iter().skip(ring * IDEAS_PER_RING).take(IDEAS_PER_RING).copied().collect();
                let rad = OBSIDIAN_LINK + ring as f64 * 62.0;
                for (i, idea) in in_ring.iter().enumerate() {
                    let a = (i as f64 / in_ring.len() as f64) * std::f64::consts::PI * 2.0
                        + ring as f64 * 0.6;
                    offs.insert(*idea, Pt { x: cx + a.cos() * rad, y: cy + a.sin() * rad });
                }
            }
        }
        let mut r: f64 = 0.0;
        for (x, y, pr) in &here {
            r = r.max((x * x + y * y).sqrt() + pr);
        }
        // The furthest member plus the pad the disc is drawn with, exactly the
        // circle the paint pass will draw.
        laid.push((key.clone(), r.max(28.0) + DISC_PAD, offs));
    }

    // Largest first, each set down at the first place walking out from the
    // centre on the golden angle that clears every disc already there.
    laid.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut placed: Vec<(f64, f64, f64)> = Vec::new();
    let mut discs: Vec<Disc> = Vec::new();
    let mut at: HashMap<usize, Pt> = HashMap::new();
    for (key, r, offs) in laid {
        let start = r + GROUP_GAP;
        let mut cx = 0.0;
        let mut cy = 0.0;
        for step in 0..4000 {
            let d = start + step as f64 * (12.0f64).max(r * 0.5);
            let t = step as f64 * 2.399_963;
            cx = t.cos() * d;
            cy = t.sin() * d;
            let clash = placed.iter().any(|p| {
                ((cx - p.0).powi(2) + (cy - p.1).powi(2)).sqrt() < r + p.2 + GROUP_GAP
            });
            if !clash {
                break;
            }
        }
        placed.push((cx, cy, r));
        discs.push(Disc { key, x: cx, y: cy, r });
        for (n, o) in offs {
            at.insert(n, Pt { x: cx + o.x, y: cy + o.y });
        }
    }
    let reach = placed.iter().fold(0.0f64, |m, p| m.max((p.0 * p.0 + p.1 * p.1).sqrt() + p.2));
    Packed { at, discs, reach }
}

/// Shortest distance from a point to a polyline.
fn polyline_distance(pts: &[Pt], px: f64, py: f64) -> f64 {
    if pts.len() == 1 {
        return ((px - pts[0].x).powi(2) + (py - pts[0].y).powi(2)).sqrt();
    }
    let mut best = f64::INFINITY;
    for i in 1..pts.len() {
        let a = pts[i - 1];
        let b = pts[i];
        let vx = b.x - a.x;
        let vy = b.y - a.y;
        let l2 = vx * vx + vy * vy;
        let t = if l2 == 0.0 {
            0.0
        } else {
            (((px - a.x) * vx + (py - a.y) * vy) / l2).clamp(0.0, 1.0)
        };
        best = best.min(((px - a.x - vx * t).powi(2) + (py - a.y - vy * t).powi(2)).sqrt());
    }
    best
}

/// A point on a cubic curve.
fn cubic(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

/// A cubic curve as a polyline.
fn sample_cubic(a: Pt, c1: Pt, c2: Pt, b: Pt, steps: usize) -> Vec<Pt> {
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            Pt { x: cubic(a.x, c1.x, c2.x, b.x, t), y: cubic(a.y, c1.y, c2.y, b.y, t) }
        })
        .collect()
}

/// How far out the view may go: the usual floor, or further when the whole map
/// only fits below it — a narrow side panel needs a lot less than 0.15.
fn min_zoom(fit: f64) -> f64 {
    MIN_ZOOM.min(fit * 0.6)
}

/// What each spacing multiplies the view scale by.
///
/// It is a zoom, not a layout parameter: the layout is the same map at every
/// setting, and "Room" simply stands closer to it — nodes and gaps larger,
/// titles the size they always are — while "Close" steps back until the whole
/// shape is in view. A layout that scaled instead could not show: the force
/// system is self-similar under it, and `fit_view` divided the same factor back
/// out, so a framed map looked identical at every setting.
fn spread_zoom(spread: &str) -> f64 {
    match spread {
        "loose" => 1.25,
        "tight" => 0.8,
        _ => 1.0,
    }
}

/// The per-frame factor `x += d * k` written as a rate per second, so the same
/// easing takes the same time at 60Hz and at 165Hz. `k` is read as "what one
/// sixtieth of a second used to do".
fn ease(k: f64, dt: f64) -> f64 {
    1.0 - (1.0 - k).powf(dt * 60.0)
}

/// Which of the offered repulsions a stored value means. Unknown values fall
/// back to "Firm", which is what the map remembers as its own default.
fn repulsion_of(value: &str) -> &'static FamilyRepulsion {
    MAP_FAMILY_REPULSIONS.iter().find(|r| r.value == value).unwrap_or(&MAP_FAMILY_REPULSIONS[2])
}

/// Everything the layout needs from the map's settings and grouping.
#[derive(Clone, Debug, Default)]
struct Grouping {
    grouped: bool,
    /// The disc each node belongs to, if any.
    disc_of: Vec<Option<usize>>,
    /// Which conversation each node came from; a conversation maps to itself.
    family: Vec<Option<usize>>,
    /// The place the packing gave each node, read by the family anchor.
    anchor: Vec<Option<Pt>>,
    discs: Vec<Disc>,
    /// How much harder ideas of other conversations push inside one disc.
    cross_charge: f64,
    /// And how much more weakly their link holds.
    link_factor: f64,
}

/// The force simulation, exactly as `d3-force` runs it.
///
/// Kept apart from the drawing and the DOM so the layout can be ticked in a
/// test: no palette, no canvas, no browser clock.
#[derive(Clone, Debug)]
struct Sim {
    nodes: Vec<Node>,
    links: Vec<Link>,
    alpha: f64,
    alpha_target: f64,
    alpha_min: f64,
    alpha_decay: f64,
    velocity_decay: f64,
    /// Per link, precomputed the way `forceLink`'s `initialize` does.
    link_distance: Vec<f64>,
    link_strength: Vec<f64>,
    /// How many links touch each node, which decides which end of a link moves.
    degree: Vec<f64>,
    charge: Vec<f64>,
    collide: Vec<f64>,
    grouped: bool,
    disc_of: Vec<Option<usize>>,
    family: Vec<Option<usize>>,
    anchor: Vec<Option<Pt>>,
    discs: Vec<Disc>,
    cross_charge: f64,
    link_factor: f64,
    seed: u32,
}

impl Sim {
    fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            links: Vec::new(),
            alpha: 0.0,
            alpha_target: 0.0,
            alpha_min: 0.001,
            alpha_decay: 0.02,
            velocity_decay: 0.35,
            link_distance: Vec::new(),
            link_strength: Vec::new(),
            degree: Vec::new(),
            charge: Vec::new(),
            collide: Vec::new(),
            grouped: false,
            disc_of: Vec::new(),
            family: Vec::new(),
            anchor: Vec::new(),
            discs: Vec::new(),
            cross_charge: 1.0,
            link_factor: 1.0,
            seed: 0x2545_f491,
        }
    }

    fn new(nodes: Vec<Node>, links: Vec<Link>, grouping: Grouping) -> Self {
        let mut sim = Sim {
            nodes,
            links,
            alpha: 1.0,
            grouped: grouping.grouped,
            disc_of: grouping.disc_of,
            family: grouping.family,
            anchor: grouping.anchor,
            discs: grouping.discs,
            cross_charge: grouping.cross_charge,
            link_factor: grouping.link_factor,
            ..Sim::empty()
        };
        sim.refresh();
        sim
    }

    /// Recompute every force's per-node values, the way d3's `initialize` does
    /// when an accessor is set again. The map calls this when it changes size,
    /// since a panel and a full pane draw at different scales.
    fn refresh(&mut self) {
        let grouped = self.grouped;
        let link_factor = self.link_factor;
        let family = &self.family;
        let mut degree = vec![0.0; self.nodes.len()];
        for l in &self.links {
            degree[l.source] += 1.0;
            degree[l.target] += 1.0;
        }
        let charge: Vec<f64> = self.nodes.iter().map(charge_of).collect();
        let collide: Vec<f64> = self.nodes.iter().map(collide_of).collect();
        let link_distance: Vec<f64> =
            self.links.iter().map(|l| link_distance_of(&l.kind)).collect();
        let link_strength: Vec<f64> = self
            .links
            .iter()
            .map(|l| {
                if l.kind == "bridges" {
                    return 0.0;
                }
                // Not softened across categories like the others: what a main
                // idea gathers is the point, wherever the sparks came from.
                if l.kind == "holds" {
                    return HOLDS_LINK_STRENGTH;
                }
                if !grouped {
                    return OBSIDIAN_LINK_STRENGTH;
                }
                match (family[l.source], family[l.target]) {
                    (Some(a), Some(b)) if a != b => OBSIDIAN_LINK_STRENGTH * link_factor,
                    _ => OBSIDIAN_LINK_STRENGTH,
                }
            })
            .collect();
        self.degree = degree;
        self.charge = charge;
        self.collide = collide;
        self.link_distance = link_distance;
        self.link_strength = link_strength;
    }

    /// A push in a random direction for two points that sit exactly on top of
    /// each other. Seeded rather than `Math.random`, so a layout repeats.
    fn jiggle(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        (f64::from(self.seed) / f64::from(0x7fff_ffffu32) - 0.5) * 1e-6
    }

    /// One step, in d3's order: decay alpha, run every force, then move.
    ///
    /// `k` is how much time the step covers, counted in d3 ticks: 1.0 is one
    /// sixtieth of a second, 0.4167 is one frame of a 144 Hz display. Rates d3
    /// states per tick are raised to that fraction rather than applied whole,
    /// so the map settles at the same speed and moves on every frame drawn,
    /// whatever the display refreshes at: no frame repeats the last one.
    fn tick(&mut self, k: f64) {
        let k = k.clamp(0.0, 6.0);
        if k <= 0.0 {
            return;
        }
        self.alpha += (self.alpha_target - self.alpha) * (1.0 - (1.0 - self.alpha_decay).powf(k));
        // Forces are velocity impulses for one tick, so they shorten with the
        // step the same way the integration does.
        let alpha = self.alpha * k;
        // The grouped forces never fall below a floor, which is per tick too:
        // flooring the shortened figure would push harder the faster the
        // display.
        let floored = self.alpha.max(0.05) * k;
        self.link_force(alpha);
        if self.grouped {
            self.group_charge_force(floored);
        } else {
            self.charge_force(alpha);
        }
        self.collide_force(k);
        if self.grouped {
            self.group_centre_force(floored);
        } else {
            self.centre_force(k);
            self.axis_force(alpha);
        }
        if self.grouped {
            self.bounds_force();
            self.anchor_force(floored);
        }
        self.integrate(k);
    }

    fn link_force(&mut self, alpha: f64) {
        for k in 0..self.links.len() {
            let (si, ti) = (self.links[k].source, self.links[k].target);
            let (mut x, mut y) = {
                let s = &self.nodes[si];
                let t = &self.nodes[ti];
                (t.x + t.vx - s.x - s.vx, t.y + t.vy - s.y - s.vy)
            };
            if x == 0.0 {
                x = self.jiggle();
            }
            if y == 0.0 {
                y = self.jiggle();
            }
            let l = (x * x + y * y).sqrt();
            let k = (l - self.link_distance[k]) / l * alpha * self.link_strength[k];
            x *= k;
            y *= k;
            let ds = self.degree[si];
            let dt = self.degree[ti];
            let bias = if ds + dt == 0.0 { 0.5 } else { dt / (dt + ds) };
            // `x` points source -> target, so applying it with the *other*
            // node's share of the link pushes each towards the other.
            self.nodes[ti].vx -= x * bias;
            self.nodes[ti].vy -= y * bias;
            self.nodes[si].vx += x * (1.0 - bias);
            self.nodes[si].vy += y * (1.0 - bias);
        }
    }

    /// `forceManyBody`'s falloff, walked pair by pair: each pushes the other by
    /// `strength * alpha / distance²`, with d3's clamp under one unit.
    fn charge_force(&mut self, alpha: f64) {
        let n = self.nodes.len();
        for i in 0..n {
            for j in (i + 1)..n {
                let (mut dx, mut dy) =
                    { (self.nodes[j].x - self.nodes[i].x, self.nodes[j].y - self.nodes[i].y) };
                let mut l = dx * dx + dy * dy;
                if l == 0.0 {
                    dx = self.jiggle();
                    dy = self.jiggle();
                    l = dx * dx + dy * dy;
                }
                if l < 1.0 {
                    l = l.sqrt();
                }
                let wi = self.charge[i] * alpha / l;
                let wj = self.charge[j] * alpha / l;
                self.nodes[i].vx += dx * wj;
                self.nodes[i].vy += dy * wj;
                self.nodes[j].vx -= dx * wi;
                self.nodes[j].vy -= dy * wi;
            }
        }
    }

    /// Grouped by category, charge shoves only within a disc: a conversation
    /// and the ideas that came out of it still spread apart, but a node in one
    /// category feels nothing from another, so the packed discs cannot shove
    /// each other.
    ///
    /// Ideas of other conversations inside the same disc are pushed `cross()`
    /// times harder, so a category's own members separate into the piles they
    /// came from rather than mingling.
    fn group_charge_force(&mut self, a: f64) {
        let n = self.nodes.len();
        for disc in 0..self.discs.len() {
            let members: Vec<usize> = (0..n).filter(|i| self.disc_of[*i] == Some(disc)).collect();
            for ii in 0..members.len() {
                for jj in (ii + 1)..members.len() {
                    let (i, j) = (members[ii], members[jj]);
                    let (mut dx, mut dy) =
                        { (self.nodes[j].x - self.nodes[i].x, self.nodes[j].y - self.nodes[i].y) };
                    let mut l = dx * dx + dy * dy;
                    if l == 0.0 {
                        dx = self.jiggle();
                        dy = self.jiggle();
                        l = dx * dx + dy * dy;
                    }
                    if l < 1.0 {
                        l = l.sqrt();
                    }
                    // Different conversations in the same disc push each other
                    // apart, so their ideas do not mingle; the same
                    // conversation's own ideas keep the ordinary strength.
                    let k = match (self.family[i], self.family[j]) {
                        (Some(a), Some(b)) if a != b => self.cross_charge,
                        _ => 1.0,
                    };
                    let wn = (self.charge[i] * a / l) * k;
                    let wm = (self.charge[j] * a / l) * k;
                    // `dx` points i -> j, so applying it with the *other*
                    // node's weight pushes each away from the other, as
                    // `forceManyBody` does.
                    self.nodes[i].vx += dx * wm;
                    self.nodes[i].vy += dy * wm;
                    self.nodes[j].vx -= dx * wn;
                    self.nodes[j].vy -= dy * wn;
                }
            }
        }
    }

    /// `forceCollide`, pair by pair: the same predicted positions, the same
    /// radius-weighted split, so neither node is shoved further than the other.
    fn collide_force(&mut self, k: f64) {
        let n = self.nodes.len();
        for i in 0..n {
            let xi = self.nodes[i].x + self.nodes[i].vx;
            let yi = self.nodes[i].y + self.nodes[i].vy;
            let ri = self.collide[i];
            for j in (i + 1)..n {
                let rj = self.collide[j];
                let (jx, jy, jvx, jvy) = {
                    let m = &self.nodes[j];
                    (m.x, m.y, m.vx, m.vy)
                };
                let mut x = xi - jx - jvx;
                let mut y = yi - jy - jvy;
                let r = ri + rj;
                if x * x + y * y >= r * r {
                    continue;
                }
                if x == 0.0 {
                    x = self.jiggle();
                }
                if y == 0.0 {
                    y = self.jiggle();
                }
                let l = (x * x + y * y).sqrt();
                let odd = (r - l) / l;
                x *= odd;
                y *= odd;
                // A position correction, so it shortens with the step too.
                x *= k;
                y *= k;
                let weight = rj * rj / (ri * ri + rj * rj);
                self.nodes[i].vx += x * weight;
                self.nodes[i].vy += y * weight;
                self.nodes[j].vx -= x * (1.0 - weight);
                self.nodes[j].vy -= y * (1.0 - weight);
            }
        }
    }

    /// `forceCenter`: translate the whole map so its centroid is the origin.
    /// Grouped, each node is held to its own disc centre instead, so the
    /// packing is not dragged onto the origin.
    fn centre_force(&mut self, k: f64) {
        let n = self.nodes.len();
        if n == 0 {
            return;
        }
        let mut sx = 0.0;
        let mut sy = 0.0;
        for node in &self.nodes {
            sx += node.x;
            sy += node.y;
        }
        // A quarter of the way home per tick, whatever length the step is.
        let strength = 1.0 - 0.75_f64.powf(k);
        sx = (sx / n as f64) * strength;
        sy = (sy / n as f64) * strength;
        for node in &mut self.nodes {
            node.x -= sx;
            node.y -= sy;
        }
    }

    fn group_centre_force(&mut self, a: f64) {
        for i in 0..self.nodes.len() {
            let Some(di) = self.disc_of[i] else { continue };
            let d = &self.discs[di];
            let node = &mut self.nodes[i];
            node.vx += (d.x - node.x) * OBSIDIAN_CENTER * a;
            node.vy += (d.y - node.y) * OBSIDIAN_CENTER * a;
        }
    }

    /// `forceX`/`forceY`: ideas only link back to the conversations they came
    /// from, so anything disconnected feels no pull but the charge's push, and
    /// given enough ticks flies off on its own. A gentle spring to the origin
    /// per axis holds every component in one map while leaving the local shape
    /// to the links.
    fn axis_force(&mut self, alpha: f64) {
        let k = OBSIDIAN_CENTER * alpha;
        for node in &mut self.nodes {
            node.vx += -node.x * k;
            node.vy += -node.y * k;
        }
    }

    /// Keep every member inside its disc: a node past the rim is set back onto
    /// it and the outward part of its velocity removed, so the charge cannot
    /// leak a category over the ring drawn around it.
    fn bounds_force(&mut self) {
        for i in 0..self.nodes.len() {
            let Some(di) = self.disc_of[i] else { continue };
            let (cx, cy, r) = {
                let d = &self.discs[di];
                (d.x, d.y, d.r)
            };
            let max = r - self.collide[i];
            let node = &mut self.nodes[i];
            let dx = node.x - cx;
            let dy = node.y - cy;
            let dist = if dx == 0.0 && dy == 0.0 { 1.0 } else { (dx * dx + dy * dy).sqrt() };
            if max <= 0.0 || dist <= max {
                continue;
            }
            let ux = dx / dist;
            let uy = dy / dist;
            node.x = cx + ux * max;
            node.y = cy + uy * max;
            // Only the outward part is damped; motion across the rim still
            // slides.
            let vrad = node.vx * ux + node.vy * uy;
            if vrad > 0.0 {
                node.vx -= vrad * ux;
                node.vy -= vrad * uy;
            }
        }
    }

    /// Nudge each conversation back toward the place the packing gave it, so
    /// other conversations' ideas pushing from the rim cannot drift it off its
    /// own system. Ideas are left to the links that hold them to the
    /// conversation they came from; only conversations are read.
    fn anchor_force(&mut self, a: f64) {
        for i in 0..self.nodes.len() {
            let Some(t) = self.anchor[i] else { continue };
            if self.family[i] != Some(i) {
                continue;
            }
            let node = &mut self.nodes[i];
            node.vx += (t.x - node.x) * 0.04 * a;
            node.vy += (t.y - node.y) * 0.04 * a;
        }
    }

    fn integrate(&mut self, k: f64) {
        // Velocity decays over the step, not once per frame: `vd` is d3's
        // per-tick figure, so a short step decays less and a long one more.
        let vd = self.velocity_decay.powf(k);
        for node in &mut self.nodes {
            match node.fx {
                Some(fx) => {
                    node.x = fx;
                    node.vx = 0.0;
                }
                None => {
                    node.vx *= vd;
                    node.x += node.vx * k;
                }
            }
            match node.fy {
                Some(fy) => {
                    node.y = fy;
                    node.vy = 0.0;
                }
                None => {
                    node.vy *= vd;
                    node.y += node.vy * k;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the map

/// The colours the map draws with, read from the stylesheet so the map follows
/// the theme like everything else.
#[derive(Clone, Debug, PartialEq)]
struct Palette {
    conversation: String,
    contradicts: String,
    walkback: String,
    /// A translucent ground laid over the map when a category is picked out, so
    /// its own nodes stand forward instead of the whole map shouting at once.
    wash: String,
    /// The map wears Obsidian's graph colours, light or dark to match the
    /// theme.
    obsidian_bg: String,
    obsidian_line: String,
    obsidian_text: String,
    /// The theme's gold: a main idea's ring, a strong rating's dot, and the ring
    /// round an idea picked to be separated.
    gold: String,
    /// What a main idea holds, as a line: the gold, quieter.
    holds: String,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            conversation: "#7fa8c9".to_string(),
            contradicts: "rgba(201, 107, 95, 0.7)".to_string(),
            walkback: "rgba(127, 168, 201, 0.55)".to_string(),
            wash: "rgba(32, 29, 27, 0.82)".to_string(),
            obsidian_bg: "#201d1b".to_string(),
            obsidian_line: "#4a4644".to_string(),
            obsidian_text: "#d9d3c9".to_string(),
            gold: "#dba53f".to_string(),
            holds: "rgba(219, 165, 63, 0.6)".to_string(),
        }
    }
}

fn token(style: &web_sys::CssStyleDeclaration, name: &str, fallback: &str) -> String {
    let v = style.get_property_value(name).unwrap_or_default();
    let v = v.trim();
    if v.is_empty() {
        fallback.to_string()
    } else {
        v.to_string()
    }
}

fn read_palette() -> Palette {
    let fallback = Palette::default();
    let Some(root) = document().document_element() else { return fallback };
    let Ok(Some(style)) = window().get_computed_style(&root) else { return fallback };
    let accent = token(&style, "--accent", "#7fa8c9");
    let muted = token(&style, "--muted", "#9a9186");
    let fg = token(&style, "--fg", "#ece5d9");
    let danger = token(&style, "--danger", "#c96b5f");
    let bg = token(&style, "--bg", "#201d1b");
    let gold = token(&style, "--gold", "#dba53f");
    Palette {
        holds: format!("color-mix(in srgb, {gold} 60%, transparent)"),
        gold,
        conversation: accent.clone(),
        contradicts: format!("color-mix(in srgb, {danger} 70%, transparent)"),
        // Calmer and quieter than a contradiction: a walk-back is a note that
        // both sides stay, not a question waiting to be answered.
        walkback: format!("color-mix(in srgb, {accent} 55%, transparent)"),
        wash: format!("color-mix(in srgb, {bg} 82%, transparent)"),
        // The theme's own ground, so the map is not a grey slab in a warm or
        // light theme. Lines are mixed from it rather than fixed.
        obsidian_bg: bg.clone(),
        obsidian_line: format!("color-mix(in srgb, #8c8c8c 28%, {bg})"),
        obsidian_text: format!("color-mix(in srgb, {fg} 85%, {muted})"),
    }
}

fn performance_now() -> f64 {
    window().performance().map_or_else(now_ms, |p| p.now())
}

/// The canvas view: one scale and one offset for positions and sizes alike.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    x: f64,
    y: f64,
    scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glow {
    node: Option<usize>,
    t: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Travel {
    node: usize,
    from_x: f64,
    from_y: f64,
    from_scale: f64,
    to_scale: f64,
    /// Where the node was when the travel began, in world units.
    to_x: f64,
    to_y: f64,
    t0: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoomTo {
    scale: f64,
    px: f64,
    py: f64,
    at: f64,
    done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pan {
    x: f64,
    y: f64,
    moved: bool,
}

/// Everything the draw loop and the canvas handlers read, in one place. Held
/// in a `RefCell` rather than in signals: the loop reads it sixty times a
/// second and a signal read per node would redraw the DOM's worth of state.
struct Map {
    sim: Sim,
    palette: Palette,
    view: View,
    /// The scale the last fit landed on, so zooming out can always get back to
    /// it.
    fit_scale: f64,
    /// The view the force layout was last framed at while it settles, or none
    /// once the person has moved it.
    framed: Option<View>,
    hover: Option<usize>,
    /// The map's hover highlight, eased in and out as Obsidian's is: how far it
    /// has come, and the node it is for (kept while it fades).
    glow: Glow,
    /// A subject picked out of the legend. Clicking pins it — that is what
    /// reveals titles; hovering only previews the highlight, because a preview
    /// that also rearranged the labels would flicker the map on the way past.
    legend_pin: Option<String>,
    legend_hover: Option<String>,
    /// The node being looked at, and everything it touches.
    focus: Option<usize>,
    /// Set when a click lets go of the focused node, so the resize that follows
    /// (a file closing) keeps the view instead of refitting it.
    keep_view: bool,
    /// A view in flight, stepped by the draw loop.
    travel: Option<Travel>,
    /// Where the wheel and zoom buttons are taking the scale, and the screen
    /// point that stays put on the way.
    zoom_to: Option<ZoomTo>,
    drag: Option<usize>,
    pan: Option<Pan>,
    moons: Vec<Moon>,
    /// Until when the map keeps painting though nothing in it is moving.
    busy_until: f64,
    sim_frame: Option<f64>,
    sim_ended: bool,
    /// Seconds since the last drawn frame, capped so a stalled or hidden window
    /// does not come back and jump every eased value straight to its target.
    frame_at: Option<f64>,
    /// Every conversation's category, by session id.
    tags_by_session: HashMap<i64, String>,
    by_tag: bool,
    spread: String,
    repulsion: String,
    locked: bool,
    /// The graph last laid out, to tell a real change from a repeat.
    last_graph: Option<GraphData>,
    handle: Option<AnimationFrameRequestHandle>,
    /// "Separate" mode: a click on an idea picks it instead of opening its file.
    separate: bool,
    /// The ideas picked, by idea id so a rebuilt map still knows them. The
    /// ordered list the toolbar shows is a signal; this is the copy the canvas
    /// reads sixty times a second.
    selected: HashSet<i64>,
    /// The bold font main ideas are named in, at the size it was made for (in
    /// quarter pixels), so the draw loop builds the string only when the zoom
    /// has moved it.
    main_font: (i32, String),
}

impl Map {
    fn new() -> Self {
        Self {
            sim: Sim::empty(),
            palette: Palette::default(),
            view: View { x: 0.0, y: 0.0, scale: 1.0 },
            fit_scale: MIN_ZOOM,
            framed: None,
            hover: None,
            glow: Glow { node: None, t: 0.0 },
            legend_pin: None,
            legend_hover: None,
            focus: None,
            keep_view: false,
            travel: None,
            zoom_to: None,
            drag: None,
            pan: None,
            moons: Vec::new(),
            busy_until: 0.0,
            sim_frame: None,
            sim_ended: true,
            frame_at: None,
            tags_by_session: HashMap::new(),
            by_tag: false,
            spread: "balanced".to_string(),
            repulsion: "firm".to_string(),
            locked: false,
            last_graph: None,
            handle: None,
            separate: false,
            selected: HashSet::new(),
            main_font: (0, String::new()),
        }
    }

    fn wake(&mut self) {
        self.busy_until = performance_now() + 300.0;
    }
}

/// The map, shared by the draw loop and every handler. `SendWrapper` because
/// the webview is one thread and Leptos still asks callbacks for `Send`.
type Shared = SendWrapper<Rc<RefCell<Map>>>;

/// The state the DOM shows, as opposed to the state the canvas paints.
#[derive(Clone, Copy)]
struct Ui {
    empty: RwSignal<bool>,
    legend: RwSignal<Vec<(String, String)>>,
    /// The ideas picked in "Separate" mode, in the order they were picked.
    selected: RwSignal<Vec<i64>>,
}

/// Where a node's file is open, if one is.
#[derive(Clone, Debug, PartialEq)]
struct Panel {
    kind: String,
    id: i64,
    /// For a conversation opened from a citation: which idea's words to flash.
    flash: Option<i64>,
}

/// A node right-clicked on the map, and where.
#[derive(Clone, Debug, PartialEq)]
struct Menu {
    x: f64,
    y: f64,
    node: GraphNode,
}

#[derive(Clone, Debug, PartialEq)]
struct EdgeHover {
    kind: String,
    a: GraphNode,
    b: GraphNode,
    reasoning: Option<String>,
    x: f64,
    y: f64,
}

/// The window open for the ideas picked in "Separate" mode.
#[derive(Clone, Debug, PartialEq)]
enum Separating {
    /// Make a main idea of them.
    Gather(Vec<IdeaRef>),
    /// Ask the model what they point at. `titles` names every idea on the map,
    /// so a proposal can say what it gathers.
    Suggest { among: Vec<i64>, titles: Vec<IdeaRef> },
}

/// A contradiction the person has clicked, to settle it.
#[derive(Clone, Debug, PartialEq)]
struct Resolving {
    relation_id: i64,
    a: Side,
    b: Side,
    reasoning: Option<String>,
}

fn canvas_size(canvas: &NodeRef<html::Canvas>) -> (f64, f64) {
    canvas
        .try_get_untracked()
        .flatten()
        .map_or((0.0, 0.0), |c| (f64::from(c.client_width()), f64::from(c.client_height())))
}

fn set_cursor(canvas: &web_sys::HtmlCanvasElement, cursor: &str) {
    let element: &web_sys::HtmlElement = canvas.unchecked_ref();
    let _ = element.style().set_property("cursor", cursor);
}

/// World to screen: one scale and one offset, for positions and sizes alike.
///
/// The force layout used to breathe — positions took a factor on top of the
/// zoom that sizes did not — and arranged shapes were rebuilt in screen pixels
/// with their own clamps. So nothing kept its proportions as the view moved.
/// One affine map, applied the same way to everything, is what makes the map a
/// picture you zoom rather than a set of things that resize.
fn to_screen(map: &Map, index: usize, w: f64, h: f64) -> Pt {
    let n = &map.sim.nodes[index];
    Pt {
        x: n.x * map.view.scale + map.view.x + w / 2.0,
        y: n.y * map.view.scale + map.view.y + h / 2.0,
    }
}

/// Canvas coordinates to world coordinates: the exact inverse of `to_screen`.
fn to_world(map: &Map, rect: &web_sys::DomRect, client_x: f64, client_y: f64) -> Pt {
    let k = map.view.scale;
    Pt {
        x: (client_x - rect.left() - rect.width() / 2.0 - map.view.x) / k,
        y: (client_y - rect.top() - rect.height() / 2.0 - map.view.y) / k,
    }
}

fn frame_delta(map: &mut Map) -> f64 {
    let now = performance_now();
    let dt = map.frame_at.map_or(SIM_STEP_MS, |last| now - last);
    map.frame_at = Some(now);
    (0.1f64).min(dt / 1000.0)
}

/// Frame the whole map.
fn fit_view(map: &mut Map, w: f64, h: f64) {
    let nodes = &map.sim.nodes;
    if nodes.is_empty() || w == 0.0 || h == 0.0 {
        return;
    }
    let xs: Vec<f64> = nodes.iter().map(|n| n.x).collect();
    let ys: Vec<f64> = nodes.iter().map(|n| n.y).collect();
    let max_x = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_x = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
    // Room for a node's disc and a title beside it. The disc is in world units
    // and the title in screen pixels, so the title's share depends on the scale
    // being chosen: three passes land it.
    let max_r = nodes.iter().map(|n| n.r).fold(0.0, f64::max) * node_scale(w);
    let mut pad = max_r + 34.0;
    let mut scale = 1.0;
    for _ in 0..3 {
        let span_x = (max_x - min_x + pad * 2.0).max(1.0);
        let span_y = (max_y - min_y + pad * 2.0).max(1.0);
        scale = ((w * 0.94) / span_x).min((h * 0.94) / span_y).min(3.2);
        pad = max_r + 34.0 / scale;
    }
    // The spacing setting is a zoom on the framed map, so "Room" shows the same
    // shape closer and "Close" steps back until it is all in view. It is
    // applied here, not in the layout: a layout that scaled was self-similar
    // and this fit divided the same factor straight back out.
    scale = MAX_ZOOM.min(scale * spread_zoom(&map.spread));
    let mid_x = (max_x + min_x) / 2.0;
    let mid_y = (max_y + min_y) / 2.0;
    // One node with no position made the whole view NaN, and nothing was drawn
    // again — the next fit read the same NaN.
    if !mid_x.is_finite() || !mid_y.is_finite() || !scale.is_finite() {
        return;
    }
    map.zoom_to = None;
    map.view = View { x: -mid_x * scale, y: -mid_y * scale, scale };
    map.fit_scale = scale;
}

/// Stop a flight in progress, releasing whatever it had pinned.
fn cancel_travel(map: &mut Map) {
    if let Some(travel) = map.travel.take() {
        if let Some(n) = map.sim.nodes.get_mut(travel.node) {
            n.fx = None;
            n.fy = None;
        }
    }
}

/// Release a node that was held still because it was being pointed at.
///
/// A node being dragged keeps its drag pin, and one being flown to keeps its
/// travel pin — releasing those here would be the same bug wearing gloves.
fn release_pin(map: &mut Map, node: Option<usize>) {
    let Some(node) = node else { return };
    if map.drag == Some(node) || map.travel.is_some_and(|t| t.node == node) {
        return;
    }
    if let Some(n) = map.sim.nodes.get_mut(node) {
        n.fx = None;
        n.fy = None;
    }
}

/// Let go of whatever was being pointed at. The ring is anchored to where the
/// node was on screen, so any move of the view leaves it over empty map.
fn drop_hover(map: &mut Map) {
    release_pin(map, map.hover);
    map.hover = None;
}

/// Fly the view to a node and hold it still while doing so.
fn travel_to(map: &mut Map, node: usize) {
    let v = map.view;
    let Some(n) = map.sim.nodes.get_mut(node) else { return };
    // Pinned for the flight. Without this the node drifts under the simulation
    // while the view is moving toward it, and the whole map appears to shake.
    n.fx = Some(n.x);
    n.fy = Some(n.y);
    let (to_x, to_y) = (n.x, n.y);
    map.zoom_to = None;
    map.travel = Some(Travel {
        node,
        from_x: v.x,
        from_y: v.y,
        from_scale: v.scale,
        // Close enough to read, without throwing away the surroundings. Already
        // closer than that, and the zoom is left where it was.
        to_scale: 2.2f64.min(v.scale.max(1.15)),
        to_x,
        to_y,
        t0: performance_now(),
    });
}

/// Frame a node: travel the view to it, and name it along with everything it
/// touches.
fn focus_on(map: &mut Map, node: usize) {
    if map.focus == Some(node) {
        map.focus = None;
        cancel_travel(map);
        return;
    }
    map.focus = Some(node);
    travel_to(map, node);
}

/// Aim the eased zoom by a factor about a screen point (from the frame's
/// centre). Repeated notches stack on the target, not the current scale, so a
/// fast spin goes as far as the notches say. False if already at the limit.
fn zoom_towards(map: &mut Map, factor: f64, px: f64, py: f64) -> bool {
    let from = map.zoom_to.map_or(map.view.scale, |z| z.scale);
    let scale = MAX_ZOOM.min(min_zoom(map.fit_scale).max(from * factor));
    if scale == from {
        return false;
    }
    let at = map.zoom_to.map_or_else(performance_now, |z| z.at);
    map.zoom_to = Some(ZoomTo { scale, px, py, at, done: false });
    true
}

/// Zoom about the middle of the map, by a factor.
///
/// The same arithmetic the wheel does, minus the cursor: a button has no
/// position on the map, so the centre of the frame is what stays put.
fn zoom_by(map: &mut Map, factor: f64) {
    cancel_travel(map);
    if !zoom_towards(map, factor, 0.0, 0.0) {
        return;
    }
    // Pulling back is a way of saying you are done with what you were looking
    // at, the same as it is on the wheel.
    if factor < 1.0 && map.focus.is_some() {
        map.focus = None;
    }
    drop_hover(map);
}

/// Whether relation lines answer to the pointer at this zoom.
///
/// Always. A contradiction is the one thing on the map asking a question, and
/// gating it by zoom left the red lines of a framed map unclickable — the hit
/// tolerance is in screen pixels, so it is as easy to hit far out.
fn edges_readable() -> bool {
    true
}

/// The nearest node under the pointer.
fn node_at(map: &Map, w: f64, h: f64, px: f64, py: f64) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut best_dist = f64::INFINITY;
    for i in 0..map.sim.nodes.len() {
        let s = to_screen(map, i, w, h);
        let drawn = drawn_radius(map.sim.nodes[i].r, map.view.scale, w);
        // Only the node itself answers, not a comfort zone round it: a title
        // should appear when the pointer is on the dot, not merely near it.
        let r = drawn.max(3.0);
        let d = ((px - s.x).powi(2) + (py - s.y).powi(2)).sqrt();
        if d <= r && d < best_dist {
            best = Some(i);
            best_dist = d;
        }
    }
    best
}

fn is_relation(link: &Link) -> bool {
    matches!(link.kind.as_str(), "related" | "recall" | "contradicts" | "walkback")
}

/// A relation line as drawn: a straight cubic curve from one idea to the other.
/// One definition for drawing and hit test.
fn relation_curve(map: &Map, index: usize, w: f64, h: f64) -> (Pt, Pt, Pt, Pt, f64) {
    let link = &map.sim.links[index];
    let a = to_screen(map, link.source, w, h);
    let b = to_screen(map, link.target, w, h);
    let raw = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let len = if raw == 0.0 { 1.0 } else { raw };
    let dx = (b.x - a.x) / len;
    let dy = (b.y - a.y) / len;
    let reach = len / 3.0;
    let c1 = Pt { x: a.x + reach * dx, y: a.y + reach * dy };
    let c2 = Pt { x: b.x - reach * dx, y: b.y - reach * dy };
    (a, c1, c2, b, len)
}

/// The nearest correlation or contradiction line, if the click landed close
/// enough to it — the only edges meant to be clickable.
fn edge_at(map: &Map, w: f64, h: f64, px: f64, py: f64) -> Option<usize> {
    let mut best: Option<usize> = None;
    // Generous enough to land on a dashed line by hand.
    let mut best_dist = 12.0;
    for i in 0..map.sim.links.len() {
        if !is_relation(&map.sim.links[i]) {
            continue;
        }
        // The drawn line, not the straight chord.
        let (a, c1, c2, b, len) = relation_curve(map, i, w, h);
        let steps = (len / 4.0).ceil().clamp(24.0, 160.0) as usize;
        let d = polyline_distance(&sample_cubic(a, c1, c2, b, steps), px, py);
        if d < best_dist {
            best = Some(i);
            best_dist = d;
        }
    }
    best
}

fn dash(ctx: &web_sys::CanvasRenderingContext2d, pattern: &[f64]) {
    let arr = js_sys::Array::new();
    for p in pattern {
        arr.push(&JsValue::from_f64(*p));
    }
    let _ = ctx.set_line_dash(&arr);
}

/// The simplified map, drawn the way Obsidian draws its graph view: flat grey
/// dots sized by their links, hairline links, names under the dots that fade in
/// as you zoom, and hovering a dot lights it and its links in the accent while
/// everything it is not linked to falls back.
fn draw_obsidian(
    map: &mut Map,
    ctx: &web_sys::CanvasRenderingContext2d,
    w: f64,
    h: f64,
    k: f64,
) {
    let p = map.palette.clone();
    let _ = ctx.set_fill_style_str(&p.obsidian_bg);
    ctx.fill_rect(0.0, 0.0, w, h);

    // A category picked out of the key gets the same treatment here: a dark
    // ground over the flat map, its own conversations and ideas left bright.
    let legend_focus = map.legend_pin.clone().or_else(|| map.legend_hover.clone());
    if legend_focus.is_some() {
        ctx.set_global_alpha(1.0);
        let _ = ctx.set_fill_style_str(&p.wash);
        ctx.fill_rect(0.0, 0.0, w, h);
    }

    // Group discs — they belong to "Grouped by category", the map setting, not
    // to a button of their own. Each category's conversations and the ideas
    // that came out of them sit in one circle washed in the group's colour, so
    // a group reads as a group before a single line is drawn over it. The
    // circles are the ones the packing reserved, drawn from the plan so they
    // cannot drift.
    if map.by_tag {
        let v = map.view;
        for d in &map.sim.discs {
            if d.key == NONE_GROUP {
                continue;
            }
            let cx = d.x * v.scale + v.x + w / 2.0;
            let cy = d.y * v.scale + v.y + h / 2.0;
            let r = (28.0f64).max(d.r * v.scale);
            let col = label_color(&d.key);
            ctx.set_global_alpha(0.16);
            let _ = ctx.set_fill_style_str(&col);
            ctx.begin_path();
            let _ = ctx.arc(cx, cy, r, 0.0, std::f64::consts::PI * 2.0);
            ctx.fill();
            ctx.set_global_alpha(0.5);
            let _ = ctx.set_stroke_style_str(&col);
            ctx.set_line_width(1.5);
            ctx.stroke();
            ctx.set_global_alpha(1.0);
        }
    }

    if let Some(hover) = map.hover {
        map.glow.node = Some(hover);
    }
    // Eased on the clock, not per frame: `t += d * 0.18` once a frame fades in
    // at 60Hz and snaps at 165Hz. The exponential is the same curve, expressed
    // as a rate per second, so it looks the same on any display.
    let target = if map.hover.is_some() { 1.0 } else { 0.0 };
    let dt = frame_delta(map);
    map.glow.t += (target - map.glow.t) * ease(0.18, dt);
    if map.hover.is_none() && map.glow.t < 0.01 {
        map.glow.t = 0.0;
        map.glow.node = None;
    }
    let lit = map.glow.node;
    let glow_t = map.glow.t;
    let mut near: HashSet<usize> = HashSet::new();
    if let Some(lit) = lit {
        near.insert(lit);
        for l in &map.sim.links {
            if l.source == lit {
                near.insert(l.target);
            }
            if l.target == lit {
                near.insert(l.source);
            }
        }
    }
    let fade = |n: usize| if lit.is_some() && !near.contains(&n) { 1.0 - glow_t * 0.85 } else { 1.0 };
    // A category in the key dims everything outside it and leaves its own
    // conversations and ideas at full strength.
    let in_focus = |n: &Node| match &legend_focus {
        None => true,
        Some(f) => {
            (n.data.kind != "conversation" && n.data.tag == *f)
                || (n.data.kind == "conversation"
                    && n.data.session_id.is_some_and(|s| map.tags_by_session.get(&s) == Some(f)))
        }
    };
    let alpha_of = |n: &Node, i: usize| {
        if legend_focus.is_some() {
            if in_focus(n) {
                1.0
            } else {
                0.22
            }
        } else {
            fade(i)
        }
    };

    let line_w = (0.5f64).max(1.5f64.min(k));
    for i in 0..map.sim.links.len() {
        let link = &map.sim.links[i];
        let (a, b) = (link.source, link.target);
        let sa = to_screen(map, a, w, h);
        let sb = to_screen(map, b, w, h);
        let touches = lit.is_some() && (Some(a) == lit || Some(b) == lit);
        ctx.set_global_alpha(if legend_focus.is_some() {
            if in_focus(&map.sim.nodes[a]) || in_focus(&map.sim.nodes[b]) {
                1.0
            } else {
                0.18
            }
        } else if touches {
            1.0
        } else {
            fade(a).min(fade(b)) * if lit.is_some() { 1.0 - glow_t * 0.5 } else { 1.0 }
        });
        // A contradiction keeps its red, dashed and a little heavier, so it
        // stands out of the grey hairlines even when nothing is hovered. A
        // walk-back is dashed too, but calm and thin: it is a note, not a
        // question.
        let clash = link.kind == "contradicts";
        let walked = link.kind == "walkback";
        // What a main idea holds: gold and thin, with a head at the main idea
        // so the line reads as "this points at that".
        let holds = link.kind == "holds";
        let stroke: &str = if clash {
            &p.contradicts
        } else if walked {
            &p.walkback
        } else if holds {
            &p.holds
        } else if touches && glow_t > 0.5 {
            &p.conversation
        } else {
            &p.obsidian_line
        };
        let _ = ctx.set_stroke_style_str(stroke);
        ctx.set_line_width(
            (if touches { line_w * 1.6 } else { line_w })
                * if clash {
                    1.8
                } else if walked {
                    0.9
                } else if holds {
                    0.8
                } else {
                    1.0
                },
        );
        dash(ctx, if clash {
            &[5.0, 4.0]
        } else if walked {
            &[4.0, 4.0]
        } else {
            &[]
        });
        ctx.begin_path();
        ctx.move_to(sa.x, sa.y);
        ctx.line_to(sb.x, sb.y);
        ctx.stroke();
        if holds {
            let stop = drawn_radius(map.sim.nodes[b].r, k, w) + 3.0;
            if let Some([tip, left, right]) = arrow_points(sa, sb, stop, (4.0f64).max(5.0 * k.min(1.6))) {
                let _ = ctx.set_fill_style_str(&p.holds);
                ctx.begin_path();
                ctx.move_to(tip.x, tip.y);
                ctx.line_to(left.x, left.y);
                ctx.line_to(right.x, right.y);
                ctx.close_path();
                ctx.fill();
            }
        }
    }
    dash(ctx, &[]);

    let node_count = map.sim.nodes.len();
    for i in 0..node_count {
        let s = to_screen(map, i, w, h);
        let r = drawn_radius(map.sim.nodes[i].r, k, w);
        if s.x < -r || s.y < -r || s.x > w + r || s.y > h + r {
            continue;
        }
        ctx.set_global_alpha(alpha_of(&map.sim.nodes[i], i));
        // An idea wears its subject's colour and a conversation the accent, so
        // the two kinds stay apart; the hover mark is a ring, not a recolour.
        // A conversation is hollow with a thick outline — the thing you came
        // from, not another dot of subject matter. The outline is inset by half
        // its width so the outer edge stays on the radius hit-testing uses.
        let rr = r.max(1.0);
        ctx.begin_path();
        let node = &map.sim.nodes[i];
        if node.data.kind == "conversation" {
            let stroke = (2.5f64).max(r * 0.28);
            let _ = ctx.set_stroke_style_str(&node.color);
            ctx.set_line_width(stroke);
            let _ = ctx.arc(s.x, s.y, (0.5f64).max(rr - stroke / 2.0), 0.0, std::f64::consts::PI * 2.0);
            ctx.stroke();
        } else {
            let _ = ctx.set_fill_style_str(&node.color);
            let _ = ctx.arc(s.x, s.y, rr, 0.0, std::f64::consts::PI * 2.0);
            ctx.fill();
        }
        // A main idea wears a gold ring just outside its fill. The ring is part
        // of what hit-testing treats as the idea, so it is outside `rr` rather
        // than inset like a conversation's.
        let main = node.data.kind == "main";
        let ring = (1.6f64).max(r * 0.12);
        let edge = if main { rr + ring } else { rr };
        if main {
            let _ = ctx.set_stroke_style_str(&p.gold);
            ctx.set_line_width(ring);
            ctx.begin_path();
            let _ = ctx.arc(s.x, s.y, rr + ring / 2.0, 0.0, std::f64::consts::TAU);
            ctx.stroke();
        }
        // A strong rating is a small gold dot on the node's shoulder, with a
        // line of the ground's colour round it so it reads over any fill.
        if is_strong(node.data.quality) {
            let dot = (2.0f64).max(rr * 0.34);
            let (dx, dy) = (s.x + edge * 0.74, s.y - edge * 0.74);
            ctx.begin_path();
            let _ = ctx.arc(dx, dy, dot, 0.0, std::f64::consts::TAU);
            let _ = ctx.set_fill_style_str(&p.gold);
            ctx.fill();
            let _ = ctx.set_stroke_style_str(&p.obsidian_bg);
            ctx.set_line_width(1.0);
            ctx.stroke();
        }
        // Picked to be separated: a thicker gold ring a little way out, at full
        // strength whatever the map has dimmed.
        if !map.selected.is_empty()
            && node.data.idea_id.is_some_and(|id| map.selected.contains(&id))
        {
            ctx.set_global_alpha(1.0);
            let _ = ctx.set_stroke_style_str(&p.gold);
            ctx.set_line_width(2.5);
            ctx.begin_path();
            let _ = ctx.arc(s.x, s.y, edge + 5.0, 0.0, std::f64::consts::TAU);
            ctx.stroke();
        }
        if Some(i) == lit && glow_t > 0.05 {
            ctx.set_global_alpha(glow_t);
            let _ = ctx.set_stroke_style_str(&p.obsidian_text);
            ctx.set_line_width(1.5);
            ctx.begin_path();
            let _ = ctx.arc(s.x, s.y, r.max(1.0) + 3.0, 0.0, std::f64::consts::PI * 2.0);
            ctx.stroke();
        }
    }

    // A main idea is named all the time, in bold, under its ring: it is what the
    // ideas round it point at, and a map of them with no names on is a map of
    // dots. Ideas are named only when pointed at.
    if node_count > 0 && map.sim.nodes.iter().any(|n| n.data.kind == "main") {
        let px = 12.0 * k.clamp(0.8, 1.5);
        let key = (px * 4.0).round() as i32;
        if map.main_font.0 != key {
            map.main_font = (
                key,
                format!("600 {px}px ui-sans-serif, -apple-system, \"Segoe UI\", Inter, sans-serif"),
            );
        }
        ctx.set_text_align("center");
        ctx.set_text_baseline("top");
        ctx.set_font(&map.main_font.1);
        ctx.set_line_join("round");
        ctx.set_line_width((3.0f64).max(px * 0.3));
        for i in 0..node_count {
            let node = &map.sim.nodes[i];
            if node.data.kind != "main" || node.short.is_empty() {
                continue;
            }
            // The hovered one has the pointed-at name beneath it instead.
            if Some(i) == lit && glow_t > 0.05 {
                continue;
            }
            let s = to_screen(map, i, w, h);
            let r = drawn_radius(node.r, k, w);
            if s.x < -r * 4.0 || s.y < -r || s.x > w + r * 4.0 || s.y > h + r {
                continue;
            }
            let y = s.y + r.max(1.0) + (1.6f64).max(r * 0.12) + px * 0.35;
            ctx.set_global_alpha(alpha_of(node, i));
            let _ = ctx.set_stroke_style_str(&p.obsidian_bg);
            let _ = ctx.stroke_text(&node.short, s.x, y);
            let _ = ctx.set_fill_style_str(&p.obsidian_text);
            let _ = ctx.fill_text(&node.short, s.x, y);
        }
    }

    // Only the hovered note is named, fading in and out with the highlight.
    if let Some(lit) = lit {
        if glow_t > 0.05 {
            let s = to_screen(map, lit, w, h);
            let r = drawn_radius(map.sim.nodes[lit].r, k, w);
            let px = 12.0f64.max(12.0 * k.min(1.6));
            ctx.set_text_align("center");
            ctx.set_text_baseline("top");
            ctx.set_font(&format!(
                "{px}px ui-sans-serif, -apple-system, \"Segoe UI\", Inter, sans-serif"
            ));
            ctx.set_global_alpha(glow_t);
            // In the accent, cut out of the map by an outline in the
            // background's colour, so lines and dots behind it never run
            // through the letters.
            ctx.set_line_join("round");
            ctx.set_line_width((3.0f64).max(px * 0.3));
            let _ = ctx.set_stroke_style_str(&p.obsidian_bg);
            let label = &map.sim.nodes[lit].data.label;
            let _ = ctx.stroke_text(label, s.x, s.y + r + px * 0.35);
            let _ = ctx.set_fill_style_str(&p.conversation);
            let _ = ctx.fill_text(label, s.x, s.y + r + px * 0.35);
            // What the model made of it, once it has: a rating is worth reading
            // on the way past, and it is the only place the map says it.
            if let Some(q) = map.sim.nodes[lit].data.quality {
                let small = px * 0.85;
                let line = format!(
                    "{}{}",
                    if is_strong(Some(q)) { "★ " } else { "" },
                    quality_score(q),
                );
                ctx.set_font(&format!(
                    "{small}px ui-sans-serif, -apple-system, \"Segoe UI\", Inter, sans-serif"
                ));
                let y = s.y + r + px * 1.5;
                let _ = ctx.set_stroke_style_str(&p.obsidian_bg);
                let _ = ctx.stroke_text(&line, s.x, y);
                let _ = ctx.set_fill_style_str(&p.gold);
                let _ = ctx.fill_text(&line, s.x, y);
            }
        }
    }
    ctx.set_global_alpha(1.0);
}

fn draw_frame(map: &mut Map, ctx: &web_sys::CanvasRenderingContext2d, w: f64, h: f64) {
    let dpr = window().device_pixel_ratio();
    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    ctx.clear_rect(0.0, 0.0, w, h);

    // A click on the map travels the view to what was clicked.
    if let Some(mut z) = map.zoom_to {
        let now = performance_now();
        let dt = (0.1f64).min((now - z.at) / 1000.0);
        z.at = now;
        // Eased in log space, so zooming in and out feel the same speed.
        let step = ease(0.35, dt);
        let v = &mut map.view;
        let mut scale = (v.scale.ln() + (z.scale.ln() - v.scale.ln()) * step).exp();
        if (scale / z.scale - 1.0).abs() < 0.001 {
            scale = z.scale;
            z.done = true;
        }
        let k = scale / v.scale;
        if k.is_finite() {
            v.x = z.px - (z.px - v.x) * k;
            v.y = z.py - (z.py - v.y) * k;
            v.scale = scale;
        }
        map.zoom_to = if z.done { None } else { Some(z) };
    }
    let had_travel = map.travel.is_some();
    if let Some(travel) = map.travel {
        let t = (1.0f64).min((performance_now() - travel.t0) / 460.0);
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        let scale = travel.from_scale + (travel.to_scale - travel.from_scale) * e;
        let v = &mut map.view;
        v.scale = scale;
        // Aimed at where the node was when it was clicked, not at where it is
        // this frame. Re-aiming every frame chased a target the simulation was
        // still moving, and easing toward a moving point oscillates — which is
        // what the shaking was. The node is pinned for the duration instead, so
        // the destination and the thing at it agree.
        v.x = travel.from_x + (-travel.to_x * scale - travel.from_x) * e;
        v.y = travel.from_y + (-travel.to_y * scale - travel.from_y) * e;
        if t >= 1.0 {
            if let Some(n) = map.sim.nodes.get_mut(travel.node) {
                n.fx = None;
                n.fy = None;
            }
            map.travel = None;
        }
    }

    // A force layout still spreading out keeps the frame it was given, eased,
    // for as long as nobody has moved the view themselves.
    if let Some(framed) = map.framed {
        if !had_travel && map.drag.is_none() {
            if map.view != framed {
                map.framed = None;
            } else if map.sim.alpha > map.sim.alpha_min {
                let v = map.view;
                fit_view(map, w, h);
                let to = map.view;
                let eased = View {
                    x: v.x + (to.x - v.x) * 0.12,
                    y: v.y + (to.y - v.y) * 0.12,
                    scale: v.scale + (to.scale - v.scale) * 0.12,
                };
                map.view = eased;
                map.framed = Some(eased);
            }
        }
    }

    // Whatever moved the map this frame, the bridges follow.
    settle_moons(&mut map.sim.nodes, &map.moons, map.hover);
    let k = map.view.scale;
    draw_obsidian(map, ctx, w, h, k);
}

fn draw(shared: &Shared, canvas: &NodeRef<html::Canvas>) {
    let Some(Some(canvas_el)) = canvas.try_get_untracked() else { return };
    let Some(ctx) = canvas_el
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    let dpr = window().device_pixel_ratio();
    let w = f64::from(canvas_el.client_width());
    let h = f64::from(canvas_el.client_height());
    let want_w = (w * dpr) as u32;
    let want_h = (h * dpr) as u32;
    if canvas_el.width() != want_w || canvas_el.height() != want_h {
        canvas_el.set_width(want_w);
        canvas_el.set_height(want_h);
    }
    let mut map = shared.borrow_mut();
    draw_frame(&mut map, &ctx, w, h);
}

/// Advance the simulation once for each frame drawn, by the time that frame
/// covers. Fixed sixtieth-of-a-second steps left a faster display redrawing the
/// same positions two frames in three, which reads as stutter.
fn step_simulation(shared: &Shared, canvas: &NodeRef<html::Canvas>) {
    let (w, h) = canvas_size(canvas);
    let mut map = shared.borrow_mut();
    let now = performance_now();
    let last = map.sim_frame;
    map.sim_frame = Some(now);
    let Some(last) = last else { return };
    // Capped, so a window that was hidden or a frame that stalled does not come
    // back and move everything by a second's worth of force in one go.
    let k = ((now - last) / SIM_STEP_MS).clamp(0.0, 6.0);
    // At rest until something reheats it. d3's order: step first, then test,
    // because a step is what pulls alpha back up toward a raised
    // `alpha_target`; testing first would leave a resting map unable to respond
    // to a drag.
    if k <= 0.0 || map.sim_ended {
        return;
    }
    let steps = strides(k);
    for _ in 0..steps {
        map.sim.tick(k / f64::from(steps));
        if map.sim.alpha < map.sim.alpha_min {
            map.sim_ended = true;
            // Not `sim.on("end")`: that fires from d3's timer, which is stopped
            // here. The render loop calls this the first time alpha falls below
            // its minimum.
            let framed = map.framed.take();
            let same = framed == Some(map.view);
            if same {
                fit_view(&mut map, w, h);
            }
            break;
        }
    }
}

/// How many equal steps cover `k` ticks of time. A late or throttled frame is
/// never taken as one long stride: collisions and springs overshoot when a step
/// is much longer than a tick. A hair over a tick, which an ordinary 60 Hz
/// frame often is, still counts as one.
fn strides(k: f64) -> u32 {
    (k - 0.05).ceil().max(1.0) as u32
}

fn wake(shared: &Shared) {
    shared.borrow_mut().wake();
}

/// Run a simulation toward rest for at most `budget` milliseconds. Whatever is
/// left it finishes live, a tick per frame, instead of in one blocking go.
fn settle_for(sim: &mut Sim, budget: f64) {
    let t0 = performance_now();
    while sim.alpha > sim.alpha_min && performance_now() - t0 < budget {
        sim.tick(1.0);
    }
}

/// One render loop for the life of the component. The simulation is stepped
/// just above; this only draws, so panning and hovering stay smooth while it
/// settles.
fn loop_frame(shared: &Shared, canvas: NodeRef<html::Canvas>) {
    // A frame can be delivered after the map has been taken down — a layout
    // switch, a folder change — and reading the node ref then panics. So the
    // canvas is asked for first, through `try_`, and a map with no canvas
    // stops the loop here rather than scheduling another frame.
    let Some(Some(c)) = canvas.try_get_untracked() else { return };
    // The next frame is asked for next: a frame that threw used to end the
    // loop for good, leaving the map blank until the app was restarted.
    {
        let next = shared.clone();
        if let Ok(handle) =
            request_animation_frame_with_handle(move || loop_frame(&next, canvas))
        {
            if let Ok(mut map) = shared.try_borrow_mut() {
                map.handle = Some(handle);
            }
        }
    }
    // Nothing is drawn while the map is off screen — another tab, a hidden
    // panel, a minimised window. A zero-sized canvas still ran the whole frame,
    // and the rest of the app paid for it.
    if c.client_width() == 0 || document().hidden() {
        return;
    }
    // A map at rest is not repainted. Redrawing every node and label sixty
    // times a second while nothing moved kept a core busy for as long as the
    // map was on screen. Anything that can change the picture either shows up
    // below or wakes the map for a moment (see `Map::wake`).
    let busy = {
        let map = shared.borrow();
        let dpr = window().device_pixel_ratio();
        !map.sim_ended
            || map.travel.is_some()
            || map.zoom_to.is_some()
            || map.drag.is_some()
            || map.pan.is_some()
            || (map.framed.is_some() && map.sim.alpha > map.sim.alpha_min)
            || ((if map.hover.is_some() { 1.0 } else { 0.0 }) - map.glow.t).abs() > 0.01
            || c.width() != (f64::from(c.client_width()) * dpr).round() as u32
            || performance_now() < map.busy_until
    };
    if !busy {
        let mut map = shared.borrow_mut();
        map.sim_frame = None;
        map.frame_at = None;
        return;
    }
    step_simulation(shared, &canvas);
    draw(shared, &canvas);
}

// ------------------------------------------------------------------- build

fn apply_graph(shared: &Shared, ui: Ui, canvas: NodeRef<html::Canvas>, data: GraphData) {
    // Reached from loads, observers and bus events that outlive the map: with
    // the map gone there is nothing to lay out.
    if canvas.try_get_untracked().is_none() {
        return;
    }
    let mut map = shared.borrow_mut();
    map.last_graph = Some(data.clone());
    let _ = ui.empty.try_set(data.nodes.is_empty());

    let colors = label_colors(data.nodes.iter().map(|n| n.tag.as_str()));
    let cat_map = categories();
    // The key lists the categories conversations are filed under — the thing
    // the map gathers and colours them by — not the subjects on the ideas.
    // Biggest categories first, so the few listed before "and N more" account
    // for most of the map.
    let mut sizes: HashMap<String, usize> = HashMap::new();
    for n in &data.nodes {
        if n.kind == "conversation" {
            if let Some(sid) = n.session_id {
                if let Some(cat) = cat_map.get(&sid) {
                    *sizes.entry(cat.clone()).or_default() += 1;
                }
            }
        }
    }
    let mut legend: Vec<(String, String)> =
        label_colors(sizes.keys().map(String::as_str)).into_iter().collect();
    legend.sort_by(|(a, _), (b, _)| {
        sizes
            .get(b)
            .copied()
            .unwrap_or(0)
            .cmp(&sizes.get(a).copied().unwrap_or(0))
            .then_with(|| a.cmp(b))
    });
    let _ = ui.legend.try_set(legend);

    let palette = map.palette.clone();
    let by_tag = map.by_tag;
    // Reuse positions of nodes that already exist, so re-extraction does not
    // throw the whole map in the air.
    let old: HashMap<String, (f64, f64)> =
        map.sim.nodes.iter().map(|n| (n.data.id.clone(), (n.x, n.y))).collect();
    let mut nodes: Vec<Node> = data
        .nodes
        .iter()
        .map(|d| {
            let is_conversation = d.kind == "conversation";
            let is_bridge = d.kind == "bridge";
            let conv_tag = if is_conversation && by_tag {
                d.session_id
                    .and_then(|s| cat_map.get(&s).cloned())
                    .filter(|c| !c.is_empty())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let (x, y) = old
                .get(&d.id)
                .copied()
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .unwrap_or_else(|| {
                    (
                        (js_sys::Math::random() - 0.5) * 400.0,
                        (js_sys::Math::random() - 0.5) * 400.0,
                    )
                });
            Node {
                data: d.clone(),
                // A bridge is visibly smaller than the claims it stands
                // between — it is the sentence that settled them, not a second
                // idea.
                r: if is_conversation {
                    CONVERSATION_RADIUS
                } else if is_bridge {
                    MOON_RADIUS
                } else if d.kind == "main" {
                    main_radius(d.weight)
                } else {
                    IDEA_RADIUS + ((d.weight - 1.0) * 4.0).min(8.0)
                },
                short: if d.kind == "main" {
                    short_label(&d.label, MAIN_LABEL_CHARS)
                } else {
                    String::new()
                },
                // A bridge is nobody's subject: it is the sentence that let two
                // subjects disagree and both stand, so it takes the colour the
                // contradiction line had rather than either side's.
                // Grouped by tag, a conversation takes its tag's colour, so the
                // whole group reads as one; untagged it keeps the conversation
                // accent.
                color: if !conv_tag.is_empty() {
                    label_color(&conv_tag)
                } else if is_conversation {
                    palette.conversation.clone()
                } else if is_bridge {
                    palette.contradicts.clone()
                } else {
                    colors.get(&d.tag).cloned().unwrap_or_else(|| UNLABELLED.to_string())
                },
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                fx: None,
                fy: None,
            }
        })
        .collect();

    // By session id rather than node, so the discs read live nodes even after a
    // rebuild has replaced the node objects.
    map.tags_by_session = nodes
        .iter()
        .filter(|n| n.data.kind == "conversation" && n.data.session_id.is_some())
        .map(|n| {
            let id = n.data.session_id.unwrap_or_default();
            (id, cat_map.get(&id).cloned().unwrap_or_default())
        })
        .collect();

    let by_id: HashMap<String, usize> =
        nodes.iter().enumerate().map(|(i, n)| (n.data.id.clone(), i)).collect();
    let mut links: Vec<Link> = data
        .edges
        .iter()
        .filter(|e| by_id.contains_key(&e.source) && by_id.contains_key(&e.target))
        // A link from a node to itself has no length to rest at.
        .filter(|e| e.source != e.target)
        // Correlations are off the map for now; an older backend may still send
        // them.
        .filter(|e| e.kind != "recall")
        .map(|e| Link {
            source: by_id[&e.source],
            target: by_id[&e.target],
            id: e.id,
            kind: e.kind.clone(),
            reasoning: e.reasoning.clone(),
        })
        .collect();

    // A conversation that produced no ideas is clutter: it has no ideas to hang
    // off it, and the map is a map of what was thought.
    let mut claimed: HashSet<usize> = HashSet::new();
    for l in &links {
        if l.kind == "from" {
            claimed.insert(l.source);
        }
    }
    let keep: Vec<bool> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| n.data.kind != "conversation" || claimed.contains(&i))
        .collect();
    if keep.iter().any(|k| !k) {
        let mut moved = vec![usize::MAX; nodes.len()];
        let mut kept: Vec<Node> = Vec::new();
        for (i, n) in nodes.into_iter().enumerate() {
            if keep[i] {
                moved[i] = kept.len();
                kept.push(n);
            }
        }
        links.retain(|l| moved[l.source] != usize::MAX && moved[l.target] != usize::MAX);
        for l in &mut links {
            l.source = moved[l.source];
            l.target = moved[l.target];
        }
        nodes = kept;
    }

    let _ = ui.empty.try_set(nodes.is_empty());

    for n in &mut nodes {
        n.fx = None;
        n.fy = None;
        n.vx = 0.0;
        n.vy = 0.0;
    }
    let moons = moons_of(&nodes);

    // Obsidian sizes a note by how many links it has, and nothing else.
    let mut degree = vec![0.0f64; nodes.len()];
    for l in &links {
        degree[l.source] += 1.0;
        degree[l.target] += 1.0;
    }
    for (i, n) in nodes.iter_mut().enumerate() {
        if tethered(n) {
            continue;
        }
        // A main idea is sized by what it gathers, not by how many lines touch it.
        n.r = if is_main(n) { main_radius(n.data.weight) } else { 4.0 + degree[i].sqrt() * 2.2 };
    }

    // Grouped by category: pack one disc per category and give every
    // conversation, and every idea that came out of it, a starting place inside
    // it. Read after the radii are set, so the packing measures each system by
    // the disc it will actually draw.
    let mut grouping = Grouping::default();
    let mut group_of: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut family: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut anchor: Vec<Option<Pt>> = vec![None; nodes.len()];
    // Nothing categorised means nothing to group: leave "Grouped by category" a
    // no-op rather than gathering the whole map into one undrawn disc.
    let categorised = nodes.iter().any(|n| {
        n.data.kind == "conversation"
            && n.data
                .session_id
                .is_some_and(|s| cat_map.get(&s).is_some_and(|c| !c.is_empty()))
    });
    if by_tag && categorised {
        let mut group_list: Vec<(String, Vec<GroupSpot>)> = Vec::new();
        let mut key_index: HashMap<String, usize> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            if n.data.kind != "conversation" {
                continue;
            }
            let Some(sid) = n.data.session_id else { continue };
            let key = cat_map
                .get(&sid)
                .cloned()
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| NONE_GROUP.to_string());
            let spot = GroupSpot { conv: i, ideas: Vec::new() };
            match key_index.get(&key) {
                Some(at) => group_list[*at].1.push(spot),
                None => {
                    key_index.insert(key.clone(), group_list.len());
                    group_list.push((key, vec![spot]));
                }
            }
        }
        // An idea belongs to the conversation it came from, so it is filed by
        // the "from" links rather than guessed at. A shared idea can only sit
        // in one disc: it goes to the first conversation that produced it, and
        // its links to the others still draw across the edges.
        let mut assigned: HashSet<usize> = HashSet::new();
        for l in &links {
            if l.kind != "from" || assigned.contains(&l.target) {
                continue;
            }
            for (_, members) in group_list.iter_mut() {
                if let Some(spot) = members.iter_mut().find(|s| s.conv == l.source) {
                    spot.ideas.push(l.target);
                    assigned.insert(l.target);
                    break;
                }
            }
        }
        let radii: Vec<f64> = nodes.iter().map(|n| n.r).collect();
        let plan = pack_group_targets(&group_list, &radii);
        // Every conversation, and every idea it was assigned, now knows its
        // disc.
        for (di, disc) in plan.discs.iter().enumerate() {
            let Some((_, members)) = group_list.iter().find(|(key, _)| *key == disc.key) else {
                continue;
            };
            for spot in members {
                group_of[spot.conv] = Some(di);
                family[spot.conv] = Some(spot.conv);
                for idea in &spot.ideas {
                    group_of[*idea] = Some(di);
                    family[*idea] = Some(spot.conv);
                }
            }
        }
        for (node, pt) in &plan.at {
            anchor[*node] = Some(*pt);
        }
        // A main idea sits in the disc most of its sparks are in.
        adopt_mains(&nodes, &links, &mut group_of);
        // Cross-disc links are gone: a shared idea is filed in one disc, so its
        // links to the others no longer pull or draw. Except what a main idea
        // holds: gathering ideas from different categories under one is the
        // point of it, so those lines cross the discs.
        links.retain(|l| match (group_of[l.source], group_of[l.target]) {
            (Some(a), Some(b)) => a == b || l.kind == "holds",
            _ => false,
        });
        // Turning grouping on with the groups already mixed together used to be
        // what flung the map apart: seed every conversation and idea at the
        // place the packing gave it, so the change is a settle rather than a
        // scramble.
        for (node, pt) in &plan.at {
            nodes[*node].x = pt.x;
            nodes[*node].y = pt.y;
        }
        grouping = Grouping {
            grouped: true,
            disc_of: group_of,
            family,
            anchor,
            discs: plan.discs,
            cross_charge: repulsion_of(&map.repulsion).charge,
            link_factor: repulsion_of(&map.repulsion).link,
        };
    }

    // A main idea with no earlier place starts among its sparks, after the
    // grouping has put those where they go.
    let fresh: Vec<bool> = nodes.iter().map(|n| !old.contains_key(&n.data.id)).collect();
    seed_mains(&mut nodes, &links, &fresh);

    // What was picked stays picked across a rebuild, unless the idea has gone.
    let live: HashSet<i64> = nodes.iter().filter_map(|n| n.data.idea_id).collect();
    map.selected.retain(|id| live.contains(id));
    if ui.selected.try_with_untracked(|s| s.iter().any(|id| !live.contains(id))) == Some(true) {
        let _ = ui.selected.try_update(|s| s.retain(|id| live.contains(id)));
    }

    let mut sim = Sim::new(nodes, links, grouping);
    sim.alpha_target = 0.0;
    map.sim = sim;
    map.moons = moons;
    map.sim_frame = None;
    map.sim_ended = false;
    map.keep_view = false;

    // Let it find most of its shape before framing, or the first fit captures
    // the initial scatter. Only most: ticking all the way to rest in one go
    // froze the app for seconds on a large map, every time the style changed or
    // the map came back on screen.
    settle_for(&mut map.sim, 60.0);
    // Before the frame is measured, or a bridge the simulation flung somewhere
    // is part of what the map is framed around. (`map` here is the borrow
    // guard, so the two fields cannot be split apart by hand.)
    let moons = map.moons.clone();
    settle_moons(&mut map.sim.nodes, &moons, None);
    let (w, h) = canvas_size(&canvas);
    fit_view(&mut map, w, h);
    // What the budget left unsettled finishes live. Frame it again when it
    // comes to rest — unless the view has been moved in the meantime.
    map.framed = Some(map.view);
}

/// Load the map for a folder and lay it out, or lay out a graph already
/// fetched (the idea watcher compares before rebuilding).
fn build(
    shared: Shared,
    ui: Ui,
    canvas: NodeRef<html::Canvas>,
    folder: Option<i64>,
    loaded: Option<GraphData>,
) {
    if let Some(data) = loaded {
        apply_graph(&shared, ui, canvas, data);
        return;
    }
    leptos::task::spawn_local(async move {
        if let Ok(data) = load_graph(folder).await {
            apply_graph(&shared, ui, canvas, data);
        }
    });
}

/// Step the view to a new spacing. It is a zoom on the framed map, pinned on
/// the middle of the frame, and the next frame draws it.
fn rezoom(map: &mut Map, next: &str) {
    let from = spread_zoom(&map.spread);
    map.spread = next.to_string();
    let v = map.view;
    let wanted = v.scale * (spread_zoom(next) / from);
    let scale = MAX_ZOOM.min(min_zoom(map.fit_scale).max(wanted));
    if scale != v.scale {
        let k = scale / v.scale;
        map.view.x *= k;
        map.view.y *= k;
        map.view.scale = scale;
        map.fit_scale *= k;
    }
    cancel_travel(map);
    drop_hover(map);
}

/// Apply one field's worth of settings to the map: spacing is a zoom, locking
/// decides whether a press may pick a node up, and the repulsion between
/// conversations only re-seats the simulation.
fn apply_settings(
    shared: &Shared,
    spread: RwSignal<String>,
    locked: RwSignal<bool>,
    repulsion: RwSignal<String>,
    s: &Settings,
) {
    let mut map = shared.borrow_mut();
    let sp = if s.map_spread.is_empty() { "balanced".to_string() } else { s.map_spread.clone() };
    // The control always shows what is set, whatever the draw loop is already
    // doing.
    let _ = spread.try_set(sp.clone());
    if sp != map.spread {
        // Nothing to rebuild: the layout is the same map at every setting, and
        // the setting only stands the view closer or further back.
        rezoom(&mut map, &sp);
        map.wake();
    }
    map.locked = s.map_lock_nodes;
    let _ = locked.try_set(s.map_lock_nodes);
    let next = repulsion_of(&s.map_family_repulsion).value.to_string();
    let _ = repulsion.try_set(next.clone());
    if next != map.repulsion {
        map.repulsion = next;
        // The forces read this every tick, so the map only has to be woken to
        // settle at the new repulsion rather than rebuilt.
        map.sim.cross_charge = repulsion_of(&map.repulsion).charge;
        map.sim.alpha = 0.4;
        map.sim_ended = false;
    }
}

/// Listen for the theme changing, so the map's palette is read again.
///
/// `MutationObserver` and `matchMedia` are reached through `js_sys` rather than
/// `web_sys`: this crate's `web-sys` feature list carries neither, and adding
/// one is a dependency change of its own.
fn watch_theme(shared: Shared, ui: Ui, canvas: NodeRef<html::Canvas>, folder: Option<i64>) {
    let refresh = {
        let (shared, ui) = (shared.clone(), ui);
        move || {
            shared.borrow_mut().palette = read_palette();
            build(shared.clone(), ui, canvas, folder, None);
        }
    };
    let refresh = Rc::new(refresh);

    // Theme and accent are attributes on the document element.
    if let Some(root) = document().document_element() {
        let Ok(ctor) = js_sys::Reflect::get(&window(), &JsValue::from_str("MutationObserver")) else {
            return;
        };
        let Ok(ctor) = ctor.dyn_into::<js_sys::Function>() else { return };
        let again = refresh.clone();
        let callback = Closure::<dyn FnMut(JsValue)>::new(move |_| again());
        let args = js_sys::Array::of1(callback.as_ref().unchecked_ref());
        let Ok(observer) = js_sys::Reflect::construct(&ctor, &args) else { return };
        let filter = js_sys::Array::of2(
            &JsValue::from_str("data-theme"),
            &JsValue::from_str("data-accent"),
        );
        let options = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&options, &JsValue::from_str("attributeFilter"), &filter);
        if let Ok(observe) =
            js_sys::Reflect::get(&observer, &JsValue::from_str("observe")).map(JsCast::unchecked_into::<js_sys::Function>)
        {
            let _ = observe.call2(&observer, &root, &options);
        }
        let disconnect = js_sys::Reflect::get(&observer, &JsValue::from_str("disconnect"))
            .ok()
            .and_then(|d| d.dyn_into::<js_sys::Function>().ok());
        on_cleanup(move || {
            if let Some(d) = &disconnect {
                let _ = d.call0(&observer);
            }
            // Kept, not dropped: a queued mutation can arrive after the
            // disconnect, and calling a detached function throws.
            callback.forget();
        });
    }

    // And the system's own preference, when the theme is set to "auto".
    let Ok(media) = js_sys::Reflect::get(&window(), &JsValue::from_str("matchMedia"))
        .map(JsCast::unchecked_into::<js_sys::Function>)
    else {
        return;
    };
    let mql = media.call1(&window(), &JsValue::from_str("(prefers-color-scheme: dark)"));
    let Ok(mql) = mql else { return };
    let Ok(add) = js_sys::Reflect::get(&mql, &JsValue::from_str("addEventListener"))
        .map(JsCast::unchecked_into::<js_sys::Function>)
    else {
        return;
    };
    let again = refresh;
    let listener = Closure::<dyn FnMut(JsValue)>::new(move |_| again());
    let _ = add.call2(&mql, &JsValue::from_str("change"), listener.as_ref().unchecked_ref());
    let remove = js_sys::Reflect::get(&mql, &JsValue::from_str("removeEventListener"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    on_cleanup(move || {
        if let Some(remove) = &remove {
            let _ = remove.call2(&mql, &JsValue::from_str("change"), listener.as_ref().unchecked_ref());
        }
        listener.forget();
    });
}

/// Refit whenever the canvas changes size by a meaningful amount, not just
/// once. The map lives in a side panel that can be expanded to fill the pane,
/// and keeping the old framing across that leaves everything in a knot in the
/// middle of a mostly empty canvas.
fn watch_resize(shared: Shared, canvas: NodeRef<html::Canvas>) {
    let Some(Some(el)) = canvas.try_get_untracked() else { return };
    let last = Rc::new(Cell::new((0.0f64, 0.0f64)));
    let settle: Rc<Cell<Option<TimeoutHandle>>> = Rc::new(Cell::new(None));
    // Set when the map is taken down. A resize notification can arrive after
    // that, and reading the canvas's node ref then panics — so the callback
    // checks this before it touches anything.
    let gone = Rc::new(Cell::new(false));
    let callback = {
        let (shared, last, settle, gone) =
            (shared.clone(), last.clone(), settle.clone(), gone.clone());
        Closure::<dyn FnMut()>::new(move || {
            if gone.get() {
                return;
            }
            shared.borrow_mut().wake();
            let Some(Some(el)) = canvas.try_get_untracked() else { return };
            let (w, h) = (f64::from(el.client_width()), f64::from(el.client_height()));
            if w == 0.0 || h == 0.0 {
                return;
            }
            let (last_w, last_h) = last.get();
            if (w - last_w).abs() < 24.0 && (h - last_h).abs() < 24.0 {
                return;
            }
            last.set((w, h));
            // Debounced: the expand is animated, so this fires every frame of it
            // and refitting mid-transition would fight the animation.
            if let Some(previous) = settle.take() {
                previous.clear();
            }
            let (shared, canvas, gone) = (shared.clone(), canvas, gone.clone());
            let work = move || {
                if gone.get() {
                    return;
                }
                shared.borrow_mut().wake();
                // Crossing between panel and full pane changes the rules, so
                // nudge the simulation hard enough to settle into the new
                // spacing. Every accessor the forces read is recomputed first,
                // the way handing d3 its accessors back re-initialised them.
                {
                    let mut map = shared.borrow_mut();
                    map.sim.refresh();
                    map.sim.alpha = 0.8;
                    map.sim_ended = false;
                }
                settle_for_from(&shared, 60.0);
                // Opening a file resizes the canvas, and refitting here threw
                // away the framing that opening it had just set up. Re-aim at
                // what is being looked at instead, so it ends up centred in the
                // space that is left. Closing a file after letting go of its
                // node resizes the canvas too, and a refit there zoomed all the
                // way out.
                let mut map = shared.borrow_mut();
                match map.focus {
                    Some(node) => travel_to(&mut map, node),
                    None if map.keep_view => map.keep_view = false,
                    None => {
                        let (w, h) = canvas_size(&canvas);
                        fit_view(&mut map, w, h);
                    }
                }
            };
            let handle = set_timeout_with_handle(work, Duration::from_millis(180)).ok();
            settle.set(handle);
        })
    };
    let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) else {
        return;
    };
    observer.observe(&el);
    // The callback is kept for the page's life, not for the map's. This runs
    // from a frame as often as not, where there is no reactive owner to hold a
    // cleanup — and a closure dropped then leaves the browser calling a
    // detached function ("invoked recursively or after being dropped"). The
    // `gone` flag is what makes it harmless; it costs one small function per
    // map opened.
    callback.forget();
    on_cleanup(move || {
        // Marked first: a notification already queued finds a no-op rather
        // than a canvas that is gone.
        gone.set(true);
        if let Some(handle) = settle.take() {
            handle.clear();
        }
        observer.disconnect();
    });
}

/// `settle_for`, from outside the borrow: the resize handler needs the map back
/// afterwards to re-aim or refit.
fn settle_for_from(shared: &Shared, budget: f64) {
    let t0 = performance_now();
    loop {
        let done = {
            let mut map = shared.borrow_mut();
            if map.sim.alpha <= map.sim.alpha_min || performance_now() - t0 >= budget {
                true
            } else {
                map.sim.tick(1.0);
                false
            }
        };
        if done {
            return;
        }
    }
}

// -------------------------------------------------------------- the surface

/// `FilePanel`, inline.
///
/// `file_panel.rs` is still a stub, and the map cannot open a file without a
/// panel to put it in; this is the same markup and the same drag, written here
/// so the map is whole. Replace it with the shared component once it is ported.
#[component]
fn NodePanel(
    #[prop(into)] side: Signal<String>,
    on_side_change: Callback<String>,
    #[prop(into)] width: Signal<Option<f64>>,
    on_width_change: Callback<f64>,
    children: Children,
) -> impl IntoView {
    /// How much of the split the panel takes when first opened. Two thirds. A
    /// file is opened to be read, and the map behind it only has to show where
    /// the thing being read sits — a third is enough for that, and less than
    /// that for the words is not enough to read them in.
    const DEFAULT_SHARE: f64 = 0.65;
    /// Narrower than this and the transcript and the list of ideas cannot both
    /// fit beside each other at a readable width.
    const MIN_WIDTH: f64 = 640.0;

    let node = NodeRef::<html::Div>::new();
    let drag: Rc<Cell<Option<(f64, f64)>>> = Rc::new(Cell::new(None));

    let start = {
        let (drag, node) = (drag.clone(), node);
        move |e: ev::MouseEvent| {
            e.prevent_default();
            // Measured rather than taken from the prop, so the first drag from
            // the default share starts from where the panel actually is.
            let w = node.get_untracked().map_or(0.0, |d| f64::from(d.client_width()));
            drag.set(Some((f64::from(e.client_x()), w)));
        }
    };

    {
        let (drag_move, drag_up) = (drag.clone(), drag.clone());
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousemove", None, move |e| {
            let Some((from_x, from_w)) = drag_move.get() else { return };
            let Some(e) = e.dyn_ref::<web_sys::MouseEvent>() else { return };
            // A move can land after the panel is gone.
            let Some(docked) = side.try_get_untracked() else { return };
            // Dragging toward the panel's own edge grows it, whichever side it
            // is docked on.
            let dx = if docked == "right" {
                from_x - f64::from(e.client_x())
            } else {
                f64::from(e.client_x()) - from_x
            };
            let parent = node
                .try_get_untracked()
                .flatten()
                .and_then(|d| d.parent_element())
                .map_or_else(|| window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0), |p| {
                    f64::from(p.client_width())
                });
            // Always leave the other half something to be. A panel dragged to
            // fill the window would be the full-page view this exists to
            // replace — and one dragged below MIN_WIDTH has a transcript too
            // narrow to read, which is the same thing from the other end.
            let wanted = (from_w + dx).max(MIN_WIDTH);
            on_width_change.run(wanted.min(parent - 260.0));
        });
        let doc_up: web_sys::EventTarget = document().into();
        listen_dom(&doc_up, "mouseup", None, move |_| drag_up.set(None));
    }

    view! {
        <div
            node_ref=node
            class=move || format!("file-panel {}", side.get())
            style:flex-basis=move || match width.get() {
                // A share of the split, but never below what the file needs —
                // on a small screen a third of the window is not enough to read
                // in.
                None => format!("max({}%, {}px)", DEFAULT_SHARE * 100.0, MIN_WIDTH),
                Some(w) => format!("{w}px"),
            }
        >
            <div class="file-panel-resize" on:mousedown=start></div>
            <button
                class="file-panel-flip"
                data-tip=move || {
                    if side.get() == "right" { "Move to the left" } else { "Move to the right" }
                }
                on:click=move |_| {
                    let next = if side.get_untracked() == "right" { "left" } else { "right" };
                    on_side_change.run(next.to_string());
                }
            >
                "⇄"
            </button>
            {children()}
        </div>
    }
}

/// The map, drawn on a canvas over a live force simulation.
#[component]
pub fn Graph(
    folder: Option<i64>,
    /// Open a node's file over the whole app instead of in the map's own side
    /// panel. Passed when the map itself is confined to a small pane — inside
    /// the advanced layout's workspace — where a second panel opening within
    /// that pane has nowhere to be but cramped. Full-page map keeps its own
    /// side panel, which has room to be one.
    #[prop(optional, into)]
    on_open_file: Option<Callback<(String, i64)>>,
) -> impl IntoView {
    let canvas = NodeRef::<html::Canvas>::new();

    let empty = RwSignal::new(false);
    let legend = RwSignal::new(Vec::<(String, String)>::new());
    let legend_pin = RwSignal::new(None::<String>);
    let legend_focus = RwSignal::new(None::<String>);
    let legend_all = RwSignal::new(false);
    let by_tag = RwSignal::new(stored("map.groupByTag").as_deref() == Some("1"));
    let spread = RwSignal::new("balanced".to_string());
    let repulsion = RwSignal::new("firm".to_string());
    let locked = RwSignal::new(false);
    let show_arrange = RwSignal::new(false);
    let panel = RwSignal::new(None::<Panel>);
    let panel_side = RwSignal::new("right".to_string());
    let panel_width = RwSignal::new(None::<f64>);
    let menu = RwSignal::new(None::<Menu>);
    let edge_hover = RwSignal::new(None::<EdgeHover>);
    let resolving = RwSignal::new(None::<Resolving>);
    // "Separate": pick ideas on the map, then gather them under a main idea.
    let separate = RwSignal::new(false);
    let selected = RwSignal::new(Vec::<i64>::new());
    let separating = RwSignal::new(None::<Separating>);

    let ui = Ui { empty, legend, selected };
    let shared: Shared = SendWrapper::new(Rc::new(RefCell::new(Map::new())));
    shared.borrow_mut().by_tag = by_tag.get_untracked();
    // A copyable handle to the map for everything inside the view. The canvas
    // state is not something a signal can hold, and a move closure in the
    // view would otherwise take the one handle for itself.
    let map_handle = StoredValue::new_local(shared.clone());
    // Read before the first layout: the palette is baked into every node as it
    // is built, so a build before the stylesheet has been read would leave the
    // map in the fallback colours until something rebuilt it.
    shared.borrow_mut().palette = read_palette();

    // The map's settings live here rather than two tabs away in Settings: the
    // spacing between nodes, how conversations are grouped, and whether a node
    // can be dragged. They change the thing on screen, so they sit on it.
    {
        let first = map_handle.get_value();
        leptos::task::spawn_local(async move {
            if let Ok(s) = get_settings().await {
                apply_settings(&first, spread, locked, repulsion, &s);
            }
        });
        let later = map_handle.get_value();
        listen_scoped::<Settings>(SETTINGS_CHANGED, move |s: Settings| {
            apply_settings(&later, spread, locked, repulsion, &s)
        });
    }

    // Anything may change the graph: a new read, a category moved, a theme
    // switched. The same graph again is not laid out again — that reheated the
    // whole simulation.
    {
        let (shared, canvas) = (shared.clone(), canvas);
        on_bus!(CATEGORIES_CHANGED, move |()| build(
            shared.clone(),
            ui,
            canvas,
            folder,
            None
        ));
    }
    {
        let (shared, canvas) = (shared.clone(), canvas);
        on_ideas_changed(move || {
            let (shared, canvas) = (shared.clone(), canvas);
            leptos::task::spawn_local(async move {
                let Ok(data) = load_graph(folder).await else { return };
                let same = shared.borrow().last_graph.as_ref() == Some(&data);
                if same {
                    return;
                }
                build(shared, ui, canvas, folder, Some(data));
            });
        });
    }

    // A theme change is a new palette and, since the colours are baked into
    // every node, a relayout. The map's own canvas is set up after it mounts.
    {
        let shared = map_handle.get_value();
        crate::local::frame(move || {
            watch_resize(shared.clone(), canvas);
            watch_theme(shared.clone(), ui, canvas, folder);
            loop_frame(&shared, canvas);
            on_cleanup({
                let shared = shared.clone();
                move || {
                    if let Some(handle) = shared.borrow_mut().handle.take() {
                        handle.cancel();
                    }
                }
            });
        });
    }

    build(shared.clone(), ui, canvas, folder, None);

    let open_conversation = {
        let panel = panel;
        move |id: i64, flash: Option<i64>| {
            if let Some(cb) = on_open_file {
                cb.run(("conversation".to_string(), id));
                return;
            }
            panel.update(|p| {
                let same = p.as_ref().is_some_and(|p| p.kind == "conversation" && p.id == id);
                *p = if same && flash.is_none() {
                    None
                } else {
                    Some(Panel { kind: "conversation".to_string(), id, flash })
                };
            });
        }
    };

    view! {
        <div
            class=move || {
                if panel.get().is_some() && panel_side.get() == "left" {
                    "split panel-left"
                } else {
                    "split"
                }
            }
            // Any hand on the map may change the picture: it paints until it
            // rests.
            on:pointermove:capture=move |_| map_handle.with_value(wake)
            on:pointerdown:capture=move |_| map_handle.with_value(wake)
            on:pointerup:capture=move |_| map_handle.with_value(wake)
            on:wheel:capture=move |_| map_handle.with_value(wake)
            on:keydown:capture=move |_| map_handle.with_value(wake)
        >
            <div
                class="split-main graph-wrap"
                // Hover ends when the pointer leaves the map — not when it lands
                // on the hover overlay, which is part of the hover state.
                on:mouseleave={
                    let shared = map_handle.get_value();
                    move |_| {
                        let mut map = shared.borrow_mut();
                        map.pan = None;
                        if let Some(drag) = map.drag.take() {
                            if let Some(n) = map.sim.nodes.get_mut(drag) {
                                n.fx = None;
                                n.fy = None;
                            }
                            // Or the layout is left running hot forever, never
                            // coming to rest.
                            map.sim.alpha_target = 0.0;
                        }
                        let pointed = map.hover;
                        release_pin(&mut map, pointed);
                        map.hover = None;
                        edge_hover.set(None);
                        if let Some(c) = canvas.get_untracked() {
                            set_cursor(&c, "");
                        }
                    }
                }
            >
                <canvas
                    node_ref=canvas
                    class="graph"
                    on:mousedown={
                        let shared = map_handle.get_value();
                        move |e: ev::MouseEvent| {
                            // The right button belongs to the context menu.
                            // Letting it through here made a right-press pin a
                            // node and its release run the click path — so
                            // opening the menu also flew the map into the idea
                            // and opened its file underneath the menu.
                            if e.button() != 0 {
                                return;
                            }
                            let Some(c) = canvas.get_untracked() else { return };
                            let (w, h) = (f64::from(c.client_width()), f64::from(c.client_height()));
                            let rect = c.get_bounding_client_rect();
                            let px = f64::from(e.client_x()) - rect.left();
                            let py = f64::from(e.client_y()) - rect.top();
                            let mut map = shared.borrow_mut();
                            // Any deliberate move of the view takes it over from
                            // the animation.
                            cancel_travel(&mut map);
                            map.wake();
                            set_cursor(&c, "grabbing");
                            // With the nodes locked, pressing one is never the
                            // start of a drag. Panning still works, and so does
                            // clicking through.
                            let hit = if map.locked { None } else { node_at(&map, w, h, px, py) };
                            if let Some(hit) = hit {
                                // Pinned while held, so the rest of the map
                                // reorganises around it. Held where it already
                                // is, and the layout left asleep: a press is
                                // usually a click, and waking the simulation for
                                // one flung loose clusters off the map.
                                map.drag = Some(hit);
                                let n = &mut map.sim.nodes[hit];
                                n.fx = Some(n.x);
                                n.fy = Some(n.y);
                                // Drop the hover ring. It is anchored to where
                                // the node was when you pointed at it, so during
                                // a drag it hangs in empty space while the node
                                // moves away.
                                map.hover = None;
                            }
                            map.pan = Some(Pan {
                                x: f64::from(e.client_x()),
                                y: f64::from(e.client_y()),
                                moved: false,
                            });
                        }
                    }
                    on:mousemove={
                        let shared = map_handle.get_value();
                        move |e: ev::MouseEvent| {
                            let Some(c) = canvas.get_untracked() else { return };
                            let (w, h) = (f64::from(c.client_width()), f64::from(c.client_height()));
                            let rect = c.get_bounding_client_rect();
                            let cx = f64::from(e.client_x());
                            let cy = f64::from(e.client_y());
                            let px = cx - rect.left();
                            let py = cy - rect.top();
                            let mut map = shared.borrow_mut();
                            if let Some(drag) = map.drag {
                                set_cursor(&c, "grabbing");
                                let at = to_world(&map, &rect, cx, cy);
                                if let Some(n) = map.sim.nodes.get_mut(drag) {
                                    n.fx = Some(at.x);
                                    n.fy = Some(at.y);
                                }
                                // Same threshold the pan branch uses. Marking
                                // this moved on any motion event at all meant a
                                // click only counted if the pointer held
                                // perfectly still between press and release —
                                // one pixel of tremor, and opening a node
                                // silently did nothing.
                                let moved = map.pan.as_ref().is_some_and(|pan| {
                                    !pan.moved && (cx - pan.x).abs() + (cy - pan.y).abs() > 2.0
                                });
                                if moved {
                                    if let Some(pan) = map.pan.as_mut() {
                                        pan.moved = true;
                                    }
                                    map.sim.alpha_target = 0.3;
                                    map.sim_ended = false;
                                }
                                return;
                            }
                            if let Some(pan) = map.pan {
                                set_cursor(&c, "grabbing");
                                let (dx, dy) = (cx - pan.x, cy - pan.y);
                                let moved = pan.moved || dx.abs() + dy.abs() > 2.0;
                                map.pan = Some(Pan { x: cx, y: cy, moved });
                                map.view.x += dx;
                                map.view.y += dy;
                                // A pan moves every node out from under the
                                // pointer. The hover overlay is anchored to
                                // where its node stood when you pointed at it,
                                // so carrying it through the pan hangs a card in
                                // empty space at the old position.
                                if map.hover.is_some() {
                                    drop_hover(&mut map);
                                }
                                return;
                            }
                            // Pointing works at every zoom. Pulled back far
                            // enough, pointing at a speck draws only the node's
                            // own ring and name, not the card that dims the
                            // whole map.
                            let hit = node_at(&map, w, h, px, py);
                            if hit != map.hover {
                                // Whatever was held still for being pointed at
                                // goes back into the movement of the map, and
                                // the one being pointed at now holds still for
                                // as long as it is being read.
                                let pointed = map.hover;
                                release_pin(&mut map, pointed);
                                map.hover = hit;
                                if let Some(hit) = hit {
                                    if map.drag.is_none() {
                                        let n = &mut map.sim.nodes[hit];
                                        n.fx = Some(n.x);
                                        n.fy = Some(n.y);
                                    }
                                }
                            }
                            if hit.is_some() {
                                set_cursor(&c, "pointer");
                                if edge_hover.get_untracked().is_some() {
                                    edge_hover.set(None);
                                }
                                return;
                            }
                            // A correlation or contradiction line names how two
                            // ideas connect — worth reading on the way past, not
                            // worth a click to find out.
                            let edge = if edges_readable() { edge_at(&map, w, h, px, py) } else { None };
                            if let Some(edge) = edge {
                                let link = &map.sim.links[edge];
                                let next = EdgeHover {
                                    kind: link.kind.clone(),
                                    a: map.sim.nodes[link.source].data.clone(),
                                    b: map.sim.nodes[link.target].data.clone(),
                                    reasoning: link.reasoning.clone(),
                                    x: px,
                                    y: py,
                                };
                                edge_hover.set(Some(next));
                                set_cursor(&c, "pointer");
                            } else {
                                set_cursor(&c, "");
                                if edge_hover.get_untracked().is_some() {
                                    edge_hover.set(None);
                                }
                            }
                        }
                    }
                    on:mouseup={
                        let shared = map_handle.get_value();
                        move |e: ev::MouseEvent| {
                            // A release of any other button is not a click: the
                            // press was never allowed to start a drag or a pan,
                            // and it must not finish one.
                            if e.button() != 0 {
                                return;
                            }
                            let Some(c) = canvas.get_untracked() else { return };
                            let (w, h) = (f64::from(c.client_width()), f64::from(c.client_height()));
                            let rect = c.get_bounding_client_rect();
                            let px = f64::from(e.client_x()) - rect.left();
                            let py = f64::from(e.client_y()) - rect.top();
                            let mut map = shared.borrow_mut();
                            let was_drag = map.pan.is_some_and(|p| p.moved);
                            set_cursor(&c, "");
                            if let Some(drag) = map.drag.take() {
                                // Released back into the simulation rather than
                                // left pinned, so the map keeps behaving like
                                // one thing.
                                if let Some(n) = map.sim.nodes.get_mut(drag) {
                                    n.fx = None;
                                    n.fy = None;
                                }
                                map.sim.alpha_target = 0.0;
                            }
                            map.pan = None;
                            if was_drag {
                                return;
                            }

                            // A node answers a click at every zoom, the same as
                            // it answers hovering.
                            let Some(hit) = node_at(&map, w, h, px, py) else {
                                // A contradiction is the one edge worth
                                // clicking: it is the only thing on the map
                                // that asks the person a question. Checked
                                // before the map is cleared, or the click would
                                // only ever dismiss labels.
                                let edge = if edges_readable() {
                                    edge_at(&map, w, h, px, py)
                                } else {
                                    None
                                };
                                if let Some(edge) = edge {
                                    let link = &map.sim.links[edge];
                                    if link.kind == "contradicts" {
                                        if let (Some(relation_id), Some(a), Some(b)) = (
                                            link.id,
                                            link_source_idea(&map, edge),
                                            link_target_idea(&map, edge),
                                        ) {
                                            let (a_label, b_label) = (
                                                map.sim.nodes[link.source].data.label.clone(),
                                                map.sim.nodes[link.target].data.label.clone(),
                                            );
                                            let reasoning = link.reasoning.clone();
                                            edge_hover.set(None);
                                            resolving.set(Some(Resolving {
                                                relation_id,
                                                a: Side { idea_id: a, claim: a_label },
                                                b: Side { idea_id: b, claim: b_label },
                                                reasoning,
                                            }));
                                            return;
                                        }
                                    }
                                }
                                // Clicking the bare map puts the titles away
                                // again, leaving the view where it is.
                                if map.focus.is_some() {
                                    map.keep_view = true;
                                }
                                map.focus = None;
                                cancel_travel(&mut map);
                                return;
                            };
                            // In "Separate" mode a click picks an idea instead of
                            // opening it. A conversation or a bridge is not an
                            // idea, and answers as it always did.
                            if map.separate {
                                let node = &map.sim.nodes[hit].data;
                                let idea = matches!(node.kind.as_str(), "idea" | "main")
                                    .then_some(node.idea_id)
                                    .flatten();
                                if let Some(idea) = idea {
                                    let mut list = selected.get_untracked();
                                    toggle_selected(&mut list, idea);
                                    map.selected = list.iter().copied().collect();
                                    map.wake();
                                    // Let go of the map before the signal
                                    // wakes whatever reads it.
                                    drop(map);
                                    selected.set(list);
                                    return;
                                }
                            }
                            // Clicking the node already in focus lets go of it.
                            // The view stays where it is: letting go of a thing
                            // is not asking to see the whole map again.
                            if map.focus == Some(hit) {
                                map.keep_view = true;
                                map.focus = None;
                                cancel_travel(&mut map);
                                if panel.get_untracked().is_some() {
                                    panel.set(None);
                                }
                                return;
                            }
                            // The file and the framing are one thing. A node
                            // whose file is already open closes it and stays
                            // where it is — flying the map somewhere while
                            // taking away what you were reading is the worst of
                            // both. Anything else opens and travels together.
                            // A bridge has no file of its own to open,
                            // deliberately: it is the sentence that let two
                            // claims both stand, not a claim.
                            let is_conversation = map.sim.nodes[hit].data.kind == "conversation";
                            let id = if is_conversation {
                                map.sim.nodes[hit].data.session_id
                            } else {
                                map.sim.nodes[hit].data.idea_id
                            };
                            let Some(id) = id else { return };
                            let kind = if is_conversation { "conversation" } else { "idea" };
                            if let Some(cb) = on_open_file {
                                focus_on(&mut map, hit);
                                cb.run((kind.to_string(), id));
                                return;
                            }
                            if panel
                                .get_untracked()
                                .is_some_and(|p| p.kind == kind && p.id == id)
                            {
                                map.focus = None;
                                cancel_travel(&mut map);
                                panel.set(None);
                                return;
                            }
                            focus_on(&mut map, hit);
                            panel.set(Some(Panel {
                                kind: kind.to_string(),
                                id,
                                flash: None,
                            }));
                        }
                    }
                    on:contextmenu={
                        let shared = map_handle.get_value();
                        move |e: ev::MouseEvent| {
                            // The map's own menu, not the browser's. A node
                            // answers here on the same terms as a click, at
                            // every zoom.
                            e.prevent_default();
                            let Some(c) = canvas.get_untracked() else { return };
                            let (w, h) = (f64::from(c.client_width()), f64::from(c.client_height()));
                            let rect = c.get_bounding_client_rect();
                            let px = f64::from(e.client_x()) - rect.left();
                            let py = f64::from(e.client_y()) - rect.top();
                            let map = shared.borrow();
                            if let Some(hit) = node_at(&map, w, h, px, py) {
                                menu.set(Some(Menu {
                                    x: f64::from(e.client_x()),
                                    y: f64::from(e.client_y()),
                                    node: map.sim.nodes[hit].data.clone(),
                                }));
                            }
                        }
                    }
                    on:wheel={
                        let shared = map_handle.get_value();
                        move |e: ev::WheelEvent| {
                            let Some(c) = canvas.get_untracked() else { return };
                            let rect = c.get_bounding_client_rect();
                            let mouse: &ev::MouseEvent = e.unchecked_ref();
                            let px = f64::from(mouse.client_x()) - rect.left() - rect.width() / 2.0;
                            let py = f64::from(mouse.client_y()) - rect.top() - rect.height() / 2.0;
                            let factor = (-e.delta_y() * 0.0015).exp();
                            let mut map = shared.borrow_mut();
                            cancel_travel(&mut map);
                            // Pulling back is a way of saying you are done with
                            // what you were looking at, the same as clicking
                            // away from it. Zooming further in is not — that is
                            // still looking. Neither is pulling back while a
                            // file is open: that is reading one thing and
                            // glancing at where it sits, and dropping the focus
                            // there would leave the open file with nothing lit
                            // on the map.
                            if factor < 1.0
                                && map.focus.is_some()
                                && panel.get_untracked().is_none()
                            {
                                map.focus = None;
                            }
                            // Whatever is under the cursor stays under it, all
                            // the way there.
                            zoom_towards(&mut map, factor, px, py);
                            // The overlay is anchored to where the node was on
                            // screen when it was pointed at. Zooming moves the
                            // node and left the highlight behind, sitting over
                            // empty map — so it goes, the same way it does when
                            // the map is dragged.
                            drop_hover(&mut map);
                        }
                    }
                ></canvas>

                // The map's own zoom, as icons, in the corner opposite the
                // arrange panel. "Fit" used to be a bare text button pinned to
                // the top left — which is exactly where the arrange chip sits,
                // so the one control that gets you back to seeing everything was
                // underneath the one that changes how it is drawn, invisible and
                // unclickable.
                <Show when=move || !empty.get()>
                    <div class="graph-zoom">
                        <button
                            type="button"
                            class="icon-btn"
                            data-tip="Closer"
                            aria-label="Zoom in"
                            on:click={
                                let shared = map_handle.get_value();
                                move |_| {
                                    let mut map = shared.borrow_mut();
                                    zoom_by(&mut map, ZOOM_STEP);
                                    map.wake();
                                }
                            }
                        >
                            <IconZoomIn />
                        </button>
                        <button
                            type="button"
                            class="icon-btn"
                            data-tip="Further back"
                            aria-label="Zoom out"
                            on:click={
                                let shared = map_handle.get_value();
                                move |_| {
                                    let mut map = shared.borrow_mut();
                                    zoom_by(&mut map, 1.0 / ZOOM_STEP);
                                    map.wake();
                                }
                            }
                        >
                            <IconZoomOut />
                        </button>
                        <button
                            type="button"
                            class="icon-btn"
                            data-tip="Frame everything"
                            aria-label="Frame everything"
                            on:click={
                                let shared = map_handle.get_value();
                                move |_| {
                                    let (w, h) = canvas_size(&canvas);
                                    let mut map = shared.borrow_mut();
                                    cancel_travel(&mut map);
                                    map.focus = None;
                                    drop_hover(&mut map);
                                    fit_view(&mut map, w, h);
                                    map.sim.alpha = 0.4;
                                    map.sim_ended = false;
                                    map.wake();
                                }
                            }
                        >
                            <IconFit />
                        </button>
                    </div>
                </Show>

                <Show when=move || !empty.get()>
                    <div class="graph-arrange">
                        <div class="hy-map-row">
                            <button
                                type="button"
                                class=move || {
                                    if show_arrange.get() {
                                        "graph-arrange-btn on"
                                    } else {
                                        "graph-arrange-btn"
                                    }
                                }
                                aria-expanded=move || show_arrange.get().to_string()
                                on:click=move |_| show_arrange.update(|v| *v = !*v)
                            >
                                "Arrange"
                            </button>
                            // Picking ideas to gather under a main idea. A mode,
                            // so a click can mean "open it" the rest of the time.
                            <button
                                type="button"
                                class=move || {
                                    if separate.get() { "graph-arrange-btn on" } else { "graph-arrange-btn" }
                                }
                                aria-pressed=move || separate.get().to_string()
                                data-tip=move || t("map_main_separate_tip")
                                on:click={
                                    let shared = map_handle.get_value();
                                    move |_| {
                                        let on = !separate.get_untracked();
                                        separate.set(on);
                                        {
                                            let mut map = shared.borrow_mut();
                                            map.separate = on;
                                            map.wake();
                                        }
                                        // Leaving the mode drops what was picked.
                                        if !on {
                                            set_picks(&shared, selected, Vec::new());
                                        }
                                    }
                                }
                            >
                                {move || t("map_main_separate")}
                            </button>
                        </div>
                        <Show when=move || show_arrange.get()>
                            <div class="graph-arrange-panel">
                                <p class="graph-arrange-head">"Spacing"</p>
                                <div class="graph-arrange-row">
                                    {MAP_SPREADS
                                        .iter()
                                        .map(|m| {
                                            let (value, label, blurb) = *m;
                                            view! {
                                                <button
                                                    type="button"
                                                    class=move || {
                                                        (spread.get() == value).then_some("on")
                                                    }
                                                    title=blurb
                                                    on:click={
                                                        let value = value.to_string();
                                                        move |_| {
                                                            leptos::task::spawn_local({
                                                                let value = value.clone();
                                                                async move {
                                                                    if let Ok(st) = get_settings().await {
                                                                        let next = Settings {
                                                                            map_spread: value,
                                                                            ..st
                                                                        };
                                                                        let _ = save_settings(&next).await;
                                                                    }
                                                                }
                                                            });
                                                        }
                                                    }
                                                >
                                                    {label}
                                                </button>
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </div>
                                <p class="graph-arrange-head">"Notes"</p>
                                <div class="graph-arrange-row">
                                    <button
                                        type="button"
                                        class=move || (!by_tag.get()).then_some("on")
                                        on:click={
                                            let shared = map_handle.get_value();
                                            move |_| {
                                                store("map.groupByTag", "0");
                                                by_tag.set(false);
                                                shared.borrow_mut().by_tag = false;
                                                build(shared.clone(), ui, canvas, folder, None);
                                            }
                                        }
                                    >
                                        "As they are"
                                    </button>
                                    <button
                                        type="button"
                                        class=move || by_tag.get().then_some("on")
                                        title="Put notes of the same category together"
                                        on:click={
                                            let shared = map_handle.get_value();
                                            move |_| {
                                                store("map.groupByTag", "1");
                                                by_tag.set(true);
                                                shared.borrow_mut().by_tag = true;
                                                build(shared.clone(), ui, canvas, folder, None);
                                            }
                                        }
                                    >
                                        "Grouped by category"
                                    </button>
                                </div>
                                <Show when=move || by_tag.get()>
                                    <p class="graph-arrange-head">"Other notes' ideas"</p>
                                    <div class="graph-arrange-row">
                                        {MAP_FAMILY_REPULSIONS
                                            .iter()
                                            .map(|m| {
                                                let value = m.value;
                                                view! {
                                                    <button
                                                        type="button"
                                                        class=move || {
                                                            (repulsion.get() == value).then_some("on")
                                                        }
                                                        title=m.blurb
                                                        on:click={
                                                            let value = value.to_string();
                                                            move |_| {
                                                                leptos::task::spawn_local({
                                                                    let value = value.clone();
                                                                    async move {
                                                                        if let Ok(st) = get_settings().await {
                                                                            let next = Settings {
                                                                                map_family_repulsion: value,
                                                                                ..st
                                                                            };
                                                                            let _ = save_settings(&next).await;
                                                                        }
                                                                    }
                                                                });
                                                            }
                                                        }
                                                    >
                                                        {m.label}
                                                    </button>
                                                }
                                            })
                                            .collect::<Vec<_>>()}
                                    </div>
                                </Show>
                                <p class="graph-arrange-head">"Moving the nodes"</p>
                                <div class="graph-arrange-row">
                                    <button
                                        type="button"
                                        class=move || (!locked.get()).then_some("on")
                                        title="Push nodes around; a force layout reorganises around the one you hold"
                                        on:click=move |_| {
                                            leptos::task::spawn_local(async move {
                                                if let Ok(st) = get_settings().await {
                                                    let next = Settings { map_lock_nodes: false, ..st };
                                                    let _ = save_settings(&next).await;
                                                }
                                            });
                                        }
                                    >
                                        "Free"
                                    </button>
                                    <button
                                        type="button"
                                        class=move || locked.get().then_some("on")
                                        title="Nothing can be dragged out of place — the layout stays exactly as drawn"
                                        on:click=move |_| {
                                            leptos::task::spawn_local(async move {
                                                if let Ok(st) = get_settings().await {
                                                    let next = Settings { map_lock_nodes: true, ..st };
                                                    let _ = save_settings(&next).await;
                                                }
                                            });
                                        }
                                    >
                                        "Locked"
                                    </button>
                                </div>
                            </div>
                        </Show>
                    </div>
                </Show>

                // The picks made in "Separate" mode, and what to do with them. A
                // floating bar like the zoom buttons: over the map, out of the
                // way of the ideas being picked.
                <Show when=move || separate.get() && !empty.get()>
                    <div class="hy-map-bar" role="toolbar">
                        <span class="hy-bar-count">
                            {move || {
                                let n = selected.with(Vec::len);
                                if n == 0 { t("map_main_pick") } else { tv("map_main_selected", &[("n", &n)]) }
                            }}
                        </span>
                        <button
                            type="button"
                            class="btn on"
                            disabled=move || selected.with(Vec::is_empty)
                            on:click=move |_| {
                                let ids = selected.get_untracked();
                                let refs = map_handle
                                    .with_value(|shared| refs_of(&shared.borrow().sim.nodes, &ids));
                                separating.set(Some(Separating::Gather(refs)));
                            }
                        >
                            {move || t("map_main_gather")}
                        </button>
                        <button
                            type="button"
                            class="btn"
                            disabled=move || selected.with(Vec::is_empty)
                            on:click=move |_| {
                                let among = selected.get_untracked();
                                let titles =
                                    map_handle.with_value(|shared| idea_refs(&shared.borrow().sim.nodes));
                                separating.set(Some(Separating::Suggest { among, titles }));
                            }
                        >
                            {move || t("map_main_suggest")}
                        </button>
                        <button
                            type="button"
                            class="btn"
                            on:click={
                                let shared = map_handle.get_value();
                                move |_| {
                                    separate.set(false);
                                    {
                                        let mut map = shared.borrow_mut();
                                        map.separate = false;
                                        map.wake();
                                    }
                                    set_picks(&shared, selected, Vec::new());
                                }
                            }
                        >
                            {move || t("map_main_cancel")}
                        </button>
                    </div>
                </Show>

                {move || {
                    separating
                        .get()
                        .map(|what| {
                            let spent = Callback::new({
                                let shared = map_handle.get_value();
                                move |_: i64| set_picks(&shared, selected, Vec::new())
                            });
                            let close = Callback::new(move |()| separating.set(None));
                            match what {
                                Separating::Gather(refs) => view! {
                                    <GatherSheet
                                        selected=refs
                                        folder=folder
                                        on_done=Callback::new(move |id: i64| {
                                            spent.run(id);
                                            separating.set(None);
                                        })
                                        on_close=close
                                    />
                                }
                                .into_any(),
                                Separating::Suggest { among, titles } => view! {
                                    <SuggestSheet
                                        among=Some(among)
                                        folder=folder
                                        titles=titles
                                        on_done=spent
                                        on_close=close
                                    />
                                }
                                .into_any(),
                            }
                        })
                }}

                <Show when=move || empty.get()>
                    <p class="empty graph-empty">
                        "Nothing mapped yet. Have a conversation and press Make note."
                    </p>
                </Show>

                // The hovered node's name is drawn on the canvas beside it —
                // the card that used to pin itself to a corner of the screen
                // said the same thing twice, and stayed long after the pointer
                // had moved on.

                <div class=move || if legend_all.get() { "graph-key all" } else { "graph-key" }>
                    <span class="conv-key">
                        // A note (its source session, kind "conversation" in
                        // the map's data) is drawn hollow, so its key swatch
                        // is too.
                        <i style="background: transparent; border: 2px solid var(--accent)"></i>
                        " note"
                    </span>
                    // Every category can be reached, but only the first few are
                    // listed until asked — a pinned one always stays in view.
                    {move || {
                        let all = legend_all.get();
                        let pin = legend_pin.get();
                        let focus = legend_focus.get();
                        legend
                            .get()
                            .into_iter()
                            .enumerate()
                            .filter(|(i, (name, _))| {
                                all || *i < LEGEND_SHOWN || pin.as_deref() == Some(name.as_str())
                            })
                            .map(|(_, (name, color))| {
                                let key = name.clone();
                                let picked = pin.as_deref() == Some(key.as_str());
                                let previewed = focus.as_deref() == Some(key.as_str());
                                let shown = StoredValue::new(name.clone());
                                view! {
                                    <button
                                        type="button"
                                        class=if picked {
                                            "on pinned"
                                        } else if previewed {
                                            "on"
                                        } else {
                                            ""
                                        }
                                        aria-pressed=picked.to_string()
                                        on:click={
                                            let key = key.clone();
                                            let shared = map_handle.get_value();
                                            move |_| {
                                                let next = if legend_pin.get_untracked().as_deref()
                                                    == Some(key.as_str())
                                                {
                                                    None
                                                } else {
                                                    Some(key.clone())
                                                };
                                                // The canvas reads the pin from the
                                                // map, so the two move together.
                                                {
                                                    let mut map = shared.borrow_mut();
                                                    map.legend_pin = next.clone();
                                                    map.wake();
                                                }
                                                legend_pin.set(next);
                                            }
                                        }
                                        on:mouseenter={
                                            let key = key.clone();
                                            let shared = map_handle.get_value();
                                            move |_| {
                                                {
                                                    let mut map = shared.borrow_mut();
                                                    map.legend_hover = Some(key.clone());
                                                    map.wake();
                                                }
                                                legend_focus.set(Some(key.clone()))
                                            }
                                        }
                                        on:mouseleave={
                                            let shared = map_handle.get_value();
                                            move |_| {
                                                {
                                                    let mut map = shared.borrow_mut();
                                                    map.legend_hover = None;
                                                    map.wake();
                                                }
                                                legend_focus.set(None)
                                            }
                                        }
                                    >
                                        <i style=format!("background: {color}")></i>
                                        " "
                                        {shown.get_value()}
                                    </button>
                                }
                            })
                            .collect::<Vec<_>>()
                    }}
                    {move || {
                        (legend.with(Vec::len) > LEGEND_SHOWN)
                            .then(|| {
                                view! {
                                    <button
                                        type="button"
                                        class="more"
                                        on:click=move |_| legend_all.update(|a| *a = !*a)
                                    >
                                        {move || {
                                            if legend_all.get() {
                                                "show fewer".to_string()
                                            } else {
                                                format!(
                                                    "and {} more",
                                                    legend.with(Vec::len).saturating_sub(LEGEND_SHOWN),
                                                )
                                            }
                                        }}
                                    </button>
                                }
                            })
                    }}
                </div>

                {move || {
                    menu.get()
                        .map(|m| {
                            let items = menu_items(
                                &m,
                                map_handle.get_value(),
                                ui,
                                canvas,
                                folder,
                                panel,
                            );
                            view! {
                                <ContextMenu
                                    x=m.x
                                    y=m.y
                                    items=items
                                    on_close=Callback::new(move |()| menu.set(None))
                                />
                            }
                        })
                }}

                {move || {
                    edge_hover.get().map(|e| view! {
                        <div
                            class="relation-popup"
                            style:left=format!("{}px", e.x)
                            style:top=format!("{}px", e.y)
                        >
                            <div class=format!("relation-kind {}", e.kind)>
                                {if e.kind == "contradicts" {
                                    "Contradiction"
                                } else if e.kind == "walkback" {
                                    "Walk-back"
                                } else {
                                    "Related"
                                }}
                            </div>
                            <div class="relation-side">{e.a.label.clone()}</div>
                            <div class="relation-side">{e.b.label.clone()}</div>
                            // Captured when the pair was judged, not
                            // reconstructed now — the only moment anything knew.
                            // Absent on the older links, and on the ones drawn
                            // from a similarity score alone.
                            {e.reasoning
                                .clone()
                                .filter(|r| !r.is_empty())
                                .map(|r| view! { <div class="relation-why">{r}</div> })}
                            // Otherwise the line is only ever a complaint. Said
                            // here because this is the moment somebody is
                            // looking at it.
                            {(e.kind == "contradicts")
                                .then(|| view! { <div class="relation-do">"Click to resolve it"</div> })}
                            {(e.kind == "walkback")
                                .then(|| {
                                    view! {
                                        <div class="relation-do">
                                            "You were unsure — both ideas stay"
                                        </div>
                                    }
                                })}
                        </div>
                    })
                }}

                {move || {
                    resolving.get().map(|r| view! {
                        <Resolve
                            a=r.a
                            b=r.b
                            relation_id=r.relation_id
                            // An empty string is what the sheet reads as "no
                            // reason was recorded", which is what a missing one
                            // means here.
                            reasoning=r.reasoning.clone().unwrap_or_default()
                            // On the map, in its corner: the two nodes it is
                            // about are lit behind it, and a sheet over
                            // everything hid the very pair being argued about.
                            docked=true
                            on_close=Callback::new(move |()| resolving.set(None))
                            on_changed=Callback::new({
                                let shared = map_handle.get_value();
                                move |()| build(shared.clone(), ui, canvas, folder, None)
                            })
                        />
                    })
                }}
            </div>

            {move || {
                if on_open_file.is_some() {
                    return ().into_any();
                }
                let Some(p) = panel.get() else { return ().into_any() };
                let side_signal = Signal::derive(move || panel_side.get());
                let width_signal = Signal::derive(move || panel_width.get());
                let shut = Callback::new(move |()| panel.set(None));
                view! {
                    <NodePanel
                        side=side_signal
                        on_side_change=Callback::new(move |s: String| panel_side.set(s))
                        width=width_signal
                        on_width_change=Callback::new(move |w: f64| panel_width.set(Some(w)))
                    >
                        {if p.kind == "idea" {
                            let open = open_conversation;
                            view! {
                                <IdeaFile
                                    idea_id=p.id
                                    on_open_conversation=Callback::new(move |(id, flash): (
                                        i64,
                                        Option<i64>,
                                    )| open(id, flash))
                                    on_close=shut
                                />
                            }
                                .into_any()
                        } else {
                            match p.flash {
                                // An idea's words to flash, when the file was
                                // opened from a citation.
                                Some(flash) => {
                                    view! {
                                        <ConversationFile
                                            session_id=p.id
                                            highlight_idea=flash
                                            on_close=shut
                                        />
                                    }
                                        .into_any()
                                }
                                None => {
                                    view! { <ConversationFile session_id=p.id on_close=shut /> }
                                        .into_any()
                                }
                            }
                        }}
                    </NodePanel>
                }
                    .into_any()
            }}
        </div>
    }
}

/// Replace the ideas picked in "Separate" mode: the canvas's copy and the
/// toolbar's, together, and the map woken to draw the rings.
fn set_picks(shared: &Shared, selected: RwSignal<Vec<i64>>, list: Vec<i64>) {
    {
        let mut map = shared.borrow_mut();
        map.selected = list.iter().copied().collect();
        map.wake();
    }
    // After the borrow is let go: setting the signal wakes what reads the map.
    selected.set(list);
}

/// The idea at one end of a contradiction, where the link's source is that end.
fn link_source_idea(map: &Map, edge: usize) -> Option<i64> {
    map.sim.nodes.get(map.sim.links[edge].source).and_then(|n| n.data.idea_id)
}

/// And at the other.
fn link_target_idea(map: &Map, edge: usize) -> Option<i64> {
    map.sim.nodes.get(map.sim.links[edge].target).and_then(|n| n.data.idea_id)
}

/// The right-click menu for one node.
fn menu_items(
    m: &Menu,
    shared: Shared,
    ui: Ui,
    canvas: NodeRef<html::Canvas>,
    folder: Option<i64>,
    panel: RwSignal<Option<Panel>>,
) -> Vec<MenuItem> {
    let rebuild = {
        let (shared, ui, canvas) = (shared.clone(), ui, canvas);
        move || build(shared.clone(), ui, canvas, folder, None)
    };
    if m.node.kind == "conversation" {
        let Some(id) = m.node.session_id else { return Vec::new() };
        // A note's log is not a conversation: it is filed, set aside and deleted
        // through the note. What it has is the note, and a read.
        if let Some(note) = m.node.note_id {
            let again = {
                let rebuild = rebuild.clone();
                crate::local::cb(move |()| {
                    let rebuild = rebuild.clone();
                    leptos::task::spawn_local(async move {
                        let _ = reextract_session(id).await;
                        rebuild();
                    });
                })
            };
            return vec![
                MenuItem::new(
                    t("note_open_source"),
                    crate::local::cb(move |()| OPEN_NOTE.with(|b| b.emit(note))),
                ),
                MenuItem::new("Read it again", again).confirm("Yes, read it again"),
            ];
        }
        let archive = {
            let rebuild = rebuild.clone();
            crate::local::cb(move |()| {
                let rebuild = rebuild.clone();
                leptos::task::spawn_local(async move {
                    let _ = set_session_archived(id, true).await;
                    rebuild();
                });
            })
        };
        let remove = {
            let rebuild = rebuild.clone();
            crate::local::cb(move |()| {
                let rebuild = rebuild.clone();
                leptos::task::spawn_local(async move {
                    let _ = delete_session(id).await;
                    let _ = panel.try_set(None);
                    rebuild();
                });
            })
        };
        // No "Read it again": a conversation is not read on its own.
        vec![
            MenuItem::new("Archive it", archive).confirm("Yes, archive it"),
            MenuItem::new("Delete it", remove).confirm("Yes, delete it").danger(),
        ]
    } else {
        let Some(id) = m.node.idea_id else { return Vec::new() };
        let remove = crate::local::cb(move |()| {
            let rebuild = rebuild.clone();
            leptos::task::spawn_local(async move {
                let _ = delete_idea(id).await;
                let _ = panel.try_set(None);
                rebuild();
            });
        });
        let label = if m.node.kind == "main" { t("map_main_delete") } else { "Delete this idea".to_string() };
        vec![MenuItem::new(label, remove).confirm("Yes, delete it").danger()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A point standing in for a node when measuring.
    fn pt(x: f64, y: f64) -> Pt {
        Pt { x, y }
    }

    #[test]
    fn a_point_off_a_line_measures_its_perpendicular() {
        let line = [pt(0.0, 0.0), pt(10.0, 0.0)];
        assert!((polyline_distance(&line, 5.0, 3.0) - 3.0).abs() < 1e-9);
        // Past the end, the nearest point is the corner rather than the line's
        // infinite continuation.
        assert!((polyline_distance(&line, 13.0, 4.0) - 5.0).abs() < 1e-9);
        assert!((polyline_distance(&[pt(2.0, 2.0)], 2.0, 5.0) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_cubic_curve_starts_where_it_is_told_and_ends_where_it_is_told() {
        let (a, b) = (pt(0.0, 0.0), pt(30.0, 0.0));
        let curve = sample_cubic(a, pt(10.0, 10.0), pt(20.0, 10.0), b, 24);
        assert_eq!(curve.first(), Some(&a));
        assert!((curve.last().unwrap().x - b.x).abs() < 1e-9);
        // Symmetric control points bulge the curve by half their height.
        let middle = curve[12];
        assert!((middle.x - 15.0).abs() < 1e-9);
        assert!((middle.y - 7.5).abs() < 1e-9);
    }

    #[test]
    fn a_conversation_pays_for_one_ring_per_nine_ideas() {
        let base = system_radius(CONVERSATION_RADIUS, 0);
        assert!((base - (CONVERSATION_RADIUS + OBSIDIAN_LINK + 24.0)).abs() < 1e-9);
        // Nine ideas still fit the first ring; the tenth asks for a second, and
        // the nineteenth for a third.
        assert_eq!(system_radius(CONVERSATION_RADIUS, 9), base);
        assert!((system_radius(CONVERSATION_RADIUS, 10) - (base + 62.0)).abs() < 1e-9);
        assert!((system_radius(CONVERSATION_RADIUS, 19) - (base + 2.0 * 62.0)).abs() < 1e-9);
    }

    #[test]
    fn a_drawn_radius_follows_the_zoom_exactly() {
        let wide = drawn_radius(IDEA_RADIUS, 1.0, 900.0);
        assert!((wide - IDEA_RADIUS * 0.85).abs() < 1e-9);
        // Twice the zoom, twice the radius — the gap between nodes grows at
        // the same rate, which is the whole point.
        assert!((drawn_radius(IDEA_RADIUS, 2.0, 900.0) - wide * 2.0).abs() < 1e-9);
        // In a panel the same nodes are smaller.
        assert!(drawn_radius(IDEA_RADIUS, 1.0, 400.0) < wide);
    }

    #[test]
    fn groups_are_packed_clear_of_each_other_and_inside_their_own_disc() {
        let radii = vec![CONVERSATION_RADIUS; 4];
        let groups = vec![
            (
                "project".to_string(),
                vec![
                    GroupSpot { conv: 0, ideas: vec![10, 11, 12] },
                    GroupSpot { conv: 1, ideas: vec![13] },
                ],
            ),
            ("story".to_string(), vec![GroupSpot { conv: 2, ideas: vec![14, 15] }]),
            ("work".to_string(), vec![GroupSpot { conv: 3, ideas: Vec::new() }]),
        ];
        let plan = pack_group_targets(&groups, &radii);
        assert_eq!(plan.discs.len(), 3, "one disc per category");
        // No disc reaches inside another, by the gap the separating force
        // leaves between them.
        for (i, a) in plan.discs.iter().enumerate() {
            for b in plan.discs.iter().skip(i + 1) {
                let gap = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt() - a.r - b.r;
                assert!(gap >= GROUP_GAP - 1e-6, "{} and {} stand {gap} apart", a.key, b.key);
            }
        }
        // Every conversation, and every idea it was given, sits inside its own
        // disc — which is the whole promise the ring drawn round it makes.
        for (key, members) in &groups {
            let disc = plan.discs.iter().find(|d| d.key == *key).expect("a disc per group");
            for spot in members {
                for node in std::iter::once(spot.conv).chain(spot.ideas.iter().copied()) {
                    let at = plan.at.get(&node).expect("every member placed");
                    let d = ((at.x - disc.x).powi(2) + (at.y - disc.y).powi(2)).sqrt();
                    assert!(d <= disc.r, "node {node} sits {d} out, in {}", disc.r);
                }
            }
        }
        assert!(plan.at.len() == 10, "four conversations and six ideas");
        assert!(plan.reach > 0.0);
    }

    /// A node standing in for one of the map's own, without the backend.
    fn node(id: &str, kind: &str, x: f64, y: f64) -> Node {
        Node {
            data: GraphNode {
                id: id.to_string(),
                kind: kind.to_string(),
                label: id.to_string(),
                weight: 1.0,
                session_id: None,
                idea_id: None,
                answer_id: None,
                between: None,
                tag: String::new(),
                date: String::new(),
                shared: false,
                just_revised: false,
                imported: false,
                quality: None,
                note_id: None,
            },
            r: IDEA_RADIUS,
            short: String::new(),
            color: String::new(),
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            fx: None,
            fy: None,
        }
    }

    #[test]
    fn a_tick_decays_alpha_by_its_own_step() {
        let mut sim = Sim::new(vec![node("a", "idea", 0.0, 0.0)], Vec::new(), Grouping::default());
        sim.alpha = 1.0;
        sim.tick(1.0);
        // `alpha += (alphaTarget - alpha) * alphaDecay`, once per tick.
        assert!((sim.alpha - 0.98).abs() < 1e-12);
        sim.tick(1.0);
        assert!((sim.alpha - 0.98 * 0.98).abs() < 1e-12);
    }

    /// What makes a 144 Hz display and a 60 Hz one settle at the same speed.
    #[test]
    fn a_step_split_in_two_cools_the_map_as_much_as_the_whole_step() {
        let mut sim = Sim::new(vec![node("a", "idea", 0.0, 0.0)], Vec::new(), Grouping::default());
        sim.alpha = 1.0;
        sim.tick(0.5);
        sim.tick(0.5);
        assert!((sim.alpha - 0.98).abs() < 1e-12);
        // No time passed, so nothing happens.
        sim.tick(0.0);
        assert!((sim.alpha - 0.98).abs() < 1e-12);
    }

    #[test]
    fn a_long_frame_is_taken_in_steps_of_about_a_tick() {
        // 144 Hz, 60 Hz with its jitter, 30 Hz and a stall at the cap.
        assert_eq!(strides(0.4167), 1);
        assert_eq!(strides(1.0003), 1);
        assert_eq!(strides(2.0), 2);
        assert_eq!(strides(6.0), 6);
    }

    #[test]
    fn a_pinned_node_is_held_where_it_was_put_and_loses_its_push() {
        let mut pinned = node("pinned", "idea", 40.0, 40.0);
        pinned.fx = Some(40.0);
        pinned.fy = Some(40.0);
        let mut sim = Sim::new(
            vec![pinned, node("free", "idea", 0.0, 0.0)],
            Vec::new(),
            Grouping::default(),
        );
        for _ in 0..40 {
            sim.tick(1.0);
        }
        assert_eq!((sim.nodes[0].x, sim.nodes[0].y), (40.0, 40.0));
        assert_eq!((sim.nodes[0].vx, sim.nodes[0].vy), (0.0, 0.0));
        // The node left to the forces is pushed off the origin and kept in the
        // map by the origin springs.
        assert!(sim.nodes[1].x.abs() > 1.0 || sim.nodes[1].y.abs() > 1.0);
    }

    #[test]
    fn a_bridge_sits_between_the_two_ideas_it_joins() {
        let mut a = node("a", "idea", 0.0, 0.0);
        a.data.idea_id = Some(1);
        let mut b = node("b", "idea", 100.0, 40.0);
        b.data.idea_id = Some(2);
        let mut bridge = node("bridge", "bridge", 0.0, 0.0);
        bridge.data.between = Some((1, 2));
        let mut nodes = vec![a, b, bridge];
        let moons = moons_of(&nodes);
        assert_eq!(moons.len(), 1);
        settle_moons(&mut nodes, &moons, None);
        assert!((nodes[2].x - 50.0).abs() < 1e-9);
        assert!((nodes[2].y - 20.0).abs() < 1e-9);
        // Pinned, so neither the simulation nor a drag can pull it off its pair.
        assert_eq!((nodes[2].fx, nodes[2].fy), (Some(50.0), Some(20.0)));
    }

    #[test]
    fn easing_takes_the_same_time_at_any_refresh_rate() {
        // One second of a 0.18-per-sixtieth easing, however it is chopped up.
        let whole = 1.0 - (0..60).fold(1.0f64, |left, _| left * (1.0 - ease(0.18, 1.0 / 60.0)));
        let coarse = 1.0 - (0..10).fold(1.0f64, |left, _| left * (1.0 - ease(0.18, 1.0 / 10.0)));
        assert!((whole - coarse).abs() < 1e-9);
        assert!(whole > 0.99);
    }

    // ---- main ideas ------------------------------------------------------

    /// A main idea standing in for one of the map's own: idea id `idea`.
    fn main_idea(id: &str, idea: i64, weight: f64, x: f64, y: f64) -> Node {
        let mut n = node(id, "main", x, y);
        n.data.idea_id = Some(idea);
        n.data.weight = weight;
        n.r = main_radius(weight);
        n
    }

    fn spark(id: &str, idea: i64, x: f64, y: f64) -> Node {
        let mut n = node(id, "idea", x, y);
        n.data.idea_id = Some(idea);
        n
    }

    /// The line from a spark to the main idea it sits under.
    fn holds(spark: usize, main: usize) -> Link {
        Link { source: spark, target: main, id: None, kind: "holds".to_string(), reasoning: None }
    }

    #[test]
    fn a_holds_link_is_short_and_stiff_and_the_others_are_as_they_were() {
        assert!(link_distance_of("holds") < OBSIDIAN_LINK);
        assert_eq!(link_distance_of("from"), OBSIDIAN_LINK);
        assert_eq!(link_distance_of("related"), OBSIDIAN_LINK);
        assert_eq!(link_distance_of("bridges"), MOON_ORBIT);
        let sim = Sim::new(
            vec![spark("s", 1, 0.0, 0.0), main_idea("m", 2, 2.0, 30.0, 0.0)],
            vec![holds(0, 1)],
            Grouping::default(),
        );
        assert_eq!(sim.link_strength[0], HOLDS_LINK_STRENGTH);
        assert!(HOLDS_LINK_STRENGTH > OBSIDIAN_LINK_STRENGTH);
        assert_eq!(sim.link_distance[0], HOLDS_LINK);
    }

    #[test]
    fn a_main_idea_pushes_harder_and_keeps_more_room_than_an_idea() {
        let (m, s) = (main_idea("m", 1, 3.0, 0.0, 0.0), spark("s", 2, 0.0, 0.0));
        assert!(charge_of(&m) < charge_of(&s), "charge is negative: more negative pushes harder");
        assert!(collide_of(&m) > collide_of(&s));
        // A bridge is still tethered: no push of its own.
        assert_eq!(charge_of(&node("b", "bridge", 0.0, 0.0)), 0.0);
    }

    #[test]
    fn a_main_idea_is_larger_than_an_idea_and_grows_with_what_it_gathers() {
        assert!(main_radius(1.0) > IDEA_RADIUS);
        assert!(main_radius(5.0) > main_radius(2.0));
        // A weight under one (a bad figure) still gives a real radius.
        assert_eq!(main_radius(0.0), main_radius(1.0));
        assert!(main_radius(f64::from(u8::MAX)).is_finite());
    }

    #[test]
    fn sparks_gather_round_their_main_idea_without_positions_of_their_own() {
        // Everything on the same point: no embeddings, no earlier layout.
        let mut nodes = vec![main_idea("m", 10, 4.0, 0.0, 0.0)];
        let mut links = Vec::new();
        for i in 0..3 {
            nodes.push(spark(&format!("s{i}"), i64::from(i), 0.0, 0.0));
            links.push(holds(i as usize + 1, 0));
        }
        let mut sim = Sim::new(nodes, links, Grouping::default());
        for _ in 0..400 {
            sim.tick(1.0);
        }
        assert!(sim.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite()));
        for s in &sim.nodes[1..] {
            let d = ((s.x - sim.nodes[0].x).powi(2) + (s.y - sim.nodes[0].y).powi(2)).sqrt();
            assert!(d < OBSIDIAN_LINK, "a spark stays inside an ordinary link's length: {d}");
            assert!(d > sim.nodes[0].r * 0.5, "and is not on top of the main idea: {d}");
        }
    }

    #[test]
    fn a_main_idea_over_a_main_idea_is_the_hub_of_hubs() {
        // Two main ideas with two sparks each, both under one higher main idea.
        let mut nodes = vec![main_idea("top", 100, 3.0, 0.0, 0.0)];
        let mut links = Vec::new();
        for (m, name) in [(1usize, "a"), (4, "b")] {
            nodes.push(main_idea(name, 10 + m as i64, 3.0, 0.0, 0.0));
            links.push(holds(m, 0));
            for k in 0..2 {
                nodes.push(spark(&format!("{name}{k}"), 20 + m as i64 + k, 0.0, 0.0));
                links.push(holds(nodes.len() - 1, m));
            }
        }
        let mut sim = Sim::new(nodes, links, Grouping::default());
        for _ in 0..500 {
            sim.tick(1.0);
        }
        assert!(sim.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite()));
        let dist = |a: usize, b: usize| {
            ((sim.nodes[a].x - sim.nodes[b].x).powi(2) + (sim.nodes[a].y - sim.nodes[b].y).powi(2)).sqrt()
        };
        // Each branch's main idea sits closer to its own sparks than to the
        // other branch's.
        assert!(dist(1, 2) < dist(1, 5), "{} vs {}", dist(1, 2), dist(1, 5));
        assert!(dist(4, 5) < dist(4, 2));
    }

    #[test]
    fn a_new_main_idea_starts_in_the_middle_of_its_sparks() {
        let mut nodes = vec![
            main_idea("m", 9, 4.0, 999.0, -999.0),
            spark("a", 1, 0.0, 0.0),
            spark("b", 2, 60.0, 0.0),
            spark("c", 3, 30.0, 90.0),
        ];
        let links = vec![holds(1, 0), holds(2, 0), holds(3, 0)];
        seed_mains(&mut nodes, &links, &[true, false, false, false]);
        assert!((nodes[0].x - 30.0).abs() < 1e-9);
        assert!((nodes[0].y - 30.0).abs() < 1e-9);
        // The sparks are not moved.
        assert_eq!((nodes[1].x, nodes[2].x), (0.0, 60.0));
    }

    #[test]
    fn a_main_idea_that_was_laid_out_before_stays_where_it_is() {
        let mut nodes = vec![main_idea("m", 9, 2.0, 500.0, 500.0), spark("a", 1, 0.0, 0.0)];
        seed_mains(&mut nodes, &[holds(1, 0)], &[false, false]);
        assert_eq!((nodes[0].x, nodes[0].y), (500.0, 500.0));
    }

    #[test]
    fn a_main_idea_over_main_ideas_is_placed_after_them() {
        let mut nodes = vec![
            main_idea("top", 9, 3.0, 800.0, 800.0),
            main_idea("low", 8, 2.0, -800.0, -800.0),
            spark("a", 1, 10.0, 20.0),
        ];
        // `top` is listed first but holds `low`, which holds `a`.
        let links = vec![holds(1, 0), holds(2, 1)];
        seed_mains(&mut nodes, &links, &[true, true, false]);
        assert_eq!((nodes[1].x, nodes[1].y), (10.0, 20.0));
        assert_eq!((nodes[0].x, nodes[0].y), (10.0, 20.0));
    }

    #[test]
    fn a_main_idea_with_no_sparks_keeps_the_position_it_was_given_and_does_not_block_the_rest() {
        let mut nodes = vec![
            main_idea("top", 9, 2.0, 5.0, 5.0),
            main_idea("empty", 8, 1.0, 70.0, 70.0),
        ];
        seed_mains(&mut nodes, &[holds(1, 0)], &[true, true]);
        assert_eq!((nodes[1].x, nodes[1].y), (70.0, 70.0));
        assert_eq!((nodes[0].x, nodes[0].y), (70.0, 70.0));
    }

    #[test]
    fn a_main_idea_takes_the_disc_most_of_its_sparks_are_in() {
        let nodes = vec![
            main_idea("m", 9, 4.0, 0.0, 0.0),
            spark("a", 1, 0.0, 0.0),
            spark("b", 2, 0.0, 0.0),
            spark("c", 3, 0.0, 0.0),
            main_idea("top", 8, 2.0, 0.0, 0.0),
        ];
        let links = vec![holds(1, 0), holds(2, 0), holds(3, 0), holds(0, 4)];
        let mut disc_of = vec![None, Some(1), Some(1), Some(0), None];
        adopt_mains(&nodes, &links, &mut disc_of);
        assert_eq!(disc_of[0], Some(1));
        // And the one above it follows once that has a disc.
        assert_eq!(disc_of[4], Some(1));
        // A tie goes to the lower disc, so the layout repeats.
        let mut tied = vec![None, Some(3), Some(2), None, None];
        adopt_mains(&nodes, &[holds(1, 0), holds(2, 0)], &mut tied);
        assert_eq!(tied[0], Some(2));
    }

    #[test]
    fn the_head_on_a_holds_line_points_at_the_main_idea_and_stops_at_its_ring() {
        let [tip, a, b] =
            arrow_points(Pt { x: 0.0, y: 0.0 }, Pt { x: 100.0, y: 0.0 }, 12.0, 6.0).unwrap();
        assert!((tip.x - 88.0).abs() < 1e-9 && tip.y.abs() < 1e-9);
        // The base is a little way back along the line, and the two corners are
        // either side of it.
        assert!((a.x - 82.0).abs() < 1e-9 && (b.x - 82.0).abs() < 1e-9);
        assert!((a.y + b.y).abs() < 1e-9 && a.y != b.y);
        // Too short to tell from the nodes at either end, or no length at all.
        assert!(arrow_points(Pt { x: 0.0, y: 0.0 }, Pt { x: 20.0, y: 0.0 }, 12.0, 6.0).is_none());
        assert!(arrow_points(Pt { x: 3.0, y: 3.0 }, Pt { x: 3.0, y: 3.0 }, 12.0, 6.0).is_none());
    }

    #[test]
    fn a_name_is_cut_between_characters_and_only_when_it_is_long() {
        assert_eq!(short_label("  Rest is part of the work ", 30), "Rest is part of the work");
        assert_eq!(short_label("Making things last means planning the slow parts", 20), "Making things last m…");
        // Four letters outside Latin, cut at two.
        assert_eq!(short_label("żółw", 2), "żó…");
    }

    #[test]
    fn picks_are_named_by_what_the_map_calls_them_and_never_lost() {
        let mut a = spark("a", 1, 0.0, 0.0);
        a.data.label = "Rest".to_string();
        let mut m = main_idea("m", 2, 2.0, 0.0, 0.0);
        m.data.label = "Rest is work".to_string();
        let conversation = node("c", "conversation", 0.0, 0.0);
        let nodes = vec![a, m, conversation];
        let named = refs_of(&nodes, &[2, 7, 1]);
        assert_eq!(
            named.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["Rest is work", "Idea 7", "Rest"]
        );
        // Everything a window could name: ideas and main ideas, not conversations.
        assert_eq!(idea_refs(&nodes).iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_main_idea_with_nothing_under_it_and_nothing_to_push_off_stays_finite() {
        let mut sim = Sim::new(
            vec![main_idea("m", 1, 1.0, 0.0, 0.0), main_idea("n", 2, 1.0, 0.0, 0.0)],
            Vec::new(),
            Grouping::default(),
        );
        for _ in 0..200 {
            sim.tick(1.0);
        }
        assert!(sim.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite()));
    }
}
