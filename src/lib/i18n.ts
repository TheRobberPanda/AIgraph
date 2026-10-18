/**
 * The app's own words, in the languages people actually use it in.
 *
 * This is separate from the language setting that steers the model — that one
 * decides what the model writes into your notes and ideas; this one decides
 * what the app's own buttons and labels say. They share one dropdown in
 * Settings because most people want both to agree, but a Polish speaker
 * reading a Spanish idea is a real and reasonable choice, so the two stay
 * independently readable in code even though the UI sets them together.
 *
 * English is the source text and the fallback: a key with no Polish or
 * Spanish entry yet still reads correctly in English rather than showing a
 * key name or a blank space. Add entries as they come up rather than trying
 * to translate every string in the app in one pass — a stale translation
 * sitting unnoticed next to a live one is worse than an English string in a
 * Polish screen, which is at least legible.
 */

import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getSettings, type Language } from "./settings";

type Key = keyof typeof en;

const en = {
  tab_chat: "Think",
  tab_ask: "Ask",
  tab_map: "Map",
  tab_ideas: "Ideas",
  tab_make: "Make",
  tab_book: "Book",
  tab_learn: "Learn",
  tab_definitions: "Definitions",
  tab_settings: "Settings",
  learn_toggle: "Learning mode",
  learn_hint: "Hand the app a finished document and read the ideas back out.",
  chat_placeholder_ready: "Start anywhere",
  chat_placeholder_connecting: "Connecting…",
  chat_placeholder_offline: "No model yet — write anyway, it sends once one is picked",
  chat_send_tip: "Send (Enter)",
  call_button_off: "Call mode — like a call with your ideas: short answers, read aloud",
  call_button_on: "Call mode on — like a call with your ideas: short answers, read aloud",
  voice_button_on: "Replies are read aloud — click to stop",
  voice_button_off: "Read replies aloud",
  queue_loading: "Loading…",
  queue_empty: "Nothing waiting.",
  queue_count: "{n} waiting to be read",
  back: "← Back",
  delete: "Delete",
  close: "Close",
  no_ideas_title: "Conversations with no ideas ({n})",
  no_ideas_note: "Nothing was found in these. Read one back if that looks wrong, or put it away.",
  no_ideas_empty: "All dealt with.",
  no_ideas_archive: "Archive",
  no_ideas_archive_tip: "Set this one aside",
  no_ideas_delete_tip: "Move this one to the trash",
  no_ideas_archive_all: "Archive all {n}",
  no_ideas_delete_all: "Delete all {n}",
  no_ideas_confirm_archive: "Set {n} conversations with no ideas aside?",
  no_ideas_confirm_delete: "Move {n} conversations with no ideas to the trash?",
  cancel: "Cancel",

  // The conversation rail.
  rail_loading: "Loading…",
  rail_empty: "Nothing here yet.",
  rail_unread: "Not read yet ({n})",
  rail_conversations: "Conversations ({n})",
  rail_recent: "Recently opened ({n})",
  rail_recent_tip: "Opened {when}",
  rail_assistant: "Assistant ({n})",
  rail_repeats: "Likely repeated ({n})",
  rail_repeats_tip: "Conversations that likely say again what an earlier one said. Ghost copies — each stays in its own place below as well.",
  rail_no_ideas: "no ideas ({n})",
  rail_no_ideas_tip: "See the conversations here with no ideas",
  rail_archived: "archived",
  rail_current: "current",
  rail_archived_tip: "{n} archived",
  rail_current_tip: "Back to the current ones",
  rail_continue_tip: "Pick this conversation back up in the chat",
  rail_open_tip: "Open this conversation on its own",
  rail_repeat_tip: "You likely repeated this conversation somewhere — click to go there",
  rail_turns: "{n} turns",
  rail_ideas: "{n} ideas",
  rail_idea: "1 idea",
  rail_unread_mark: "not read yet",
  rail_continued_mark: "+{n} new turns to read",
  rail_continued_tip: "Continued after it was read. The next read adds the new part and keeps what was found. Read it again after that to go over the whole conversation.",
  rail_untitled: "Conversation {n}",
  rail_find: "Filter",
  rail_find_tip: "Filter the conversations here by name",
  rail_find_placeholder: "Filter by name…",
  rail_find_none: "Nothing here matches.",
  rail_find_count: "{n} of {all}",

  // The chat, around the box.
  chat_stop: "Stop",
  chat_stop_tip: "Stop and keep what has arrived",
  chat_send: "Send",
  chat_folder_tip: "Where this conversation is filed",
  chat_folder_label: "This conversation goes in",
  chat_folder_change: "Change",
  chat_foreign_title: "This conversation refers to ideas filed elsewhere.",
  chat_foreign_note: "It is about to go in {folder}. Choose the folder it belongs with instead:",
  chat_foreign_count: "{n} ideas",
  chat_foreign_one: "1 idea",
  chat_foreign_here: "File in {folder} anyway",
  chat_suggestion_tip: "Press Tab to take this",

  // The digest window.
  queue_reading_now: "Reading now",
  queue_stop: "Stop reading",
  queue_stopping: "Stopping…",
  queue_idle: "Not reading anything.",
} as const;

