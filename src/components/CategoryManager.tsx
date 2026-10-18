import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import {
  forgetCategoryEverywhere,
  onCategoriesChanged,
  renameCategoryEverywhere,
  singleWord,
  syncCatalog,
} from "../lib/categories";
import {
  categoryKinds,
  deleteCategory,
  renameCategory,
  resetDefaultCategories,
  setCategoryMeta,
  suggestCategoryMeta,
  type CategoryKinds,
  type CategoryMeta,
} from "../lib/chat";
import { LABEL_COLORS, labelColor, onLabelColors, setLabelColor } from "../lib/labels";
import ArmedButton from "./ArmedButton";
import Select from "./Select";
import { IconPlus, IconTrash } from "./Icons";

/** Only a single word is a valid category, so a name box refuses whitespace
 *  before it is ever typed. */
const oneWord = (raw: string) => raw.replace(/\s+/g, "").toLowerCase();

const talks = (n: number) => `${n} talk${n === 1 ? "" : "s"}`;

/**
 * The categories table in Settings: every category, what kind of talk it is,
 * the line the model is told, and how many conversations wear it. The rail's
 * picker only picks; creating, renaming and deleting happen here.
 *
 * A default keeps its name, kind and line, and is hidden rather than deleted —
 * the model stops guessing it and the picker stops offering it, until the
 * defaults are reset.
 */
export default function CategoryManager({ startAdding }: { startAdding: boolean }) {
  const [data, setData] = useState<CategoryKinds | null>(null);
  const [error, setError] = useState("");
  const [adding, setAdding] = useState(startAdding);

  const reload = useCallback(
    () =>
      categoryKinds()
        .then((k) => {
          setData(k);
          syncCatalog({ hidden: k.hidden, custom: k.custom.map((m) => m.name) });
        })
        .catch((e) => setError(String(e))),
    [],
  );

  useEffect(() => {
    void reload();
  }, [reload]);
  // A pick in the rail changes the counts.
  useEffect(() => onCategoriesChanged(() => void reload()), [reload]);

  if (!data) return error ? <p className="error">{error}</p> : null;

  const usage = new Map(data.usage);
  const defaultNames = new Set(data.defaults.map((d) => d.name));
  const hidden = new Set(data.hidden);
  // Custom: those given a kind, and any worn by hand without one (an older
  // category, or a retired default kept) — those can still be given a kind.
  const custom: CategoryMeta[] = [...data.custom];
  for (const [name] of data.usage) {
    if (!defaultNames.has(name) && !custom.some((m) => m.name === name)) {
      custom.push({ name, kind: "", hint: "" });
    }
  }
  custom.sort((a, b) => a.name.localeCompare(b.name));
  const taken = new Set([...defaultNames, ...custom.map((m) => m.name)]);

  const run = (p: Promise<unknown>) => {
    setError("");
    return p.then(reload).catch((e) => setError(String(e)));
  };

  const rename = (from: string, to: string) =>
    run(
      renameCategory(from, to).then(() => {
        renameCategoryEverywhere(from, to);
      }),
    );

  const remove = (name: string) =>
    run(
      deleteCategory(name).then(() => {
        forgetCategoryEverywhere(name);
      }),
    );

  return (
    <div className="cat-mgr">
      {error && <p className="error">{error}</p>}

      <div className="section">
        Yours
        {!adding && (
          <button className="btn subtle cat-mgr-add-btn" type="button" onClick={() => setAdding(true)}>
            <IconPlus />
            New category
          </button>
        )}
      </div>
      {adding && (
        <NewCategory
          kinds={data.kinds}
          taken={taken}
          hidden={hidden}
          onCancel={() => setAdding(false)}
          onAdd={(name, kind, hint) =>
            run(setCategoryMeta(name, kind, hint)).then(() => setAdding(false))
          }
        />
      )}
      {custom.length === 0 && !adding && (
        <p className="set-desc cat-mgr-empty">
          None yet. Add one only when no default fits: the set stays small so a glance at the map
          means something.
        </p>
      )}
      <div className="cat-mgr-list">
        {custom.map((m) => (
          <CustomRow
            key={m.name}
            meta={m}
            count={usage.get(m.name) ?? 0}
            kinds={data.kinds}
            taken={taken}
            onRename={(to) => rename(m.name, to)}
            onMeta={(kind, hint) => run(setCategoryMeta(m.name, kind, hint))}
            onDelete={() => remove(m.name)}
          />
        ))}
      </div>

      <div className="section">Defaults</div>
      <div className="cat-mgr-list">
        {data.defaults
          .filter((d) => !hidden.has(d.name))
          .map((d) => {
            const n = usage.get(d.name) ?? 0;
            return (
              <div key={d.name} className="cat-mgr-row">
                <i className="tag-dot" style={{ background: labelColor(d.name) }} aria-hidden="true" />
                <span className="cat-mgr-name">{d.name}</span>
                <span className="cat-mgr-kind">{d.kind}</span>
                <span className="cat-mgr-hint">{d.hint}</span>
                <span className="cat-mgr-count">{talks(n)}</span>
                <ArmedButton
                  tip={
                    n
                      ? `Hide “${d.name}” and take it off ${talks(n)} — click again`
                      : `Hide “${d.name}” — click again`
                  }
                  danger
                  onFire={() => void remove(d.name)}
                >
                  <IconTrash />
                </ArmedButton>
              </div>
            );
          })}
      </div>
      {hidden.size > 0 && (
        <div className="row cat-mgr-hidden">
          <span className="set-desc">
            Hidden: {[...hidden].join(", ")}. The model won't file anything under these.
          </span>
          <button className="btn" type="button" onClick={() => void run(resetDefaultCategories())}>
            Reset defaults
          </button>
        </div>
      )}
    </div>
  );
}

