import Select from "./Select";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import RuntimePanel from "./Runtime";
import RoutePicker from "./RoutePicker";
import Agents from "./Agents";
import { modelName } from "../lib/format";
import {
  IconCheck,
  IconCloud,
  IconPlug,
  IconComputer,
  IconDownload,
  IconPlay,
  IconRemake,
  IconStop,
} from "./Icons";
import { detectLocal, startup, type Detected, type LocalKind, type ModelInfo } from "../lib/chat";
import { stopDigest } from "../lib/ideas";
import {
  activeModels,
  chooseModel,
  clearAnthropicKey,
  clearOpenRouterKey,
  setOpenRouterKey,
  keyStatus,
  setAnthropicKey,
  type ActiveModels,
  type KeyStatus,
  downloadEmbeddedModel,
  embeddedStatus,
  startEmbedded,
  stopEmbedded,
  onModelDownload,
  searchModels,
  modelFiles,
  downloadModelFile,
  type EmbeddedStatus,
  type ModelSort,
  type RemoteModel,
  type RemoteFile,
  testModel,
  openrouterCatalog,
  type ModelTest,
  type OpenRouterModel,
} from "../lib/settings";

/** Where a model comes from. One tab each, because the setup is different. */
/**
 * Where the model comes from.
 *
 * Flat, and named after the thing rather than the category. It was two levels
 * — Local, then "in the app" or "my own server" — which meant two clicks and a
 * taxonomy lesson to reach the four answers that actually exist.
 */
type Source = "local" | "cloud" | "mcp";
/** Agents' own CLIs: the MCP side, not the cloud one. */
const isAgent = (kind: string) => kind === "claudecli" || kind === "codex" || kind === "geminicli";
export const sideOf = (kind: string): Source => (isAgent(kind) ? "mcp" : isRemote(kind) ? "cloud" : "local");
const SOURCE_KEY = "models.source";
/** The model last chosen on each side, so switching tabs switches back to it. */
const lastKey = (side: Source) => `models.last.${side}`;
type LastModel = { kind: LocalKind; host: string; model: string };
function readLast(side: Source): LastModel | null {
  try {
    return JSON.parse(localStorage.getItem(lastKey(side)) ?? "null");
  } catch {
    return null;
  }
}
function writeLast(m: LastModel) {
  try {
    localStorage.setItem(lastKey(sideOf(m.kind)), JSON.stringify(m));
  } catch {
    // Not remembered.
  }
}

/**
 * Whether using this sends transcripts off the machine.
 *
 * Module scope, not the component body. It was declared below its first use —
 * `here`, which is built before it — and `const` bindings are in the temporal
 * dead zone until their line runs. Only the cloud branch of that ternary calls
 * it, so the Cloud API tab, and nothing else, threw
 * "Cannot access 'isRemote' before initialization" on every render.
 */
const isRemote = (kind: string) =>
  kind === "anthropic" ||
  kind === "claudecli" ||
  kind === "codex" ||
  kind === "geminicli" ||
  kind === "openrouter";

/** Where OpenRouter lives, for a picker drawn before any key could name it. */
const OPENROUTER_HOST = "https://openrouter.ai/api/v1";

/** Tell the top bar which model was just picked, ahead of the backend. */
export const MODEL_PICKED = "aigraph:model-picked";
type Picked = { kind: LocalKind; label: string; model: string } | null;
/** The last pick shown, so rapid tab clicks judge against it, not against a
 *  backend answer that has not come back yet. Undefined until the first. */
let shown: Picked | undefined;
/** With no model: which side is being waited on, for the top bar to say. */
let waitingSide: Source | undefined;
const announcePick = (s: Picked, waiting?: "mcp", side?: Source) => {
  shown = s;
  waitingSide = s ? undefined : (waiting ?? side ?? "local");
  window.dispatchEvent(new CustomEvent(MODEL_PICKED, { detail: s ?? (waiting ? { waiting } : null) }));
};

/** Backend switches run one at a time, in click order, so the last click
 *  wins. While any are queued the top bar trusts the clicks, not the events
 *  the earlier switches send back on the way. */
let pending = 0;
let chain: Promise<unknown> = Promise.resolve();
export const picksPending = () => pending > 0;
function serial(work: () => Promise<unknown>, settled: () => void) {
  pending++;
  chain = chain
    .then(work)
    .catch(() => {})
    .finally(() => {
      if (--pending === 0) settled();
    });
}

/** How long a test waits for an answer before giving up. */
const TEST_TIMEOUT_MS = 5000;

/** The hover on a model that cannot answer without reasoning first. */
const REASONING_ONLY_TIP =
  "Reasoning-only: this model always thinks before it answers and cannot be told not to. " +
  "It is asked to think as little as it allows, but replies and reads are still slow — " +
  "often minutes each. Pick one without this mark if speed matters.";

/** Why the tick matters, said once where the tick is. */
const STRUCTURED_TIP =
  "Structured output: the model is handed the exact JSON shape a read needs and held to it. " +
  "Without it the ideas come back as prose the app has to dig out, and more reads fail.";

/**
 * Whether a model can be held to a JSON schema. A tick where it can, a quiet
 * dash where it cannot, nothing where nobody said.
 */
function StructuredMark({ on }: { on: boolean | undefined }) {
  if (on === undefined) return <span className="model-json" />;
  return (
    <span
      className={on ? "model-json yes" : "model-json no"}
      data-tip={on ? STRUCTURED_TIP : "No structured output — reads rely on the model writing JSON unprompted."}
    >
      {on ? <IconCheck /> : "–"}
    </span>
  );
}

/** The hover on the second mark: no schema, so reads are more fragile. */
const NO_JSON_TIP =
  "No structured output: this model cannot be held to the JSON shape a read needs. " +
  "It is asked for JSON and usually gives it, but more reads fail or come back thin.";

const KEEPS_DATA_TIP =
  "May keep your data: none of this model's providers promise zero data retention, " +
  "so what you send may be logged or used for training.";

/** Which cloud providers take a schema. OpenRouter says per model. */
const PROVIDER_STRUCTURED: Record<string, boolean | undefined> = {
  anthropic: true,
  claudecli: false,
  codex: false,
  geminicli: false,
};