const pl: Partial<Record<Key, string>> = {
  tab_chat: "Myśl",
  tab_ask: "Pytaj",
  tab_map: "Mapa",
  tab_ideas: "Pomysły",
  tab_make: "Twórz",
  tab_book: "Książka",
  tab_learn: "Ucz się",
  tab_definitions: "Definicje",
  tab_settings: "Ustawienia",
  learn_toggle: "Tryb nauki",
  learn_hint: "Podaj gotowy dokument, a aplikacja odczyta z niego idee.",
  chat_placeholder_ready: "Zacznij od czegokolwiek",
  chat_placeholder_connecting: "Łączenie…",
  chat_placeholder_offline: "Nie ma jeszcze modelu — pisz, wiadomość wyśle się po wybraniu modelu",
  chat_send_tip: "Wyślij (Enter)",
  call_button_off: "Tryb rozmowy — jak rozmowa z twoimi pomysłami: krótkie odpowiedzi, czytane na głos",
  call_button_on: "Tryb rozmowy włączony — jak rozmowa z twoimi pomysłami: krótkie odpowiedzi, czytane na głos",
  voice_button_on: "Odpowiedzi są czytane na głos — kliknij, aby zatrzymać",
  voice_button_off: "Czytaj odpowiedzi na głos",
  queue_loading: "Wczytywanie…",
  queue_empty: "Nic nie czeka.",
  queue_count: "{n} czeka na przeczytanie",
  back: "← Wstecz",
  delete: "Usuń",
  close: "Zamknij",
  no_ideas_title: "Rozmowy bez pomysłów ({n})",
  no_ideas_note: "Nic w nich nie znaleziono. Przeczytaj ponownie, jeśli to wygląda źle, albo schowaj.",
  no_ideas_empty: "Wszystko załatwione.",
  no_ideas_archive: "Archiwizuj",
  no_ideas_archive_tip: "Odłóż tę rozmowę na bok",
  no_ideas_delete_tip: "Przenieś tę rozmowę do kosza",
  no_ideas_archive_all: "Zarchiwizuj wszystkie ({n})",
  no_ideas_delete_all: "Usuń wszystkie ({n})",
  no_ideas_confirm_archive: "Odłożyć na bok {n} rozmów bez pomysłów?",
  no_ideas_confirm_delete: "Przenieść {n} rozmów bez pomysłów do kosza?",
  cancel: "Anuluj",

  rail_loading: "Wczytywanie…",
  rail_empty: "Jeszcze nic tu nie ma.",
  rail_unread: "Nieprzeczytane ({n})",
  rail_conversations: "Rozmowy ({n})",
  rail_recent: "Ostatnio otwarte ({n})",
  rail_recent_tip: "Otwarte {when}",
  rail_assistant: "Asystent ({n})",
  rail_repeats: "Prawdopodobne powtórzenia ({n})",
  rail_repeats_tip: "Rozmowy, które pewnie powtarzają to, co powiedziano wcześniej. Duplikaty-cienie — każda zostaje też na swoim miejscu poniżej.",
  rail_no_ideas: "bez pomysłów ({n})",
  rail_no_ideas_tip: "Zobacz rozmowy, z których nie wyszedł żaden pomysł",
  rail_archived: "zarchiwizowane",
  rail_current: "bieżące",
  rail_archived_tip: "{n} w archiwum",
  rail_current_tip: "Wróć do bieżących",
  rail_continue_tip: "Wróć do tej rozmowy w czacie",
  rail_open_tip: "Otwórz tę rozmowę osobno",
  rail_repeat_tip: "Ta rozmowa chyba już gdzieś była — kliknij, aby tam przejść",
  rail_turns: "{n} tur",
  rail_ideas: "{n} pomysłów",
  rail_idea: "1 pomysł",
  rail_unread_mark: "jeszcze nieprzeczytane",
  rail_continued_mark: "+{n} nowych wypowiedzi do przeczytania",
  rail_continued_tip: "Kontynuowana po przeczytaniu. Następne czytanie doda nową część i zachowa to, co znaleziono. Przeczytaj ponownie potem, by przejść całą rozmowę.",
  rail_untitled: "Rozmowa {n}",
  rail_find: "Filtruj",
  rail_find_tip: "Filtruj tutejsze rozmowy po nazwie",
  rail_find_placeholder: "Filtruj po nazwie…",
  rail_find_none: "Nic tu nie pasuje.",
  rail_find_count: "{n} z {all}",

  chat_stop: "Zatrzymaj",
  chat_stop_tip: "Zatrzymaj i zachowaj to, co przyszło",
  chat_send: "Wyślij",
  chat_folder_tip: "Gdzie trafia ta rozmowa",
  chat_folder_label: "Ta rozmowa trafi do",
  chat_folder_change: "Zmień",
  chat_suggestion_tip: "Naciśnij Tab, aby przyjąć",

  queue_reading_now: "Czytane teraz",
  queue_stop: "Przerwij czytanie",
  queue_stopping: "Przerywanie…",
  queue_idle: "Nic nie jest czytane.",
};

