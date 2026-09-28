import { memo, useCallback, useEffect, useRef, useState } from "react";
import {
  forceCenter,
  forceCollide,
  forceLink,
  forceManyBody,
  forceSimulation,
  forceX,
  forceY,
  type Simulation,
  type SimulationLinkDatum,
  type SimulationNodeDatum,
} from "d3-force";
import { loadGraph, type GraphNode } from "../lib/graph";
import { deleteIdea, onIdeasChanged, reextractSession } from "../lib/ideas";
import { deleteSession, setSessionArchived } from "../lib/chat";
import ContextMenu from "./ContextMenu";
import { labelColor, labelColors, UNLABELLED } from "../lib/labels";
import {
  getSettings,
  onSettingsChanged,
  saveSettings,
  MAP_SPREADS,
  type MapSpread,
} from "../lib/settings";
import { ConversationFile, IdeaFile } from "./Deep";
import FilePanel from "./FilePanel";
import Resolve from "./Resolve";
import { IconFit, IconZoomIn, IconZoomOut } from "./Icons";
// `categories`: each conversation's category, which is what the map
// colours a node by and gathers it with. The rest of what it wears is on the
// rail.
import { onCategoriesChanged, categories as allCategories } from "../lib/categories";

/**
 * The map, drawn on a 2D canvas over a live force simulation.
 *
 * Deliberately **not** WebGL: Sigma.js renders nodes through WebGL, and in
 * WebKitGTK — which Tauri uses on Linux — that layer silently produced nothing.
 * Canvas 2D works wherever a webview does, and at the scale one person's
 * thinking reaches it draws well inside a frame.
 *
 * The layout runs continuously rather than being computed once. A settled
 * picture is easier to memorise, but a map you can push around and watch settle
 * tells you more about how strongly things are connected — and it invites you to
 * poke at it, which is the point of having one.
 */

const CONVERSATION_RADIUS = 18;
const IDEA_RADIUS = 8.5;

/**
 * A rough guess at a label's rendered half-width, in the same world units the
 * force simulation already uses for link distance. Nothing here is drawn with
 * this number — it only tells the collision force how much room a long title
 * needs, so nodes spread out enough that every label ends up with space
 * rather than losing a fight over the same patch of canvas.
 */
function estimateLabelHalfWidth(label: string, isConversation: boolean): number {
  const avgCharPx = isConversation ? 7.6 : 6.6;
  const cap = isConversation ? 168 : 120;
  return Math.min(label.length * avgCharPx, cap) / 2;
}

interface Node extends SimulationNodeDatum {
  data: GraphNode;
  r: number;
  color: string;
  /** Half the label's estimated rendered width, so nodes with long titles
   *  push each other further apart instead of drawing over the label. */
  labelHalf: number;
}

interface Link extends SimulationLinkDatum<Node> {
  /** The stored relation, where there is one. Only these can be settled. */
  id?: number;
  kind: string;
  /** Why these two relate, in the adjudicator's words. */
  reasoning?: string;
}

interface Palette {
  conversation: string;
  contradicts: string;
  /** A translucent ground laid over the map when a category is picked out, so
   *  its own nodes stand forward instead of the whole map shouting at once. */
  wash: string;
  /** The map wears Obsidian's graph colours, light or dark to match the theme. */
  obsidian: { bg: string; line: string; text: string };
}

function token(style: CSSStyleDeclaration, name: string, fallback: string): string {
  return style.getPropertyValue(name).trim() || fallback;
}

/** Read from the stylesheet so the map follows the theme like everything else. */
function readPalette(): Palette {
  const st = getComputedStyle(document.documentElement);
  const accent = token(st, "--accent", "#7fa8c9");
  const muted = token(st, "--muted", "#9a9186");
  const fg = token(st, "--fg", "#ece5d9");
  const danger = token(st, "--danger", "#c96b5f");
  const bg = token(st, "--bg", "#201d1b");
  return {
    conversation: accent,
    contradicts: `color-mix(in srgb, ${danger} 70%, transparent)`,
    wash: `color-mix(in srgb, ${bg} 82%, transparent)`,
    // The theme's own ground, so the map is not a grey slab in a warm or
    // light theme. Lines and names are mixed from it rather than fixed.
    obsidian: {
      bg: token(st, "--bg", "#201d1b"),
      line: `color-mix(in srgb, ${muted} 45%, ${token(st, "--bg", "#201d1b")})`,
      text: `color-mix(in srgb, ${fg} 85%, ${muted})`,
    },
  };
}

/**
 * A node's drawn radius, in screen pixels.
 *
 * Exactly proportional to the zoom, like everything else on the map. Sizes
 * used to stop growing at a zoom of two while the distances between nodes
 * kept growing, and positions got a "breathing" factor that sizes did not —
 * a map whose things and gaps zoom at different rates cannot show spacing,
 * so every spacing setting looked the same once framed.
 */
function drawnRadius(base: number, scale: number, width: number): number {
  return base * scale * ruleset(width).nodeScale;
}

// ---------------------------------------------------------------- placed

/** A point in world units. */
interface Pt {
  x: number;
  y: number;
}

/** A moon and the planet it keeps station on — or a bridge and the two it
 *  stands between, which is the same problem: a node with no place of its own,
 *  placed against nodes that are still moving. */
interface Moon {
  node: Node;
  planet: Node;
  angle: number;
  away: number;
  /** Bridges only: the claim on the other side. Put at the midpoint instead. */
  other?: Node;
}

/** A node placed against other nodes rather than laid out with the rest. */
function tethered(n: Node): boolean {
  return n.data.kind === "moon" || n.data.kind === "bridge";
}

/**
 * Work out where every moon sits relative to the idea it answers.
 *
 * A moon has no conversation of its own, so rather than teach the layout what
 * one is, it is placed by the one rule that matters: an answer sits beside the
 * claim it defends, close enough that nothing comes between them. Which is a
 * *relative* position, so it is worked out once here and applied every frame
 * while the force layout is still settling.
 *
 * Above and to the right, fanning as they multiply.
 */
function moonsOf(nodes: Node[]): Moon[] {
  const byIdea = new Map<number, Node>();
  for (const n of nodes) {
    if (n.data.kind === "idea" && n.data.idea_id !== null) byIdea.set(n.data.idea_id, n);
  }
  const counted = new Map<Node, number>();
  const moons: Moon[] = [];
  // A bridge belongs to neither of its two claims, so it goes between them:
  // it is what makes both stand, and hanging it off one side would read as
  // that side's footnote rather than as the thing that resolved the pair.
  for (const n of nodes) {
    if (n.data.kind !== "bridge" || !n.data.between) continue;
    const [x, y] = n.data.between;
    const planet = byIdea.get(x);
    const other = byIdea.get(y);
    if (!planet || !other) continue;
    moons.push({ node: n, planet, other, angle: 0, away: 0 });
  }
  for (const n of nodes) {
    if (n.data.kind !== "moon" || n.data.idea_id === null) continue;
    const planet = byIdea.get(n.data.idea_id);
    if (!planet) continue;
    const k = counted.get(planet) ?? 0;
    counted.set(planet, k + 1);
    // A fifth of a turn per moon, starting up and to the right. A second lap
    // sits slightly further out rather than on top of the first.
    moons.push({
      node: n,
      planet,
      angle: -Math.PI / 3 + (k % 4) * (Math.PI / 5),
      away: MOON_ORBIT + Math.floor(k / 4) * 16,
    });
  }
  return moons;
}

/** Put every moon where it belongs, given where its planet is right now. */
function settleMoons(moons: Moon[], except?: Node | null) {
  for (const m of moons) {
    // The moon being pointed at stands still: its overlay is anchored where
    // it was, and a moon that kept moving read as the map drifting away from
    // its own highlight.
    if (except && m.node === except) continue;
    if (m.other) {
      m.node.x = ((m.planet.x ?? 0) + (m.other.x ?? 0)) / 2;
      m.node.y = ((m.planet.y ?? 0) + (m.other.y ?? 0)) / 2;
      m.node.fx = m.node.x;
      m.node.fy = m.node.y;
      continue;
    }
    m.node.x = (m.planet.x ?? 0) + Math.cos(m.angle) * m.away;
    m.node.y = (m.planet.y ?? 0) + Math.sin(m.angle) * m.away;
    // Pinned, so neither the simulation nor a drag pulls one away from the
    // claim it belongs to.
    m.node.fx = m.node.x;
    m.node.fy = m.node.y;
  }
}

/** How far a packed category's disc stands clear of its neighbours. */
const GROUP_GAP = 90;

/** What a category's disc is drawn past its furthest member: room for the
 *  label a node wears. The one figure the paint pass, the separating force and
 *  the packing all measure a group by. */
const DISC_PAD = 30;

function ruleset(width: number) {
  // Nodes are drawn smaller in a panel; at full size they crowd it out.
  return { nodeScale: (width < 560 ? 0.62 : 1) * 0.85 };
}

/**
 * The map is Obsidian's graph view: one spring length, one push, a pull to
 * the centre, and nodes that only keep off each other's discs. No room is held
 * for labels — Obsidian fades them out instead.
 */
const OBSIDIAN = { link: 110, linkStrength: 0.5, charge: -320, center: 0.06, collide: 3 };

function chargeOf(n: Node): number {
  return tethered(n) ? 0 : OBSIDIAN.charge;
}

function collideOf(n: Node): number {
  return tethered(n) ? n.r + 2 : n.r + OBSIDIAN.collide;
}

/** Shortest distance from a point to a polyline. */
function polylineDistance(pts: Pt[], px: number, py: number): number {
  if (pts.length === 1) return Math.hypot(px - pts[0].x, py - pts[0].y);
  let best = Infinity;
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1];
    const b = pts[i];
    const vx = b.x - a.x;
    const vy = b.y - a.y;
    const l2 = vx * vx + vy * vy;
    const t = l2 ? Math.max(0, Math.min(1, ((px - a.x) * vx + (py - a.y) * vy) / l2)) : 0;
    best = Math.min(best, Math.hypot(px - a.x - vx * t, py - a.y - vy * t));
  }
  return best;
}

/** A point on a cubic curve. */
function cubic(
  p0: number,
  p1: number,
  p2: number,
  p3: number,
  t: number,
): number {
  const u = 1 - t;
  return (
    u * u * u * p0 + 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t * p3
  );
}

