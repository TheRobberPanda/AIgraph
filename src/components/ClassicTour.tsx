import { useEffect, useRef } from "react";

const KEY = "aigraph-classic-tour";

type Side = "left" | "right";

/**
 * The first start in classic: each side panel shows as an empty slot, and the
 * ribbon icon for what belongs there drags itself across and opens into it.
 * Shown once, so the ribbon reads as things to drag rather than only to click.
 */
export default function ClassicTour({ sides }: { sides: Record<Side, string> }) {
  const layer = useRef<HTMLDivElement>(null);

  useEffect(() => {
    try {
      if (localStorage.getItem(KEY) === "1") return;
      localStorage.setItem(KEY, "1");
    } catch {
      return;
    }
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const root = layer.current;
    if (!root) return;
    const made: HTMLElement[] = [];
    const add = (cls: string, box: DOMRect) => {
      const el = document.createElement("div");
      el.className = cls;
      Object.assign(el.style, {
        left: `${box.left}px`,
        top: `${box.top}px`,
        width: `${box.width}px`,
        height: `${box.height}px`,
      });
      root.appendChild(el);
      made.push(el);
      return el;
    };

    // Wait a beat for the panels to be laid out.
    const start = window.setTimeout(() => {
      (["left", "right"] as Side[]).forEach((side, i) => {
        const panel = document.querySelector(`[data-side="${side}"]`)?.getBoundingClientRect();
        const btn = document.querySelector<HTMLElement>(`.ribbon [data-place="${sides[side]}"]`);
        if (!panel || !btn) return;
        const from = btn.getBoundingClientRect();
        const delay = 400 + i * 1500;

        const slot = add("tour-slot", panel);
        const hint = document.createElement("span");
        hint.className = "tour-hint";
        hint.textContent = "Drag an icon here";
        slot.appendChild(hint);
        slot.animate([{ opacity: 1 }, { opacity: 1 }, { opacity: 0 }], {
          duration: delay + 1500,
          fill: "forwards",
        });

        const ghost = add("tour-ghost", from);
        ghost.innerHTML = btn.innerHTML;
        const dx = panel.left + panel.width / 2 - (from.left + from.width / 2);
        const dy = panel.top + panel.height / 2 - (from.top + from.height / 2);
        const sx = panel.width / from.width;
        const sy = panel.height / from.height;
        ghost.animate(
          [
            { transform: "translate(0,0) scale(1)", opacity: 0, offset: 0 },
            { transform: "translate(0,0) scale(1.15)", opacity: 1, offset: 0.1 },
            { transform: `translate(${dx}px,${dy}px) scale(1.15)`, opacity: 1, offset: 0.55, easing: "ease-in-out" },
            { transform: `translate(${dx}px,${dy}px) scale(${sx},${sy})`, opacity: 0.9, offset: 0.85, easing: "ease-out" },
            { transform: `translate(${dx}px,${dy}px) scale(${sx},${sy})`, opacity: 0, offset: 1 },
          ],
          { duration: 1600, delay, fill: "both" },
        );
      });
    }, 300);

    const end = window.setTimeout(() => made.forEach((el) => el.remove()), 4200);
    return () => {
      window.clearTimeout(start);
      window.clearTimeout(end);
      made.forEach((el) => el.remove());
    };
    // Once, from the sides as they were at start.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return <div ref={layer} className="tour-layer" aria-hidden="true" />;
}