const es: Partial<Record<Key, string>> = {
  tab_chat: "Pensar",
  tab_ask: "Preguntar",
  tab_map: "Mapa",
  tab_ideas: "Ideas",
  tab_make: "Crear",
  tab_book: "Libro",
  tab_learn: "Aprender",
  tab_definitions: "Definiciones",
  tab_settings: "Ajustes",
  learn_toggle: "Modo aprender",
  learn_hint: "Entrega un documento terminado y la aplicación leerá las ideas.",
  chat_placeholder_ready: "Empieza por donde quieras",
  chat_placeholder_connecting: "Conectando…",
  chat_placeholder_offline: "Aún no hay modelo — escribe igual, se enviará al elegir uno",
  chat_send_tip: "Enviar (Intro)",
  call_button_off: "Modo llamada — como una llamada con tus ideas: respuestas breves, leídas en voz alta",
  call_button_on: "Modo llamada activado — como una llamada con tus ideas: respuestas breves, leídas en voz alta",
  voice_button_on: "Las respuestas se leen en voz alta — haz clic para detener",
  voice_button_off: "Leer las respuestas en voz alta",
  queue_loading: "Cargando…",
  queue_empty: "Nada pendiente.",
  queue_count: "{n} pendientes de leer",
  back: "← Atrás",
  delete: "Eliminar",
  close: "Cerrar",
  no_ideas_title: "Conversaciones sin ideas ({n})",
  no_ideas_note: "No se encontró nada en ellas. Vuelve a leer alguna si eso parece un error, o guárdala.",
  no_ideas_empty: "Todo resuelto.",
  no_ideas_archive: "Archivar",
  no_ideas_archive_tip: "Apartar esta conversación",
  no_ideas_delete_tip: "Mover esta conversación a la papelera",
  no_ideas_archive_all: "Archivar las {n}",
  no_ideas_delete_all: "Eliminar las {n}",
  no_ideas_confirm_archive: "¿Apartar {n} conversaciones sin ideas?",
  no_ideas_confirm_delete: "¿Mover {n} conversaciones sin ideas a la papelera?",
  cancel: "Cancelar",

  rail_loading: "Cargando…",
  rail_empty: "Aquí todavía no hay nada.",
  rail_unread: "Sin leer ({n})",
  rail_conversations: "Conversaciones ({n})",
  rail_recent: "Abiertas recientemente ({n})",
  rail_recent_tip: "Abierta {when}",
  rail_assistant: "Asistente ({n})",
  rail_repeats: "Probablemente repetidas ({n})",
  rail_repeats_tip: "Conversaciones que probablemente repiten lo dicho antes. Copias fantasma — cada una sigue también en su propio lugar abajo.",
  rail_no_ideas: "sin ideas ({n})",
  rail_no_ideas_tip: "Ver las conversaciones de aquí que no dieron ninguna idea",
  rail_archived: "archivadas",
  rail_current: "actuales",
  rail_archived_tip: "{n} archivadas",
  rail_current_tip: "Volver a las actuales",
  rail_continue_tip: "Retomar esta conversación en el chat",
  rail_open_tip: "Abrir esta conversación por separado",
  rail_repeat_tip: "Esta conversación probablemente ya está en otro sitio — haz clic para ir allí",
  rail_turns: "{n} turnos",
  rail_ideas: "{n} ideas",
  rail_idea: "1 idea",
  rail_unread_mark: "sin leer todavía",
  rail_continued_mark: "+{n} turnos nuevos por leer",
  rail_continued_tip: "Continuada después de leerla. La próxima lectura añade la parte nueva y conserva lo encontrado. Léela de nuevo después para repasar toda la conversación.",
  rail_untitled: "Conversación {n}",
  rail_find: "Filtrar",
  rail_find_tip: "Filtrar por nombre las conversaciones de aquí",
  rail_find_placeholder: "Filtrar por nombre…",
  rail_find_none: "Aquí no coincide nada.",
  rail_find_count: "{n} de {all}",

  chat_stop: "Parar",
  chat_stop_tip: "Parar y quedarse con lo que ha llegado",
  chat_send: "Enviar",
  chat_folder_tip: "Dónde se guarda esta conversación",
  chat_folder_label: "Esta conversación va en",
  chat_folder_change: "Cambiar",
  chat_suggestion_tip: "Pulsa Tab para aceptarlo",

  queue_reading_now: "Leyendo ahora",
  queue_stop: "Parar la lectura",
  queue_stopping: "Parando…",
  queue_idle: "No se está leyendo nada.",
};

