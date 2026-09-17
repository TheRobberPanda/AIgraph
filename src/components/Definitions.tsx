import { useEffect, useMemo, useRef, useState } from "react";
import ArmedButton from "./ArmedButton";
import {
  editDefinition,
  listDefinitions,
  removeDefinition,
  setDefinitionArchived,
  type Definition,
} from "../lib/definitions";
import { onIdeasChanged } from "../lib/ideas";
import { longDate } from "../lib/format";
import { conversationView } from "../lib/views";
import { locate } from "./Deep";
import { nearEnd } from "./RecallHighlight";
import Sheet from "./Sheet";
import { IconArchive, IconClose, IconPencil, IconTrash } from "./Icons";

/**
 * What the person has said their words mean.
 *
 * Found by the same read that finds ideas: when a conversation is digested,
 * anywhere the person pinned down what they mean by a word is kept here, with
 * the words they said it in. A term defined more than once shows every
 * version, newest first — a meaning that shifted is worth seeing shift.
 */
export default function Definitions({
  folder,
  onOpenConversation,
}: {
  folder: number | null;
  /** Opens the conversation at the words the definition was said in. */
  onOpenConversation: (sessionId: number, quote: string) => void;
}) {
  const [rows, setRows] = useState<Definition[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<{ id: number; term: string; definition: string } | null>(
    null,
  );
  const [saving, setSaving] = useState(false);
  /** The entry opened in its own window. */
  const [opened, setOpened] = useState<Definition | null>(null);
  const mainRef = useRef<HTMLDivElement>(null);
  /** The term last jumped to from the rail, lit so the eye finds it. */
  const [jumped, setJumped] = useState<string | null>(null);

  const save = () => {
    if (!editing || saving) return;
    const term = editing.term.trim();
    const definition = editing.definition.trim();
    if (!term || !definition) return;
    setSaving(true);
    editDefinition(editing.id, term, definition)
      .then(() => {
        setRows((r) => (r ?? []).map((x) => (x.id === editing.id ? { ...x, term, definition } : x)));
        setEditing(null);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setSaving(false));
  };

  useEffect(() => {
    const refresh = () =>
      listDefinitions(folder)
        .then(setRows)
        .catch((e) => setError(String(e)));
    void refresh();
    // A read that finishes while this is open adds to it.
    const off = onIdeasChanged(() => void refresh());
    return () => {
      void off.then((un) => un());
    };
  }, [folder]);

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    const all = rows ?? [];
    const hit = q
      ? all.filter((d) => d.term.toLowerCase().includes(q) || d.definition.toLowerCase().includes(q))
      : all;
    return [...hit].sort(
      (a, b) =>
        a.term.localeCompare(b.term, undefined, { sensitivity: "base" }) ||
        b.started_at.localeCompare(a.started_at),
    );
  }, [rows, query]);

  /** Every term once, in the list's order, for the rail. */
  const terms = useMemo(() => {
    const seen = new Map<string, { key: string; term: string; n: number }>();
    for (const d of shown) {
      const key = d.term.trim().toLowerCase();
      const hit = seen.get(key);
      if (hit) hit.n++;
      else seen.set(key, { key, term: d.term, n: 1 });
    }
    return [...seen.values()];
  }, [shown]);

  const jump = (key: string) => {
    // A term the search is hiding has nowhere to scroll to, so the search gives way.
    if (!shown.some((d) => d.term.trim().toLowerCase() === key)) setQuery("");
    setJumped(key);
    requestAnimationFrame(() => {
      const main = mainRef.current;
      const el = main?.querySelector<HTMLElement>(`[data-term="${CSS.escape(key)}"]`);
      if (main && el) {
        main.scrollTo({
          top: el.getBoundingClientRect().top - main.getBoundingClientRect().top + main.scrollTop - 12,
          behavior: "smooth",
        });
      }
    });
  };

  return (
    <div className="defs-page">
    <div className="pane-inner defs-main" ref={mainRef}>
      <header className="head">
        <h1>Definitions</h1>
        <span className="muted">
          {rows === null ? "Loading…" : `${rows.length} ${rows.length === 1 ? "term" : "terms"}`}
        </span>
      </header>

      {error && <p className="error">{error}</p>}

      {rows !== null && rows.length === 0 ? (
        <p className="empty">
          Nothing yet. When you say what you mean by a word — “by freedom I mean…” — reading the
          conversation back keeps it here.
        </p>
      ) : (
        <div>
          {shown.map((d) =>
            editing?.id === d.id ? (
              <div key={d.id} data-term={d.term.trim().toLowerCase()} className="def-item editing">
                <div className="def-edit">
                  <input
                    className="field"
                    value={editing.term}
                    autoFocus
                    placeholder="Term"
                    onChange={(e) => setEditing({ ...editing, term: e.target.value })}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") setEditing(null);
                      if (e.key === "Enter") {
                        e.preventDefault();
                        save();
                      }
                    }}
                  />
                  <textarea
                    className="field"
                    rows={3}
                    value={editing.definition}
                    placeholder="What you mean by it"
                    onChange={(e) => setEditing({ ...editing, definition: e.target.value })}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") setEditing(null);
                      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                        e.preventDefault();
                        save();
                      }
                    }}
                  />
                  <div className="row">
                    <button
                      className="btn"
                      disabled={saving || !editing.term.trim() || !editing.definition.trim()}
                      onClick={save}
                    >
                      Save
                    </button>
                    <button className="btn subtle" disabled={saving} onClick={() => setEditing(null)}>
                      Cancel
                    </button>
                  </div>
                </div>
              </div>
            ) : (
            // The whole entry opens, not just the quote: the term is what the
            // eye lands on, so it is what gets clicked.
            <div
              key={d.id}
              data-term={d.term.trim().toLowerCase()}
              className={jumped === d.term.trim().toLowerCase() ? "def-item jumped" : "def-item"}
              role="link"
              tabIndex={0}
              onClick={() => setOpened(d)}
              onKeyDown={(e) => {
                if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
                  e.preventDefault();
                  setOpened(d);
                }
              }}
            >
              <div className="def-head">
                <span className="def-term">{d.term}</span>
                <span className="def-tools">
                  <button
                    className="icon-btn"
                    data-tip="Edit"
                    onClick={(e) => {
                      e.stopPropagation();
                      setEditing({ id: d.id, term: d.term, definition: d.definition });
                    }}
                  >
                    <IconPencil />
                  </button>
                  <ArmedButton
                    tip="Archive"
                    onFire={() => {
                      void setDefinitionArchived(d.id, true)
                        .then(() => setRows((r) => (r ?? []).filter((x) => x.id !== d.id)))
                        .catch((err) => setError(String(err)));
                    }}
                  >
                    <IconArchive />
                  </ArmedButton>
                  <ArmedButton
                    tip="Move to the trash bin"
                    danger
                    onFire={() => {
                      void removeDefinition(d.id)
                        .then(() => setRows((r) => (r ?? []).filter((x) => x.id !== d.id)))
                        .catch((e) => setError(String(e)));
                    }}
                  >
                    <IconTrash />
                  </ArmedButton>
                </span>
              </div>
              <p className="def-text">{d.definition}</p>
              <span className="def-quote">“{d.quote}”</span>
              <div className="def-meta">
                {d.session_title || `Conversation ${d.session_id}`}
                {d.started_at && ` · ${longDate(d.started_at)}`}
              </div>
            </div>
            ),
          )}
          {rows !== null && rows.length > 0 && shown.length === 0 && (
            <p className="empty">No term matches “{query}”.</p>
          )}
        </div>
      )}

      {opened && (
        <DefinitionSheet
          d={opened}
          onClose={() => setOpened(null)}
          onOpenConversation={() => {
            setOpened(null);
            onOpenConversation(opened.session_id, opened.quote);
          }}
        />
      )}
    </div>
    {rows !== null && rows.length > 0 && (
      <nav className="defs-rail" aria-label="Terms">
        <input
          className="field defs-search"
          type="search"
          placeholder="Find a term"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <div className="defs-rail-head">
          {terms.length} {terms.length === 1 ? "word" : "words"}
        </div>
        {terms.map((t) => (
          <button
            key={t.key}
            type="button"
            className={jumped === t.key ? "defs-rail-term on" : "defs-rail-term"}
            onClick={() => jump(t.key)}
          >
            <span>{t.term}</span>
            {t.n > 1 && <span className="row-meta">{t.n}</span>}
          </button>
        ))}
      </nav>
    )}
    </div>
  );
}

