//! The category a conversation is filed under: one word saying what the
//! conversation *is* — a project, a story, a piece of politics.
//!
//! One per conversation. The category names a kind, not a subject, so it stays
//! small enough to sort the rail and colour the map by. A category is given by
//! the person: the picker offers the defaults and whatever is already in use,
//! and the app's own guesses may only ever choose from those.
//!
//! Kept on this machine rather than in the store: it is a label for finding
//! and grouping, not part of what was said. The store carries a copy so the
//! assistant and the digest can read it, but this is what the rail and the
//! map read.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::local::{store, stored, Bus};

const KEY: &str = "conversation.category";
/// The old key, from when a conversation could wear several categories.
const LEGACY_KEY: &str = "conversation.tags";

/// Offered first when picking, and the only categories the app itself may use.
/// Each names what the person is doing in the conversation, never its subject.
/// Kept in step with `DEFAULT_CATEGORIES` in the store.
pub const DEFAULT_CATEGORIES: [&str; 8] =
    ["project", "work", "study", "philosophy", "opinion", "story", "dream", "personal"];

/// Former defaults that named a subject, and where the store moved the app's
/// own guesses of them.
fn retired(category: &str) -> Option<&'static str> {
    match category {
        "health" => Some("personal"),
        "politics" => Some("opinion"),
        "game" => Some("project"),
        _ => None,
    }
}

thread_local! {
    pub static CATEGORIES_CHANGED: Bus<()> = const { Bus::new() };
    /// Asks Settings to open its categories table; the flag is whether the add
    /// row should be ready.
    pub static OPEN_CATEGORY_MANAGER: Bus<bool> = const { Bus::new() };
    /// The request Settings has not seen yet: it mounts only after the app has
    /// switched to it, so it picks this up then.
    static PENDING_OPEN: RefCell<Option<bool>> = const { RefCell::new(None) };
}

fn changed() {
    CATEGORIES_CHANGED.with(|b| b.emit(()));
}

/// A category is one word, lowercased. Anything multi-word collapses to its
/// first word, so no stored category ever spans whitespace.
pub fn single_word(category: &str) -> String {
    category.trim().to_lowercase().split_whitespace().next().unwrap_or("").to_string()
}

