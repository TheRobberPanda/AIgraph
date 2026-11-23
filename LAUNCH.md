# Launch Plan — YouTube + Open Source

The order matters. Relicence and Patreon must be live *before* the video, so
every viewer who clicks through finds a real page and no dead promise.

## Before recording

- [ ] Licence is MIT (done), README says so, GitHub shows "MIT" on the repo.
- [ ] Patreon page is live with at least one tier and the video's link works.
- [ ] `.github/FUNDING.yml` has the real `patreon:` username (the line is
      commented out until then), and the README's top links carry a
      "Support on Patreon" link again.
- [ ] Repo description, topics (`local-first`, `note-taking`, `llm`,
      `knowledge-management`, `tauri`), and social preview image set.
- [ ] A tagged release exists and the download link at the top of the README
      works from a clean machine.
- [ ] Record on a machine where the local model is already downloaded — do not
      put a 4 GB download in the video.

## The one video that matters

Two cuts. Post the short first as a hook; the long one is the actual launch.

### Short (45–60s, vertical and horizontal)

No intro. Screen recording, the map front and centre.

| Time | Shot | Voiceover |
|---|---|---|
| 0:00 | Map already full, slowly panning | "This is a month of thinking out loud, turned into a map." |
| 0:06 | Click a node, its quote highlights in the transcript | "Every idea links to the exact sentence it came from." |
| 0:14 | Talk tab, press Done, ideas animate onto the map | "You talk. You press Done. It pulls out what you actually meant." |
| 0:24 | Two similar ideas merge across dates | "Say it again in a month and it merges, quotes and all." |
| 0:34 | Make tab → export PDF | "Then ask it to write the book." |
| 0:44 | Title card + download/open-source line | "Free, open source, runs on your machine. Link below." |

### Long (5–8 min)

1. **The problem (30s).** You think in voice, take notes in text, and lose the
   connection between what you said and what you wrote. No demo yet.
2. **The loop (2 min).** Live: talk → Done → watch ideas appear → click a node →
   quote highlights. Do not cut the wait; the wait is honest.
3. **The trust bit (1 min).** Show a dropped idea ("this one's quote wasn't in
   there, so it's gone"), then the local model picker, then turn off wi-fi and
   keep working. This is the segment HN and r/LocalLLaMA will quote.
4. **The map (1 min).** Zoom out, switch layout, click a bridge between two
   conversations. This is the thumbnail shot.
5. **Make (1 min).** Select conversations, ask for an essay, export to PDF.
6. **The ask (30s).** Free and MIT, no account, no telemetry. "If you want this
   to keep getting better, Patreon's in the description." Say it once, plainly,
   then stop.
7. **Close (15s).** Download link on screen, hold.

## Title and thumbnail

- Title: **I built an app that turns talking out loud into a map of ideas**
  (alternate: "Talk for an hour. Get a map of what you actually think.")
- Thumbnail: the map, zoomed, one highlighted node with its quote visible.
  Face optional; the map is the hook. Text: "talk → map".

## Description

```
AIgraph turns thinking out loud into a map. You talk, press Done, and a model
that runs on your own machine pulls out the ideas you actually stated — each
one linked to the exact sentence. Then you can have it write the book.

Free, open source (MIT), Linux + Windows.
Download: <release link>
Source:   <repo link>
Support:  <patreon link>

No account. No telemetry. Nothing leaves your machine unless you point it at a
cloud model yourself.

00:00 the problem
00:30 talk, then Done
02:30 why you can trust the map
03:30 the map
04:30 Make
05:30 why it's open source
```

## Patreon tiers (recognition, not software)

- **€3 — Supporter.** Name in the README's backers list.
- **€8 — Early build.** Test builds a day before release, same code.
- **€20 — Name a shape.** Suggest a map layout or a subject colour, in the
  queue with everything else.

Do not promise features, timelines, or support SLAs. Promise time, and spend it.

## Launch-day checklist

1. Push the licence, README, and funding commit.
2. Create the release tag so the download link is live.
3. Publish the short. Pin the long in the comments.
4. Post Show HN (`Show HN: AIgraph – talk out loud, get a map, local-first`) at
   roughly 8am US Eastern on a weekday.
5. Post the map clip + one paragraph to r/LocalLLaMA and r/PKMS. Follow each
   subreddit's self-promo rules; lead with the local-model detail, not the app.
6. Answer every comment for the first six hours. That is the whole launch.

## After launch

- Ship a patch within the first week that fixes the top bug report and say so in
  the release notes. It is the strongest signal that the project is alive.
- Keep `TODO.md` current; a public roadmap is what converts a viewer into a
  patron.
