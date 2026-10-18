import Select from "./Select";
import { memo, Fragment, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import {
  deleteSession,
  listSessions,
  markSessionOpened,
  onArchived,
  onSessionsChanged,
  renameSession,
  setSessionArchived,
  type SessionSummary,
} from "../lib/chat";
import { labelColor } from "../lib/labels";
import { onIdeasChanged } from "../lib/ideas";
import { useRememberedOpen } from "../lib/remembered";
import { autoName, longDate, whenAgo } from "../lib/format";
import { dismissRepeat, dismissedRepeats, laterRepeats, onRepeatsChanged } from "../lib/repeats";
import { ConversationFile } from "./Deep";
import Sheet from "./Sheet";
import MoveTo from "./MoveTo";
import { IconArchive, IconArrowUp, IconChevron, IconClock, IconClose, IconGroup, IconIdeas, IconRepeat, IconSearch, IconShort, IconStomach, IconTag } from "./Icons";
import ContextMenu, { iconFor, type ContextMenuItem } from "./ContextMenu";
import { sessionMenuItems } from "./SessionMenu";
import { isImportConversation } from "../lib/import";
import ImportNote from "./ImportNote";
import { isNoModelConversation } from "../lib/import";
import Markdown from "./Markdown";
import { Tree } from "./Helper";
import WindowedList from "./WindowedList";
import { t, useLang } from "../lib/i18n";
import { byNewest, fileTalkForDigest, forgetTalk, onTalksChanged, type Talk } from "../lib/talks";
import { onCategoriesChanged, seedFrom, categories as allCategories } from "../lib/categories";
import CategoryPicker from "./CategoryPicker";
import { onRecentChanged, markRead, RECENT_LIMIT, recentlyRead, type RecentEntry } from "../lib/recent";
import { categoriesInRows, onCategoriesInRowsChanged } from "../lib/railView";
import { sharedWords, textSimilarity } from "../lib/similarity";
import { getSettings, onSettingsChanged } from "../lib/settings";

/** Not read for ideas yet: waiting, or being read now. */
/** Read once, then picked back up: the new turns wait for the next read,
 *  which adds to what the first one found rather than starting over. */
function isContinued(s: SessionSummary): boolean {
  return isUnread(s) && s.digested_turns > 0 && s.turn_count > s.digested_turns;
}

function isUnread(s: SessionSummary): boolean {
  // A conversation queued for a re-read is not unread: it was read, and its
  // ideas are still there while it waits to be read again.
  return (
    !s.reread_queued &&
    !s.archived &&
    (s.extract_state === "pending" || s.extract_state === "extracting")
  );
}

/** Which of the head's controls a button is: age and ideas order the list,
 *  category narrows it to conversations wearing one. */
type SortKey = "age" | "ideas" | "category";
type Dir = "asc" | "desc";
/** One ordering rule. Several stack: the first decides, the next breaks its
 *  ties, and so on. */
type SortRule = { key: "age" | "ideas"; dir: Dir };

const SORTS: { key: SortKey; name: string; label: string; Icon: typeof IconClock }[] = [
  { key: "age", name: "Age", label: "Sort by age", Icon: IconClock },
  { key: "ideas", name: "Ideas", label: "Sort by number of ideas", Icon: IconIdeas },
  { key: "category", name: "Category", label: "Filter by category", Icon: IconTag },
];

/** The choices an ordering button offers, with giving it up last. */
function sortOptions(key: "age" | "ideas"): { label: string; dir: Dir | null }[] {
  if (key === "age")
    return [
      { label: "Oldest", dir: "asc" },
      { label: "Newest", dir: "desc" },
      { label: "Off", dir: null },
    ];
  return [
    { label: "Fewest", dir: "asc" },
    { label: "Most", dir: "desc" },
    { label: "Off", dir: null },
  ];
}

/** What an applied ordering rule says on its button once the icon is gone. */
function ruleText(key: "age" | "ideas", dir: Dir): string {
  if (key === "age") return dir === "asc" ? "Oldest" : "Newest";
  return dir === "asc" ? "Fewest" : "Most";
}

/**
 * The folder's conversations, beside the one being had.
 *
 * The Think tab is where a folder is talked to, so its past is what sits next
 * to the present: every conversation filed here, one click to read it whole,
 * one to pick it back up and continue it. Scoped hard to the folder — a list
 * that quietly included a neighbouring folder's thinking would read as
 * something it is not.
 */
function ConversationsRail({
  folder,
  action,
  version = 0,
  onContinue,
  openId,
  busy = false,
  onGone,
}: {
  folder: number | null;
  /** Sits in the head beside the folder's name — the Read button, told how
   *  many here are waiting. */
  action?: (unread: number) => React.ReactNode;
  /** Changes when a conversation has been filed, so the list is read again. */
  version?: number;
  /** Pick an archived conversation back up as the live one. */
  onContinue: (sessionId: number) => void;
  /** The conversation open in the chat, shown as selected. */
  openId?: number | null;
  /** A conversation is still loading; others can't be picked until it has. */
  busy?: boolean;
  /** A conversation was deleted or archived from here, so the chat can let go
   *  of it if it is the one open. */
  onGone?: (sessionId: number) => void;
}) {
  useLang();
  const [sessions, setSessions] = useState<SessionSummary[] | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  /** Whether the open conversation was reached from the repeat warning, so its
   *  file can say so and offer to delete it. */
  const [openRepeat, setOpenRepeat] = useState(false);
  /** A repeat and the conversation it repeats, read side by side. */
  const [comparing, setComparing] = useState<{ repeat: number; original: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Right-clicked, and where. */
  const [menu, setMenu] = useState<SessionSummary | null>(null);
  const [renaming, setRenaming] = useState<{ id: number; value: string } | null>(null);
  /** The conversation being filed somewhere else, or somewhere new. */
  const [moving, setMoving] = useState<number | null>(null);
  /** Archived ones are out of the way, not gone — one toggle brings them back. */
  const [showArchived, setShowArchived] = useState(false);
  /** The filter box, folded away until the magnifying glass is clicked. */
  const [finding, setFinding] = useState(false);
  const [query, setQuery] = useState("");
  /** Typing stays responsive in a folder of thousands: the keystroke paints
   *  the box, and the list is refiltered in the next, interruptible pass. */
  const slowQuery = useDeferredValue(query);
  /** Which sections are unfolded, remembered between visits and restarts. */
  const [unreadOpen, toggleUnread] = useRememberedOpen("rail.unreadOpen");
  const [restOpen, toggleRest] = useRememberedOpen("rail.restOpen");
  const [bubikOpen, toggleBubik] = useRememberedOpen("rail.bubikOpen", false);
  const [repeatsOpen, toggleRepeats] = useRememberedOpen("rail.repeatsOpen");
  const [recentOpen, toggleRecent] = useRememberedOpen("rail.recentOpen");
  const [recentEntries, setRecentEntries] = useState<RecentEntry[]>(recentlyRead);
  useEffect(() => onRecentChanged(() => setRecentEntries(recentlyRead())), []);
  /** How many the recent section holds, from Settings. 0 keeps it out. */
  const [recentCount, setRecentCount] = useState(RECENT_LIMIT);
  useEffect(() => {
    void getSettings()
      .then((s) => setRecentCount(s.rail_recent_count ?? RECENT_LIMIT))
      .catch(() => {});
    const un = onSettingsChanged((s) => setRecentCount(s.rail_recent_count ?? RECENT_LIMIT));
    return () => void un.then((f) => f());
  }, []);
  /** Whether a row says its category as a word, or only as a dot. A preview
   *  switch in Settings, read here so the rail redraws the moment it moves. */
  const [catInRows, setCatInRows] = useState(categoriesInRows);
  useEffect(() => onCategoriesInRowsChanged(() => setCatInRows(categoriesInRows())), []);
  /** The ordering rules in force, in the order they were added. Several stack:
   *  the first orders the list, the next breaks its ties. Empty is the app's
   *  own order: conversations as they were filed. */
  const [rules, setRules] = useState<SortRule[]>([]);
  /** Add, change or drop one ordering rule, keeping its place in the stack. */
  const applyRule = (key: "age" | "ideas", dir: Dir | null) => {
    setRules((rs) => {
      const i = rs.findIndex((r) => r.key === key);
      if (!dir) return rs.filter((r) => r.key !== key);
      if (i === -1) return [...rs, { key, dir }];
      const next = [...rs];
      next[i] = { key, dir };
      return next;
    });
    setOpenSort(null);
  };
  /** Which sort button has been clicked and is showing its choices in place. */
  const [openSort, setOpenSort] = useState<SortKey | null>(null);
  // A click anywhere but on the sort controls folds the open one away, so the
  // choices never linger and crowd the head.
  useEffect(() => {
    if (!openSort) return;
    const onDown = (e: MouseEvent) => {
      if (!(e.target as HTMLElement).closest(".rail-sorts")) setOpenSort(null);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [openSort]);
  const continueTo = onContinue;
  /** Talks with Bubik: their own section, never filed with the conversations. */
  const [talks, setTalks] = useState<Talk[]>(() => byNewest());
  const [readingTalk, setReadingTalk] = useState<Talk | null>(null);
  useEffect(() => onTalksChanged(() => setTalks(byNewest())), []);
  /** Each conversation's category, by id. */
  const [catMap, setCatMap] = useState<Record<number, string>>(() => allCategories());
  useEffect(() => onCategoriesChanged(() => setCatMap(allCategories())), []);
  /** Deleted, but held back for a while behind a notice that can restore it.
   *  The row keeps its place so the notice sits where the conversation was. */
  const [doomed, setDoomed] = useState<Set<number>>(new Set());
  const [doomedTalks, setDoomedTalks] = useState<Set<number>>(new Set());
  const timers = useRef(new Map<string, { timer: number; run: () => void }>());
  const hold = (key: string, run: () => void) => {
    timers.current.set(key, {
      run,
      timer: window.setTimeout(() => {
        timers.current.delete(key);
        run();
      }, 8000),
    });
  };
  const restore = (key: string) => {
    const t = timers.current.get(key);
    if (t) window.clearTimeout(t.timer);
    timers.current.delete(key);
  };
  // Leaving the rail carries out what was waiting, rather than dropping it.
  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const { timer, run } of pending.values()) {
        window.clearTimeout(timer);
        run();
      }
      pending.clear();
    };
  }, []);
  // A row's actions are swapped in where its words were; pressing anywhere
  // but one of those buttons puts the words back.
  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => {
      // A right-click belongs to the contextmenu handler: it either opens the
      // menu or, on the same row again, puts it away.
      if (e.button === 2) return;
      if (!(e.target as HTMLElement).closest(".menu-btn, .tag-menu")) setMenu(null);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [menu]);
  const deleteLater = (id: number) => {
    setDoomed((d) => new Set(d).add(id));
    onGone?.(id);
    hold(`s${id}`, () => {
      deleteSession(id)
        .catch((e) => setError(String(e)))
        .finally(() => {
          setDoomed((d) => {
            const next = new Set(d);
            next.delete(id);
            return next;
          });
          refreshRef.current();
        });
    });
  };
  const undelete = (id: number) => {
    restore(`s${id}`);
    setDoomed((d) => {
      const next = new Set(d);
      next.delete(id);
      return next;
    });
  };
  const forgetLater = (id: number) => {
    setDoomedTalks((d) => new Set(d).add(id));
    hold(`t${id}`, () => {
      void forgetTalk(id).finally(() =>
        setDoomedTalks((d) => {
          const next = new Set(d);
          next.delete(id);
          return next;
        }),
      );
    });
  };
  const unforget = (id: number) => {
    restore(`t${id}`);
    setDoomedTalks((d) => {
      const next = new Set(d);
      next.delete(id);
      return next;
    });
  };
  /** A talk with Bubik right-clicked, and where. */
  const [talkMenu, setTalkMenu] = useState<{ x: number; y: number; above?: number; talk: Talk } | null>(null);

  /** The one row being pointed at, so only it draws its icons. */
  const [hover, setHover] = useState<number | null>(null);
  /** The single scroller every section's window is measured against. */
  const scroller = useRef<HTMLDivElement | null>(null);

  /** Ids already shown, so one that arrives later can be animated in. */
  const seen = useRef<Set<number> | null>(null);
  const [arrived, setArrived] = useState<Set<number>>(new Set());

  const refresh = useCallback(() => {
    listSessions(folder)
      .then((list) => {
        const before = seen.current;
        if (before) {
          const fresh = list.filter((s) => !before.has(s.id)).map((s) => s.id);
          if (fresh.length > 0) setArrived(new Set(fresh));
        }
        seen.current = new Set(list.map((s) => s.id));
        setSessions(list);
        // The categories the app assigned — the live annotation's, the
        // digest's — go into the picker's cache, so the list it offers is the
        // same list the categories on conversations come from.
        seedFrom(list);
      })
      .catch((e) => setError(String(e)));
  }, [folder]);

  // Run late by a held delete, so it must read the folder shown then, not the
  // one shown when the delete was asked for.
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;

  // Deleted, archived or renamed anywhere else — the graph, the helper, the trash.
  useEffect(() => onSessionsChanged(refresh), [refresh]);

  useEffect(() => {
    // A different folder is a different list, not a list with new arrivals.
    seen.current = null;
    setArrived(new Set());
    setSessions(null);
    refresh();
  }, [refresh]);

  // Filed from the composer (Done, New) or by the idle timeout.
  useEffect(() => {
    if (version > 0) refresh();
  }, [version, refresh]);
  useEffect(() => {
    const p = onArchived(() => refresh());
    return () => {
      void p.then((un) => un());
    };
  }, [refresh]);

  // A conversation that has just been read gains its ideas, and the count on
  // its line goes stale unless this hears about it.
  useEffect(() => {
    const p = onIdeasChanged(refresh);
    return () => {
      void p.then((un) => un());
    };
  }, [refresh]);

  const shown = useMemo(
    () => (sessions ?? []).filter((s) => s.archived === showArchived),
    [sessions, showArchived],
  );
  // The text each row is matched against, folded once per list rather than
  // once per row per keystroke — an imported archive is thousands of rows, and
  // lowercasing all of them on every letter is the whole cost of filtering.
  const haystacks = useMemo(() => {
    const m = new Map<number, string>();
    for (const s of sessions ?? [])
      m.set(s.id, `${s.title ?? ""} ${s.opening ?? ""} ${catMap[s.id] ?? ""}`.toLowerCase());
    return m;
  }, [sessions, catMap]);
  const needle = slowQuery.trim().toLowerCase();
  /** The category the search is narrowed to, from the dropdown. */
  const [catFilter, setCatFilter] = useState("");
  // Every word has to be in there somewhere, in any order: "tax march" finds
  // a conversation called "March, and the tax thing".
  const words = useMemo(() => (needle ? needle.split(/\s+/) : []), [needle]);
  // The chosen order, applied once to the archive-filtered list so every
  // section below it follows the same order. Rules stack: each settles what
  // the one before it left tied, and the app's own date order settles the
  // rest, so the list never jumps around.
  const sorted = useMemo(() => {
    if (rules.length === 0) return shown;
    const metric = (key: "age" | "ideas", s: SessionSummary) =>
      key === "age" ? Date.parse(s.started_at) || 0 : s.idea_count;
    return [...shown].sort((a, b) => {
      for (const r of rules) {
        const d = metric(r.key, a) - metric(r.key, b);
        if (d !== 0) return r.dir === "asc" ? d : -d;
      }
      // Newest first, the same as the backend's own order, so a rule's ties
      // never read as a list that jumped oldest-first.
      return (Date.parse(b.started_at) || 0) - (Date.parse(a.started_at) || 0);
    });
  }, [shown, rules]);
  const found = useMemo(
    () =>
      words.length === 0 && !catFilter
        ? sorted
        : sorted.filter((s) => {
            const hay = haystacks.get(s.id) ?? "";
            return (
              words.every((w) => hay.includes(w)) &&
              // A category filter narrows to conversations wearing it; the
              // words stay free for the title.
              (!catFilter || catMap[s.id] === catFilter)
            );
          }),
    [sorted, words, haystacks, catFilter, catMap],
  );
  // Every category in use, in any folder — the cache is keyed by conversation,
  // not by the folder the rail happens to be showing.
  const categories = useMemo(
    () => [...new Set(Object.values(catMap))].filter(Boolean).sort(),
    [catMap],
  );
  const foundTalks = useMemo(
    () =>
      showArchived
        ? []
        : talks.filter((x) => {
            const hay = `${x.title} ${x.text}`.toLowerCase();
            return words.every((w) => hay.includes(w));
          }),
    [talks, words, showArchived],
  );
  const archivedCount = (sessions ?? []).filter((s) => s.archived).length;
  // Conversations that are likely the same thinking said twice, so the rail can
  // point from one to the other.
  const [dismissed, setDismissed] = useState(dismissedRepeats);
  useEffect(() => onRepeatsChanged(() => setDismissed(dismissedRepeats())), []);
  const repeats = useMemo(() => laterRepeats(sessions ?? [], dismissed), [sessions, dismissed]);
  /** A right-clicked row's actions, laid out in place of its text. Kept for
   *  just the one conversation, and ordered so the categories sit together. */
  const menuItems = useMemo(() => {
    if (!menu) return null;
    const s = menu;
    const rank = (g?: string) => (g === "work" ? 0 : g === "file" ? 1 : g === "danger" ? 2 : 3);
    return sessionMenuItems({
      session: s,
      onRename: (id, current) => setRenaming({ id, value: current }),
      onMove: setMoving,
      onChanged: (change) => {
        if (change === "deleted" || (change === "archived" && !s.archived)) onGone?.(s.id);
        refresh();
      },
      onError: setError,
      onDelete: deleteLater,
    })
      .concat({
        // Its category — the one-word type the map sorts conversations by.
        // "Category", never "group": Bubik heard "group these conversations"
        // as a request to file them into a folder, and folders are a
        // different thing entirely.
        label: "Category…",
        group: "file",
        icon: <IconGroup />,
        onSelect: () => {},
        panel: ({ close, anchor }) => <CategoryPicker sessionId={s.id} anchor={anchor} onClose={close} />,
      })
      .concat(
        repeats.has(s.id)
          ? [
              {
                label: "Compare with the original",
                group: "repeat",
                // The menu is a row of icons; without one these draw as empty
                // boxes, since no label rule in ContextMenu matches them.
                icon: <IconRepeat />,
                onSelect: () => setComparing({ repeat: s.id, original: repeats.get(s.id)! }),
              },
              { label: "Not a repeat", group: "repeat", icon: <IconClose />, onSelect: () => dismissRepeat(s.id) },
            ]
          : [],
      )
      .map((it, i) => ({ it, i }))
      .sort((a, b) => rank(a.it.group) - rank(b.it.group) || a.i - b.i)
      .map((x) => x.it);
  }, [menu, continueTo, catMap, repeats, deleteLater, refresh, onGone]);
  // What the match was made on, so the side-by-side can say why.
  const why = useMemo(() => {
    if (!comparing) return null;
    const a = sessions?.find((x) => x.id === comparing.repeat);
    const b = sessions?.find((x) => x.id === comparing.original);
    if (!a || !b) return null;
    const ta = `${a.title} ${a.opening}`;
    const tb = `${b.title} ${b.opening}`;
    return { score: textSimilarity(ta, tb), words: sharedWords(ta, tb) };
  }, [comparing, sessions]);
  // A conversation is recent if it was opened lately. The local list is the
  // one that keeps a time; the store's own last-opened time fills in the rest.
  const recentOrder = useMemo(() => {
    const stored = (sessions ?? [])
      .filter((s) => !!s.last_opened_at)
      .sort((a, b) => (b.last_opened_at ?? "").localeCompare(a.last_opened_at ?? ""))
      .map((s) => s.id);
    const listed = recentEntries.map((e) => e.id);
    return [...listed, ...stored.filter((id) => !listed.includes(id))];
  }, [sessions, recentEntries]);
  // When each conversation was last opened, for the rows in the recent
  // section: the local list's own time, else the store's.
  const openedAt = useMemo(() => {
    const m = new Map<number, string>();
    for (const s of sessions ?? []) if (s.last_opened_at) m.set(s.id, s.last_opened_at);
    for (const e of recentEntries) if (e.at) m.set(e.id, e.at);
    return m;
  }, [sessions, recentEntries]);
  // Recent is its own folded section now, newest first: a conversation does
  // not leave where its digest state puts it, but the mark is no longer a
  // small chip scattered through the other sections.
  const recent = showArchived || recentCount <= 0
    ? []
    : recentOrder
        .map((id) => found.find((s) => s.id === id))
        .filter((s): s is SessionSummary => !!s)
        .slice(0, recentCount);
  const inRecent = new Set(recent.map((s) => s.id));
  // Not read yet goes first and on its own: "0 ideas" on one of these means
  // nobody has looked, not that nothing was there. The archived view is one
  // list, as before.
  const unreadList = showArchived ? [] : found.filter(isUnread);
  const restList = showArchived ? found : found.filter((s) => !isUnread(s));
  const sections = [
    {
      key: "recent",
      list: recent,
      open: recentOpen || recent.some((s) => arrived.has(s.id)),
      head: (
        <button className="rail-section-head" aria-expanded={recentOpen} onClick={toggleRecent}>
          <IconChevron className={recentOpen ? "flip" : undefined} />
          {t("rail_recent", { n: recent.length })}
        </button>
      ),
    },
    {
      key: "unread",
      list: unreadList,
      open: unreadOpen || unreadList.some((s) => arrived.has(s.id)),
      head: (
        <button className="rail-section-head" aria-expanded={unreadOpen} onClick={toggleUnread}>
          <IconChevron className={unreadOpen ? "flip" : undefined} />
          {t("rail_unread", { n: unreadList.length })}
        </button>
      ),
    },
    {
      key: "rest",
      list: restList,
      // Alone, it has no heading to unfold it by, so it cannot stay folded.
      open: restOpen || unreadList.length === 0 || restList.some((s) => arrived.has(s.id)),
      head:
        unreadList.length > 0 ? (
          <button className="rail-section-head" aria-expanded={restOpen} onClick={toggleRest}>
            <IconChevron className={restOpen ? "flip" : undefined} />
            {t("rail_conversations", { n: restList.length })}
          </button>
        ) : null,
    },
  ].filter((sec) => sec.list.length > 0);
  // Likely-repeated conversations, again, as ghost copies: a category of
  // their own to see at a glance what was flagged — without moving anything,
  // so a wrongly flagged one (say, among many imports) is still where it
  // always was, and waving the flag off here is the only thing that hides it.
  const repeatList = found.filter((s) => repeats.has(s.id));
  const repeatsSection = repeatList.length > 0 && {
    key: "repeats",
    list: repeatList,
    open: repeatsOpen,
    head: (
      <button
        className="rail-section-head"
        aria-expanded={repeatsOpen}
        data-tip={t("rail_repeats_tip")}
        onClick={toggleRepeats}
      >
        <IconChevron className={repeatsOpen ? "flip" : undefined} />
        {t("rail_repeats", { n: repeatList.length })}
      </button>
    ),
  };
  const talksSection = foundTalks.length > 0 && (
    <div className="rail-section rail-bubik">
      <button className="rail-section-head" aria-expanded={bubikOpen} onClick={toggleBubik}>
        <IconChevron className={bubikOpen ? "flip" : undefined} />
        {t("rail_assistant", { n: foundTalks.length })}
      </button>
      {bubikOpen && (
        <ul className="rail-list">
          {foundTalks.map((x) =>
            doomedTalks.has(x.id) ? (
              <DeletedNotice key={x.id} name={x.title.replace(/^Bubik: /, "")} onRestore={() => unforget(x.id)} />
            ) : (
            <li
              key={x.id}
              className="rail-item bubik"
              onContextMenu={(e) => {
                e.preventDefault();
                const box = e.currentTarget.getBoundingClientRect();
                setTalkMenu({ x: box.left, y: box.bottom + 4, above: box.top, talk: x });
              }}
            >
              <button className="rail-row bubik" data-tip={x.why || "Read this talk"} onClick={() => setReadingTalk(x)}>
                <span className="rail-name">
                  <span className="import-note" data-tip="A talk with Bubik, not a conversation">
                    Bubik
                  </span>
                  {x.title.replace(/^Bubik: /, "")}
                </span>
                <span className="rail-meta">{longDate(x.saved_at)}</span>
              </button>
            </li>
            ),
          )}
        </ul>
      )}
    </div>
  );

  return (
    <aside className="rail">
      <div className="rail-head">
        {action?.((sessions ?? []).filter(isUnread).length)}
        {(archivedCount > 0 || showArchived) && (
          <button
            className={showArchived ? "icon-btn rail-toggle on" : "icon-btn rail-toggle"}
            data-tip={showArchived ? t("rail_current_tip") : t("rail_archived_tip", { n: archivedCount })}
            aria-label={showArchived ? t("rail_current") : t("rail_archived")}
            onClick={() => setShowArchived((v) => !v)}
          >
            <IconArchive />
          </button>
        )}
        <span className="rail-sorts" role="group" aria-label="Sort and filter conversations">
          {SORTS.map(({ key, name, label, Icon }) => {
            const rule = key === "category" ? undefined : rules.find((r) => r.key === key);
            const on = key === "category" ? !!catFilter : !!rule;
            const open = openSort === key;
            const tip =
              key === "category"
                ? catFilter
                  ? `${label} — showing ${catFilter}`
                  : label
                : rule
                  ? `${label} — ${ruleText(key, rule.dir)}`
                  : label;
            // Age and Ideas: the icon gives way, in place, to the few choices.
            // Picking one adds it to the stack, or drops it.
            if (open && key !== "category") {
              return (
                <span key={key} className="rail-sort-open">
                  <span className="rail-sort-name">{name}</span>
                  {sortOptions(key).map((o) => {
                    const active = o.dir ? rule?.dir === o.dir : !rule;
                    return (
                      <button
                        key={o.label}
                        type="button"
                        className={active ? "rail-sort-opt on" : "rail-sort-opt"}
                        aria-pressed={active}
                        onClick={() => applyRule(key, o.dir)}
                      >
                        {o.label}
                      </button>
                    );
                  })}
                </span>
              );
            }
            return (
              <span key={key} className="rail-sort-slot">
                <button
                  type="button"
                  className={on ? "rail-sort-current" : "icon-btn rail-sort-btn"}
                  data-tip={tip}
                  aria-label={tip}
                  aria-pressed={on}
                  aria-haspopup={key === "category" ? "listbox" : undefined}
                  aria-expanded={key === "category" ? open : undefined}
                  onClick={() => setOpenSort(open ? null : key)}
                >
                  {key === "category" ? (
                    catFilter ? (
                      <>
                        <i className="rail-cat-dot" style={{ background: labelColor(catFilter) }} />
                        <span>{catFilter}</span>
                      </>
                    ) : (
                      <Icon />
                    )
                  ) : rule ? (
                    <span>{ruleText(key, rule.dir)}</span>
                  ) : (
                    <Icon />
                  )}
                </button>
                {/* Category: the categories in use only, each in its own
                    colour. Choosing one hides every conversation not under it;
                    choosing it again puts them all back. */}
                {key === "category" && open && (
                  <div className="rail-cat-menu" role="listbox" aria-label="Categories">
                    {categories.map((c) => (
                      <button
                        key={c}
                        type="button"
                        className={catFilter === c ? "rail-sort-opt on" : "rail-sort-opt"}
                        aria-selected={catFilter === c}
                        onClick={() => {
                          setCatFilter(catFilter === c ? "" : c);
                          setOpenSort(null);
                        }}
                      >
                        <i className="rail-cat-dot" style={{ background: labelColor(c) }} />
                        {c}
                      </button>
                    ))}
                    {categories.length === 0 && (
                      <span className="rail-sort-empty">No categories yet</span>
                    )}
                  </div>
                )}
              </span>
            );
          })}
        </span>
        <button
          className={finding ? "icon-btn rail-find-btn on" : "icon-btn rail-find-btn"}
          data-tip={t("rail_find_tip")}
          aria-label={t("rail_find")}
          aria-expanded={finding}
          onClick={() => {
            setFinding((v) => !v);
            if (finding) {
              setQuery("");
              setCatFilter("");
            }
          }}
        >
          <IconSearch />
        </button>
      </div>

      {finding && (
        <div className="rail-find">
          <input
            className="field rail-find-box"
            autoFocus
            value={query}
            placeholder={t("rail_find_placeholder")}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              // First press clears what was typed, second puts the box away.
              if (query) setQuery("");
              else setFinding(false);
            }}
          />
          {needle && (
            <span className="rail-find-count">
              {t("rail_find_count", { n: found.length, all: shown.length })}
            </span>
          )}
          {categories.length > 0 && (
            <Select
              className="rail-find-cat"
              value={catFilter}
              label="Filter by category"
              tip="Only conversations of this category"
              onChange={setCatFilter}
              options={[
                { value: "", label: "All categories" },
                ...categories.map((c) => ({ value: c, label: c, color: labelColor(c) })),
              ]}
            />
          )}
        </div>
      )}

      {error && <p className="error">{error}</p>}

      {sessions === null ? (
        <p className="muted rail-empty">{t("rail_loading")}</p>
      ) : shown.length === 0 && foundTalks.length === 0 ? (
        <p className="muted rail-empty">{t("rail_empty")}</p>
      ) : found.length === 0 && foundTalks.length === 0 ? (
        <p className="muted rail-empty">{t("rail_find_none")}</p>
      ) : (
        <div className="rail-scroll" ref={scroller}>
        {[...sections, ...(repeatsSection ? [repeatsSection] : [])].map((sec) => (
          <div key={sec.key} className={sec.key === "repeats" ? "rail-section repeats" : "rail-section"}>
            {sec.head}
            {sec.open && (
        <WindowedList scroller={scroller} className="rail-list" list={sec.list}>
          {(s, last) =>
            doomed.has(s.id) ? (
              <DeletedNotice
                key={s.id}
                last={last}
                name={s.title || autoName(s.opening || "") || t("rail_untitled", { n: s.id })}
                onRestore={() => undelete(s.id)}
              />
            ) : (
            <li
              key={s.id}
              className={[arrived.has(s.id) ? "rail-item arrived" : "rail-item", last ? "last" : ""]
                .filter(Boolean)
                .join(" ")}
              onMouseEnter={() => setHover(s.id)}
              onMouseLeave={() => setHover((h) => (h === s.id ? null : h))}
              onFocus={() => setHover(s.id)}
              onBlur={() => setHover((h) => (h === s.id ? null : h))}
              onAnimationEnd={() =>
                setArrived((a) => {
                  if (!a.has(s.id)) return a;
                  const next = new Set(a);
                  next.delete(s.id);
                  return next;
                })
              }
              onContextMenu={(e) => {
                e.preventDefault();
                // The row's text is swapped for its actions, in place. A
                // second right-click on the same row puts the words back.
                setMenu((m) => (m?.id === s.id ? null : s));
              }}
              >
              {renaming?.id === s.id ? (
                <input
                  className="field rail-rename"
                  autoFocus
                  value={renaming.value}
                  onChange={(e) => setRenaming({ id: s.id, value: e.target.value })}
                  onBlur={() => setRenaming(null)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") setRenaming(null);
                    if (e.key !== "Enter") return;
                    const name = renaming.value.trim();
                    setRenaming(null);
                    if (name) void renameSession(s.id, name).then(refresh).catch(() => {});
                  }}
                />
              ) : (
                <button
                  className={(isImportConversation(s.model) ? "rail-row imported" : "rail-row") + (s.id === openId ? " open" : "")}
                  aria-current={s.id === openId || undefined}
                  disabled={busy}
                  aria-busy={busy && s.id === openId ? true : undefined}
                  data-tip={t("rail_continue_tip")}
                  onClick={() => continueTo(s.id)}
                >
                  <span className="rail-name">
                  {/* Both marks stand on their own, not in place of each
                      other: a short import is both brought in and brief, so
                      it carries the imported tag and the short mark. */}
                  {(catMap[s.id] ?? "") &&
                    (catInRows ? (
                      // Preview: the category as a word in the row, in the
                      // colour the map paints it, rather than only a dot the
                      // hover has to name.
                      <span
                        className="cat-chip"
                        style={{
                          color: labelColor(catMap[s.id]),
                          borderColor: labelColor(catMap[s.id]),
                        }}
                      >
                        {catMap[s.id]}
                      </span>
                    ) : (
                      // The category's own colour — the same colour the map
                      // paints the group — naming itself on hover, where the
                      // word used to sit as a chip.
                      <span
                        className="group-dot primary"
                        data-tip={catMap[s.id]}
                        aria-label={`Category: ${catMap[s.id]}`}
                      >
                        <i style={{ background: labelColor(catMap[s.id]) }} />
                      </span>
                    ))}
                  {isImportConversation(s.model) && <ImportNote compact />}
                  {isNoModelConversation(s.model) && (
                    <span
                      className="import-note nomodel-note"
                      data-tip="Made without a model"
                      aria-label="Made without a model"
                    >
                      <IconStomach />
                    </span>
                  )}
                  {isShort(s) && (
                        <span
                          className="import-note short-note"
                          data-tip="Short conversation"
                          aria-label="Short conversation"
                        >
                          <IconShort />
                        </span>
                      )}
                    <span className="rail-title-text">
                      {s.title || autoName(s.opening || "") || t("rail_untitled", { n: s.id })}
                    </span>
                    {inRecent.has(s.id) && openedAt.has(s.id) && (
                      <span
                        className="recent-note"
                        data-tip={t("rail_recent_tip", { when: openedAt.get(s.id) ?? "" })}
                      >
                        {whenAgo(openedAt.get(s.id) ?? "")}
                      </span>
                    )}
                    {s.reread_queued && (
                      <span className="reread-note" data-tip="Waiting to be read again">
                        re-read
                      </span>
                    )}
                  </span>
                  <span className="rail-meta">
                    {s.started_at ? longDate(s.started_at) : ""} ·{" "}
                    {t("rail_turns", { n: s.turn_count })} ·{" "}
                    {/* "0 ideas" on one nobody has read yet reads as a
                        verdict that nothing was in it. */}
                    {isContinued(s) ? (
                      <>
                        <span className="rail-ideas">
                          {s.idea_count === 1 ? t("rail_idea") : t("rail_ideas", { n: s.idea_count })}
                        </span>{" "}
                        <span className="rail-continued" data-tip={t("rail_continued_tip")}>
                          {t("rail_continued_mark", { n: s.turn_count - s.digested_turns })}
                        </span>
                      </>
                    ) : isUnread(s) ? (
                      <span className="rail-ideas">{t("rail_unread_mark")}</span>
                    ) : (
                      <span className={s.idea_count === 0 ? "rail-ideas none" : "rail-ideas"}>
                        {s.idea_count === 1 ? t("rail_idea") : t("rail_ideas", { n: s.idea_count })}
                      </span>
                    )}
                  </span>
                </button>
              )}
              {menu?.id === s.id && menuItems && (
                // The row keeps its words; its actions unfold beneath it,
                // pushing the rows below down rather than covering them.
                <div className="rail-menu-drop">
                  <RailMenu items={menuItems} onClose={() => setMenu(null)} />
                </div>
              )}
              {repeats.has(s.id) && (
                <button
                  type="button"
                  className="repeat-mark"
                  data-tip={t("rail_repeat_tip")}
                  aria-label="Likely repeated elsewhere"
                  onClick={() => setComparing({ repeat: s.id, original: repeats.get(s.id)! })}
                >
                  !
                </button>
              )}
              <button
                className="icon-btn rail-continue"
                data-tip={t("rail_open_tip")}
                aria-label="Open this conversation on its own"
                onClick={() => {
                  // Opening it to read counts as opening it: recency is not
                  // only for conversations picked back up in the chat.
                  markRead(s.id);
                  void markSessionOpened(s.id).catch(() => {});
                  setOpenRepeat(false);
                  setOpen(s.id);
                }}
              >
                {/* Drawn only for the row being pointed at. The arrow is two
                    paths, and a rail of thousands paid for every one of them
                    on every restyle. The button keeps its size either way, so
                    nothing moves when it appears. */}
                {hover === s.id && <IconArrowUp />}
              </button>
            </li>
            )
          }
        </WindowedList>
            )}
          </div>
        ))}
        {talksSection}
        </div>
      )}

      {talkMenu && (
        <ContextMenu
          x={talkMenu.x}
          y={talkMenu.y}
          above={talkMenu.above}
          onClose={() => setTalkMenu(null)}
          items={[
            { label: "Read", onSelect: () => setReadingTalk(talkMenu.talk) },
            talkMenu.talk.read_as !== undefined
              ? { label: "In the digest already", onSelect: () => {} }
              : {
                  label: "Send to digest",
                  onSelect: () => {
                    void fileTalkForDigest(talkMenu.talk).catch((e) => setError(String(e)));
                  },
                },
            { label: "Forget", danger: true, onSelect: () => forgetLater(talkMenu.talk.id) },
          ]}
        />
      )}

      {readingTalk && (
        <Sheet className="sheet-talk" onClose={() => setReadingTalk(null)}>
          <div className="sheet-head rail-bubik">
            <span className="import-note talk-mark" data-tip="A talk with Bubik, not a conversation">
              Bubik
            </span>
            <h2 className="sheet-title">{readingTalk.title.replace(/^Bubik: /, "")}</h2>
            {readingTalk.why && <span className="row-meta">{readingTalk.why}</span>}
            <button
              className="btn danger"
              onClick={() => {
                const id = readingTalk.id;
                setReadingTalk(null);
                forgetLater(id);
              }}
            >
              Forget
            </button>
          </div>
          <div className="sheet-body">
            {/* His balloon as it looked, drained of colour and stopped: the talk is over. */}
            <div className="helper-anchor talk-frozen" aria-readonly="true">
              <div className="helper-bubble" aria-label="Bubik">
                <div className="helper-name">Bubik</div>
                <div className="helper-log">
                  {talkTurns(readingTalk.text).map((x, i) =>
                    x.role === "user" ? (
                      <p key={i} className="helper-you">
                        {x.text}
                      </p>
                    ) : (
                      <div key={i} className="helper-say">
                        <Markdown>{x.text}</Markdown>
                      </div>
                    ),
                  )}
                </div>
                <div className="helper-big" aria-hidden="true">
                  <Tree mood="idle" />
                </div>
              </div>
            </div>
          </div>
        </Sheet>
      )}

      {moving !== null && (
        <MoveTo
          sessionId={moving}
          onDone={refresh}
          onClose={() => setMoving(null)}
        />
      )}

      {open !== null && (
        <Sheet
          onClose={() => {
            setOpen(null);
            setOpenRepeat(false);
          }}
        >
          {openRepeat && repeats.has(open) && (
            <div className="repeat-banner">
              <span className="repeat-banner-text">
                <strong>Likely repeated.</strong> This reads like a conversation filed earlier.
              </span>
              <button
                className="btn"
                onClick={() => setComparing({ repeat: open, original: repeats.get(open)! })}
              >
                Side by side
              </button>
              <button
                className="btn"
                onClick={() => {
                  dismissRepeat(open);
                  setOpenRepeat(false);
                }}
              >
                <IconClose /> Dismiss
              </button>
              <button
                className="btn danger"
                onClick={() => {
                  const id = open;
                  setOpen(null);
                  setOpenRepeat(false);
                  deleteSession(id).then(refresh).catch((e) => setError(String(e)));
                }}
              >
                Delete
              </button>
            </div>
          )}
          <ConversationFile
            sessionId={open}
            unread={(() => {
              const s = sessions?.find((x) => x.id === open);
              return s ? isUnread(s) : false;
            })()}
            onRead={refresh}
            repeatWarning={openRepeat}
            onClose={() => {
              setOpen(null);
              setOpenRepeat(false);
            }}
          />
        </Sheet>
      )}

      {comparing && (
        <Sheet depth={open !== null ? 1 : 0} className="sheet-compare" onClose={() => setComparing(null)}>
          <div className="repeat-banner">
            <span className="repeat-banner-text">
              <strong>Side by side.</strong> The later one, on the left, is marked as the repeat.
              {why && (
                <span className="repeat-why">
                  {" "}Flagged because their titles and openings are {Math.round(why.score * 100)}% alike, sharing:{" "}
                  {why.words.map((w) => (
                    <mark key={w} className="repeated-word">{w}</mark>
                  ))}
                </span>
              )}
            </span>
            <button className="btn" onClick={() => setComparing(null)}>
              <IconClose /> Close
            </button>
          </div>
          <ComparePanes
            words={new Set(why?.words ?? [])}
            repeat={comparing.repeat}
            original={comparing.original}
            archived={(id) => !!sessions?.find((x) => x.id === id)?.archived}
            onArchive={(id, archived) =>
              void setSessionArchived(id, archived).then(refresh).catch((e) => setError(String(e)))
            }
            onUnmark={() => {
              dismissRepeat(comparing.repeat);
              dismissRepeat(comparing.original);
              setComparing(null);
              setOpenRepeat(false);
            }}
          />
        </Sheet>
      )}
    </aside>
  );
}

