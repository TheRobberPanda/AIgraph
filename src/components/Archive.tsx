import { useCallback, useEffect, useMemo, useState } from "react";
import ArmedButton from "./ArmedButton";
import { deleteSession, setSessionArchived, type SessionSummary } from "../lib/chat";
import {
  archivedIdeas,
  archivedSessions,
  deleteIdea,
  onIdeasChanged,
  type ArchivedIdea,
} from "../lib/ideas";
import {
  deleteMakeOutput,
  listMakeOutputs,
  setMakeOutputArchived,
  type MakeOutput,
} from "../lib/outputs";
import { archivedDefinitions, removeDefinition, setDefinitionArchived, type Definition } from "../lib/definitions";
import { longDate } from "../lib/format";
import Confirm from "./Confirm";
import Sheet from "./Sheet";
import { BinSection } from "./BinSection";
import { IconRewind, IconTrash } from "./Icons";

type Kind = "session" | "idea" | "output" | "definition";

interface Row {
  key: string;
  kind: Kind;
  id: number;
  title: string;
  sub: string;
  meta: string;
}

const KINDS: { kind: Kind; heading: string; restore: string | null }[] = [
  { kind: "session", heading: "Conversations", restore: "Put it back in the waiting list" },
  { kind: "idea", heading: "Ideas", restore: null },
  { kind: "output", heading: "Outputs", restore: "Put it back with the other outputs" },
  { kind: "definition", heading: "Terms", restore: "Put it back in the definitions" },
];

/** A conversation's name when it has no title yet: its first spoken line. */
function titleOf(s: SessionSummary): string {
  if (s.title.trim()) return s.title;
  const first = s.opening
    .split("\n")
    .map((line) => line.trim())
    .find(Boolean);
  return (first ?? "").slice(0, 90) || `Conversation ${s.id}`;
}

/**
 * What was set aside — out of the way, not gone.
 *
 * Conversations put aside before they were read, ideas a re-read left with no
 * conversation to stand on, and outputs archived from Make. From here any of
 * it goes back, or on to the trash bin; nothing here is destroyed.
 */