/** A cubic curve as a polyline. */
function sampleCubic(a: Pt, c1: Pt, c2: Pt, b: Pt, steps: number): Pt[] {
  const pts: Pt[] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    pts.push({
      x: cubic(a.x, c1.x, c2.x, b.x, t),
      y: cubic(a.y, c1.y, c2.y, b.y, t),
    });
  }
  return pts;
}

/**
 * How far in and out the map goes, and where it stops being a map of things
 * with names and becomes a shape.
 *
 * Past `READABLE_ZOOM` a node draws as a dot in a bed of dots: titles are not
 * drawn at that size, and neither is the hover card — a bubble a fifth of the
 * screen wide, hanging off a speck, describing something you cannot see.
 * Pulled back that far the question is "what shape is this", and the map
 * itself is the answer to it.
 */
const MIN_ZOOM = 0.15;

/** How far out the view may go: the usual floor, or further when the whole
 *  map only fits below it — a narrow side panel needs a lot less than 0.15. */
function minZoom(fit: number): number {
  return Math.min(MIN_ZOOM, fit * 0.6);
}
const MAX_ZOOM = 4;
const READABLE_ZOOM = 0.55;

/** How many categories the map's legend lists before "and N more". */
const LEGEND_SHOWN = 6;
/** One press of a zoom button. About four presses to double. */
const ZOOM_STEP = 1.2;

/** How far a moon sits from the idea it answers, in world units. Close: the
 *  point of it is that it belongs to that one claim. */
const MOON_ORBIT = 46;
/** And how big it is. Smaller than an idea, on purpose. */
const MOON_RADIUS = 3.2;

/** Run a simulation toward rest for at most `budget` milliseconds. Whatever
 *  is left it finishes live, a tick per frame, instead of in one blocking go. */
const SIM_STEP_MS = 1000 / 60;

/** Seconds since the last drawn frame, capped so a stalled or hidden window
 *  does not come back and jump every eased value straight to its target. */
let lastFrameAt: number | null = null;
function frameDelta(): number {
  const now = performance.now();
  const dt = lastFrameAt === null ? SIM_STEP_MS : now - lastFrameAt;
  lastFrameAt = now;
  return Math.min(0.1, dt / 1000);
}

/** The per-frame factor `x += d * k` written as a rate per second, so the same
 *  easing takes the same time at 60Hz and at 165Hz. `k` is read as "what one
 *  sixtieth of a second used to do". */
function ease(k: number, dt: number): number {
  return 1 - Math.pow(1 - k, dt * 60);
}

function settleFor(sim: Simulation<Node, Link>, budget: number) {
  const t0 = performance.now();
  while (sim.alpha() > sim.alphaMin() && performance.now() - t0 < budget) sim.tick();
}

/** Pull conversations that share a tag toward each other, ideas in tow via their springs. */
function forceTags(tagOf: Map<Node, string>) {
  return (alpha: number) => {
    const groups = new Map<string, Node[]>();
    for (const [n, t] of tagOf) groups.set(t, [...(groups.get(t) ?? []), n]);
    for (const g of groups.values()) {
      if (g.length < 2) continue;
      let cx = 0;
      let cy = 0;
      for (const n of g) {
        cx += n.x ?? 0;
        cy += n.y ?? 0;
      }
      cx /= g.length;
      cy /= g.length;
      for (const n of g) {
        n.vx = (n.vx ?? 0) + (cx - (n.x ?? 0)) * alpha * 0.08;
        n.vy = (n.vy ?? 0) + (cy - (n.y ?? 0)) * alpha * 0.08;
      }
    }
  };
}

/**
 * Keep each category's disc clear of the next, as wholes.
 *
 * `forceTags` pulls a group's conversations together, which is what makes a
 * group read as one — but two groups pulled that way can still settle on top
 * of each other, and then their colour rings overlap: every idea near the seam
 * sits inside the wrong one's ring. So every member of a group takes the same
 * shove: no group changes shape, only the distance between groups grows, until
 * the discs the paint pass draws around them — the furthest member plus its pad
 * — clear each other.
 *
 * An idea two conversations share is counted in neither: inside both radii,
 * each push would stretch them by as much as it moved the groups, and the next
 * push would be bigger.
 */
function forceTagGroups(tagOf: Map<Node, string>, links: Link[]) {
  const owner = new Map<Node, string>();
  for (const l of links) {
    if (l.kind !== "from") continue;
    const t = tagOf.get(l.source as Node);
    if (!t) continue;
    const idea = l.target as Node;
    owner.set(idea, owner.has(idea) ? "\u0000shared" : t);
  }
  const members = new Map<string, Node[]>();
  for (const [n, t] of tagOf) members.set(t, [...(members.get(t) ?? []), n]);
  for (const [idea, t] of owner) members.get(t)?.push(idea);
  const groups = [...members.values()];
  return (alpha: number) => {
    const info = groups.map((g) => {
      let cx = 0;
      let cy = 0;
      for (const n of g) {
        cx += n.x ?? 0;
        cy += n.y ?? 0;
      }
      cx /= g.length;
      cy /= g.length;
      let r = 0;
      for (const n of g) r = Math.max(r, Math.hypot((n.x ?? 0) - cx, (n.y ?? 0) - cy) + n.r);
      // The pad the disc is drawn with, so what is kept apart is what is seen.
      return { g, cx, cy, r: r + DISC_PAD };
    });
    for (let i = 0; i < info.length; i++) {
      for (let j = i + 1; j < info.length; j++) {
        const a = info[i];
        const b = info[j];
        const d = Math.hypot(b.cx - a.cx, b.cy - a.cy) || 1;
        // The pad the discs are DRAWN with, plus a little clearance: drawn
        // discs that merely touch read as overlapping, and the force settles a
        // touch inside its target.
        const need = a.r + b.r + GROUP_GAP;
        if (d >= need) continue;
        const push = ((need - d) / d) * alpha * 0.3;
        const dx = (b.cx - a.cx) * push;
        const dy = (b.cy - a.cy) * push;
        for (const n of a.g) {
          n.vx = (n.vx ?? 0) - dx;
          n.vy = (n.vy ?? 0) - dy;
        }
        for (const n of b.g) {
          n.vx = (n.vx ?? 0) + dx;
          n.vy = (n.vy ?? 0) + dy;
        }
      }
    }
  };
}

/** What each spacing multiplies the room between ideas by. Gentle, so the
 *  map keeps its shape at every setting. */
const SPREAD_INNER: Record<MapSpread, number> = {
  loose: 1.25,
  balanced: 1,
  tight: 0.8,
};

