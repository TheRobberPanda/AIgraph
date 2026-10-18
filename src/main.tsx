import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";

// While the window is in the background, decorative loops (the helper's sway
// and blink) stop: nobody is looking, and the webview repaints for each frame.
const markAway = () => document.documentElement.classList.toggle("away", !document.hasFocus());
window.addEventListener("focus", markAway);
window.addEventListener("blur", markAway);
markAway();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