/** A right-clicked row's actions, swapped into the row in place of its
 *  words: one small icon button per action, the categories spaced apart.
 *  Right-clicked again on the row, or pressing anywhere else, puts them back. */
function RailMenu({ items, onClose }: { items: ContextMenuItem[]; onClose: () => void }) {
  const [armed, setArmed] = useState<string | null>(null);
  const [panel, setPanel] = useState<{ label: string; anchor: DOMRect } | null>(null);
  return (
    <span className="rail-menu">
      {items.map((item, i) => {
        const isArmed = armed === item.label;
        const prev = i > 0 ? items[i - 1].group : undefined;
        const open = panel?.label === item.label;
        return (
          <Fragment key={item.label}>
            {i > 0 && item.group !== prev && <span className="rail-menu-sep" aria-hidden="true" />}
            <button
              type="button"
              className={[
                "menu-btn",
                i === 0 && !item.danger && !item.confirm ? "primary" : "",
                item.danger || isArmed ? "danger" : "",
                isArmed ? "armed" : "",
                open ? "open" : "",
              ]
                .filter(Boolean)
                .join(" ")}
              onMouseDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                if (item.panel) {
                  if (open) {
                    setPanel(null);
                    return;
                  }
                  setPanel({ label: item.label, anchor: e.currentTarget.getBoundingClientRect() });
                  return;
                }
                if (item.confirm && !isArmed) {
                  setArmed(item.label);
                  return;
                }
                item.onSelect();
                onClose();
              }}
              onMouseLeave={() => isArmed && setArmed(null)}
              data-tip={isArmed ? item.confirm : item.label}
              aria-label={isArmed ? item.confirm : item.label}
              aria-expanded={item.panel ? open : undefined}
            >
              {iconFor(item)}
            </button>
            {open && item.panel?.({ close: () => setPanel(null), anchor: panel.anchor })}
          </Fragment>
        );
      })}
      {/* The arrow that folds the menu back into the row's words: a bare
          arrow, not another boxed button among the actions, parked at the
          end of the row. Clicking it is the same gesture as right-clicking
          the row again. */}
      <button
        type="button"
        className="rail-menu-collapse"
        data-tip="Put the words back"
        aria-label="Close the actions"
        onMouseDown={(e) => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation();
          onClose();
        }}
      >
        <IconArrowUp />
      </button>
    </span>
  );
}