/** One category the person added: its name renames on leaving the box, its
 *  kind saves on choosing, its line on leaving the box. */
function CustomRow({
  meta,
  count,
  kinds,
  taken,
  onRename,
  onMeta,
  onDelete,
}: {
  meta: CategoryMeta;
  count: number;
  kinds: [string, string][];
  taken: Set<string>;
  onRename: (to: string) => Promise<unknown>;
  onMeta: (kind: string, hint: string) => Promise<unknown>;
  onDelete: () => void;
}) {
  const [name, setName] = useState(meta.name);
  const [hint, setHint] = useState(meta.hint);
  useEffect(() => setName(meta.name), [meta.name]);
  useEffect(() => setHint(meta.hint), [meta.hint]);

  const clash = name !== meta.name && taken.has(name);
  const commitName = () => {
    const to = singleWord(name);
    if (!to || to === meta.name || clash) return setName(meta.name);
    void onRename(to);
  };
  const commitHint = () => {
    // A line with no kind has nowhere to be kept: the store files it by kind.
    if (hint !== meta.hint && meta.kind) void onMeta(meta.kind, hint);
  };

  return (
    <div className="cat-mgr-row">
      <DotPicker name={meta.name} />
      <input
        className={clash ? "field cat-mgr-name bad" : "field cat-mgr-name"}
        value={name}
        aria-label="Name"
        data-tip={clash ? `“${name}” is already a category` : "Rename on every talk wearing it"}
        onChange={(e) => setName(oneWord(e.target.value))}
        onBlur={commitName}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") setName(meta.name);
        }}
      />
      <Select
        className="cat-mgr-kind"
        value={meta.kind}
        label="Kind of talk"
        placeholder="Kind…"
        onChange={(v) => void onMeta(v, hint)}
        options={kinds.map(([k, line]) => ({ value: k, label: k, meta: line }))}
      />
      <input
        className="field cat-mgr-hint"
        value={hint}
        placeholder={meta.kind ? "Which talks go here" : "Pick a kind first"}
        disabled={!meta.kind}
        aria-label="Which talks go here"
        onChange={(e) => setHint(e.target.value)}
        onBlur={commitHint}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
      <span className="cat-mgr-count">{talks(count)}</span>
      <ArmedButton
        tip={
          count
            ? `Delete “${meta.name}” and take it off ${talks(count)} — click again`
            : `Delete “${meta.name}” — click again`
        }
        danger
        onFire={onDelete}
      >
        <IconTrash />
      </ArmedButton>
    </div>
  );
}

/** The add row. A new category needs a kind — which the model is shown, never
 *  the person elsewhere — and a line saying what it holds, so the app's own
 *  guesses can choose it as well as a default. The model suggests both; the
 *  person's own edits are never overwritten by a suggestion that lands late. */