function Graph({
  folder,
  onOpenFile,
}: {
  folder: number | null;
  /**
   * Open a node's file over the whole app instead of in the map's own side
   * panel. Passed when the map itself is confined to a small pane — inside
   * the advanced layout's workspace — where a second panel opening within
   * that pane has nowhere to be but cramped. Full-page map keeps its own
   * side panel, which has room to be one.
   */
  onOpenFile?: (kind: "idea" | "conversation", id: number) => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // Lazily: `useRef(readPalette())` would re-read the stylesheet on every
  // render (the argument is evaluated each time) and throw the result away.
  const paletteRef = useRef<Palette | null>(null);
  if (paletteRef.current === null) paletteRef.current = readPalette();
  const nodesRef = useRef<Node[]>([]);
  const linksRef = useRef<Link[]>([]);
  const simRef = useRef<Simulation<Node, Link> | null>(null);
  // The simulation is stepped from the render loop at a fixed rate rather than
  // by d3's own timer, which ticks once per animation frame. On a 144Hz or
  // 165Hz display that timer advanced the map almost three times as fast as it
  // does at 60Hz: the layout snapped into place, and every drag sprang back
  // faster than the hand that made it. These three carry that clock.
  const simAccRef = useRef(0);
  const simFrameRef = useRef<number | null>(null);
  const simEndRef = useRef<(() => void) | null>(null);
  const simEndedRef = useRef(true);
  const viewRef = useRef({ x: 0, y: 0, scale: 1 });
  /** The scale the last fit landed on, so zooming out can always get back to it. */
  const fitScaleRef = useRef(MIN_ZOOM);
  /** The view the force layout was last framed at while it settles, or null
   *  once the person has moved it. */
  const framedRef = useRef<{ x: number; y: number; scale: number } | null>(null);
  const hoverRef = useRef<Node | null>(null);
  /** The map's hover highlight, eased in and out as Obsidian's is:
   *  how far it has come, and the node it is for (kept while it fades). */
  const glowRef = useRef<{ node: Node | null; t: number }>({ node: null, t: 0 });
  /** A subject picked out of the legend. Clicking pins it — that is what
   *  reveals titles; hovering only previews the highlight, because a preview
   *  that also rearranged the labels would flicker the map on the way past. */
  const legendPinRef = useRef<string | null>(null);
  const legendHoverRef = useRef<string | null>(null);
  const [legendPin, setLegendPin] = useState<string | null>(null);
  const [legendFocus, setLegendFocus] = useState<string | null>(null);
  /** Whether the legend lists every subject or only the first few. */
  const [legendAll, setLegendAll] = useState(false);
  /** The node being looked at, and everything it touches: the only ideas
   *  named on the map when no subject is pinned. */
  const focusNodeRef = useRef<Node | null>(null);
  /** Set when a click lets go of the focused node, so the resize that
   *  follows (a file closing) keeps the view instead of refitting it. */
  const keepViewRef = useRef(false);
  const revealRef = useRef<Set<string>>(new Set());
  /** An idea being pointed at in the open file, so the list and the map are
   *  reading the same thing at the same time. */
  const tracedRef = useRef<number | null>(null);
  /** A view in flight, stepped by the draw loop. Retargeted every frame from
   *  the node's live position, so it lands centred even though the layout is
   *  still moving underneath it. */
  const travelRef = useRef<{
    node: Node;
    fromX: number;
    fromY: number;
    fromScale: number;
    toScale: number;
    /** Where the node was when the travel began, in world units. */
    toX: number;
    toY: number;
    t0: number;
  } | null>(null);
  const dragNodeRef = useRef<Node | null>(null);
  const panRef = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const frameRef = useRef(0);

  const [hovered, setHovered] = useState<GraphNode | null>(null);
  const [hoverAt, setHoverAt] = useState<
    { x: number; y: number; r: number; color: string; below: boolean; disc: boolean; width: number } | null
  >(null);
  const [empty, setEmpty] = useState(false);
  const [legend, setLegend] = useState<[string, string][]>([]);
  /** Conversations that share a tag gathered side by side. Remembered here. */
  const [byTag, setByTag] = useState(() => {
    try {
      return localStorage.getItem("map.groupByTag") === "1";
    } catch {
      return false;
    }
  });
  const byTagRef = useRef(byTag);
  /** When grouped by tag, the tag of each conversation, so the draw loop can
   *  ring the ones that share one. Empty when grouping is off. */
  const tagGroupsRef = useRef<[Node, string][]>([]);
  /** Every conversation's group, by session id. */
  const tagsBySessionRef = useRef<Map<number, string>>(new Map());
  /** Answers and the claims they hang from, applied every frame. */
  const moonsRef = useRef<Moon[]>([]);
  const [, restyle] = useState(0);
  /** Held in a ref because the draw loop and the hit test read it every frame;
   *  the counter is only to get one render out of a change. `buildRef` because
   *  rebuilding is what a spacing change means. */
  const spreadRef = useRef<MapSpread>("balanced");
  /** Mirror of the spacing setting, so the map's own control can show which is
   *  on. The ref above is what the draw loop reads. */
  const [spread, setSpread] = useState<MapSpread>("balanced");
  /** Whether nodes may be dragged out of place. The handlers read the ref;
   *  the state is for the toggle that shows what is set. */
  const [locked, setLocked] = useState(false);
  const lockRef = useRef(false);
  const [showArrange, setShowArrange] = useState(false);
  const buildRef = useRef<() => void>(() => {});
  useEffect(() => {
    let alive = true;
    const apply = (sp: MapSpread) => {
      if (!alive) return;
      // The control always shows what is set, whatever the draw loop is
      // already doing.
      setSpread(sp);
      if (sp === spreadRef.current) return;
      spreadRef.current = sp;
      restyle((n) => n + 1);
      buildRef.current();
    };
    const applyLock = (on: boolean | undefined) => {
      if (!alive || on === undefined) return;
      lockRef.current = on;
      setLocked(on);
    };
    void getSettings().then((st) => {
      if (!alive) return;
      apply(st.map_spread ?? "balanced");
      applyLock(st.map_lock_nodes);
    });
    const un = onSettingsChanged((st) => {
      apply(st.map_spread ?? "balanced");
      applyLock(st.map_lock_nodes);
    });
    return () => {
      alive = false;
      void un.then((f) => f());
    };
  }, []);

  // Opening a node's file happens over the map, not instead of it — clicking
  // the same node again closes it, clicking a different one swaps the panel's
  // content, rather than navigating away and losing the map's state.
  const [panel, setPanel] = useState<{
    kind: "idea" | "conversation";
    id: number;
    /** For a conversation opened from a citation: which idea's words to flash. */
    flash?: number;
  } | null>(null);
  /** A node right-clicked on the map, and where. */
  const [menu, setMenu] = useState<{ x: number; y: number; node: GraphNode } | null>(null);
  /** The open file, readable from the canvas handlers without making them
   *  depend on a re-render. */
  const panelRef = useRef(panel);
  panelRef.current = panel;
  const [panelSide, setPanelSide] = useState<"left" | "right">("right");
  const [panelWidth, setPanelWidth] = useState<number | null>(null);
  const [edgeHover, setEdgeHover] = useState<{
    kind: "related" | "recall" | "contradicts";
    a: GraphNode;
    b: GraphNode;
    reasoning?: string;
    x: number;
    y: number;
  } | null>(null);
  /** Mirror of `edgeHover` for the draw loop and the handlers, which read it
   *  every frame; the state is for the popup that renders it. */
  const edgeHoverRef = useRef<{
    kind: "related" | "recall" | "contradicts";
    a: GraphNode;
    b: GraphNode;
    reasoning?: string;
    x: number;
    y: number;
  } | null>(null);
  /** A contradiction the person has clicked, to settle it. Hovering explains
   *  the tension; clicking is where something can be done about it. */
  const [resolving, setResolving] = useState<{
    relationId: number;
    a: { idea_id: number; claim: string };
    b: { idea_id: number; claim: string };
    reasoning?: string;
  } | null>(null);
  /** Following a link out of an idea's file to the conversation it came from,
   *  which swaps the panel rather than stacking. */
  const openConversation = useRef((id: number, flash?: number) => {
    if (onOpenFile) {
      onOpenFile("conversation", id);
      return;
    }
    setPanel((p) =>
      p?.kind === "conversation" && p.id === id && flash === undefined
        ? null
        : { kind: "conversation", id, flash },
    );
  });
  useEffect(() => {
    openConversation.current = (id: number, flash?: number) => {
      if (onOpenFile) {
        onOpenFile("conversation", id);
        return;
      }
      setPanel((p) =>
        p?.kind === "conversation" && p.id === id && flash === undefined
          ? null
          : { kind: "conversation", id, flash },
      );
    };
  }, [onOpenFile]);

  /**
   * World to screen: one scale and one offset, for positions and sizes alike.
   *
   * The force layout used to breathe — positions took a factor on top of the
   * zoom that sizes did not — and arranged shapes were rebuilt in screen
   * pixels with their own clamps. So nothing kept its proportions as the
   * view moved. One affine map, applied the same way to everything, is what
   * makes the map a picture you zoom rather than a set of things that resize.
   */
  const toScreen = useCallback((n: { x?: number; y?: number }, w: number, h: number) => {
    const v = viewRef.current;
    return {
      x: (n.x ?? 0) * v.scale + v.x + w / 2,
      y: (n.y ?? 0) * v.scale + v.y + h / 2,
    };
  }, []);

  /**
   * The simplified map, drawn the way Obsidian draws its graph view: flat
   * grey dots sized by their links, hairline links, names under the dots that
   * fade in as you zoom, and hovering a dot lights it and its links in the
   * accent while everything it is not linked to falls back.
   */
  const drawObsidian = (ctx: CanvasRenderingContext2D, w: number, h: number, k: number) => {
    const O = paletteRef.current!.obsidian;
    ctx.fillStyle = O.bg;
    ctx.fillRect(0, 0, w, h);

    // A category picked out of the key gets the same treatment here: a dark
    // ground over the flat map, its own conversations and ideas left bright.
    const legendFocus = legendPinRef.current || legendHoverRef.current;
    if (legendFocus) {
      ctx.globalAlpha = 1;
      ctx.fillStyle = paletteRef.current!.wash;
      ctx.fillRect(0, 0, w, h);
    }

    // Group discs — they belong to "Grouped by category", the map setting,
    // not to a button of their own. Each tagged
    // conversation and the ideas that came out of it sit in one circle washed
    // in the group's colour, so a group reads as a group before a single line
    // is drawn over it.
    if (byTagRef.current) {
      const groups = new Map<string, Node[]>();
      const tagOf = new Map<Node, string>();
      for (const n of nodesRef.current) {
        if (n.data.kind !== "conversation" || n.data.session_id == null) continue;
        const t = tagsBySessionRef.current.get(n.data.session_id) ?? "";
        if (!t) continue;
        tagOf.set(n, t);
        groups.set(t, [...(groups.get(t) ?? []), n]);
      }
      for (const l of linksRef.current) {
        if (l.kind !== "from") continue;
        const t = tagOf.get(l.source as Node);
        if (t) groups.get(t)!.push(l.target as Node);
      }
      for (const [t, g] of groups) {
        if (!g.length) continue;
        let cx = 0;
        let cy = 0;
        const pts = g.map((n) => {
          const s = toScreen(n, w, h);
          cx += s.x;
          cy += s.y;
          return s;
        });
        cx /= g.length;
        cy /= g.length;
        // Clear the furthest member plus a fixed pad, as the tag rings do.
        let R = 0;
        for (const s of pts) R = Math.max(R, Math.hypot(s.x - cx, s.y - cy));
        // The pad is a distance on the map, not on the glass: scaled with the
        // view, the circle drawn is the circle the packing reserved, so two
        // groups stay clear of each other at every zoom.
        R = Math.max(28, R + DISC_PAD * viewRef.current.scale);
        const col = labelColor(t);
        ctx.globalAlpha = 0.16;
        ctx.fillStyle = col;
        ctx.beginPath();
        ctx.arc(cx, cy, R, 0, Math.PI * 2);
        ctx.fill();
        ctx.globalAlpha = 0.5;
        ctx.strokeStyle = col;
        ctx.lineWidth = 1.5;
        ctx.stroke();
        ctx.globalAlpha = 1;
      }
    }

    const glow = glowRef.current;
    const hover = hoverRef.current;
    if (hover) glow.node = hover;
    // Eased on the clock, not per frame: `t += d * 0.18` once a frame fades in
    // at 60Hz and snaps at 165Hz. The exponential is the same curve, expressed
    // as a rate per second, so it looks the same on any display.
    glow.t += ((hover ? 1 : 0) - glow.t) * ease(0.18, frameDelta());
    if (!hover && glow.t < 0.01) {
      glow.t = 0;
      glow.node = null;
    }
    const lit = glow.node;
    const near = new Set<Node>();
    if (lit) {
      near.add(lit);
      for (const l of linksRef.current) {
        if (l.source === lit) near.add(l.target as Node);
        if (l.target === lit) near.add(l.source as Node);
      }
    }
    const fade = (n: Node) => (lit && !near.has(n) ? 1 - glow.t * 0.85 : 1);
    // A category in the key dims everything outside it and leaves its own
    // conversations and ideas at full strength.
    const inFocus = (n: Node) =>
      !legendFocus ||
      (n.data.kind !== "conversation" && n.data.tag === legendFocus) ||
      (n.data.kind === "conversation" &&
        n.data.session_id != null &&
        tagsBySessionRef.current.get(n.data.session_id) === legendFocus);
    const alphaOf = (n: Node) => (legendFocus ? (inFocus(n) ? 1 : 0.22) : fade(n));

    const lineW = Math.max(0.5, Math.min(1.5, k));
    for (const l of linksRef.current) {
      const a = l.source as Node;
      const b = l.target as Node;
      const sa = toScreen(a, w, h);
      const sb = toScreen(b, w, h);
      const touches = lit !== null && (a === lit || b === lit);
      ctx.globalAlpha = legendFocus
        ? inFocus(a) || inFocus(b)
          ? 1
          : 0.18
        : touches
          ? 1
          : Math.min(fade(a), fade(b)) * (lit ? 1 - glow.t * 0.5 : 1);
      // A contradiction keeps its red, dashed and a little heavier, so it
      // stands out of the grey hairlines even when nothing is hovered.
      const clash = l.kind === "contradicts";
      ctx.strokeStyle = clash
        ? paletteRef.current!.contradicts
        : touches && glow.t > 0.5
          ? paletteRef.current!.conversation
          : O.line;
      ctx.lineWidth = (touches ? lineW * 1.6 : lineW) * (clash ? 1.8 : 1);
      ctx.setLineDash(clash ? [5, 4] : []);
      ctx.beginPath();
      ctx.moveTo(sa.x, sa.y);
      ctx.lineTo(sb.x, sb.y);
      ctx.stroke();
    }
    ctx.setLineDash([]);

    for (const n of nodesRef.current) {
      const s = toScreen(n, w, h);
      const r = drawnRadius(n.r, k, w);
      if (s.x < -r || s.y < -r || s.x > w + r || s.y > h + r) continue;
      ctx.globalAlpha = alphaOf(n);
      // An idea wears its subject's colour and a conversation the accent, so
      // the two kinds stay apart; the hover mark is a ring, not a recolour.
      ctx.fillStyle = n.color;
      ctx.beginPath();
      ctx.arc(s.x, s.y, Math.max(1, r), 0, Math.PI * 2);
      ctx.fill();
      if (n === lit && glow.t > 0.05) {
        ctx.globalAlpha = glow.t;
        ctx.strokeStyle = O.text;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(s.x, s.y, Math.max(1, r) + 3, 0, Math.PI * 2);
        ctx.stroke();
      }
    }

    // Only the hovered note is named, fading in and out with the highlight.
    if (lit && glow.t > 0.05) {
      const s = toScreen(lit, w, h);
      const r = drawnRadius(lit.r, k, w);
      const px = Math.max(12, 12 * Math.min(k, 1.6));
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      ctx.font = `${px}px ui-sans-serif, -apple-system, "Segoe UI", Inter, sans-serif`;
      ctx.globalAlpha = glow.t;
      // In the accent, cut out of the map by an outline in the background's
      // colour, so lines and dots behind it never run through the letters.
      ctx.lineJoin = "round";
      ctx.lineWidth = Math.max(3, px * 0.3);
      ctx.strokeStyle = O.bg;
      ctx.strokeText(lit.data.label, s.x, s.y + r + px * 0.35);
      ctx.fillStyle = paletteRef.current!.conversation;
      ctx.fillText(lit.data.label, s.x, s.y + r + px * 0.35);
    }
    ctx.globalAlpha = 1;
  };

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    // A click on the map travels the view to what was clicked. Retargeted
    // each frame rather than aimed once, because the node is still drifting.
    const travel = travelRef.current;
    if (travel) {
      const t = Math.min(1, (performance.now() - travel.t0) / 460);
      const e = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
      const scale = travel.fromScale + (travel.toScale - travel.fromScale) * e;
      const v = viewRef.current;
      v.scale = scale;
      // Aimed at where the node was when it was clicked, not at where it is
      // this frame. Re-aiming every frame chased a target the simulation was
      // still moving, and easing toward a moving point oscillates — which is
      // what the shaking was. The node is pinned for the duration instead, so
      // the destination and the thing at it agree.
      v.x = travel.fromX + (-travel.toX * scale - travel.fromX) * e;
      v.y = travel.fromY + (-travel.toY * scale - travel.fromY) * e;
      if (t >= 1) {
        travel.node.fx = null;
        travel.node.fy = null;
        travelRef.current = null;
      }
    }

    // A force layout still spreading out keeps the frame it was given, eased,
    // for as long as nobody has moved the view themselves.
    const framed = framedRef.current;
    const live = simRef.current;
    if (framed && live && !travel && !dragNodeRef.current) {
      const v = viewRef.current;
      if (v.x !== framed.x || v.y !== framed.y || v.scale !== framed.scale) {
        framedRef.current = null;
      } else if (live.alpha() > live.alphaMin()) {
        fitToView();
        const to = viewRef.current;
        const eased = {
          x: v.x + (to.x - v.x) * 0.12,
          y: v.y + (to.y - v.y) * 0.12,
          scale: v.scale + (to.scale - v.scale) * 0.12,
        };
        viewRef.current = eased;
        framedRef.current = { ...eased };
      }
    }

    // Whatever moved the map this frame, the moons follow.
    settleMoons(moonsRef.current, hoverRef.current);

    drawObsidian(ctx, w, h, viewRef.current.scale);
    return;
  }, [toScreen]);

  /** Frame the whole map. */
  const fitToView = useCallback(() => {
    const canvas = canvasRef.current;
    const nodes = nodesRef.current;
    if (!canvas || !nodes.length || !canvas.clientWidth) return;

    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    const xs = nodes.map((n) => n.x ?? 0);
    const ys = nodes.map((n) => n.y ?? 0);
    // Room for a node's disc and a title beside it. The disc is in world
    // units and the title in screen pixels, so the title's share depends on
    // the scale being chosen: three passes land it.
    const maxR = Math.max(...nodes.map((n) => n.r)) * ruleset(w).nodeScale;
    let pad = maxR + 34;
    let scale = 1;
    for (let i = 0; i < 3; i++) {
      const spanX = Math.max(1, Math.max(...xs) - Math.min(...xs) + pad * 2);
      const spanY = Math.max(1, Math.max(...ys) - Math.min(...ys) + pad * 2);
      scale = Math.min((w * 0.94) / spanX, (h * 0.94) / spanY, 3.2);
      pad = maxR + 34 / scale;
    }
    const midX = (Math.max(...xs) + Math.min(...xs)) / 2;
    const midY = (Math.max(...ys) + Math.min(...ys)) / 2;
    // One node with no position made the whole view NaN, and nothing was
    // drawn again — the next fit read the same NaN.
    if (!Number.isFinite(midX) || !Number.isFinite(midY) || !Number.isFinite(scale)) return;
    viewRef.current = { x: -midX * scale, y: -midY * scale, scale };
    fitScaleRef.current = scale;
  }, []);

  const build = useCallback(async () => {
    const data = await loadGraph(folder);
    setEmpty(data.nodes.length === 0);

    const colors = labelColors(data.nodes.map((n) => n.tag));
    const catMap = allCategories();
    // The key lists the categories conversations are filed under — the thing
    // the map gathers and colours them by — not the subjects on the ideas.
    // Biggest categories first, so the few listed before "and N more" account
    // for most of the map.
    const sizes = new Map<string, number>();
    for (const n of data.nodes)
      if (n.kind === "conversation" && n.session_id != null) {
        const cat = catMap[n.session_id];
        if (cat) sizes.set(cat, (sizes.get(cat) ?? 0) + 1);
      }
    setLegend(
      [...labelColors([...sizes.keys()]).entries()].sort(
        ([a], [b]) => (sizes.get(b) ?? 0) - (sizes.get(a) ?? 0) || a.localeCompare(b),
      ),
    );

    const C = paletteRef.current!;
    // Reuse positions of nodes that already exist, so re-extraction does not
    // throw the whole map in the air.
    const previous = new Map(nodesRef.current.map((n) => [n.data.id, n]));
    let nodes: Node[] = data.nodes.map((d) => {
      const old = previous.get(d.id);
      const isConversation = d.kind === "conversation";
      const isMoon = d.kind === "moon" || d.kind === "bridge";
      const convTag =
        isConversation && d.session_id != null && byTagRef.current ? catMap[d.session_id] : "";
      return {
        data: d,
        // A moon is visibly smaller than the claim it hangs from. It is the
        // reply, not a second idea — drawn the same size it would read as one
        // more thing to be argued with rather than as the argument back.
        r: isConversation
          ? CONVERSATION_RADIUS + Math.min(12, d.weight * 2)
          : isMoon
            ? MOON_RADIUS
            : IDEA_RADIUS + Math.min(8, (d.weight - 1) * 4),
        // Its planet's colour: an answer is about the same subject as the
        // claim it defends, and giving it one of its own would put a stray
        // colour in the key for something that is not a subject.
        // A bridge is nobody's subject: it is the sentence that let two
        // subjects disagree and both stand, so it takes the colour the
        // contradiction line had rather than either side's.
        // Grouped by tag, a conversation takes its tag's colour, so the whole
        // group reads as one; untagged it keeps the conversation accent.
        color: convTag
          ? labelColor(convTag)
          : isConversation
            ? C.conversation
            : d.kind === "bridge"
              ? C.contradicts
              : colors.get(d.tag) ?? UNLABELLED,
        labelHalf: estimateLabelHalfWidth(d.label, isConversation),
        x: Number.isFinite(old?.x) ? old!.x : (Math.random() - 0.5) * 400,
        y: Number.isFinite(old?.y) ? old!.y : (Math.random() - 0.5) * 400,
      };
    });

    // Grouped by tag: conversations sharing one are put next to each other,
    // and a force layout pulls them together below. Untagged ones come last.
    const tagOfNode = new Map<Node, string>();
    if (byTagRef.current) {
      for (const n of nodes)
        if (n.data.kind === "conversation" && n.data.session_id != null && catMap[n.data.session_id])
          tagOfNode.set(n, catMap[n.data.session_id]);
      const convs = nodes
        .filter((n) => n.data.kind === "conversation")
        .map((n, i) => ({ n, i }))
        .sort((a, b) => {
          const ta = tagOfNode.get(a.n);
          const tb = tagOfNode.get(b.n);
          if (ta && tb && ta !== tb) return ta.localeCompare(tb);
          if (!!ta !== !!tb) return ta ? -1 : 1;
          return a.i - b.i;
        });
      let k = 0;
      nodes = nodes.map((n) => (n.data.kind === "conversation" ? convs[k++].n : n));
    }
    tagGroupsRef.current = [...tagOfNode.entries()];
    // By session id rather than node, so the discs read live nodes even after
    // a rebuild has replaced the node objects.
    tagsBySessionRef.current = new Map(
      nodes
        .filter((n) => n.data.kind === "conversation" && n.data.session_id != null)
        .map((n) => [n.data.session_id as number, catMap[n.data.session_id as number] ?? ""]),
    );

    let byId = new Map(nodes.map((n) => [n.data.id, n]));
    let links: Link[] = data.edges
      .filter((e) => byId.has(e.source) && byId.has(e.target))
      // Correlations are off the map for now; an older backend may still send them.
      .filter((e) => e.kind !== "recall")
      .map((e) => ({
        source: byId.get(e.source)!,
        target: byId.get(e.target)!,
        id: e.id,
        kind: e.kind,
        reasoning: e.reasoning,
      }));

    // A conversation that produced no ideas is clutter: it has no ideas to
    // hang off it, and the map is a map of what was thought.
    const claimed = new Set<string>();
    for (const l of links) if (l.kind === "from") claimed.add((l.source as Node).data.id);
    const kept = nodes.filter((n) => n.data.kind !== "conversation" || claimed.has(n.data.id));
    if (kept.length !== nodes.length) {
      nodes = kept;
      byId = new Map(nodes.map((n) => [n.data.id, n]));
      links = links.filter(
        (l) => byId.has((l.source as Node).data.id) && byId.has((l.target as Node).data.id),
      );
    }

    nodesRef.current = nodes;
    linksRef.current = links;
    setEmpty(nodes.length === 0);

    simRef.current?.stop();

    for (const n of nodes) {
      n.fx = null;
      n.fy = null;
      n.vx = 0;
      n.vy = 0;
    }
    moonsRef.current = moonsOf(nodes);

    // Obsidian sizes a note by how many links it has, and nothing else.
    const degree = new Map<Node, number>();
    for (const l of links) {
      for (const end of [l.source as Node, l.target as Node]) degree.set(end, (degree.get(end) ?? 0) + 1);
    }
    for (const n of nodes) {
      if (tethered(n)) continue;
      n.r = 4 + Math.sqrt(degree.get(n) ?? 0) * 2.2;
    }
    const sim = forceSimulation<Node, Link>(nodes)
      .force(
        "link",
        forceLink<Node, Link>(links)
          .id((n) => n.data.id)
          .distance((l) => {
            // The spacing setting widens and narrows the springs as well as
            // the push: without this it only moved the charge, and "roomy"
            // mostly fought the link springs instead of spreading the map.
            const spacing = SPREAD_INNER[spreadRef.current];
            // A moon is already pinned beside its planet every frame, so this
            // spring can only pull on the *planet*. At the "related" distance
            // it would shove the claim 280 units away from its own answer.
            if (l.kind === "answers" || l.kind === "bridges") return MOON_ORBIT;
            return OBSIDIAN.link * spacing;
          })
          .strength((l) =>
            l.kind === "answers" || l.kind === "bridges" ? 0 : OBSIDIAN.linkStrength,
          ),
      )
      // Bigger nodes push harder, so conversations claim their own space.
      .force("charge", forceManyBody<Node>().strength((n) => chargeOf(n)))
      .force("tags", tagOfNode.size ? forceTags(tagOfNode) : null)
      // Grouped by category, the groups have to clear each other as wholes —
      // the discs the paint pass draws round them are in this same layout's
      // coordinates, so this is what keeps the rings from overlapping.
      .force("tagGroups", tagOfNode.size ? forceTagGroups(tagOfNode, links) : null)
      // The label hangs below the node rather than around it, so this is an
      // approximation, not a tight fit — but it is what keeps a node with a
      // long title from being crowded before its label ever gets a chance to
      // draw.
      .force("collide", forceCollide<Node>().radius((n) => collideOf(n)))
      // Strong enough to hold the map around the origin, so the initial framing
      // stays valid as the simulation keeps moving. Too weak and it slowly
      // wanders out of view while you watch it.
      .force("center", forceCenter(0, 0).strength(0.25))
      // Ideas only link back to the conversations they came from, so anything
      // disconnected from the rest — a conversation whose ideas nobody
      // returned to — feels no pull but the charge's push, and given enough
      // ticks flies off on its own. A gentle spring to the origin per axis
      // holds every component in one map while leaving the local shape to the
      // links; forceCenter alone translates the centroid and cannot do this.
      .force("x", forceX(0).strength(OBSIDIAN.center))
      .force("y", forceY(0).strength(OBSIDIAN.center))
      .alphaDecay(0.02)
      // Never freezes completely: a nudge keeps it alive enough to respond to a
      // drag without needing to be woken up.
      .alphaMin(0.001)
      .velocityDecay(0.35);

    simRef.current = sim;
    sim.alpha(1);
    // Constructing a simulation starts d3's timer. Stop it: the render loop is
    // the only thing that may advance this one, or the two clocks compound.
    sim.stop();
    simAccRef.current = 0;
    simFrameRef.current = null;
    simEndedRef.current = false;

    // Let it find most of its shape before framing, or the first fit
    // captures the initial scatter. Only most: ticking all the way to rest in
    // one go froze the app for seconds on a large map, every time the style
    // changed or the map came back on screen.
    settleFor(sim, 60);
    // Before the frame is measured, or a moon the simulation flung somewhere
    // is part of what the map is framed around.
    settleMoons(moonsRef.current);
    fitToView();
    // What the budget left unsettled finishes live. Frame it again when it
    // comes to rest — unless the view has been moved in the meantime.
    //
    // Until then the frame follows it (see `draw`): a large map that was only
    // a few ticks into spreading out when it was framed otherwise grew past
    // the edges and out of sight while it settled.
    framedRef.current = { ...viewRef.current };
    // Not `sim.on("end")`: that fires from d3's timer, which is stopped here.
    // The render loop calls this the first time alpha falls below its minimum.
    simEndRef.current = () => {
      const v = viewRef.current;
      const framed = framedRef.current;
      framedRef.current = null;
      if (framed && v.x === framed.x && v.y === framed.y && v.scale === framed.scale) fitToView();
    };
    // Rebuilds when the folder changes: a folder is a separate tree, so the
    // map has to be a different map, not the same one filtered on screen.
  }, [fitToView, folder]);

  useEffect(() => {
    buildRef.current = () => void build();
  }, [build]);

  // Grouping changed, or a tag did while grouped: lay the map out again.
  useEffect(() => {
    try {
      localStorage.setItem("map.groupByTag", byTag ? "1" : "0");
    } catch {
      // Only the memory of the choice is lost.
    }
    if (byTagRef.current === byTag) return;
    byTagRef.current = byTag;
    void build();
  }, [byTag, build]);
  useEffect(() => onCategoriesChanged(() => void build()), [build]);

  useEffect(() => {
    void build();
    const sub = onIdeasChanged(() => void build());
    return () => {
      void sub.then((un) => un());
      simRef.current?.stop();
    };
  }, [build]);

  // Advance the simulation on the wall clock, in fixed steps, however fast the
  // display happens to refresh. d3's own `alphaDecay` and `velocityDecay` are
  // per tick, so the only way the map settles at the same speed everywhere is
  // for the number of ticks per second to be the same everywhere.
  const stepSimulation = useCallback(() => {
    const sim = simRef.current;
    if (!sim) return;
    const now = performance.now();
    const last = simFrameRef.current;
    simFrameRef.current = now;
    if (last === null) return;
    // Capped, so a window that was hidden or a frame that stalled does not
    // come back and run a thousand ticks at once.
    simAccRef.current = Math.min(simAccRef.current + (now - last), SIM_STEP_MS * 6);
    while (simAccRef.current >= SIM_STEP_MS) {
      simAccRef.current -= SIM_STEP_MS;
      // At rest until something reheats it. The order below is d3's: tick
      // first, then test, because a tick is what pulls alpha back up toward a
      // raised `alphaTarget` — testing first would leave a map that had
      // already come to rest unable to respond to a drag.
      if (simEndedRef.current) {
        simAccRef.current = 0;
        break;
      }
      sim.tick();
      if (sim.alpha() < sim.alphaMin()) {
        simEndedRef.current = true;
        simEndRef.current?.();
        simAccRef.current = 0;
        break;
      }
    }
  }, []);

  // One render loop for the life of the component. The simulation is stepped
  // just above; this only draws, so panning and hovering stay smooth while it
  // settles.
  useEffect(() => {
    const loop = () => {
      // Nothing is drawn while the map is off screen — another tab, a hidden
      // panel, a minimised window. A zero-sized canvas still ran the whole
      // frame, and the rest of the app paid for it.
      // The next frame is asked for first: a frame that threw used to end the
      // loop for good, leaving the map blank until the app was restarted.
      frameRef.current = requestAnimationFrame(loop);
      const c = canvasRef.current;
      if (!c || c.clientWidth === 0 || document.hidden) return;
      stepSimulation();
      try {
        draw();
      } catch (err) {
        console.error("map frame failed", err);
      }
    };
    frameRef.current = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frameRef.current);
  }, [draw, stepSimulation]);

  useEffect(() => {
    const refresh = () => {
      paletteRef.current = readPalette();
      void build();
    };
    const attr = new MutationObserver(refresh);
    attr.observe(document.documentElement, { attributeFilter: ["data-theme", "data-accent"] });
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", refresh);
    return () => {
      attr.disconnect();
      media.removeEventListener("change", refresh);
    };
  }, [build]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    // Refit whenever the canvas changes size by a meaningful amount, not just
    // once. The map lives in a side panel that can be expanded to fill the
    // pane, and keeping the old framing across that leaves everything in a
    // knot in the middle of a mostly empty canvas.
    let lastW = 0;
    let lastH = 0;
    let settle: number | undefined;
    const ro = new ResizeObserver(() => {
      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      if (!w || !h) return;
      if (Math.abs(w - lastW) < 24 && Math.abs(h - lastH) < 24) return;
      lastW = w;
      lastH = h;
      // Debounced: the expand is animated, so this fires every frame of it and
      // refitting mid-transition would fight the animation.
      window.clearTimeout(settle);
      // Crossing between panel and full pane changes the rules, and the
      // forces read them once when they are set — so nudge the simulation
      // hard enough to settle into the new spacing.
      settle = window.setTimeout(() => {
        // d3 precomputes every force's per-node values once, in `initialize`,
        // so an accessor that reads the rules is only consulted then. Re-seeding
        // the links made the *distance* accessor read the new rules — and left
        // collision radii and charge strengths at whatever was computed the
        // first time, which for a panel still hidden was the cramped set. That
        // is what packed the full-page map together: padding of six and no room
        // reserved for labels at all.
        //
        // Re-setting an accessor is how you ask d3 to initialise again; the
        // functions are the same ones, they just have to be handed back.
        const sim = simRef.current;
        if (sim) {
          const link = sim.force("link") as
            | { links: (l: Link[]) => unknown; initialize?: unknown }
            | undefined;
          if (link && typeof link.links === "function") link.links(linksRef.current);

          const collide = sim.force("collide") as
            | { radius: (f: (n: Node) => number) => unknown }
            | undefined;
          if (collide && typeof collide.radius === "function") {
            collide.radius((n: Node) => collideOf(n));
          }

          const charge = sim.force("charge") as
            | { strength: (f: (n: Node) => number) => unknown }
            | undefined;
          if (charge && typeof charge.strength === "function") {
            charge.strength((n: Node) => chargeOf(n));
          }

          sim.alpha(0.8);
          simEndedRef.current = false;
          // Tick the restart out to its own minimum before fitting — the same
          // discipline the first build runs. Leaving the simulation to drift
          // after the fit let the map wander out of the frame that had just
          // been computed for it, and branches ended up pointing at nodes
          // that were no longer where the frame said.
          settleFor(sim, 60);
        }
        // Opening a file resizes the canvas, and refitting here threw away the
        // framing that opening it had just set up. Re-aim at what is being
        // looked at instead, so it ends up centred in the space that is left.
        // Closing a file after letting go of its node resizes the canvas
        // too, and a refit there zoomed all the way out.
        const focused = focusNodeRef.current;
        if (focused) travelTo(focused);
        else if (keepViewRef.current) keepViewRef.current = false;
        else fitToView();
      }, 180);
    });
    ro.observe(canvas);
    return () => {
      window.clearTimeout(settle);
      ro.disconnect();
    };
  }, [fitToView]);

  function screenPos(n: Node) {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const s = toScreen(n, canvas.clientWidth, canvas.clientHeight);
    const k = viewRef.current.scale;
    return {
      x: s.x,
      y: s.y,
      r: drawnRadius(n.r, k, canvas.clientWidth),
      color: n.color,
      below: s.y > canvas.clientHeight / 2,
      width: canvas.clientWidth,
      disc: true,
    };
  }

  /**
   * Frame a node: travel the view to it, and name it along with everything it
   * touches.
   *
   * The neighbours matter more than the node itself. A conversation is only
   * worth looking at closely to see what came out of it, and an idea to see
   * what it sits next to — so pointing at either one names the whole cluster
   * rather than the single dot you happened to hit.
   */
  function focusOn(n: Node) {
    if (focusNodeRef.current === n) {
      focusNodeRef.current = null;
      revealRef.current = new Set();
      cancelTravel();
      return;
    }
    focusNodeRef.current = n;
    const near = new Set<string>([n.data.id]);
    for (const l of linksRef.current) {
      if (l.kind === "tag") continue;
      const a = l.source as Node;
      const b = l.target as Node;
      if (a === n) near.add(b.data.id);
      if (b === n) near.add(a.data.id);
    }
    revealRef.current = near;

    travelTo(n);
  }

  /** Stop a flight in progress, releasing whatever it had pinned. */
  function cancelTravel() {
    const travel = travelRef.current;
    if (!travel) return;
    travel.node.fx = null;
    travel.node.fy = null;
    travelRef.current = null;
  }

  /**
   * Zoom about the middle of the map, by a factor.
   *
   * The same arithmetic the wheel does, minus the cursor: a button has no
   * position on the map, so the centre of the frame is what stays put.
   */
  function zoomBy(factor: number) {
    const canvas = canvasRef.current;
    if (!canvas) return;
    cancelTravel();
    const v = viewRef.current;
    const scale = Math.min(MAX_ZOOM, Math.max(minZoom(fitScaleRef.current), v.scale * factor));
    if (scale === v.scale) return;
    const k = scale / v.scale;
    v.x *= k;
    v.y *= k;
    v.scale = scale;
    // Pulling back is a way of saying you are done with what you were looking
    // at, the same as it is on the wheel.
    if (factor < 1 && focusNodeRef.current && !panelRef.current) {
      focusNodeRef.current = null;
      revealRef.current = new Set();
    }
    dropHover();
  }

  /** Let go of whatever was being pointed at. The overlay is anchored to
   *  where the node was on screen, so any move of the view leaves it sitting
   *  over empty map. */
  function dropHover() {
    releasePin(hoverRef.current);
    hoverRef.current = null;
    setHovered(null);
    setHoverAt(null);
  }

  /**
   * Release a node that was held still because it was being pointed at.
   *
   * A node being dragged keeps its drag pin, and one being flown to keeps its
   * travel pin — releasing those here would be the same bug wearing gloves.
   */
  function releasePin(n: Node | null) {
    if (!n || dragNodeRef.current === n || travelRef.current?.node === n) return;
    n.fx = null;
    n.fy = null;
  }

  /** Fly the view to a node and hold it still while doing so. */
  function travelTo(n: Node) {
    const v = viewRef.current;
    // Pinned for the flight. Without this the node drifts under the simulation
    // while the view is moving toward it, and the whole map appears to shake.
    n.fx = n.x ?? 0;
    n.fy = n.y ?? 0;
    travelRef.current = {
      node: n,
      fromX: v.x,
      fromY: v.y,
      fromScale: v.scale,
      // Close enough to read, without throwing away the surroundings. Already
      // closer than that, and the zoom is left where it was.
      toScale: Math.min(2.2, Math.max(v.scale, 1.15)),
      toX: n.fx,
      toY: n.fy,
      t0: performance.now(),
    };
  }

  /** The pointer's shape: a hand over bare map, a pointer over anything live.
   *  Set in JS because the whole map is one canvas — there is no element for a
   *  CSS `cursor: pointer` to hang off. */
  function setCursor(cursor: string) {
    const canvas = canvasRef.current;
    if (canvas) canvas.style.cursor = cursor;
  }

  /**
   * Whether relation lines answer to the pointer at this zoom.
   *
   * The gate exists because a line pulled back far enough is a pixel among
   * pixels and its popup a fifth of the screen. A contradiction is the one
   * thing on the map asking a question, though, so lines always answer.
   */
  function edgesReadable(): boolean {
    // Always. A contradiction is the one thing on the map asking a question,
    // and gating it by zoom left the red lines of a framed map unclickable —
    // the hit tolerance is in screen pixels, so it is as easy to hit far out.
    return true;
  }

  /** The nearest node under the pointer. */
  function nodeAt(clientX: number, clientY: number): Node | null {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const px = clientX - rect.left;
    const py = clientY - rect.top;

    // `clientWidth`, not `rect.width`, because that is what `draw` projects
    // through. They agree today and would quietly stop agreeing the moment
    // the canvas gained a border.
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;

    let best: Node | null = null;
    let bestDist = Infinity;
    for (const n of nodesRef.current) {
      const s = toScreen(n, w, h);
      const drawn = drawnRadius(n.r, viewRef.current.scale, canvas.clientWidth);
      // Only the node itself answers, not a comfort zone round it: a title
      // should appear when the pointer is on the dot, not merely near it.
      const r = Math.max(drawn, 3);
      const d = Math.hypot(px - s.x, py - s.y);
      if (d <= r && d < bestDist) {
        best = n;
        bestDist = d;
      }
    }
    return best;
  }

  function isRelation(link: Link): boolean {
    return (
      link.kind === "related" ||
      link.kind === "recall" ||
      link.kind === "contradicts"
    );
  }

  /**
   * A relation line as drawn: a straight cubic curve from one idea to the
   * other. One definition for drawing and hit test.
   */
  function relationCurve(link: Link, w: number, h: number) {
    const na = link.source as Node;
    const nb = link.target as Node;
    const a = toScreen(na, w, h);
    const b = toScreen(nb, w, h);
    const len = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    const dx = (b.x - a.x) / len;
    const dy = (b.y - a.y) / len;
    const reach = len / 3;
    const c1 = { x: a.x + reach * dx, y: a.y + reach * dy };
    const c2 = { x: b.x - reach * dx, y: b.y - reach * dy };
    return { a, b, c1, c2, len };
  }

  /** The nearest correlation or contradiction line, if the click landed close
   *  enough to it — the only edges meant to be clickable. */
  function edgeAt(clientX: number, clientY: number): Link | null {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const px = clientX - rect.left;
    const py = clientY - rect.top;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;

    let best: Link | null = null;
    // Generous enough to land on a dashed line by hand.
    let bestDist = 12;
    for (const link of linksRef.current) {
      if (!isRelation(link)) continue;
      // The drawn line, not the straight chord.
      const { a, b, c1, c2, len } = relationCurve(link, w, h);
      const pts = sampleCubic(a, c1, c2, b, Math.min(160, Math.max(24, Math.ceil(len / 4))));
      const d = polylineDistance(pts, px, py);
      if (d < bestDist) {
        best = link;
        bestDist = d;
      }
    }
    return best;
  }

  /** Canvas coordinates to world coordinates: the exact inverse of `toScreen`. */
  function toWorld(clientX: number, clientY: number) {
    const canvas = canvasRef.current!;
    const rect = canvas.getBoundingClientRect();
    const v = viewRef.current;
    const k = v.scale;
    return {
      x: (clientX - rect.left - rect.width / 2 - v.x) / k,
      y: (clientY - rect.top - rect.height / 2 - v.y) / k,
    };
  }

  return (
    <div className={`split${panel && panelSide === "left" ? " panel-left" : ""}`}>
    <div
      className="split-main graph-wrap"
      // Hover ends when the pointer leaves the map — not when it lands on the
      // hover overlay, which is part of the hover state. On the canvas, the
      // nudge circles (which start stacked on the node before animating outward)
      // stole the pointer the instant they appeared, clearing the very hover that
      // created them.
      onMouseLeave={() => {
        panRef.current = null;
        if (dragNodeRef.current) {
          dragNodeRef.current.fx = null;
          dragNodeRef.current.fy = null;
          dragNodeRef.current = null;
          // Or the layout is left running hot forever, never coming to rest.
          simRef.current?.alphaTarget(0);
        }
        releasePin(hoverRef.current);
        hoverRef.current = null;
        setHovered(null);
        setHoverAt(null);
        edgeHoverRef.current = null;
        setEdgeHover(null);
        setCursor("");
      }}
    >
      <canvas
        ref={canvasRef}
        className="graph"
        onMouseDown={(e) => {
          // The right button belongs to the context menu. Letting it through
          // here made a right-press pin a node and its release run the click
          // path — so opening the menu also flew the map into the idea and
          // opened its file underneath the menu.
          if (e.button !== 0) return;
          // Any deliberate move of the view takes it over from the animation.
          cancelTravel();
          setCursor("grabbing");
          // With the nodes locked, pressing one is never the start of a drag.
          // Panning still works, and so does clicking through. No zoom gate:
          // pointing shows a hand at every zoom, so a press under that hand has
          // to pick the node up rather than pan.
          const hit = !lockRef.current ? nodeAt(e.clientX, e.clientY) : null;
          if (hit) {
            // Pinned while held, so the rest of the map reorganises around it.
            dragNodeRef.current = hit;
            // Held where it already is, and the layout left asleep: a press
            // is usually a click, and waking the simulation for one flung
            // loose clusters off the map.
            // The first real movement of the drag wakes it instead.
            hit.fx = hit.x ?? 0;
            hit.fy = hit.y ?? 0;
            // Drop the hover overlay. It is anchored to where the node was when
            // you pointed at it, so during a drag the nudges hang in empty space
            // while the node moves away — and dimming the map is the opposite of
            // what you want while pushing it around.
            hoverRef.current = null;
            setHovered(null);
            setHoverAt(null);
          }
          panRef.current = { x: e.clientX, y: e.clientY, moved: false };
        }}
        onMouseMove={(e) => {
          const drag = dragNodeRef.current;
          if (drag) {
            setCursor("grabbing");
            const w = toWorld(e.clientX, e.clientY);
            drag.fx = w.x;
            drag.fy = w.y;
            // Same threshold the pan branch uses. Marking this moved on any
            // motion event at all meant a click only counted if the pointer
            // held perfectly still between press and release — one pixel of
            // tremor, and opening a node silently did nothing.
            const pan = panRef.current;
            if (pan && !pan.moved && Math.abs(e.clientX - pan.x) + Math.abs(e.clientY - pan.y) > 2) {
              pan.moved = true;
              simRef.current?.alphaTarget(0.3);
              simEndedRef.current = false;
            }
            return;
          }
          const pan = panRef.current;
          if (pan) {
            setCursor("grabbing");
            const dx = e.clientX - pan.x;
            const dy = e.clientY - pan.y;
            if (Math.abs(dx) + Math.abs(dy) > 2) pan.moved = true;
            viewRef.current.x += dx;
            viewRef.current.y += dy;
            pan.x = e.clientX;
            pan.y = e.clientY;
            // A pan moves every node out from under the pointer. The hover
            // overlay is anchored to where its node stood when you pointed at
            // it, so carrying it through the pan hangs a card in empty space
            // at the old position — dropped here, re-tested once the view is
            // still again.
            if (hoverRef.current) dropHover();
            return;
          }
          // Pointing works at every zoom. It used to stop below the zoom where
          // a label could be read, which made the far half of the map feel
          // dead — and the failure it guarded against is answered in the render
          // below: pulled back far enough, pointing at a speck draws only the
          // node's own ring and name, not the card that dims the whole map.
          const hit = nodeAt(e.clientX, e.clientY);

          if (hit !== hoverRef.current) {
            // Whatever was held still for being pointed at goes back into the
            // movement of the map, and the one being pointed at now holds
            // still for as long as it is being read.
            releasePin(hoverRef.current);
            hoverRef.current = hit;
            if (hit && !dragNodeRef.current) {
              hit.fx = hit.x ?? 0;
              hit.fy = hit.y ?? 0;
            }
            setHovered(hit?.data ?? null);
            const at = hit ? screenPos(hit) : null;
            setHoverAt(at);
          }

          // A correlation or contradiction line names how two ideas connect —
          // worth reading on the way past, not worth a click to find out.
          if (hit) {
            setCursor("pointer");
            if (edgeHoverRef.current) {
              edgeHoverRef.current = null;
              setEdgeHover(null);
            }
            return;
          }
          // The lines keep their gate, though the nodes lost theirs: a relation line
          // at that zoom is a pixel among pixels and its popup is a fifth of
          // the screen, so it is a large explanation of a line nobody can
          // point at on purpose.
          const edge = edgesReadable() ? edgeAt(e.clientX, e.clientY) : null;
          if (edge) {
            const rect = canvasRef.current?.getBoundingClientRect();
            const next = {
              kind: edge.kind as "related" | "recall" | "contradicts",
              a: (edge.source as Node).data,
              b: (edge.target as Node).data,
              reasoning: edge.reasoning,
              x: rect ? e.clientX - rect.left : 0,
              y: rect ? e.clientY - rect.top : 0,
            };
            edgeHoverRef.current = next;
            setEdgeHover(next);
            setCursor("pointer");
          } else {
            setCursor("");
            if (edgeHoverRef.current) {
              edgeHoverRef.current = null;
              setEdgeHover(null);
            }
          }
        }}
        onMouseUp={(e) => {
          // A release of any other button is not a click: the press was never
          // allowed to start a drag or a pan, and it must not finish one.
          if (e.button !== 0) return;
          const wasDrag = panRef.current?.moved ?? false;
          setCursor("");
          if (dragNodeRef.current) {
            // Released back into the simulation rather than left pinned, so the
            // map keeps behaving like one thing.
            dragNodeRef.current.fx = null;
            dragNodeRef.current.fy = null;
            dragNodeRef.current = null;
            simRef.current?.alphaTarget(0);
          }
          panRef.current = null;
          if (wasDrag) return;

          // A node answers a click at every zoom, the same as it answers
          // hovering. Pulled back, the hover names the dot before it is
          // clicked, so the click is not a guess.
          const hit = nodeAt(e.clientX, e.clientY);
          if (!hit) {
          // A contradiction is the one edge worth clicking: it is the only
          // thing on the map that asks the person a question. Checked before
          // the map is cleared, or the click would only ever dismiss labels.
          const edge = edgesReadable() ? edgeAt(e.clientX, e.clientY) : null;
            if (edge && edge.kind === "contradicts" && edge.id !== undefined) {
              const a = (edge.source as Node).data;
              const b = (edge.target as Node).data;
              if (a.idea_id !== null && b.idea_id !== null) {
                setEdgeHover(null);
                setResolving({
                  relationId: edge.id,
                  a: { idea_id: a.idea_id, claim: a.label },
                  b: { idea_id: b.idea_id, claim: b.label },
                  reasoning: edge.reasoning,
                });
                return;
              }
            }
            // Clicking the bare map puts the titles away again, leaving the
            // view where it is.
            if (focusNodeRef.current) keepViewRef.current = true;
            focusNodeRef.current = null;
            revealRef.current = new Set();
            cancelTravel();
            return;
          }
          // Clicking the node already in focus lets go of it. The view stays
          // where it is: letting go of a thing is not asking to see the
          // whole map again.
          if (focusNodeRef.current === hit) {
            keepViewRef.current = true;
            focusNodeRef.current = null;
            revealRef.current = new Set();
            cancelTravel();
            if (panelRef.current) setPanel(null);
            return;
          }
          // The file and the framing are one thing. A node whose file is
          // already open closes it and stays where it is — flying the map
          // somewhere while taking away what you were reading is the worst of
          // both. Anything else opens and travels together.
          // A moon opens the file of the idea it hangs from — that is where
          // its dispute lives, and where the answer can be added to or taken
          // back. It has no file of its own to open, deliberately: it is a
          // reply to a claim, not a claim.
          const isConversation = hit.data.kind === "conversation";
          const id = isConversation ? hit.data.session_id : hit.data.idea_id;
          if (id === null) return;
          const kind = isConversation ? "conversation" : "idea";
          if (onOpenFile) {
            focusOn(hit);
            onOpenFile(kind, id);
            return;
          }
          if (panelRef.current?.kind === kind && panelRef.current.id === id) {
            focusNodeRef.current = null;
            revealRef.current = new Set();
            cancelTravel();
            setPanel(null);
            return;
          }
          focusOn(hit);
          setPanel({ kind, id });
        }}
        onContextMenu={(e) => {
          // The map's own menu, not the browser's. A node answers here on the
          // same terms as a click, at every zoom.
          e.preventDefault();
          const hit = nodeAt(e.clientX, e.clientY);
          if (!hit) return;
          setMenu({ x: e.clientX, y: e.clientY, node: hit.data });
        }}
        onWheel={(e) => {
          const canvas = canvasRef.current;
          if (!canvas) return;
          cancelTravel();
          const rect = canvas.getBoundingClientRect();
          const px = e.clientX - rect.left - rect.width / 2;
          const py = e.clientY - rect.top - rect.height / 2;
          const v = viewRef.current;
          const scale = Math.min(
            MAX_ZOOM,
            Math.max(minZoom(fitScaleRef.current), v.scale * Math.exp(-e.deltaY * 0.0015)),
          );
          // Pulling back is a way of saying you are done with what you were
          // looking at, the same as clicking away from it. Zooming further in
          // is not — that is still looking. Neither is pulling back while a
          // file is open: that is reading one thing and glancing at where it
          // sits, and dropping the focus there would leave the open file with
          // nothing lit on the map.
          if (scale < v.scale && focusNodeRef.current && !panelRef.current) {
            focusNodeRef.current = null;
            revealRef.current = new Set();
          }
          // Whatever is under the cursor stays under it.
          const k = scale / v.scale;
          v.x = px - (px - v.x) * k;
          v.y = py - (py - v.y) * k;
          v.scale = scale;
          // The overlay is anchored to where the node was on screen when it
          // was pointed at. Zooming moves the node and left the highlight
          // behind, sitting over empty map — so it goes, the same way it does
          // when the map is dragged.
          dropHover();
        }}
      />

      {/* The map's own zoom, as icons, in the corner opposite the arrange
          panel. "Fit" used to be a bare text button pinned to the top left —
          which is exactly where the arrange chip sits, so the one control
          that gets you back to seeing everything was underneath the one that
          changes how it is drawn, invisible and unclickable. It was also the
          only button in the app wearing none of the app's own clothes. */}
      {!empty && (
        <div className="graph-zoom">
          <button
            type="button"
            className="icon-btn"
            data-tip="Closer"
            aria-label="Zoom in"
            onClick={() => zoomBy(ZOOM_STEP)}
          >
            <IconZoomIn />
          </button>
          <button
            type="button"
            className="icon-btn"
            data-tip="Further back"
            aria-label="Zoom out"
            onClick={() => zoomBy(1 / ZOOM_STEP)}
          >
            <IconZoomOut />
          </button>
          <button
            type="button"
            className="icon-btn"
            data-tip="Frame everything"
            aria-label="Frame everything"
            onClick={() => {
              cancelTravel();
              focusNodeRef.current = null;
              revealRef.current = new Set();
              dropHover();
              fitToView();
              simRef.current?.alpha(0.4);
              simEndedRef.current = false;
            }}
          >
            <IconFit />
          </button>
        </div>
      )}

      {!empty && (
        <div className="graph-arrange">
          {/* The map's own settings live here rather than two tabs away in
              Settings: the spacing between nodes, how conversations are
              grouped, and whether a node can be dragged. They change the thing
              on screen, so they sit on it. */}
          <button
            type="button"
            className={showArrange ? "graph-arrange-btn on" : "graph-arrange-btn"}
            aria-expanded={showArrange}
            onClick={() => setShowArrange((v) => !v)}
          >
            Arrange
          </button>
          {showArrange && (
            <div className="graph-arrange-panel">
              <p className="graph-arrange-head">Spacing</p>
              <div className="graph-arrange-row">
                {MAP_SPREADS.map((m) => (
                  <button
                    type="button"
                    key={m.value}
                    className={spread === m.value ? "on" : undefined}
                    title={m.blurb}
                    onClick={() => {
                      void getSettings().then((st) =>
                        saveSettings({ ...st, map_spread: m.value }),
                      );
                    }}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
              <p className="graph-arrange-head">Conversations</p>
              <div className="graph-arrange-row">
                <button
                  type="button"
                  className={!byTag ? "on" : undefined}
                  onClick={() => setByTag(false)}
                >
                  As they are
                </button>
                <button
                  type="button"
                  className={byTag ? "on" : undefined}
                  title="Put conversations of the same category together"
                  onClick={() => setByTag(true)}
                >
                  Grouped by category
                </button>
              </div>
              <p className="graph-arrange-head">Moving the nodes</p>
              <div className="graph-arrange-row">
                <button
                  type="button"
                  className={!locked ? "on" : undefined}
                  title="Push nodes around; a force layout reorganises around the one you hold"
                  onClick={() => {
                    void getSettings().then((st) => saveSettings({ ...st, map_lock_nodes: false }));
                  }}
                >
                  Free
                </button>
                <button
                  type="button"
                  className={locked ? "on" : undefined}
                  title="Nothing can be dragged out of place — the layout stays exactly as drawn"
                  onClick={() => {
                    void getSettings().then((st) => saveSettings({ ...st, map_lock_nodes: true }));
                  }}
                >
                  Locked
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {empty && (
        <p className="empty graph-empty">
          Nothing mapped yet. Have a conversation and press Done.
        </p>
      )}

      {hovered &&
        hoverAt &&
        // Pulled back far enough, pointing at a speck draws only the ring and
        // the name on the canvas — the dimming card over a dot nobody can read
        // the nudges of is the wash that made pointing stop below this zoom
        // once before.
        viewRef.current.scale >= READABLE_ZOOM && <Nudges node={hovered} at={hoverAt} />}

      {/* The hovered node's name is drawn on the canvas beside it — the card
          that used to pin itself to a corner of the screen said the same
          thing twice, and stayed long after the pointer had moved on. */}

      <div className={legendAll ? "graph-key all" : "graph-key"}>
        <span className="conv-key">
          <i style={{ background: "var(--accent)" }} /> conversation
        </span>
        {/* Every category can be reached, but only the first few are listed
            until asked — a pinned one always stays in view. */}
        {(legendAll
          ? legend
          : legend.filter(([name], i) => i < LEGEND_SHOWN || name === legendPin)
        ).map(([name, color]) => (
          <button
            type="button"
            key={name}
            // Hovering previews the highlight; clicking pins it, which is also
            // what puts that category's conversations' titles on the map.
            className={legendPin === name ? "on pinned" : legendFocus === name ? "on" : undefined}
            aria-pressed={legendPin === name}
            onClick={() => {
              const next = legendPin === name ? null : name;
              legendPinRef.current = next;
              setLegendPin(next);
            }}
            onMouseEnter={() => {
              legendHoverRef.current = name;
              setLegendFocus(name);
            }}
            onMouseLeave={() => {
              legendHoverRef.current = null;
              setLegendFocus(null);
            }}
          >
            <i style={{ background: color }} /> {name}
          </button>
        ))}
        {legend.length > LEGEND_SHOWN && (
          <button type="button" className="more" onClick={() => setLegendAll((a) => !a)}>
            {legendAll ? "show fewer" : `and ${legend.length - LEGEND_SHOWN} more`}
          </button>
        )}
      </div>

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          items={
            menu.node.kind === "conversation" && menu.node.session_id !== null
              ? [
                  {
                    label: "Archive it",
                    confirm: "Yes, archive it",
                    onSelect: () =>
                      void setSessionArchived(menu.node.session_id!, true).then(() => build()),
                  },
                  {
                    label: "Read it again",
                    confirm: "Yes, read it again",
                    onSelect: () =>
                      void reextractSession(menu.node.session_id!).then(() => build()),
                  },
                  {
                    label: "Delete it",
                    danger: true,
                    confirm: "Yes, delete it",
                    onSelect: () =>
                      void deleteSession(menu.node.session_id!).then(() => {
                        setPanel(null);
                        void build();
                      }),
                  },
                ]
              : [
                  {
                    label: "Delete this idea",
                    danger: true,
                    confirm: "Yes, delete it",
                    onSelect: () => {
                      if (menu.node.idea_id === null) return;
                      void deleteIdea(menu.node.idea_id).then(() => {
                        setPanel(null);
                        void build();
                      });
                    },
                  },
                ]
          }
        />
      )}

      {edgeHover && (
        <div
          className="relation-popup"
          style={{
            left: edgeHover.x,
            top: edgeHover.y,
          }}
        >
          <div className={`relation-kind ${edgeHover.kind}`}>
            {edgeHover.kind === "contradicts" ? "Contradiction" : "Related"}
          </div>
          <div className="relation-side">{edgeHover.a.label}</div>
          <div className="relation-side">{edgeHover.b.label}</div>
          {/* Captured when the pair was judged, not reconstructed now — the
              only moment anything knew. Absent on the older links, and on the
              ones drawn from a similarity score alone. */}
          {edgeHover.reasoning && <div className="relation-why">{edgeHover.reasoning}</div>}
          {/* Otherwise the line is only ever a complaint. Said here because
              this is the moment somebody is looking at it. */}
          {edgeHover.kind === "contradicts" && (
            <div className="relation-do">Click to resolve it</div>
          )}
        </div>
      )}

      {resolving && (
        <Resolve
          a={resolving.a}
          b={resolving.b}
          relationId={resolving.relationId}
          reasoning={resolving.reasoning}
          // On the map, in its corner: the two nodes it is about are lit
          // behind it, and a sheet over everything hid the very pair being
          // argued about.
          docked
          onClose={() => setResolving(null)}
          onChanged={() => void build()}
        />
      )}

      </div>

      {!onOpenFile && panel && (
        <FilePanel side={panelSide} onSideChange={setPanelSide} width={panelWidth} onWidthChange={setPanelWidth}>
          {panel.kind === "idea" ? (
            <IdeaFile
              ideaId={panel.id}
              onOpenConversation={(id, ideaId) => openConversation.current(id, ideaId)}
              onClose={() => setPanel(null)}
            />
          ) : (
            <ConversationFile
              sessionId={panel.id}
              highlightIdea={panel.flash}
              onTrace={(id) => {
                tracedRef.current = id;
              }}
              onClose={() => setPanel(null)}
            />
          )}
        </FilePanel>
      )}
    </div>
  );
}

/**
 * The hover treatment: the map dims, and the AI's points on this node animate
 * out from behind it — green where the thinking holds, red where it is thin.
 *
 * DOM over the canvas rather than drawn into it, because these need text, hover
 * states, and transitions. Everything animates on transform and opacity only.
 */
function Nudges({
  node,
  at,
}: {
  node: GraphNode;
  at: { x: number; y: number; r: number; color: string; below: boolean; disc: boolean; width: number };
}) {
  const points = [
    ...node.strong.map((text) => ({ text, kind: "strong" as const })),
    ...node.weak.map((text) => ({ text, kind: "weak" as const })),
  ];
  if (points.length === 0) return null;

  // Beside the node and already open. The doubts used to hide behind a ring
  // of "AI" bubbles round the node, each read only by pointing at it — over
  // the node, and over its neighbours. Left of it where they fit, because its
  // name is drawn to its right.
  const left = at.x - at.r - 18 > 300 || at.x > at.width / 2;
  return (
    <div className="nudge-layer">
      <div className="wash" />
      {at.disc && (
      <span
        className="hover-node"
        style={
          {
            left: at.x,
            top: at.y,
            width: at.r * 2,
            height: at.r * 2,
            background: at.color,
            "--halo": at.color,
          } as React.CSSProperties
        }
      />
      )}
      <div
        className={left ? "ai-notes left" : "ai-notes"}
        style={{
          left: left ? undefined : at.x + at.r + 18,
          right: left ? at.width - at.x + at.r + 18 : undefined,
          top: at.y,
        }}
      >
        {points.map((p, i) => (
          <div
            key={i}
            className={`ai-note ${p.kind}`}
            style={{ animationDelay: `${i * 45}ms` }}
          >
            <span className="ai-note-mark">{p.kind === "strong" ? "AI · holds" : "AI · doubts"}</span>
            {p.text}
            {p.kind === "weak" && node.weak_quotes?.[p.text] && (
              <span className="note-context">“{node.weak_quotes[p.text]}”</span>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}

// Memoised: props are the folder and a stable callback, so App state changes
// that do not concern the map (a keystroke, a streamed token) leave it alone.
export default memo(Graph);