/** Where a definition was said: the quote, and the words either side of it. */
type Said = { before: string; quote: string; after: string } | "none";

/**
 * One definition in a window of its own, with the words it was taken from
 * framed the way a recalled quote is: the quote lit, its surroundings greyed.
 *
 * Definitions keep no context of their own, so it is found in the person's
 * turns of the conversation, the same way the file finds it to flash it.
 */
function DefinitionSheet({
  d,
  onClose,
  onOpenConversation,
}: {
  d: Definition;
  onClose: () => void;
  onOpenConversation: () => void;
}) {
  const [said, setSaid] = useState<Said | null>(null);

  useEffect(() => {
    let live = true;
    setSaid(null);
    conversationView(d.session_id)
      .then((view) => {
        if (!live) return;
        for (const turn of view.turns) {
          if (turn.role !== "user") continue;
          const text = turn.segments.map((s) => s.text).join("");
          const range = locate(text, d.quote);
          if (!range) continue;
          setSaid({
            before: nearEnd(text.slice(0, range[0]), "before"),
            quote: text.slice(range[0], range[1]),
            after: nearEnd(text.slice(range[1]), "after"),
          });
          return;
        }
        setSaid("none");
      })
      .catch(() => live && setSaid("none"));
    return () => {
      live = false;
    };
  }, [d.session_id, d.quote]);

  return (
    <Sheet size="mid" onClose={onClose}>
      <div className="def-sheet">
        <div className="sheet-head">
          <h2 className="sheet-title">{d.term}</h2>
          <button className="icon-btn" data-tip="Close" onClick={onClose}>
            <IconClose />
          </button>
        </div>
        <p className="def-text">{d.definition}</p>
        <div className="resolve-frame def-frame">
          {said === null ? (
            <span className="resolve-frame-loading" aria-hidden="true" />
          ) : said === "none" ? (
            <span className="def-quote">“{d.quote}”</span>
          ) : (
            <>
              {said.before && <span className="recall-blur">{said.before} </span>}
              <span className="recall-focus">{said.quote}</span>
              {said.after && <span className="recall-blur"> {said.after}</span>}
            </>
          )}
        </div>
        <button className="recall-card-session" data-tip="Open this conversation" onClick={onOpenConversation}>
          {d.session_title || `Conversation ${d.session_id}`}
          {d.started_at && ` · ${longDate(d.started_at)}`} ↗
        </button>
      </div>
    </Sheet>
  );
}