export default function Archive({
  onClose,
  onChanged,
  inline = false,
}: {
  onClose: () => void;
  onChanged: () => void;
  /** Shown in a side panel rather than over the app. */
  inline?: boolean;
}) {
  const Wrap = inline ? InlineWrap : Sheet;
  const [sessions, setSessions] = useState<SessionSummary[] | null>(null);
  const [ideas, setIdeas] = useState<ArchivedIdea[] | null>(null);
  const [outputs, setOutputs] = useState<MakeOutput[] | null>(null);
  const [definitions, setDefinitions] = useState<Definition[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [binning, setBinning] = useState<Row[] | null>(null);
  const [category, setCategory] = useState<Kind | "all">("all");
  const [query, setQuery] = useState("");

  const refresh = useCallback(() => {
    archivedSessions().then(setSessions).catch((e) => setError(String(e)));
    archivedIdeas().then(setIdeas).catch((e) => setError(String(e)));
    archivedDefinitions().then(setDefinitions).catch((e) => setError(String(e)));
    listMakeOutputs(null)
      .then((all) => setOutputs(all.filter((o) => o.archived)))
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    refresh();
    const p = onIdeasChanged(refresh);
    return () => {
      void p.then((un) => un());
    };
  }, [refresh]);

  const rows = useMemo<Row[]>(
    () => [
      ...(sessions ?? []).map((s) => ({
        key: `session-${s.id}`,
        kind: "session" as const,
        id: s.id,
        title: titleOf(s),
        sub: titleOf(s) !== s.opening.trim() ? s.opening.trim() : "",
        meta: `${s.started_at ? longDate(s.started_at) : ""} · ${s.turn_count} turns`,
      })),
      ...(ideas ?? []).map((i) => ({
        key: `idea-${i.id}`,
        kind: "idea" as const,
        id: i.id,
        title: i.title,
        sub: i.title !== i.claim.trim() ? i.claim.trim() : "",
        meta: i.category || "idea",
      })),
      ...(outputs ?? []).map((o) => ({
        key: `output-${o.id}`,
        kind: "output" as const,
        id: o.id,
        title: o.title || `Output ${o.id}`,
        sub: o.summary,
        meta: o.created_at ? longDate(o.created_at) : "",
      })),
      ...(definitions ?? []).map((d) => ({
        key: `definition-${d.id}`,
        kind: "definition" as const,
        id: d.id,
        title: d.term,
        sub: d.definition,
        meta: d.session_title || `Conversation ${d.session_id}`,
      })),
    ],
    [sessions, ideas, outputs, definitions],
  );
  const q = query.trim().toLowerCase();
  const matched = q
    ? rows.filter((r) => `${r.title}\n${r.sub}\n${r.meta}`.toLowerCase().includes(q))
    : rows;
  const loading = sessions === null || ideas === null || outputs === null || definitions === null;
  const sections = KINDS.map((k) => ({ ...k, rows: matched.filter((r) => r.kind === k.kind) })).filter(
    (s) => s.rows.length > 0,
  );
  // A category that has just been emptied falls back to showing everything.
  const current = sections.some((s) => s.kind === category) ? category : "all";
  const shownSections = current === "all" ? sections : sections.filter((s) => s.kind === current);
  const shownRows = shownSections.flatMap((s) => s.rows);

  function toggle(keys: string[], on: boolean) {
    setPicked((prev) => {
      const next = new Set(prev);
      for (const k of keys) {
        if (on) next.add(k);
        else next.delete(k);
      }
      return next;
    });
  }

  async function run(list: Row[], what: "restore" | "bin") {
    try {
      for (const r of list) {
        if (what === "restore") {
          if (r.kind === "session") await setSessionArchived(r.id, false);
          else if (r.kind === "output") await setMakeOutputArchived(r.id, false);
          else if (r.kind === "definition") await setDefinitionArchived(r.id, false);
        } else if (r.kind === "session") await deleteSession(r.id);
        else if (r.kind === "idea") await deleteIdea(r.id);
        else if (r.kind === "definition") await removeDefinition(r.id);
        else await deleteMakeOutput(r.id);
      }
    } catch (e) {
      setError(String(e));
    }
    toggle(
      list.map((r) => r.key),
      false,
    );
    refresh();
    onChanged();
  }

  const selected = rows.filter((r) => picked.has(r.key));
  const restorable = selected.filter((r) => r.kind !== "idea");

  return (
    <Wrap onClose={onClose}>
      <div className="pane-inner">
        <header className="head">
          {!inline && (
            <button className="btn" onClick={onClose}>
              Back
            </button>
          )}
          <h1>Archived</h1>
          <span className="muted">{loading ? "Loading…" : `${rows.length} set aside`}</span>
          {shownRows.length > 0 && (
            <button className="btn quiet-danger head-end" onClick={() => setBinning(shownRows)}>
              <IconTrash />
              {current === "all"
                ? "Move all to the trash bin"
                : `Move all ${KINDS.find((k) => k.kind === current)!.heading.toLowerCase()} to the trash bin`}
            </button>
          )}
        </header>

        {error && <p className="error">{error}</p>}

        {rows.length > 0 && (
          <input
            className="field defs-search"
            type="search"
            placeholder="Filter"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        )}

        {sections.length > 1 && (
          <div className="row source-tabs bin-tabs" role="tablist">
            <button
              className={current === "all" ? "btn on" : "btn"}
              role="tab"
              aria-selected={current === "all"}
              onClick={() => setCategory("all")}
            >
              All <span className="muted">{matched.length}</span>
            </button>
            {sections.map((s) => (
              <button
                key={s.kind}
                className={current === s.kind ? "btn on" : "btn"}
                role="tab"
                aria-selected={current === s.kind}
                onClick={() => setCategory(s.kind)}
              >
                {s.heading} <span className="muted">{s.rows.length}</span>
              </button>
            ))}
          </div>
        )}

        {selected.length > 0 && (
          <div className="row bin-bar">
            <span className="bin-count">{selected.length} selected</span>
            {restorable.length > 0 && (
              <button className="btn" onClick={() => void run(restorable, "restore")}>
                <IconRewind />
                Put back
              </button>
            )}
            <button className="btn quiet-danger" onClick={() => setBinning(selected)}>
              <IconTrash />
              Move to the trash bin
            </button>
            <button className="btn" onClick={() => setPicked(new Set())}>
              Clear
            </button>
          </div>
        )}

        {!loading && rows.length === 0 ? (
          <p className="empty">
            Nothing set aside. Conversations you archive before they are read,
            ideas a re-read leaves without a conversation, outputs you
            archive in Make, and terms you archive wait here.
          </p>
        ) : q && matched.length === 0 ? (
          <p className="empty">Nothing set aside matches “{query}”.</p>
        ) : (
          shownSections.map((s) => (
            <BinSection
              key={s.kind}
              heading={s.heading}
              rows={s.rows}
              picked={picked}
              onToggle={toggle}
              actions={(b) => {
                const r = s.rows.find((x) => x.key === b.key)!;
                return (
                  <>
                    {s.restore && (
                      <button className="icon-btn" data-tip={s.restore} onClick={() => void run([r], "restore")}>
                        <IconRewind />
                      </button>
                    )}
                    <ArmedButton tip="Move to the trash bin" danger onFire={() => void run([r], "bin")}>
                      <IconTrash />
                    </ArmedButton>
                  </>
                );
              }}
            />
          ))
        )}

        {binning && (
          <Confirm
            title={`Move ${binning.length} ${binning.length === 1 ? "item" : "items"} to the trash bin? You can restore them from there.`}
            onCancel={() => setBinning(null)}
            onConfirm={() => {
              const list = binning;
              setBinning(null);
              void run(list, "bin");
            }}
          />
        )}
      </div>
    </Wrap>
  );
}

/** The panel version: no overlay, nothing to close. */
function InlineWrap({ children }: { onClose: () => void; children: React.ReactNode }) {
  return <>{children}</>;
}
