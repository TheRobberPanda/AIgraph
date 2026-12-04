//! Hand-drawn line icons, generated from the original set: a 24-unit box,
//! stroked in the current text colour so every icon follows the same hover
//! and active colour rules as its label with no extra CSS.
//!
//! Size or class an icon from outside with `attr:`: `<IconClose attr:width="14" />`.

use leptos::prelude::*;

/// A circling arrow — something is loading. Spun by CSS.
#[component]
pub fn IconLoading() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20 12a8 8 0 1 1-2.34-5.66" />
            <path d="M20 4v4h-4" />
        </svg>
    }
}

/// A speech bubble — the Think tab.
#[component]
pub fn IconThink() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 5h16v11H8l-4 4V5z" />
        </svg>
    }
}

/// A question mark in a bubble — Ask.
#[component]
pub fn IconAsk() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 5h16v11H8l-4 4V5z" />
            <path d="M10 8.6a2 2 0 1 1 2.6 1.9c-.4.2-.6.5-.6.9v.4M12 13.6v.1" />
        </svg>
    }
}

/// A pulse line — the debug log of what the model sends back.
#[component]
pub fn IconPulse() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 12h4l2.5-6 4 12 2.5-6h5" />
        </svg>
    }
}

/// Three linked nodes — the Map.
#[component]
pub fn IconMap() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="6" cy="7" r="2.2" />
            <circle cx="18" cy="7" r="2.2" />
            <circle cx="12" cy="18" r="2.2" />
            <path d="M8 8l6.5 8.5M16 8l-6.5 8.5" />
        </svg>
    }
}

/// A single lit bulb — Ideas.
#[component]
pub fn IconIdeas() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 18h6M10 21h4" />
            <path d="M12 3a6 6 0 0 0-3.5 10.9c.4.3.5.6.5 1.1v.5h6v-.5c0-.5.1-.8.5-1.1A6 6 0 0 0 12 3z" />
        </svg>
    }
}

/// An open book with a marked line — Definitions.
#[component]
pub fn IconDefinitions() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 5.5A1.5 1.5 0 0 1 5.5 4H11v16H5.5A1.5 1.5 0 0 1 4 18.5z" />
            <path d="M20 5.5A1.5 1.5 0 0 0 18.5 4H13v16h5.5a1.5 1.5 0 0 0 1.5-1.5z" />
            <path d="M6.5 8h2.5M6.5 11h2.5M15.5 8h2" />
        </svg>
    }
}

/// A stack of turns — Conversations.
#[component]
pub fn IconChats() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 5h13v7H9l-4 3.5V5z" />
            <path d="M9 15h11v6l-3-2H9z" opacity="0.55" />
        </svg>
    }
}

/// Lines with bullets down the left — a list of conversations.
#[component]
pub fn IconList() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 6h12M8 12h12M8 18h12" />
            <path d="M4 6v.01M4 12v.01M4 18v.01" />
        </svg>
    }
}

/// A small chip — Models.
#[component]
pub fn IconModels() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="6" y="6" width="12" height="12" rx="1.5" />
            <path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3" />
        </svg>
    }
}

/// A brain — the model picker.
#[component]
pub fn IconBrain() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 5a2.5 2.5 0 0 0-2.5 2.5v9A2.5 2.5 0 0 0 12 19a2.5 2.5 0 0 0 2.5-2.5v-9A2.5 2.5 0 0 0 12 5z" />
            <path d="M9.5 7.5H9a3 3 0 0 0-3 3c0 1.1.6 2.1 1.5 2.6M7.5 13.1A3 3 0 0 0 9 18.5h.5" />
            <path d="M14.5 7.5h.5a3 3 0 0 1 3 3c0 1.1-.6 2.1-1.5 2.6M16.5 13.1A3 3 0 0 1 15 18.5h-.5" />
            <path d="M12 5v14" />
        </svg>
    }
}

/// A screen on a stand — runs on this computer.
#[component]
pub fn IconComputer() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3" y="4" width="18" height="12" rx="1.5" />
            <path d="M9 20h6M12 16v4" />
        </svg>
    }
}