fn text_of(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A stored value, if it is a clean single word.
fn clean(v: &Value) -> Option<String> {
    let raw = text_of(v);
    let w = single_word(&raw);
    (!w.is_empty() && w == raw.trim().to_lowercase()).then_some(w)
}

/// The category each conversation is filed under, by id.
pub fn categories() -> BTreeMap<i64, String> {
    let parsed = stored(KEY).and_then(|s| serde_json::from_str::<Value>(&s).ok());
    if let Some(Value::Object(map)) = parsed {
        return map
            .iter()
            .filter_map(|(id, v)| Some((id.parse::<f64>().ok()? as i64, clean(v)?)))
            .collect();
    }
    legacy_categories()
}

/// The old cache from when a conversation wore several categories: keep each
/// conversation's first.
fn legacy_categories() -> BTreeMap<i64, String> {
    let parsed = stored(LEGACY_KEY).and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let Some(Value::Object(map)) = parsed else { return BTreeMap::new() };
    map.iter()
        .filter_map(|(id, v)| {
            let key = id.parse::<f64>().ok()? as i64;
            let first = match v {
                Value::Array(list) => list.iter().find_map(clean),
                one => clean(one),
            };
            Some((key, first?))
        })
        .collect()
}

/// A conversation's category, or the empty string when it wears none.
pub fn category_of(session_id: Option<i64>) -> String {
    session_id.and_then(|id| categories().remove(&id)).unwrap_or_default()
}

/// Write the whole cache and tell everyone it moved. A full store loses the
/// categories, nothing else.
fn persist(all: &BTreeMap<i64, String>) {
    let as_object: BTreeMap<String, &String> = all.iter().map(|(k, v)| (k.to_string(), v)).collect();
    if let Ok(s) = serde_json::to_string(&as_object) {
        store(KEY, &s);
    }
    changed();
}

fn clipped(category: &str) -> String {
    single_word(category).chars().take(40).collect()
}

/// Set a conversation's category, or clear it with an empty string. Returns it
/// as stored.
pub fn set_category(session_id: i64, category: &str) -> String {
    let mut all = categories();
    let w = clipped(category);
    if w.is_empty() {
        all.remove(&session_id);
    } else {
        all.insert(session_id, w.clone());
    }
    persist(&all);
    w
}

/// Wear this category, or take it off if it is already on — what a click in
/// the picker does. Returns it as stored.
pub fn toggle_category(session_id: i64, category: &str) -> String {
    let w = single_word(category);
    let next = if category_of(Some(session_id)) == w { String::new() } else { w };
    set_category(session_id, &next)
}

/// Take a category off every conversation wearing it. Returns how many had it.
pub fn forget_category_everywhere(category: &str) -> usize {
    let w = single_word(category);
    let mut all = categories();
    let before = all.len();
    all.retain(|_, c| *c != w);
    let n = before - all.len();
    if n > 0 {
        persist(&all);
    }
    n
}

/// Rename a category: every conversation wearing it wears the new word
/// instead. Returns the ids changed. A rename is the person's own request, so
/// the new word does not have to be one already in use.
pub fn rename_category_everywhere(from: &str, to: &str) -> Vec<i64> {
    let f = single_word(from);
    let t = clipped(to);
    if f.is_empty() || t.is_empty() || f == t {
        return Vec::new();
    }
    let mut all = categories();
    let mut ids = Vec::new();
    for (id, current) in all.iter_mut() {
        if *current == f {
            *current = t.clone();
            ids.push(*id);
        }
    }
    if !ids.is_empty() {
        persist(&all);
    }
    ids
}

/// Drop one conversation's category — its conversation is gone. One that
/// comes back from the bin is re-seeded by `seed_from`.
pub fn forget_category(session_id: i64) {
    let mut all = categories();
    if all.remove(&session_id).is_some() {
        persist(&all);
    }
}

/// Drop categories whose conversation no longer exists.
pub fn prune_categories(live_ids: &HashSet<i64>) {
    let mut all = categories();
    let before = all.len();
    all.retain(|id, _| live_ids.contains(id));
    if all.len() != before {
        persist(&all);
    }
}

/// Bring assigned categories — the live annotation's, the digest's — into the
/// cache, so the list the picker offers is the list the categories on
/// conversations come from. What the cache already holds stays: the person's
/// own pick does not move because a read filed something else.
pub fn seed_from<'a>(sessions: impl IntoIterator<Item = (i64, &'a str)>) {
    let mut all = categories();
    let mut moved_any = false;
    for (id, category) in sessions {
        let stored = single_word(category);
        if stored.is_empty() {
            continue;
        }
        // A retired default the store has since moved follows it; one the
        // person chose by hand the store kept, and so does this.
        let keep = match all.get(&id) {
            Some(have) => retired(have) != Some(stored.as_str()),
            None => false,
        };
        if keep {
            continue;
        }
        all.insert(id, stored);
        moved_any = true;
    }
    if moved_any {
        persist(&all);
    }
}

// What the store says beyond who wears what: the defaults the person hid and
// the categories they added, worn or not. Mirrored here so the picker can list
// without asking the store first.
const CATALOG_KEY: &str = "conversation.category.catalog";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(default)]
    pub custom: Vec<String>,
}

fn catalog() -> Catalog {
    stored(CATALOG_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Mirror the store's hidden defaults and added categories.
pub fn sync_catalog(mut next: Catalog) {
    next.hidden.sort();
    next.custom.sort();
    if catalog() == next {
        return;
    }
    if let Ok(s) = serde_json::to_string(&next) {
        store(CATALOG_KEY, &s);
    }
    changed();
}

/// Defaults the person hid: not offered anywhere.
pub fn hidden_categories() -> Vec<String> {
    catalog().hidden
}

/// Every category in use, most used first, then the defaults not hidden, then
/// the ones the person added that nothing wears yet.
pub fn known_categories() -> Vec<String> {
    let Catalog { hidden, custom } = catalog();
    let mut count: HashMap<String, usize> = HashMap::new();
    for c in categories().into_values() {
        *count.entry(c).or_default() += 1;
    }
    let mut used: Vec<(String, usize)> = count.iter().map(|(c, n)| (c.clone(), *n)).collect();
    used.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out: Vec<String> = used.into_iter().map(|(c, _)| c).collect();
    out.extend(
        DEFAULT_CATEGORIES
            .iter()
            .filter(|c| !count.contains_key(**c) && !hidden.iter().any(|h| h == *c))
            .map(|c| c.to_string()),
    );
    out.extend(
        custom
            .into_iter()
            .filter(|c| !count.contains_key(c) && !DEFAULT_CATEGORIES.contains(&c.as_str())),
    );
    out
}

/// Open the categories table in Settings — with the add row ready, for a new
/// one.
pub fn open_category_manager(adding: bool) {
    PENDING_OPEN.with(|p| *p.borrow_mut() = Some(adding));
    OPEN_CATEGORY_MANAGER.with(|b| b.emit(adding));
}

pub fn take_category_manager_request() -> Option<bool> {
    PENDING_OPEN.with(|p| p.borrow_mut().take())
}
