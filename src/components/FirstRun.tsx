import { useEffect, useState } from "react";
import Sheet from "./Sheet";
import { downloadSpeechModel, onDownloadProgress, speechModelStatus } from "../lib/dictation";
import { getSettings, installVoice, onVoiceDownload, voiceStatus } from "../lib/settings";

const KEY = "aigraph-first-run";

/** Where a first answer sends the model picker. */
export type Source = "local" | "cloud";

/**
 * The two questions worth asking before anything else.
 *
 * Both of these used to be discovered rather than offered: the model, by
 * noticing the chip at the top had gone red and going looking; the speech
 * download, by turning dictation on and finding out it needs half a gigabyte
 * first. Neither is a decision that gets easier for being met later, and both
 * are slow enough that starting them early is most of the help.
 *
 * It is a prompt, not a gate. Every question can be skipped, the app is behind
 * it the whole time, and nothing here has to be answered for the app to work.
 * It is shown once, and only when there is no model yet — someone who has been
 * using this for months does not need to be asked how they would like to start.
 */
export default function FirstRun({
  onDone,
}: {
  /** Closed, with the side of the picker they chose, if they chose one. The
   *  picker opens after this rather than during: opening it on the answer put
   *  a second sheet straight over the question that had not been asked yet. */
  onDone: (source?: Source) => void;
}) {
  const [step, setStep] = useState<"model" | "voice">("model");
  const [source, setSource] = useState<Source | undefined>(undefined);
  const [voice, setVoice] = useState<{ speech: boolean; neural: boolean } | null>(null);
  const [speechMb, setSpeechMb] = useState(488);
  const [voiceMb, setVoiceMb] = useState(78);
  const [fetching, setFetching] = useState<{ what: string; received: number; total: number } | null>(
    null,
  );
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  /** A size the backend did not give us must not become "NaNMB" on screen. */
  const mb = (n: unknown, fallback: number) =>
    typeof n === "number" && Number.isFinite(n) ? n : fallback;

  useEffect(() => {
    void speechModelStatus()
      .then((s) => {
        setSpeechMb(mb(s.download_mb, 488));
        setVoice((v) => ({ speech: s.installed, neural: v?.neural ?? false }));
      })
      .catch(() => {});
    void voiceStatus()
      .then((v) => {
        setVoiceMb(mb(v.download_mb, 78));
        setVoice((prev) => ({ speech: prev?.speech ?? false, neural: v.installed }));
      })
      .catch(() => {});
    const subs = [onDownloadProgress(setFetching), onVoiceDownload(setFetching)];
    return () => {
      for (const s of subs) void s.then((un) => un());
    };
  }, []);

  function done() {
    try {
      localStorage.setItem(KEY, "1");
    } catch {
      // A machine that will not keep this asks again next time, which is a
      // far smaller problem than refusing to open.
    }
    onDone(source);
  }

  /** Both downloads, back to back: dictation is the big one, the voice is the
   *  one that reads replies out. Asking about them separately would be two
   *  questions about the same answer. */
  async function fetchBoth() {
    setBusy(true);
    setFailed(null);
    try {
      if (!voice?.speech) await downloadSpeechModel();
      if (!voice?.neural) {
        const s = await getSettings().catch(() => null);
        await installVoice(s?.voice_id ?? "libritts_r");
      }
      setVoice({ speech: true, neural: true });
    } catch (e) {
      setFailed(String(e));
    } finally {
      setBusy(false);
      setFetching(null);
    }
  }

  const pct = fetching?.total ? Math.min(100, (fetching.received / fetching.total) * 100) : null;
  const already = voice?.speech && voice?.neural;

  return (
    <Sheet size="mid" className="sheet-first-run" onClose={done}>
      <div className="sheet-head">
        <h2 className="sheet-title">{step === "model" ? "Where should the thinking happen?" : "Talking and listening"}</h2>
      </div>
      <div className="sheet-body first-run">
        {step === "model" ? (
          <>
            <p className="blurb">
              This app needs a model to talk to. It can be one running on this machine, or one in
              the cloud. You can change your mind whenever — this only decides which list you see
              first.
            </p>
            <div className="first-run-choices">
              <button
                className="first-run-choice"
                onClick={() => {
                  setSource("local");
                  setStep("voice");
                }}
              >
                <strong>On this machine</strong>
                <span>
                  Nothing leaves the computer and nothing costs anything. Needs a few gigabytes of
                  download and a reasonably recent machine.
                </span>
              </button>
              <button
                className="first-run-choice"
                onClick={() => {
                  setSource("cloud");
                  setStep("voice");
                }}
              >
                <strong>In the cloud</strong>
                <span>
                  Faster, and better at long conversations. Needs an API key, and what you say goes
                  to whoever holds it.
                </span>
              </button>
            </div>
            <button className="btn quiet first-run-skip" onClick={() => setStep("voice")}>
              I'll decide later
            </button>
          </>
        ) : (
          <>
            <p className="blurb">
              You can talk to this instead of typing, and have replies read back. Both need files
              downloaded once — about {speechMb}MB to listen and {voiceMb}MB to speak. Getting them
              now means they are there the first time you reach for the microphone, instead of a
              wait in the middle of a thought.
            </p>
            {already ? (
              <p className="blurb">Both are already here. Nothing to do.</p>
            ) : busy ? (
              <div className="first-run-progress">
                <p className="blurb">
                  <span className="spinner" aria-hidden="true" /> Downloading {fetching?.what ?? "…"}
                  {pct !== null && ` · ${Math.round(pct)}%`}
                </p>
                <p className="blurb muted">
                  You can carry on using the app — this keeps going behind it.
                </p>
              </div>
            ) : (
              <div className="first-run-choices">
                <button className="first-run-choice" onClick={() => void fetchBoth()}>
                  <strong>Download them now</strong>
                  <span>About {speechMb + voiceMb}MB in all, once.</span>
                </button>
                <button className="first-run-choice" onClick={done}>
                  <strong>Not now</strong>
                  <span>Typing works without any of this. Settings has it when you want it.</span>
                </button>
              </div>
            )}
            {failed && <p className="error">{failed}</p>}
            <button className="btn first-run-skip" onClick={done}>
              {busy ? "Leave it running and get started" : "Done"}
            </button>
          </>
        )}
      </div>
    </Sheet>
  );
}

/** Whether this is the first start — asked once, and only with no model set. */
export function firstRunPending(): boolean {
  try {
    return localStorage.getItem(KEY) !== "1";
  } catch {
    return false;
  }
}
