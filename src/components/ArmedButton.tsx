import { useState, type ReactNode } from "react";
import { IconCheck, IconClose } from "./Icons";

/**
 * An icon button that takes two clicks: the first arms it — the icon turns
 * into a check on the accent colour, or an X on red with `danger` — the
 * second does it. Moving away
 * disarms it. With `once`, one click does it.
 */
export default function ArmedButton({
  tip,
  onFire,
  once = false,
  danger = false,
  children,
}: {
  tip: string;
  onFire: () => void;
  once?: boolean;
  danger?: boolean;
  children: ReactNode;
}) {
  const [armed, setArmed] = useState(false);
  return (
    <button
      className={armed ? `icon-btn armed-btn${danger ? " danger" : ""}` : "icon-btn"}
      data-tip={tip}
      onClick={(e) => {
        e.stopPropagation();
        if (!once && !armed) return setArmed(true);
        setArmed(false);
        onFire();
      }}
      onMouseLeave={() => setArmed(false)}
    >
      {armed ? danger ? <IconClose /> : <IconCheck /> : children}
    </button>
  );
}