/// A cloud — runs on someone else's servers.
#[component]
pub fn IconCloud() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M7 18h10.5a4 4 0 0 0 .6-7.95A6 6 0 0 0 6.4 9.2 4.5 4.5 0 0 0 7 18Z" />
        </svg>
    }
}

/// A plug — agents connected over MCP.
#[component]
pub fn IconPlug() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0V8ZM12 17v4" />
        </svg>
    }
}

/// A cog — Settings.
#[component]
pub fn IconSettings() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="3.1" />
            <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
    }
}

/// A paper plane — send.
#[component]
pub fn IconSend() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 3L11 13M21 3l-7 18-4-8-8-4z" />
        </svg>
    }
}

/// A trash can — deleting one message.
#[component]
pub fn IconTrash() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13" />
        </svg>
    }
}

/// The enter/return key — sending the line.
#[component]
pub fn IconReturn() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 13l-4-4 4-4" />
            <path d="M5 9h11a3 3 0 0 1 3 3v7" />
        </svg>
    }
}

/// A counter-clockwise arrow — rewinding the conversation to before a turn.
#[component]
pub fn IconRewind() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 9a8 8 0 1 1 1.5 8.5" />
            <path d="M4 4v5h5" />
        </svg>
    }
}

/// The window's own chrome, since the OS titlebar is gone.
#[component]
pub fn IconMinimize() -> impl IntoView {
    view! {
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 12h16" />
        </svg>
    }
}

#[component]
pub fn IconMaximize() -> impl IntoView {
    view! {
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="5" y="5" width="14" height="14" rx="1" />
        </svg>
    }
}

#[component]
pub fn IconClose() -> impl IntoView {
    view! {
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 5l14 14M19 5L5 19" />
        </svg>
    }
}

/// A plus — adding a conversation from outside the app.
#[component]
pub fn IconPlus() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 5v14M5 12h14" />
        </svg>
    }
}

/// Two arrows meeting head-on — a contradiction between two claims.
#[component]
pub fn IconClash() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 8h12m0 0-3-3m3 3-3 3" />
            <path d="M20 16H8m0 0 3-3m-3 3 3 3" />
        </svg>
    }
}

/// A box with a lid — the archive.
#[component]
pub fn IconArchive() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 7h18v3H3zM5 10v9h14v-9M10 14h4" />
        </svg>
    }
}

/// A balance scale — pairs the engine could not weigh on its own.
#[component]
pub fn IconReview() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 4v15M7 19h10M5 8h14" />
            <path d="M2 8l3 6 3-6z" />
            <path d="M16 8l3 6 3-6z" />
        </svg>
    }
}

/// A handset — call mode, where replies are short and spoken.
#[component]
pub fn IconCall() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M7 3H4a1 1 0 0 0-1 1c0 9.4 7.6 17 17 17a1 1 0 0 0 1-1v-3l-4-2-2 2a15 15 0 0 1-6-6l2-2z" />
        </svg>
    }
}

/// A speaker — replies read out loud.
#[component]
pub fn IconSpeaker() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 9v6h4l5 4V5L8 9H4z" />
            <path d="M17 9a4 4 0 0 1 0 6" />
        </svg>
    }
}

/// A circular arrow — ask the last question again for a new answer.
#[component]
pub fn IconRemake() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20 12a8 8 0 1 1-2.34-5.66" />
            <path d="M20 4v4h-4" />
        </svg>
    }
}

/// A clock — how long a session may sit quiet before it is filed.
#[component]
pub fn IconClock() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="8.5" />
            <path d="M12 7v5l3.5 2" />
        </svg>
    }
}

/// A chevron — expands what's collapsed. Flip with a `.flip` class for the
/// opposite direction rather than a second icon nobody would tell apart.
#[component]
pub fn IconChevron() -> impl IntoView {
    view! {
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 8.5 10 13.5 15 8.5" />
        </svg>
    }
}

