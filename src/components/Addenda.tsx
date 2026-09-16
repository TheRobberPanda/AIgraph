import type { Addendum } from "../lib/ideas";

/**
 * What settling a contradiction added to a claim, shown after it in brackets.
 *
 * The claim is not rewritten: it is the sentence the quote was verified
 * against, and editing it to end an argument quietly makes the record of what
 * was said disagree with the record of what it meant. So the answer goes
 * beside it, underlined, with a question mark that says on hover where it came
 * from — because "(only on weekdays)" appearing after a claim is otherwise an
 * unexplained edit by nobody.
 */
export default function Addenda({ addenda }: { addenda: Addendum[] }) {
  if (addenda.length === 0) return null;
  return (
    <>
      {addenda.map((a) => (
        <span key={a.id} className="addendum">
          <span className="addendum-text">({a.text})</span>
          <span
            className="addendum-mark"
            data-tip={
              a.kind === "resolution"
                ? `From settling a contradiction: what you said makes this and ${
                    a.other_claim ? `“${a.other_claim}”` : "the other claim"
                  } both stand`
                : "From settling a contradiction: you added this rather than change what you said"
            }
            aria-label="Where this came from"
          >
            ?
          </span>
        </span>
      ))}
    </>
  );
}