const TABLES: Record<Exclude<Language, "auto">, Partial<Record<Key, string>>> = {
  english: en,
  polish: pl,
  spanish: es,
};

let current: Language = "auto";
const listeners = new Set<(lang: Language) => void>();

function setCurrent(lang: Language) {
  current = lang;
  for (const cb of listeners) cb(lang);
}

// Loaded once, at module scope, so every screen agrees on the language from
// the moment it mounts rather than flashing English until its own effect runs.
void getSettings()
  .then((s) => setCurrent(s.language))
  .catch(() => {});
void listen<{ language?: Language }>("settings:changed", (e) => {
  if (e.payload.language) setCurrent(e.payload.language);
});

/** The app's own text, in the language currently chosen. */
export function t(key: Key, vars?: Record<string, string | number>): string {
  const table = current === "auto" ? undefined : TABLES[current];
  let out = table?.[key] ?? en[key];
  if (vars) {
    for (const [k, v] of Object.entries(vars)) out = out.replace(`{${k}}`, String(v));
  }
  return out;
}

/** Re-render whenever the app language changes. Call once per component. */
export function useLang(): Language {
  const [lang, setLang] = useState(current);
  useEffect(() => {
    setLang(current);
    listeners.add(setLang);
    return () => {
      listeners.delete(setLang);
    };
  }, []);
  return lang;
}