/// An arrow pointing up — opening a conversation to read it on its own, lifted
/// out of the rail. Up rather than right because nothing moves forward here:
/// the conversation is being raised to look at, not continued.
#[component]
pub fn IconArrowUp() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 19V4" />
            <path d="M6 10l6-6 6 6" />
        </svg>
    }
}

/// An open book — a folder's ideas typeset and saved as one.
#[component]
pub fn IconBook() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 7.5v12" />
            <path d="M12 7.5C10.5 6 8.5 5.5 4 5.5v12c4.5 0 6.5.5 8 2" />
            <path d="M12 7.5c1.5-1.5 3.5-2 8-2v12c-4.5 0-6.5.5-8 2" />
        </svg>
    }
}

#[component]
pub fn IconDownload() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor"
            stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 2v8" />
            <path d="M4.5 7.5 8 11l3.5-3.5" />
            <path d="M2.5 13.5h11" />
        </svg>
    }
}

#[component]
pub fn IconStop() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor">
            <rect x="4" y="4" width="8" height="8" rx="1.5" />
        </svg>
    }
}

#[component]
pub fn IconPlay() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor">
            <path d="M5 3.6v8.8a.6.6 0 0 0 .92.5l6.5-4.4a.6.6 0 0 0 0-1L5.92 3.1A.6.6 0 0 0 5 3.6Z" />
        </svg>
    }
}

/// Two bars — hold a download where it is. Added by hand, after the set was
/// generated.
#[component]
pub fn IconPause() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor">
            <rect x="4" y="3.5" width="2.8" height="9" rx="0.8" />
            <rect x="9.2" y="3.5" width="2.8" height="9" rx="0.8" />
        </svg>
    }
}

/// A down arrow over two bars of different lengths — the list of downloads, as
/// distinct from `IconDownload`, which is import. Added by hand, after the set
/// was generated.
#[component]
pub fn IconDownloads() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor"
            stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 1.8v6.4" />
            <path d="M5.2 5.8 8 8.6l2.8-2.8" />
            <path d="M2.5 11.2h11" />
            <path d="M2.5 14h6.5" />
        </svg>
    }
}

/// A magnifier with a plus in it — zoom in.
#[component]
pub fn IconZoomIn() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="10.5" cy="10.5" r="6.5" />
            <path d="M15.5 15.5 21 21M10.5 7.5v6M7.5 10.5h6" />
        </svg>
    }
}

/// The same magnifier with a minus — zoom out.
#[component]
pub fn IconZoomOut() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="10.5" cy="10.5" r="6.5" />
            <path d="M15.5 15.5 21 21M7.5 10.5h6" />
        </svg>
    }
}

/// Four corners closing on what is inside them — frame the whole map.
///
/// Not a magnifier: this is not another step of zoom, it is the one control
/// that throws away wherever you wandered to and puts everything back on
/// screen at once.
#[component]
pub fn IconFit() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 8V4a1 1 0 0 1 1-1h4M16 3h4a1 1 0 0 1 1 1v4M21 16v4a1 1 0 0 1-1 1h-4M8 21H4a1 1 0 0 1-1-1v-4" />
            <rect x="8.5" y="8.5" width="7" height="7" rx="1" />
        </svg>
    }
}

/// A small microphone.
#[component]
pub fn IconMic() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="9" y="3" width="6" height="11" rx="3" />
            <path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3" />
        </svg>
    }
}

/// A pencil — reword one of the two claims.
#[component]
pub fn IconPencil() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 20h4l11-11-4-4L4 16v4z" />
            <path d="M13 7l4 4" />
        </svg>
    }
}

/// A check mark — a test that passed, or a settled choice.
#[component]
pub fn IconCheck() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 12.5 9.5 18 20 6.5" />
        </svg>
    }
}

/// A branching line — the forks of a conversation.
#[component]
pub fn IconBranch() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="6" cy="5" r="2" />
            <circle cx="6" cy="19" r="2" />
            <circle cx="18" cy="8" r="2" />
            <path d="M6 7v10M18 10c0 4-6 3-11.2 7.4" />
        </svg>
    }
}

