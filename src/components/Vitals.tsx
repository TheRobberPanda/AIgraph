import { memo, useEffect, useState } from "react";
import {
  embeddedStatus,
  startEmbedded,
  stopEmbedded,
  type EmbeddedStatus,
} from "../lib/settings";
import { wireLog, type WireLog as Log } from "../lib/ideas";
import { IconPlay, IconStop } from "./Icons";

/**
 * What the model is doing, for anyone who wants to know.
 *
 * A local model can spend a minute reading a long prompt before it writes a
 * word, and with nothing on screen that is indistinguishable from being hung.
 * This is the difference between "it is slow" and "it is broken", which are
 * the same picture without it.
 *
 * Off by default and out of the way. Open, it is the debug log's chart of
 * reasoning against output, with no words.
 */
/** Seconds of history the strip shows. */
const STRIP = 45;

/**
 * The debug log's chart stretched long and thin: what the model spent on
 * reasoning against what it spent on output, second by second. Polled only
 * while it is open.
 */
function WireStrip() {
  const [log, setLog] = useState<Log | null>(null);

  useEffect(() => {
    let live = true;
    const tick = () => wireLog().then((l) => live && setLog(l)).catch(() => {});
    void tick();
    const id = window.setInterval(tick, 1000);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, []);

  const nowSec = Math.floor((log?.now_ms ?? Date.now()) / 1000);
  const bySec = new Map((log?.seconds ?? []).map((b) => [b.at, b]));
  const bars = Array.from({ length: STRIP }, (_, i) => {
    const at = nowSec - STRIP + 1 + i;
    return bySec.get(at) ?? { at, content: 0, reasoning: 0 };
  });
  const peak = Math.max(1, ...bars.map((b) => b.content + b.reasoning));

  return (
    <span className="vitals-strip">
      <span className="vitals-chart" aria-hidden="true">
        {bars.map((b) => (
          // Every tenth second is marked, so the strip visibly moves along
          // even when nothing has come back.
          <span key={b.at} className={b.at % 10 === 0 ? "wire-col tick" : "wire-col"}>
            <span className="wire-bar reasoning" style={{ height: `${(b.reasoning / peak) * 100}%` }} />
            <span className="wire-bar content" style={{ height: `${(b.content / peak) * 100}%` }} />
          </span>
        ))}
      </span>
    </span>
  );
}

function Vitals({
  onChanged,
  embedded = true,
  only,
}: {
  onChanged?: () => void;
  /** Only the embedded model has an engine here to start and stop. */
  embedded?: boolean;
  /** Draw just the engine switch or just the activity strip. */
  only?: "run" | "activity";
}) {
  const [open, setOpen] = useState(false);
  const [engine, setEngine] = useState<EmbeddedStatus | null>(null);
  const [busy, setBusy] = useState(false);
  // Whether the model is up is worth knowing wherever you are — it is the
  // difference between "slow" and "not running", and hunting for it in a tab
  // is the wrong moment to be navigating.
  useEffect(() => {
    if (!embedded || only === "activity") return;
    const check = () => void embeddedStatus().then(setEngine).catch(() => {});
    check();
    const id = setInterval(check, 4000);
    return () => clearInterval(id);
  }, [embedded, only]);

  async function toggle() {
    setBusy(true);
    try {
      if (engine?.running) await stopEmbedded();
      else await startEmbedded();
      setEngine(await embeddedStatus());
      onChanged?.();
    } catch {
      /* the panel that owns this says why */
    } finally {
      setBusy(false);
    }
  }

  const run = embedded && only !== "activity" && (
    <button
      className={busy ? "status-toggle busy" : engine?.running ? "status-toggle on" : "status-toggle"}
      disabled={busy || !engine?.model_ready}
      data-tip={engine?.running ? "Stop the model and free the memory" : "Start the model"}
      onClick={() => void toggle()}
    >
      {busy ? (
        <span className="spinner" aria-hidden="true" />
      ) : engine?.running ? (
        <IconStop />
      ) : (
        <IconPlay />
      )}
      {busy ? "…" : engine?.running ? "running" : "stopped"}
    </button>
  );

  if (only === "run") return <>{run}</>;

  if (!open) {
    return (
      <>
        {run}
        <button
          className="status-toggle"
          data-tip="Show what the model is doing right now — for working out why something is slow"
          onClick={() => setOpen(true)}
        >
          show activity
        </button>
      </>
    );
  }

  return (
    <>
      {run}
    <button
      className="status-toggle on vitals"
      data-tip="Reasoning (gold) against output, last 45 seconds — click to hide"
      onClick={() => setOpen(false)}
    >
      <WireStrip />
    </button>
    </>
  );
}

export default memo(Vitals);