function NewCategory({
  kinds,
  taken,
  hidden,
  onAdd,
  onCancel,
}: {
  kinds: [string, string][];
  taken: Set<string>;
  hidden: Set<string>;
  onAdd: (name: string, kind: string, hint: string) => Promise<unknown>;
  onCancel: () => void;
}) {
  const [value, setValue] = useState("");
  const [kind, setKind] = useState("");
  const [hint, setHint] = useState("");
  const [touched, setTouched] = useState({ kind: false, hint: false });
  const [advice, setAdvice] = useState<{ topic: boolean; close: string | null } | null>(null);
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => nameRef.current?.focus(), []);

  useEffect(() => {
    setAdvice(null);
    if (!value) return;
    let live = true;
    const t = window.setTimeout(() => {
      suggestCategoryMeta(value)
        .then((s) => {
          if (!live) return;
          if (s.kind) setKind((k) => (touched.kind ? k : s.kind!));
          if (s.hint) setHint((h) => (touched.hint ? h : s.hint!));
          setAdvice({ topic: s.topic, close: s.close });
        })
        .catch(() => {});
    }, 600);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [value, touched.kind, touched.hint]);

  const clash = taken.has(value)
    ? hidden.has(value)
      ? `“${value}” is a hidden default — reset the defaults to bring it back.`
      : `“${value}” is already a category.`
    : null;
  const ready = !!value && !!kind && !clash;
  const add = () => {
    if (ready) void onAdd(singleWord(value), kind, hint);
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === "Enter") add();
    if (e.key === "Escape") {
      e.stopPropagation();
      onCancel();
    }
  };

  return (
    <div className="cat-mgr-new">
      <div className="cat-mgr-row">
        <i className="tag-dot" style={{ background: value ? labelColor(value) : "var(--line)" }} aria-hidden="true" />
        <input
          ref={nameRef}
          className="field cat-mgr-name"
          value={value}
          placeholder="one word"
          aria-label="Name"
          onChange={(e) => setValue(oneWord(e.target.value))}
          onKeyDown={keys}
        />
        <Select
          className="cat-mgr-kind"
          value={kind}
          label="Kind of talk"
          placeholder="Kind…"
          onChange={(v) => {
            setKind(v);
            setTouched((t) => ({ ...t, kind: true }));
          }}
          options={kinds.map(([k, line]) => ({ value: k, label: k, meta: line }))}
        />
        <input
          className="field cat-mgr-hint"
          value={hint}
          placeholder="Which talks go here"
          aria-label="Which talks go here"
          onChange={(e) => {
            setHint(e.target.value);
            setTouched((t) => ({ ...t, hint: true }));
          }}
          onKeyDown={keys}
        />
      </div>
      <div className="cat-mgr-new-foot">
        <p className={clash || advice?.topic || advice?.close ? "cat-mgr-note warn" : "cat-mgr-note"}>
          {clash ??
            (advice?.topic
              ? "This looks like a subject. Talks about it may fit an existing category better."
              : advice?.close
                ? `Close to “${advice.close}”.`
                : "")}
        </p>
        <button className="btn" type="button" onClick={onCancel}>
          Cancel
        </button>
        <button className="btn btn-send" type="button" onClick={add} disabled={!ready}>
          Add
        </button>
      </div>
    </div>
  );
}

/** The row's dot: click to pick its colour from the label palette. */
function DotPicker({ name }: { name: string }) {
  const [open, setOpen] = useState(false);
  const [, bump] = useState(0);
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => onLabelColors(() => bump((n) => n + 1)), []);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);
  return (
    <span className="cat-dot-pick" ref={ref}>
      <button
        type="button"
        className="tag-dot cat-dot-btn"
        style={{ background: labelColor(name) }}
        aria-label="Colour"
        data-tip="Colour"
        onClick={() => setOpen((o) => !o)}
      />
      {open && (
        <span className="cat-dot-menu">
          {LABEL_COLORS.map((c) => (
            <button
              key={c}
              type="button"
              className={c === labelColor(name) ? "cat-dot-swatch on" : "cat-dot-swatch"}
              style={{ background: c }}
              aria-label={c}
              onClick={() => {
                setLabelColor(name, c);
                setOpen(false);
              }}
            />
          ))}
        </span>
      )}
    </span>
  );
}
