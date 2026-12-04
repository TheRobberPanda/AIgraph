// The Rust interface's entry: styles, fonts, and the WASM that draws
// everything else. All that is left of the frontend outside `ui/`.
import init, { mountApp } from "./wasm/aigraph_ui";
import "./styles.css";
// Surface styles kept apart from the main sheet: Review, and the workbench
// layout Make (the Outputs place's composer) uses.
import "./styles/review.css";
import "./styles/workbench.css";
import "./styles/make.css";
import "./styles/notes.css";
import "./styles/conv-rail.css";
// The chat's box: its mode pill and menu, the answer card, other conversations.
import "./styles/chat-modes.css";
// The idea hierarchy: main ideas, and what sparked them.
import "./styles/hierarchy.css";
// Picking up after a sudden closure.
import "./styles/resume.css";
// What the app is downloading, and a way to hold or cancel each.
import "./styles/downloads.css";

// While the window is in the background, decorative loops stop: nobody is
// looking, and the webview repaints for each frame.
const markAway = () => document.documentElement.classList.toggle("away", !document.hasFocus());
window.addEventListener("focus", markAway);
window.addEventListener("blur", markAway);
markAway();

async function start() {
  // Opened in a plain browser from the dev server there is no backend to
  // ask, so a stand-in answers. Never part of a built app.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    (await import("./dev-mock")).installDevMock();
  }
  await init();
  mountApp(document.getElementById("root")!);
}

void start().catch((e) => {
  // A failed start used to leave an empty window and nothing in the console.
  console.error("the interface did not start", e);
});