/** Where a deleted row was, for a few seconds: it reads like the row, and
 *  asks to be restored. */
function DeletedNotice({ name, last, onRestore }: { name: string; last?: boolean; onRestore: () => void }) {
  return (
    <li className={last ? "rail-item rail-deleted last" : "rail-item rail-deleted"}>
      <span className="rail-row">
        <span className="rail-name">{name}</span>
        <span className="rail-meta">Deleted</span>
      </span>
      <button className="btn rail-restore" autoFocus onClick={onRestore}>
        Restore
      </button>
    </li>
  );
}

/** A repeat and its original, each file told the other's words so the
 *  sentences said in both are marked on both sides. */
function ComparePanes({
  words,
  repeat,
  original,
  archived,
  onArchive,
  onUnmark,
}: {
  words: Set<string>;
  repeat: number;
  original: number;
  archived: (id: number) => boolean;
  onArchive: (id: number, archived: boolean) => void;
  /** Takes the repeat mark off both. */
  onUnmark: () => void;
}) {
  const [texts, setTexts] = useState<Record<number, string>>({});
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const pane = (id: number, other: number, isRepeat: boolean) => (
    <ConversationFile
      key={id}
      sessionId={id}
      repeatWarning={isRepeat}
      className={archived(id) ? "compare-archived" : undefined}
      titleMark={
        isRepeat ? (
          <span
            className="repeat-tag"
            onContextMenu={(e) => {
              e.preventDefault();
              setMenu({ x: e.clientX, y: e.clientY });
            }}
          >
            <IconRepeat /> Likely repeated
          </span>
        ) : undefined
      }
      compareWith={texts[other] ?? ""}
      sharedWords={words}
      onUserText={(text) => setTexts((m) => (m[id] === text ? m : { ...m, [id]: text }))}
      actions={
        <button className="btn" onClick={() => onArchive(id, !archived(id))}>
          <IconArchive /> {archived(id) ? "Unarchive" : "Archive"}
        </button>
      }
    />
  );
  return (
    <div className="compare-panes">
      {pane(repeat, original, true)}
      {pane(original, repeat, false)}
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          items={[{ label: "Remove repeated tag", onSelect: onUnmark }]}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}

/** At or under this many turns a conversation may be marked short... */
const SHORT_TURNS = 3;
/** ...if it also says no more than this: one long pasted message is not short. */
const SHORT_CHARS = 600;

function isShort(s: SessionSummary): boolean {
  return s.turn_count <= SHORT_TURNS && s.text_chars <= SHORT_CHARS;
}

/** A kept transcript, back into its turns: each starts with "You:" or "Bubik:". */
function talkTurns(text: string): { role: "user" | "assistant"; text: string }[] {
  const out: { role: "user" | "assistant"; text: string }[] = [];
  for (const part of text.split(/\n\n(?=(?:You|Bubik): )/)) {
    const m = /^(You|Bubik): ([\s\S]*)$/.exec(part);
    if (m) out.push({ role: m[1] === "You" ? "user" : "assistant", text: m[2].trim() });
    else if (out.length) out[out.length - 1].text += "\n\n" + part;
    else out.push({ role: "assistant", text: part });
  }
  return out;
}

export default memo(ConversationsRail);