/// Three sliders — more settings.
#[component]
pub fn IconSliders() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1" />
            <circle cx="15" cy="6" r="2" />
            <circle cx="9" cy="12" r="2" />
            <circle cx="17" cy="18" r="2" />
        </svg>
    }
}

/// A lit bulb — thinking before answering.
#[component]
pub fn IconReasoning() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 18h6M10 21h4" />
            <path d="M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2.1h5c0-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z" />
        </svg>
    }
}

/// A triangle with a mark in it — something to know about.
#[component]
pub fn IconWarning() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 3.5 2.5 20h19L12 3.5z" />
            <path d="M12 10v4.5M12 17.2v.1" />
        </svg>
    }
}

/// An arrow leaving a tray — exporting everything.
#[component]
pub fn IconUpload() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor"
            stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 11V3" />
            <path d="M4.5 6.5 8 3l3.5 3.5" />
            <path d="M2.5 13.5h11" />
        </svg>
    }
}

/// A dollar sign — what the credit has gone on.
#[component]
pub fn IconDollar() -> impl IntoView {
    view! {
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor"
            stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 1.5v13" />
            <path d="M11 4.5c-.5-1-1.6-1.5-3-1.5-1.7 0-3 .8-3 2.2 0 3 6 1.6 6 4.6 0 1.4-1.3 2.2-3 2.2-1.5 0-2.6-.6-3.1-1.6" />
        </svg>
    }
}

/// A magnifying glass — narrowing a long list down to what you are after.
#[component]
pub fn IconSearch() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="11" cy="11" r="6" />
            <path d="M15.5 15.5L20 20" />
        </svg>
    }
}

/// A folder — filing something somewhere else.
#[component]
pub fn IconFolder() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z" />
        </svg>
    }
}

/// Two sheets — copying.
#[component]
pub fn IconCopy() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="8" y="8" width="12" height="12" rx="2" />
            <path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3" />
        </svg>
    }
}

/// Scissors — cutting.
#[component]
pub fn IconCut() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="6" cy="6" r="3" />
            <circle cx="6" cy="18" r="3" />
            <path d="M20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12" />
        </svg>
    }
}

/// A clipboard — pasting.
#[component]
pub fn IconPaste() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" />
            <rect x="8" y="2" width="8" height="4" rx="1" />
        </svg>
    }
}

/// A label — a conversation's tag.
#[component]
pub fn IconTag() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9z" />
            <circle cx="8" cy="8" r="1.4" />
        </svg>
    }
}

/// A server: two units of a rack, a light on each.
#[component]
pub fn IconServer() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <rect x="4" y="4" width="16" height="7" rx="1.5" />
            <rect x="4" y="13" width="16" height="7" rx="1.5" />
            <path d="M7.5 7.5h.01M7.5 16.5h.01" />
        </svg>
    }
}

/// A drawing pin: keep this one at the top.
#[component]
pub fn IconPin() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 4h6l-1 6 3 3H7l3-3z" />
            <path d="M12 13v7" />
        </svg>
    }
}

/// A conversation's group: a cluster — one shape, three dots, many of a kind.
#[component]
pub fn IconGroup() -> impl IntoView {
    view! {
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="7.5" cy="8" r="2.8" />
            <circle cx="16.5" cy="8" r="2.8" />
            <circle cx="12" cy="16" r="2.8" />
        </svg>
    }
}

/// Arrows pointing outward — expand on something.
#[component]
pub fn IconExpand() -> impl IntoView {
    view! {
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7" />
        </svg>
    }
}

/// Three arrows chasing round a circle — something said again.
#[component]
pub fn IconRepeat() -> impl IntoView {
    view! {
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 4a8 8 0 0 1 6.93 4" />
            <path d="M19.9 5.3l-1 2.7-2.8-.5" />
            <path d="M18.93 16A8 8 0 0 1 12 20" />
            <path d="M13.9 22.2 12 20l1.8-2.2" />
            <path d="M5.07 16A8 8 0 0 1 5.07 8" />
            <path d="M3 9.5l2.07-1.5L6.9 9.7" />
        </svg>
    }
}
