import { useEffect, useState } from "react";
import { onNotice, type NoticeDetail } from "../lib/notice";
import { IconWarning } from "./Icons";

/**
 * The warning from `notify` or `warn`. A plain one is gone once its animation
 * ends; a sticky one stays until clicked.
 */
export default function Notice() {
  const [notice, setNotice] = useState<(NoticeDetail & { key: number }) | null>(null);

  useEffect(() => onNotice((n) => setNotice({ ...n, key: Date.now() })), []);

  if (!notice) return null;
  if (notice.sticky) {
    return (
      <button
        key={notice.key}
        className="notice-warn sticky"
        role="alert"
        data-tip="Click to close"
        onClick={() => setNotice(null)}
      >
        <IconWarning aria-hidden="true" />
        <span>{notice.text}</span>
      </button>
    );
  }
  return (
    <div
      key={notice.key}
      className="notice-warn"
      role="status"
      onAnimationEnd={() => setNotice(null)}
    >
      {notice.text}
    </div>
  );
}