const gb = (bytes: number) =>
  bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`;

/** 32768 is "32k" to everyone who has typed it; 200000 is "200k". */
const windowLabel = (tokens: number) =>
  tokens >= 1_000_000
    ? `${Math.round(tokens / 10000) / 100}M`
    : `${Math.round(tokens / (tokens % 1024 === 0 ? 1024 : 1000))}k`;

/** 12834876 is "12.8M"; 1016 is "1k". */
const countLabel = (n: number) =>
  n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : `${n}`;

/** How long ago, in the one unit that matters at that distance. */
function agoLabel(iso: string | null | undefined): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return "";
  const days = (Date.now() - t) / 864e5;
  if (days < 1) return "today";
  if (days < 30) return `${Math.round(days)}d`;
  if (days < 365) return `${Math.round(days / 30)}mo`;
  return `${(days / 365).toFixed(1)}y`;
}

/** A repository's size in billions: the GGUF header's count, else its name. */
function billionsOf(m: RemoteModel): number | null {
  if (m.params) return m.params / 1e9;
  const named = fileFacts(m.id).params;
  return named ? parseFloat(named) : null;
}

/** The real bytes of a repository's Q4_K_M (else its smallest) quantisation,
 *  with the parts of a split file added up. */
function weightOf(files: RemoteFile[]): { bytes: number; quant: string | null } | null {
  const whole = files.filter((f) => f.size > 0);
  if (whole.length === 0) return null;
  const pick = whole.find((f) => fileFacts(f.path).quant === "Q4_K_M") ?? whole[0];
  const stem = pick.path.replace(/-\d{5}-of-\d{5}\.gguf$/i, "");
  const parts = stem === pick.path ? [pick] : whole.filter((f) => f.path.startsWith(stem + "-"));
  return { bytes: parts.reduce((s, f) => s + f.size, 0), quant: fileFacts(pick.path).quant };
}

const billionsLabel =(b: number | null) =>
  b === null ? "" : `${b >= 10 ? Math.round(b) : b.toFixed(1).replace(/\.0$/, "")}B`;

/** What a GGUF file name gives away: its size class and quantisation. */
function fileFacts(name: string): { params: string | null; quant: string | null } {
  const params = name.match(/(?:^|[-_.])(\d+(?:\.\d+)?[bB])(?=[-_.]|$)/)?.[1]?.toUpperCase() ?? null;
  const quant =
    name.match(/(?:^|[-_.])(I?Q\d(?:_[A-Z0-9]+)*|BF16|F16|F32)(?=[-_.]|$)/i)?.[1]?.toUpperCase() ?? null;
  return { params, quant };
}

/** The facts column shared by every local row. */
function LocalFacts({
  params,
  quant,
  size,
  context,
  extra,
}: {
  params?: string | null;
  quant?: string | null;
  size?: number | null;
  context?: number | null;
  extra?: string | null;
}) {
  return (
    <span className="model-facts">
      {extra && <span className="model-kind">{extra}</span>}
      <span className="model-params" data-tip="Parameters">{params ?? ""}</span>
      <span className="model-quant" data-tip="Quantisation — lower bits, smaller and rougher">
        {quant ?? ""}
      </span>
      <span className="model-size" data-tip="On disk">{size ? gb(size) : ""}</span>
      <span className="model-window" data-tip="Longest context it supports">
        {context ? windowLabel(context) : ""}
      </span>
      {/* llama.cpp, LM Studio and Ollama all hold a reply to a schema. */}
      <StructuredMark on={true} />
    </span>
  );
}

/** Column names over a facts column, so the numbers say what they are. */
function FactsHead({ cols }: { cols: string[] }) {
  return (
    <div className="model-facts-head" aria-hidden="true">
      <span className="model-name" />
      <span className="model-facts">
        {cols.map((c) => (
          <span key={c} className={`model-${c}`}>
            {c === "json" ? "JSON" : c === "window" ? "ctx" : c === "dl" ? "downloads" : c}
          </span>
        ))}
      </span>
    </div>
  );
}

const SOURCES: { id: Source; label: string; hint: string }[] = [
  { id: "local", label: "Local", hint: "Runs on this computer — the bundled model, LM Studio, Ollama" },
  { id: "cloud", label: "Cloud API", hint: "Runs on a provider's servers, with an API key" },
];

/**
 * One model, for everything.
 *
 * There were two pickers — the model in the conversation, and the model that
 * reads it back — because a small fast model does fine at extraction and a
 * larger one may be wanted for talking. They are still separate objects
 * underneath, since extraction must never borrow the chat's context; but
 * asking the question twice on screen was asking almost nobody's question,
 * and answering it once is what people were doing anyway.
 */
export default function Models({ initialSource }: { initialSource?: Source } = {}) {
  const [servers, setServers] = useState<Detected[]>([]);
  /** False until the first look has come back, so an empty list is not
   *  shown as "nothing found" while it is still being asked for. */
  const [looked, setLooked] = useState(false);
  const [active, setActive] = useState<ActiveModels | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [keys, setKeys] = useState<KeyStatus | null>(null);
  const [keyInput, setKeyInput] = useState("");
  /** Keep the key past this run. Off each time the app starts, by design. */
  const [rememberKey, setRememberKey] = useState(false);
  const [keyBusy, setKeyBusy] = useState(false);
  const [source, setSourceState] = useState<Source>(() => {
    try {
      if (initialSource) {
        localStorage.setItem(SOURCE_KEY, initialSource);
        return initialSource;
      }
      const saved = localStorage.getItem(SOURCE_KEY);
      return saved === "cloud" || saved === "mcp" ? saved : "local";
    } catch {
      return initialSource ?? "local";
    }
  });
  /** The side last clicked is the side the page opens on next time. */
  const setSource = (s: Source) => {
    setSourceState(s);
    try {
      localStorage.setItem(SOURCE_KEY, s);
    } catch {
      // Not remembered.
    }
    void switchTo(s);
  };
  /** Narrowing the cloud lists — OpenRouter alone exposes hundreds. */
  const [cloudQuery, setCloudQuery] = useState("");
  /** The connection test: which model is being asked, and what it said. */
  const [testing, setTesting] = useState<string | null>(null);
  const [tested, setTested] = useState<Record<string, ModelTest>>({});
  /** OpenRouter's catalogue with prices and windows, when it answers. */
  const [catalog, setCatalog] = useState<OpenRouterModel[] | null>(null);
  const [catalogBusy, setCatalogBusy] = useState(false);
  /** Narrowing the OpenRouter catalogue: provider, sort, price, window. */
  const [routerProvider, setRouterProvider] = useState("all");
  const [routerSort, setRouterSort] = useState<"newest" | "price" | "context" | "name">("newest");
  const [routerFree, setRouterFree] = useState(false);
  const [routerMaxPrice, setRouterMaxPrice] = useState<number | null>(null);
  const [routerMinContext, setRouterMinContext] = useState<number | null>(null);
  /** Only models that can be held to a schema — what reads work best with. */
  const [routerStructured, setRouterStructured] = useState(false);
  /** Which provider the pasted key belongs to, from its prefix. */
  const detectedProvider = (() => {
    const k = keyInput.trim();
    if (k.startsWith("sk-ant-")) {
      return {
        kind: "anthropic" as const,
        host: "https://api.anthropic.com",
        label: "Anthropic",
        blurb: "Anthropic key — checked against their API, then stored in the system keychain.",
        save: () => setAnthropicKey(k, rememberKey),
      };
    }
    if (k.startsWith("sk-or-")) {
      return {
        kind: "openrouter" as const,
        host: OPENROUTER_HOST,
        label: "OpenRouter",
        blurb:
          "OpenRouter key — one key for Claude, GPT, Gemini, Llama and the rest. Checked, then stored in the system keychain.",
        save: () => setOpenRouterKey(k, rememberKey),
      };
    }
    return null;
  })();

  const [showAll, setShowAll] = useState(false);
  const [embedded, setEmbedded] = useState<EmbeddedStatus | null>(null);
  const [pulling, setPulling] = useState<{ received: number; total: number } | null>(null);
  const [starting, setStarting] = useState(false);
  const [browse, setBrowse] = useState(false);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<RemoteModel[] | null>(null);
  const [searching, setSearching] = useState(false);
  /** How the Hugging Face results are ordered, and how big a model may be. */
  const [hfSort, setHfSort] = useState<ModelSort>("downloads");
  const [hfMaxParams, setHfMaxParams] = useState<number | null>(null);
  /** Only the newest search may land: typing fires one per pause. */
  const searchSeq = useRef(0);
  /** A key is saved, but another one is being pasted anyway. */
  const [addingKey, setAddingKey] = useState(false);
  const [openRepo, setOpenRepo] = useState<string | null>(null);
  const [repoFiles, setRepoFiles] = useState<RemoteFile[] | null>(null);
  /** Each search result's file list, fetched in the background for its size. */
  const [repoWeights, setRepoWeights] = useState<Record<string, RemoteFile[] | null>>({});
  const weightAsked = useRef(new Set<string>());
  const [chosenFile, setChosenFile] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      // Sequential, not concurrent: startup() is what selects a model when the
      // choice is unambiguous, so asking what is active before it finishes
      // reports nothing chosen.
      const s = await startup();
      setServers(s.servers);
      // Shown as soon as the servers are known; the rest fills in after.
      setLooked(true);
      const now = await activeModels();
      setActive(now);
      // A model chosen before sides were remembered still counts as that side's.
      const c = now.chat;
      const host = c && s.servers.find((x) => x.kind === c.kind && x.models?.some((m) => m.id === c.model))?.host;
      if (c && host && !readLast(sideOf(c.kind))) {
        writeLast({ kind: c.kind, host, model: c.model });
      }
      setKeys(await keyStatus());
      setEmbedded(await embeddedStatus());
    } catch (e) {
      setError(String(e));
    } finally {
      setLooked(true);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  /**
   * Autodetect: while the Local tab is open, LM Studio and Ollama are asked
   * every few seconds whether they are there, so starting one — or loading a
   * model in it — shows up without pressing anything. Only a change runs the
   * full refresh, which is the part that may pick a model.
   */
  const [detecting, setDetecting] = useState(false);
  const serversKey = (list: Detected[]) =>
    JSON.stringify(
      list
        .filter((s) => s.kind === "lmstudio" || s.kind === "ollama")
        .map((s) => [s.kind, s.models.map((m) => [m.id, m.loaded])]),
    );
  const knownRef = useRef("");
  useEffect(() => {
    knownRef.current = serversKey(servers);
  }, [servers]);
  const detectNow = useCallback(async () => {
    setDetecting(true);
    try {
      const found = await detectLocal();
      if (serversKey(found) !== knownRef.current) await refresh();
    } catch {
      /* the next look will say */
    } finally {
      setDetecting(false);
    }
  }, [refresh]);
  useEffect(() => {
    if (source !== "local") return;
    const id = window.setInterval(() => void detectNow(), 4000);
    return () => window.clearInterval(id);
  }, [source, detectNow]);

  useEffect(() => {
    const p = onModelDownload((x) => setPulling({ received: x.received, total: x.total }));
    return () => {
      void p.then((un) => un());
    };
  }, []);

  async function pullModel() {
    setError(null);
    // Set before awaiting: the first progress event is a long way off on a
    // 3.8 GB file, and until now the button simply sat there looking ignored.
    setPulling({ received: 0, total: 0 });
    try {
      await downloadEmbeddedModel();
      setEmbedded(await embeddedStatus());
    } catch (e) {
      setError(String(e));
    } finally {
      setPulling(null);
    }
  }

  async function runSearch(q: string, sort: ModelSort) {
    const seq = ++searchSeq.current;
    setSearching(true);
    setError(null);
    try {
      const got = await searchModels(q.trim(), sort);
      if (seq !== searchSeq.current) return;
      setFound(got);
    } catch (e) {
      if (seq === searchSeq.current) setError(String(e));
    } finally {
      if (seq === searchSeq.current) setSearching(false);
    }
  }

  // Searched as it is typed, the way the cloud list filters — and with
  // nothing typed, the most wanted GGUFs, so the browser never opens on an
  // empty box waiting for a word someone may not know yet.
  useEffect(() => {
    if (!browse) return;
    const id = window.setTimeout(() => void runSearch(query, hfSort), query.trim() ? 350 : 0);
    return () => window.clearTimeout(id);
  }, [browse, query, hfSort]);

  // The search gives no file sizes, so each repository's file list is read
  // in turn, a few at a time — the list fills in as the answers come back.
  useEffect(() => {
    const todo = (found ?? []).map((m) => m.id).filter((id) => !weightAsked.current.has(id));
    if (todo.length === 0) return;
    todo.forEach((id) => weightAsked.current.add(id));
    let next = 0;
    const worker = async () => {
      while (next < todo.length) {
        const id = todo[next++];
        const files = await modelFiles(id).catch(() => null);
        setRepoWeights((w) => ({ ...w, [id]: files }));
      }
    };
    for (let i = 0; i < 4; i++) void worker();
  }, [found]);

  const hfRows = (found ?? []).filter((m) => {
    if (hfMaxParams === null) return true;
    const b = billionsOf(m);
    return b !== null && b <= hfMaxParams;
  });

  async function openFiles(repo: string) {
    if (openRepo === repo) {
      setOpenRepo(null);
      return;
    }
    setOpenRepo(repo);
    setRepoFiles(null);
    try {
      setRepoFiles(await modelFiles(repo));
    } catch (e) {
      setError(String(e));
    }
  }

  async function pullFile(repo: string, f: RemoteFile) {
    setError(null);
    setPulling({ received: 0, total: f.size });
    try {
      await downloadModelFile(repo, f.path, f.size);
      setEmbedded(await embeddedStatus());
      setBrowse(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setPulling(null);
    }
  }

  async function runEmbedded(file?: string) {
    setStarting(true);
    setError(null);
    const stopping = !!embedded?.running;
    // The model is on its way the moment this is clicked, not once the
    // engine has finished loading it. Otherwise the top bar sits on the
    // old provider — or "no model" — while the weights come up.
    if (!stopping) {
      const f = file ?? chosenFile;
      if (f) announcePick({ kind: "embedded", label: serverName("embedded"), model: f });
    }
    try {
      if (stopping) await stopEmbedded();
      else await startEmbedded(file ?? chosenFile);
      setEmbedded(await embeddedStatus());
      await refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setStarting(false);
    }
  }

  /**
   * Choose the model, for everything.
   *
   * There were two pickers: one for the conversation, one for reading it back
   * afterwards. They are still separate underneath — extraction must never
   * borrow the chat's context, and it gets its own object — but choosing them
   * apart was a question almost nobody wanted asked. One list, one answer,
   * both roles set from it.
   */
  /** Once the queue drains, show what the backend really has. */
  const settle = () =>
    void activeModels().then(
      (a) => {
        setActive(a);
        announcePick(a.chat ?? null, a.chat ? undefined : waitingSide === "mcp" ? "mcp" : undefined);
      },
      () => {},
    );

  function pick(s: Detected, m: ModelInfo) {
    setError(null);
    // The name at the top changes on the click, not after the backend and a
    // stopped digest have been waited on.
    announcePick({ kind: s.kind, label: serverName(s.kind), model: m.id });
    serial(async () => {
      setBusy(m.id);
      try {
        // Crossing the machine's edge stops whatever is reading conversations
        // right now. A digest that started on the cloud must not finish on the
        // local model, or the other way round: the run would be half one
        // model's reading and half another's, and the half already sent off
        // the machine cannot be taken back by changing the setting after it.
        await stopIfCrossing(s.kind);
        await chooseModel("chat", s.kind, s.host, m.id);
        await chooseModel("extraction", s.kind, s.host, m.id);
        writeLast({ kind: s.kind, host: s.host, model: m.id });
        await refresh();
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(null);
      }
    }, settle);
  }

  /**
   * A tab click is also a choice of provider: the side clicked gets back the
   * model last chosen there, if that side isn't already the one in use and
   * the model is still offered.
   */
  /**
   * Stop a running digest when the model is about to move to the other side.
   * Idempotent, and free when nothing is running — the command returns at
   * once if there is no drain to ask.
   */
  async function stopIfCrossing(kind: LocalKind) {
    const current = active?.extraction ?? active?.chat;
    if (!current) return;
    if (isRemote(current.kind) === isRemote(kind)) return;
    await stopDigest();
  }

  async function switchTo(side: Source) {
    const current = shown !== undefined ? shown : active?.chat;
    if (current && sideOf(current.kind) === side) return;
    // Already waiting on this side: nothing to change.
    if (current === null && shown !== undefined && waitingSide === side) return;
    const last = readLast(side);
    const server = last && servers.find((x) => x.kind === last.kind && x.host === last.host);
    const model = server && chatModels(server).find((x) => x.id === last.model);
    if (server && model) return pick(server, model);
    // Nothing remembered for that side, or it is gone: take what that side
    // has ready — the bundled model first, then anything loaded, then
    // anything at all — rather than leave the other side in use.
    const choose = (list: Detected[]) => {
      const side_ = list.filter((x) => sideOf(x.kind) === side);
      const ordered = [...side_].sort((a, b) => Number(b.kind === "embedded") - Number(a.kind === "embedded"));
      for (const want of [(m: ModelInfo) => m.loaded === true, () => true]) {
        for (const x of ordered) {
          const m = chatModels(x).find(want);
          if (m) {
            pick(x, m);
            return true;
          }
        }
      }
      return false;
    };
    // Whatever that side already has ready is taken; nothing is started on a
    // tab click. The bundled model is only listed while it runs, so a Local
    // click with it idle simply shows the tab and its Run row — the user says
    // when the weights get loaded.
    if (choose(servers)) return;
    // Any side with nothing to run: leave the other side anyway. No model
    // is in use until one is loaded here, or an agent makes itself the model.
    if (current || waitingSide !== side) {
      announcePick(null, side === "mcp" ? "mcp" : undefined, side);
      serial(async () => {
        await stopDigest();
        try {
          await invoke("use_no_model");
        } catch (e) {
          setError(String(e));
        }
      }, settle);
      return undefined;
    }
    // Nothing on that side to move to, so the model stays where it is — but
    // the click still means "not that side", and a digest running on the
    // other one should not carry on behind it.
    await stopDigest();
    return undefined;
  }

  // `?? []` because a provider that answered without a usable list should
  // show as empty, not throw on the way to being drawn.
  const chatModels = (s: Detected) => (s.models ?? []).filter((m) => m.kind === "chat");
  /** What a server actually has in memory right now. */
  const loadedModels = (s: Detected) => chatModels(s).filter((m) => m.loaded === true);
  const serverName = (kind: string) =>
    ({
      lmstudio: "LM Studio",
      ollama: "Ollama",
      anthropic: "Anthropic",
      openrouter: "OpenRouter",
      claudecli: "Claude CLI (subscription)",
      codex: "Codex CLI (subscription)",
      geminicli: "Gemini CLI",
    })[kind] ?? kind;

  /** Key-gated providers, detected only once usable — the cloud pickers. */
  const agentModels = servers.filter((s) => isAgent(s.kind) && chatModels(s).length > 0);
  const probedRemote = servers.filter((s) => isRemote(s.kind) && !isAgent(s.kind) && chatModels(s).length > 0);
  /**
   * OpenRouter's picker is offered whether or not the probe listed it.
   *
   * Its listing is public, so the app fetches it as the catalogue and can draw
   * the whole picker without a key being reachable. Gating the section on the
   * probe meant one short answer — a key not saved yet, a rejected key, one
   * timeout — dropped it entirely, and with it the catalogue fetch: the price
   * and Structured filters then had nothing to filter, which reads as "no
   * models load" however often they are clicked.
   */
  const openrouter: Detected = useMemo(() => {
    const found = servers.find((s) => s.kind === "openrouter");
    return found && chatModels(found).length > 0
      ? found
      : { kind: "openrouter", host: found?.host || OPENROUTER_HOST, models: found?.models ?? [] };
  }, [servers]);
  const remote = probedRemote.some((s) => s.kind === "openrouter")
    ? probedRemote
    : [...probedRemote, openrouter];

  /** One save path for whatever provider the pasted key belongs to. */
  async function saveDetectedKey() {
    if (!detectedProvider) return;
    setKeyBusy(true);
    setError(null);
    try {
      const models = await detectedProvider.save();
      setKeyInput("");
      setAddingKey(false);
      // Seed the picker with what the save just fetched, so the list is up the
      // moment the key is saved. The later re-probe is a fallback, not the only
      // way in: it can time out to an empty list, which used to drop the whole
      // provider behind "No cloud model connected".
      const kind = detectedProvider.kind;
      const host = servers.find((s) => s.kind === kind)?.host ?? detectedProvider.host;
      const entry: Detected = {
        kind,
        host,
        models: models.map((id) => ({ id, loaded: null, kind: "chat" as const })),
      };
      if (chatModels(entry).length > 0) {
        setServers((prev) => [...prev.filter((s) => s.kind !== kind), entry]);
      }
      await refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  /** Which test is current: one given up on must not report in later. */
  const testSeq = useRef(0);

  /**
   * Ask the chosen model, through its own provider, for one word.
   *
   * Given up on after five seconds, so a model that hangs does not hold the
   * button hostage — it can be asked again straight away.
   */
  async function runTest(s: Detected, model: string) {
    if (!model) return;
    const key = `${s.kind}/${model}`;
    const seq = ++testSeq.current;
    setTesting(key);
    setError(null);
    let timer = 0;
    const timeout = new Promise<ModelTest>((resolve) => {
      timer = window.setTimeout(
        () => resolve({ ok: false, ms: 0, reply: "", error: "no answer within 5s — try again" }),
        TEST_TIMEOUT_MS,
      );
    });
    try {
      const t = await Promise.race([testModel(s.kind, s.host, model), timeout]);
      if (seq !== testSeq.current) return;
      setTested((prev) => ({ ...prev, [key]: t }));
    } catch (e) {
      if (seq !== testSeq.current) return;
      setTested((prev) => ({
        ...prev,
        [key]: { ok: false, ms: 0, reply: "", error: String(e) },
      }));
    } finally {
      window.clearTimeout(timer);
      if (seq === testSeq.current) setTesting(null);
    }
  }

  /** The catalogue is fetched once the OpenRouter picker is actually on screen. */
  const wantsCatalog = source === "cloud" && remote.some((s) => s.kind === "openrouter");
  useEffect(() => {
    if (!wantsCatalog || catalog !== null || catalogBusy) return;
    setCatalogBusy(true);
    openrouterCatalog()
      .then(setCatalog)
      .catch(() => setCatalog([]))
      .finally(() => setCatalogBusy(false));
  }, [wantsCatalog, catalog, catalogBusy]);

  /** The one control that answers "does this actually work". */
  const testRow = (s: Detected, model: string | undefined) => {
    if (!model) return null;
    const key = `${s.kind}/${model}`;
    const t = tested[key];
    return (
      <div className="model-test">
        <button
          className="btn subtle"
          disabled={testing !== null}
          data-tip="One tiny request to this model, through this provider"
          onClick={() => void runTest(s, model)}
        >
          {testing === key ? <span className="spinner" aria-hidden="true" /> : "Test it"}
        </button>
        {t && (
          <span className={t.ok ? "model-test-out ok" : "model-test-out failed"}>
            {t.ok ? (
              <>
                <IconCheck /> Answers — {(t.ms / 1000).toFixed(1)}s
                {t.reply && t.reply.toLowerCase() !== "ok" && (
                  <span className="muted"> · said “{t.reply}”</span>
                )}
              </>
            ) : (
              <>
                Will not answer · {t.error}
              </>
            )}
          </span>
        )}
      </div>
    );
  };

  /**
   * The OpenRouter list, as the catalogue says it, when it can be read.
   *
   * Prices and windows come with the catalogue; the ids-only listing the
   * provider probe carries is the fallback, so a failed fetch costs the
   * filters but not the picker.
   */
  const routerModels = useMemo(() => {
    const s = remote.find((x) => x.kind === "openrouter");
    if (!s) return null;
    const chosen = active?.chat;
    const ids = [...new Map(chatModels(s).map((m) => [m.id, m])).values()].map((m) => m.id);
    const all: (OpenRouterModel | { id: string; name?: string })[] =
      catalog && catalog.length > 0
        ? catalog
        : ids.map((id) => ({ id }));
    const q = cloudQuery.trim().toLowerCase();
    let rows = all.filter(
      (m) => !q || m.id.toLowerCase().includes(q) || m.name?.toLowerCase().includes(q),
    );
    if (routerProvider !== "all") {
      rows = rows.filter((m) => m.id.split("/")[0] === routerProvider);
    }
    if (routerFree) {
      rows = rows.filter(
        (m) => "prompt_price" in m && m.prompt_price === 0 && m.completion_price === 0,
      );
    }
    if (routerMaxPrice !== null) {
      rows = rows.filter((m) => "prompt_price" in m && m.prompt_price <= routerMaxPrice);
    }
    if (routerMinContext !== null) {
      rows = rows.filter((m) => "context" in m && m.context >= routerMinContext!);
    }
    if (routerStructured) {
      rows = rows.filter((m) => "structured" in m && m.structured);
    }
    const bySort = (
      a: (OpenRouterModel | { id: string; name?: string }),
      b: (OpenRouterModel | { id: string; name?: string }),
    ): number => {
      switch (routerSort) {
        case "price": {
          const pa = "prompt_price" in a ? a.prompt_price : Number.MAX_VALUE;
          const pb = "prompt_price" in b ? b.prompt_price : Number.MAX_VALUE;
          return pa - pb || a.id.localeCompare(b.id);
        }
        case "context": {
          const ca = "context" in a ? a.context : 0;
          const cb = "context" in b ? b.context : 0;
          return cb - ca || a.id.localeCompare(b.id);
        }
        case "name":
          return a.id.localeCompare(b.id);
        default:
          return ("created" in b ? b.created : 0) - ("created" in a ? a.created : 0) || a.id.localeCompare(b.id);
      }
    };
    rows = [...rows].sort(bySort);
    // The model in use sits above the list whatever the filters say.
    const pinned =
      chosen?.kind === "openrouter"
        ? (all.find((m) => m.id === chosen.model) ?? { id: chosen.model })
        : null;
    if (pinned) rows = rows.filter((m) => m.id !== pinned.id);
    return { rows, chosen, pinned, all: all.length };
  }, [remote, catalog, active, cloudQuery, routerProvider, routerSort, routerFree, routerMaxPrice, routerMinContext, routerStructured]);

  const routerPrefixes = useMemo(() => {
    if (!catalog) return [];
    return [...new Set(catalog.map((m) => m.id.split("/")[0]))].sort((a, b) =>
      a.localeCompare(b),
    );
  }, [catalog]);

  /**
   * LM Studio or Ollama, as one part of the Local tab. They run on this
   * machine like the bundled model, so they sit beside it rather than behind
   * tabs of their own.
   */
  const remoteSection = (s: Detected) => {
                const chosen = active?.chat;
                // OpenRouter gets the catalogue treatment; the rest keep the
                // plain listing, which is all their APIs offer.
                if (s.kind === "openrouter" && routerModels) {
                  const { rows, pinned } = routerModels;
                  const shown = rows.slice(0, 60);
                  const routerRow = (m: (typeof rows)[number]) => {
                          const id = m.id;
                          const isChosen = chosen?.kind === s.kind && chosen?.model === id;
                          return (
                            <li key={id}>
                              <button
                                className={isChosen ? "model chosen" : "model"}
                                disabled={busy !== null}
                                onClick={() =>
                                  void pick(s, { id, loaded: null, kind: "chat" })
                                }
                              >
                                <span className="model-name">{m.id}</span>
                                <span className="model-facts">
                                  {"reasoning_mandatory" in m && m.reasoning_mandatory && (
                                    <span className="model-slow" data-tip={REASONING_ONLY_TIP}>
                                      !
                                    </span>
                                  )}
                                  {"keeps_data" in m && m.keeps_data && (
                                    <span className="model-keeps" data-tip={KEEPS_DATA_TIP}>
                                      !
                                    </span>
                                  )}
                                  {"created" in m && !m.structured && (
                                    <span className="model-nojson" data-tip={NO_JSON_TIP}>
                                      !
                                    </span>
                                  )}
                                  {"prompt_price" in m && (
                                    <span
                                      className="model-price"
                                      data-tip={`$${m.prompt_price.toFixed(2)} per million in · $${m.completion_price.toFixed(2)} per million out`}
                                    >
                                      {priceLabel(m.prompt_price)}
                                    </span>
                                  )}
                                  {"context" in m && (
                                    <span className="model-window">
                                      {m.context > 0 ? windowLabel(m.context) : ""}
                                    </span>
                                  )}
                                  {"created" in m && <StructuredMark on={!!m.structured} />}
                                  {isChosen && <span className="tag ready">in use</span>}
                                </span>
                              </button>
                            </li>
                          );
                                          };
                  return (
                    <section key={s.kind} className="model-role cloud">
                      <div className="cloud-head">
                        <h3 className="section">
                          {serverName(s.kind)}
                        </h3>
                        {!pinned && <p className="current">Nothing chosen yet</p>}
                      </div>
                      {pinned && (
                        <div className="model-pinned">
                          <ul className="model-list compact">{routerRow(pinned)}</ul>
                          <div className="model-pinned-actions">
                            {testRow(s, pinned.id)}
                            <RoutePicker model={pinned.id} />
                          </div>
                        </div>
                      )}
                      <input
                        className="field filter-input router-search"
                        placeholder="Filter models — claude, gpt, llama…"
                        value={cloudQuery}
                        onChange={(e) => setCloudQuery(e.target.value)}
                      />
                      <div className="router-filters">
                        <Select
                          value={routerProvider}
                          onChange={setRouterProvider}
                          label="Provider"
                          tip="Which of OpenRouter's providers to list"
                          options={[
                            { value: "all", label: "All providers" },
                            ...routerPrefixes.map((p) => ({ value: p, label: p })),
                          ]}
                        />
                        <Select value={routerSort} onChange={(v) => setRouterSort(v as typeof routerSort)} label="Sort" options={[{ value: "newest", label: "Newest first" }, { value: "price", label: "Cheapest first" }, { value: "context", label: "Biggest window" }, { value: "name", label: "Name A–Z" }]} />
                        <Select value={routerMaxPrice == null ? "" : String(routerMaxPrice)} onChange={(v) => setRouterMaxPrice(v === "" ? null : Number(v))} label="Highest price" tip="Keep only models up to this price per million prompt tokens" options={[{ value: "", label: "Any price" }, { value: "0.25", label: "≤ $0.25/M" }, { value: "1", label: "≤ $1/M" }, { value: "3", label: "≤ $3/M" }, { value: "10", label: "≤ $10/M" }]} />
                        <Select value={routerMinContext == null ? "" : String(routerMinContext)} onChange={(v) => setRouterMinContext(v === "" ? null : Number(v))} label="Smallest window" tip="Keep only models that can hold this much" options={[{ value: "", label: "Any window" }, { value: "32768", label: "≥ 32k" }, { value: "131072", label: "≥ 128k" }, { value: "1000000", label: "≥ 1M" }]} />
                        <button
                          style={{ marginLeft: "auto" }}
                          className={routerFree ? "btn on" : "btn"}
                          data-tip="Only models that cost nothing per token"
                          onClick={() => setRouterFree((v) => !v)}
                        >
                          Free
                        </button>
                        <button
                          className={routerStructured ? "btn on" : "btn"}
                          data-tip={STRUCTURED_TIP}
                          onClick={() => setRouterStructured((v) => !v)}
                        >
                          <IconCheck /> Structured
                        </button>
                      </div>
                      {catalog && catalog.length > 0 && <FactsHead cols={["price", "window", "json"]} />}
                      <ul className="model-list compact">
                        {shown.map(routerRow)}
                      </ul>
                      {/* Empty is two different things, and saying which is the
                          only way to tell a filter from a fetch that never
                          arrived. */}
                      {shown.length === 0 && !catalogBusy && (
                        <p className="empty">
                          {catalog && catalog.length > 0 ? (
                            <>
                              <strong>Nothing matches these filters.</strong>
                              <span className="empty-hint">
                                The catalogue holds {catalog.length} models — Free, Structured, price
                                and window each narrow it.
                              </span>
                            </>
                          ) : (
                            <>
                              <strong>OpenRouter's catalogue could not be read.</strong>
                              <span className="empty-hint">
                                Its listing is public and needs no key — reopen this tab to try again.
                              </span>
                            </>
                          )}
                        </p>
                      )}
                      {rows.length > shown.length && (
                        <p className="blurb">
                          {rows.length - shown.length} more — narrow it with the filters above.
                        </p>
                      )}
                      {catalogBusy && <p className="blurb">Reading the catalogue…</p>}
                    </section>
                  );
                }
                // Any other cloud provider: the plain list.
                const all = [
                  ...new Map(chatModels(s).map((m) => [m.id, m])).values(),
                ].sort((a, b) => a.id.localeCompare(b.id));
                const q = cloudQuery.trim().toLowerCase();
                const pinnedId = chosen?.kind === s.kind ? chosen.model : null;
                const pinnedModel = pinnedId
                  ? (all.find((m) => m.id === pinnedId) ??
                    ({ id: pinnedId, loaded: null, kind: "chat" } as (typeof all)[number]))
                  : null;
                const models = (
                  q ? all.filter((m) => m.id.toLowerCase().includes(q)) : all
                )
                  .filter((m) => m.id !== pinnedId)
                  .slice(0, 40);
                const plainRow = (m: (typeof all)[number]) => {
                        const isChosen = chosen?.kind === s.kind && chosen?.model === m.id;
                        return (
                          <li key={m.id}>
                            <button
                              className={isChosen ? "model chosen" : "model"}
                              disabled={busy !== null}
                              onClick={() => void pick(s, m)}
                            >
                              <span className="model-name">{m.id}</span>
                              <span className="model-facts">
                                {PROVIDER_STRUCTURED[s.kind] === false && (
                                  <span className="model-nojson" data-tip={NO_JSON_TIP}>
                                    !
                                  </span>
                                )}
                                <StructuredMark on={PROVIDER_STRUCTURED[s.kind]} />
                                {isChosen && <span className="tag ready">in use</span>}
                              </span>
                            </button>
                          </li>
                        );
                                      };
                return (
                  <section key={s.kind} className="model-role cloud">
                    <div className="cloud-head">
                      <h3 className="section">
                        {serverName(s.kind)}
                        {s.kind !== "anthropic" && <span className="tag remote">leaves this machine</span>}
                      </h3>
                      {!pinnedModel && <p className="current">Nothing chosen yet</p>}
                    </div>
                    {pinnedModel && (
                      <div className="model-pinned">
                        <ul className="model-list compact">{plainRow(pinnedModel)}</ul>
                        <div className="model-pinned-actions">{testRow(s, pinnedModel.id)}</div>
                      </div>
                    )}
                    <input
                      className="field filter-input router-search"
                      placeholder="Filter models"
                      value={cloudQuery}
                      onChange={(e) => setCloudQuery(e.target.value)}
                    />
                    <ul className="model-list compact">
                      {models.map(plainRow)}
                    </ul>
                    {all.length > models.length && (
                      <p className="blurb">
                        {all.length - models.length} more — narrow the filter above.
                      </p>
                    )}
                  </section>
                );
  };

  const serverSection = (kind: "lmstudio" | "ollama") => {
    const here = servers.filter((s) => s.kind === kind);
    const loadedCount = here.reduce((n, s) => n + loadedModels(s).length, 0);
    const usable = here.filter((s) => chatModels(s).length > 0);
    return (
      <div key={kind} className="local-server">
        <h3 className="section">{serverName(kind)}</h3>
        {loadedCount > 0 && (
          <div className="row">
            <button className={showAll ? "btn on" : "btn"} onClick={() => setShowAll((v) => !v)}>
              {showAll ? "Showing every model" : "Show models that aren't loaded"}
            </button>
            <button className="btn" onClick={() => void refresh()}>
              Look again
            </button>
          </div>
        )}

        {usable.length === 0 ? (
          <div className="model-server">
            <p className="blurb">
              Not running.{" "}
              {kind === "lmstudio" ? (
                <>Start it and load a model.</>
              ) : (
                <>
                  Run <code>ollama serve</code> after pulling one.
                </>
              )}{" "}
              This page finds it automatically.
            </p>
          </div>
        ) : (
          (() => {
            const chosen = active?.chat;
            const picked = servers.find((x) => x.kind === chosen?.kind);
            return (
              <section className="model-role">
                {chosen?.kind === kind && (
                  <>
                    <p className="current">
                      Using <b>{chosen.model}</b> on {chosen.label}
                      {loadedCount === 1 && " — the only one loaded, so it was picked for you"}
                    </p>
                    {/* The same check the cloud pickers get: a list is what the
                        server *has*, and only an answer says the model works. */}
                    {testRow(
                      picked ?? ({ kind: chosen?.kind, host: "", models: [] } as Detected),
                      chosen?.model,
                    )}
                  </>
                )}

                {usable.map((s) => (
                  <div key={s.kind} className="model-server">
                    <FactsHead cols={["params", "quant", "size", "window", "json"]} />
                    <ul className="model-list compact">
                      {/* What is loaded comes first, and when only one thing is
                          loaded anywhere it has already been adopted — there is
                          nothing to choose. The rest stay listed, marked, since
                          LM Studio will load one on demand. */}
                      {(showAll ? chatModels(s) : loadedModels(s).length ? loadedModels(s) : chatModels(s))
                        .slice()
                        .sort(
                          (a, b) =>
                            Number(b.loaded ?? true) - Number(a.loaded ?? true) ||
                            a.id.localeCompare(b.id),
                        )
                        .map((m) => {
                          const isChosen = chosen?.model === m.id;
                          return (
                            <li key={m.id}>
                              <button
                                className={isChosen ? "model chosen" : "model"}
                                disabled={busy !== null}
                                onClick={() => void pick(s, m)}
                              >
                                <span className="model-name">{modelName(m.id)}</span>
                                {m.loaded === true && <span className="tag ready">loaded</span>}
                                {m.loaded === false && (
                                  <span className="tag">needs loading</span>
                                )}
                                {m.details?.vision && <span className="tag">sees images</span>}
                                {isChosen && <span className="tag ready">in use</span>}
                                <LocalFacts
                                  params={m.details?.params ?? fileFacts(m.id).params}
                                  quant={m.details?.quant ?? fileFacts(m.id).quant}
                                  size={m.details?.size}
                                  context={m.details?.context}
                                  extra={m.details?.family ?? m.details?.format}
                                />
                              </button>
                            </li>
                          );
                        })}
                    </ul>
                  </div>
                ))}
              </section>
            );
          })()
        )}
      </div>
    );
  };

  const priceLabel = (n: number): string =>
    n === 0 ? "free" : n < 1 ? `$${n.toFixed(2)}/M` : `$${n.toFixed(n < 10 ? 2 : 0)}/M`;

  return (
    <div className="pane-inner">
      {error && <p className="error">{error}</p>}

      {/* Two halves of one switch, each with its own colour, so which side
          of the machine's edge you are on reads at a glance. */}
      <div className="source-switch" role="tablist">
        {SOURCES.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={source === t.id}
            className={`source-tab source-${t.id}${source === t.id ? " on" : ""}`}
            onClick={() => setSource(t.id)}
          >
            {t.id === "local" ? <IconComputer /> : <IconCloud />}
            <span className="source-tab-copy">
              <span className="source-tab-label">{t.label}</span>
              <span className="source-tab-hint">{t.hint}</span>
            </span>
          </button>
        ))}
      </div>
      <button
        type="button"
        role="tab"
        aria-selected={source === "mcp"}
        className={`source-tab source-mcp${source === "mcp" ? " on" : ""}`}
        onClick={() => setSource("mcp")}
      >
        <IconPlug />
        <span className="source-tab-copy">
          <span className="source-tab-label">MCP (Claude, Codex, etc)</span>
          <span className="source-tab-hint">Let agents read your ideas, add notes, or be the model</span>
        </span>
      </button>

      {source === "mcp" ? (
        <>
          <Agents claudeCli={!!keys?.claude_cli} />
          {agentModels.map(remoteSection)}
        </>
      ) : (
      <>
      {!looked && (
        <p className="muted models-looking">
          <span className="spinner" aria-hidden="true" /> Looking for models…
        </p>
      )}

      {looked && source === "cloud" && (
        <>
          <section className="model-role cloud-keys">
            {/* Once a key is in, the paste box is only in the way; it comes
                back on request, for a second provider. */}
            {(!(keys?.anthropic || keys?.openrouter) || addingKey) && (
            <div className="row key-row">
              <input
                type="password"
                className="field"
                placeholder="Paste an API key — sk-ant-… or sk-or-…"
                value={keyInput}
                onChange={(e) => setKeyInput(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void saveDetectedKey()}
              />
              <button
                className="btn"
                disabled={keyBusy || !keyInput.trim()}
                onClick={() => void saveDetectedKey()}
              >
                {keyBusy
                  ? "Checking…"
                  : detectedProvider
                    ? `Save — ${detectedProvider.label}`
                    : "Save"}
              </button>
              <button
                type="button"
                className={`key-remember${rememberKey ? " on" : ""}`}
                role="switch"
                aria-checked={rememberKey}
                data-tip={
                  rememberKey
                    ? "Saved in the system keychain, kept after the app closes"
                    : "Kept only until the app closes"
                }
                onClick={() => setRememberKey((r) => !r)}
              >
                <span className="quick-tune-track" aria-hidden="true">
                  <span className="quick-tune-knob" />
                </span>
                Remember
              </button>
              {addingKey && (
                <button
                  className="btn subtle"
                  onClick={() => {
                    setAddingKey(false);
                    setKeyInput("");
                  }}
                >
                  Cancel
                </button>
              )}
            </div>
            )}
            <div className="key-status">
              {keys?.anthropic && (
                <div className="key-saved">
                  <span className="tag ready">Anthropic key saved</span>
                  <span className="tag remote">leaves this machine</span>
                </div>
              )}
              {keys?.openrouter && (
                <div className="key-saved">
                  <span className="tag ready">OpenRouter key saved</span>
                  <span className="tag remote">leaves this machine</span>
                </div>
              )}
              {(keys?.anthropic || keys?.openrouter) && (
                <div className="key-actions">
                  {keys?.anthropic && (
                    <button className="btn key-minor" onClick={() => clearAnthropicKey().then(refresh)}>
                      {keys?.openrouter ? "Remove Anthropic" : "Remove"}
                    </button>
                  )}
                  {keys?.openrouter && (
                    <button className="btn key-minor" onClick={() => clearOpenRouterKey().then(refresh)}>
                      {keys?.anthropic ? "Remove OpenRouter" : "Remove"}
                    </button>
                  )}
                  {!addingKey && (
                    <button className="btn key-minor" onClick={() => setAddingKey(true)}>
                      Add another key
                    </button>
                  )}
                </div>
              )}
            </div>
            {keyInput.trim() && !detectedProvider && (
              <p className="blurb warn">
                Not a key this app recognises — it should start with{" "}
                <code>sk-ant-</code> (Anthropic) or <code>sk-or-</code> (OpenRouter).
              </p>
            )}
            {detectedProvider && <p className="blurb">{detectedProvider.blurb}</p>}
          </section>

          {/* The lists arrive from startup() the same way the local ones do.
              OpenRouter's is drawn from its public catalogue, so it is here
              whether or not a key reached the probe; this only says whether a
              key is saved, which is what using any of it needs. */}
          {remote.map(remoteSection)}

          {looked && !keys?.openrouter && !keys?.anthropic && (
            <p className="empty">
              <strong>No key saved yet.</strong>
              <span className="empty-hint">
                The list below is OpenRouter's public catalogue — save a key above to use it.
              </span>
            </p>
          )}
        </>
      )}


      {looked && source === "local" && (
        <>
          {/* LM Studio and Ollama together, under the switch: servers found
              on this machine rather than models the app runs itself. */}
          <section className="local-servers">
            <div className="local-servers-head">
              <h3 className="section">Local servers</h3>
              <span className="local-servers-status">
                {(["lmstudio", "ollama"] as const).map((kind) => {
                  const up = servers.some((s) => s.kind === kind);
                  return (
                    <span key={kind} className={up ? "tag ready" : "tag"}>
                      {serverName(kind)} {up ? "found" : "not found"}
                    </span>
                  );
                })}
              </span>
              <button
                type="button"
                className={detecting ? "icon-btn spinning" : "icon-btn"}
                data-tip="Look now"
                aria-label="Look for local servers now"
                onClick={() => void detectNow()}
              >
                <IconRemake />
              </button>
            </div>
            {serverSection("lmstudio")}
            {serverSection("ollama")}
          </section>

          <section className="model-role">
            {/* No heading: the only thing under it now is a download button
                that appears when there is nothing downloaded, and a heading
                over an empty space is a heading over nothing. */}
            {pulling ? (
              <div className="pulling">
                <div className="pulling-head">
                  <span className="spinner" aria-hidden="true" />
                  {pulling.received === 0
                    ? "Starting the download…"
                    : `${(pulling.received / 1e9).toFixed(2)} GB${
                        pulling.total > 0 ? ` of ${(pulling.total / 1e9).toFixed(2)} GB` : ""
                      }`}
                </div>
                {pulling.total > 0 && (
                  <div className="pulling-bar">
                    <div
                      className="pulling-fill"
                      style={{ width: `${Math.min(100, (pulling.received / pulling.total) * 100)}%` }}
                    />
                  </div>
                )}
                <p className="blurb">
                  Keep the app open. It carries on if you go elsewhere in it.
                </p>
              </div>
            ) : (
              <div className="row">
                {!embedded?.model_ready && (
                  <button className="btn on" onClick={() => void pullModel()}>
                    Download Bonsai ({embedded?.download_gb.toFixed(1) ?? "3.8"} GB)
                  </button>
                )}
              </div>
            )}

            {browse && (
              <div className="hf">
                {/* Searched live rather than a list baked into the app: a
                    hardcoded catalogue is stale the week after it ships. The
                    same shape as the cloud picker — filter as you type, sort,
                    narrow, and the facts that decide a pick in columns. */}
                <div className="router-filters">
                  <input
                    className="field filter-input"
                    placeholder="Search GGUF models — qwen, gemma, phi…"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />
                  <Select
                    value={hfSort}
                    onChange={(v) => setHfSort(v as ModelSort)}
                    label="Sort"
                    options={[
                      { value: "downloads", label: "Most downloaded" },
                      { value: "trending", label: "Trending" },
                      { value: "likes", label: "Most liked" },
                      { value: "updated", label: "Recently updated" },
                    ]}
                  />
                  <Select value={hfMaxParams == null ? "" : String(hfMaxParams)} onChange={(v) => setHfMaxParams(v === "" ? null : Number(v))} label="Largest model" options={[{ value: "", label: "Any size" }, { value: "4", label: "≤ 4B" }, { value: "9", label: "≤ 9B" }, { value: "14", label: "≤ 14B" }, { value: "32", label: "≤ 32B" }]} />
                </div>

                {found && hfRows.length === 0 && !searching && (
                  <p className="blurb">Nothing matched that.</p>
                )}

                {hfRows.length > 0 && <FactsHead cols={["params", "size", "window", "dl", "likes", "updated"]} />}
                <ul className="model-list compact hf-list">
                  {hfRows.map((m) => (
                    <li key={m.id}>
                      <button
                        className={openRepo === m.id ? "model chosen" : "model"}
                        onClick={() => void openFiles(m.id)}
                      >
                        <span className="model-name">{m.id}</span>
                        <span className="model-facts">
                          <span className="model-params">{billionsLabel(billionsOf(m))}</span>
                          {(() => {
                            const files = repoWeights[m.id];
                            const w = files ? weightOf(files) : null;
                            return (
                              <span className="model-size">
                                {w ? gb(w.bytes) : files === undefined ? "…" : "—"}
                              </span>
                            );
                          })()}
                          <span className="model-window">
                            {m.context ? windowLabel(m.context) : ""}
                          </span>
                          <span className="model-dl">{countLabel(m.downloads)}</span>
                          <span className="model-likes">{countLabel(m.likes)}</span>
                          <span className="model-updated">{agoLabel(m.last_modified)}</span>
                        </span>
                      </button>

                      {openRepo === m.id && (
                        <div className="hf-files">
                          {!repoFiles ? (
                            <p className="blurb">Reading the files…</p>
                          ) : repoFiles.length === 0 ? (
                            <p className="blurb">No GGUF files in that one.</p>
                          ) : (
                            repoFiles.map((f) => {
                              const quant = fileFacts(f.path).quant;
                              return (
                                <button
                                  key={f.path}
                                  className="hf-file"
                                  onClick={() => void pullFile(m.id, f)}
                                >
                                  <span className="hf-quant">{f.path}</span>
                                  {quant === "Q4_K_M" && (
                                    <span className="tag ready">
                                      good default
                                    </span>
                                  )}
                                  <span className="row-meta">
                                    {f.size > 0 ? `${(f.size / 1e9).toFixed(2)} GB` : "—"}
                                  </span>
                                </button>
                              );
                            })
                          )}
                        </div>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {/* One control per model: which one, and whether it is running.
                They were two sections and two buttons, which made "start" look
                like a separate thing you had to know to do rather than what
                picking a model means. */}
            {embedded && embedded.downloaded.length > 0 && (
              <div className="downloaded">

                <FactsHead cols={["params", "quant", "size", "json"]} />
                <ul className="list model-list">
                  {embedded.downloaded.map((f, fi) => {
                    const isRunning =
                      embedded.running &&
                      (embedded.running_file
                        ? embedded.running_file === f
                        : chosenFile !== null
                          ? chosenFile === f
                          : embedded.downloaded.length === 1);
                    return (
                      <li key={f}>
                        <button
                          className={isRunning ? "model-run on" : "model-run"}
                          disabled={starting || !embedded.server_ready}
                          data-tip={
                            !embedded.server_ready
                              ? "No engine yet — install one in Settings"
                              : isRunning
                                ? "Stop it and free the memory"
                                : "Start it"
                          }
                          onClick={() => {
                            setChosenFile(f);
                            void runEmbedded(f);
                          }}
                        >
                          <span className="model-run-icon" aria-hidden="true">
                            {starting && chosenFile === f ? (
                              <span className="spinner" />
                            ) : isRunning ? (
                              <IconStop />
                            ) : (
                              <IconPlay />
                            )}
                          </span>
                          <span className="row-main">{modelName(f)}</span>
                          <span className="row-meta">
                            {starting && chosenFile === f
                              ? "starting…"
                              : isRunning
                                ? "running"
                                : "stopped"}
                          </span>
                          <span className="model-facts">
                            <span className="model-params">{fileFacts(f).params ?? ""}</span>
                            <span className="model-quant">{fileFacts(f).quant ?? ""}</span>
                            <span className="model-size">
                              {embedded.downloaded_bytes?.[fi] ? gb(embedded.downloaded_bytes[fi]) : ""}
                            </span>
                            <StructuredMark on={true} />
                          </span>
                        </button>
                      </li>
                    );
                  })}
                  {/* On the end of the list, at the same size as the models in
                      it: another model is another row here, not an errand. */}
                  <li>
                    <button
                      className={browse ? "model-run add on" : "model-run add"}
                      data-tip={browse ? "Close the browser" : "Find another model on Hugging Face"}
                      onClick={() => setBrowse((b) => !b)}
                    >
                      <span className="model-run-icon" aria-hidden="true">
                        <IconDownload />
                      </span>
                      <span className="row-main">
                        {browse ? "Close the browser" : "Another model…"}
                      </span>
                    </button>
                  </li>
                </ul>
                {embedded.running && <p className="blurb">{embedded.host}</p>}
              </div>
            )}

            {embedded?.model_ready && !embedded.server_ready && (
              <p className="blurb warn">
                <span className="tag ready">weights ready</span> Nothing to run
                them with yet — install an engine in <b>Settings → Engine</b>.
              </p>
            )}
          </section>


          <RuntimePanel
            running={!!embedded?.running}
            onReload={async () => {
              await stopEmbedded();
              await startEmbedded(chosenFile);
              setEmbedded(await embeddedStatus());
              await refresh();
            }}
          />
        </>
      )}
      </>
      )}
    </div>
  );
}
