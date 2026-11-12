//! How things are worded, shared by every surface. Mirrors `src/lib/format.ts`
//! for as long as both exist.

use wasm_bindgen::JsValue;

/// A date drawn by the browser's own formatter, in the person's locale, from
/// `Intl.DateTimeFormat` options given as `(key, value)` pairs.
fn localized(iso: &str, options: &[(&str, &str)]) -> String {
    let opts = js_sys::Object::new();
    for (k, v) in options {
        let _ = js_sys::Reflect::set(&opts, &JsValue::from_str(k), &JsValue::from_str(v));
    }
    let date = js_sys::Date::new(&JsValue::from_str(iso));
    let fmt = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &opts);
    fmt.format()
        .call1(&JsValue::UNDEFINED, &date)
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| "Invalid Date".to_string())
}

/// "Friday, 21 August" — a day you might actually place.
pub fn long_date(iso: &str) -> String {
    localized(iso, &[("weekday", "long"), ("day", "numeric"), ("month", "long")])
}

/// "21 August 2026" — for places where the weekday is noise.
pub fn plain_date(iso: &str) -> String {
    localized(iso, &[("day", "numeric"), ("month", "long"), ("year", "numeric")])
}

/// "21 Aug" — a day close enough that the year is noise: a tile's date stamp.
pub fn short_date(iso: &str) -> String {
    localized(iso, &[("day", "numeric"), ("month", "short")])
}

/// "14:30" — the time of day, for placing something within a day.
pub fn time_only(iso: &str) -> String {
    localized(iso, &[("hour", "2-digit"), ("minute", "2-digit")])
}

pub fn date_time(iso: &str) -> String {
    localized(
        iso,
        &[("day", "numeric"), ("month", "long"), ("hour", "2-digit"), ("minute", "2-digit")],
    )
}

/// "14:30:05" — a moment, from epoch milliseconds, as the machine writes times.
pub fn clock(ms: f64) -> String {
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"timeStyle".into(), &"medium".into());
    let fmt = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &opts);
    fmt.format()
        .call1(&JsValue::UNDEFINED, &js_sys::Date::new(&JsValue::from_f64(ms)))
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_default()
}

/// A number with the locale's digit grouping: "12,345".
pub fn grouped(n: f64) -> String {
    let fmt = js_sys::Intl::NumberFormat::new(&js_sys::Array::new(), &js_sys::Object::new());
    fmt.format()
        .call1(&JsValue::UNDEFINED, &JsValue::from_f64(n))
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| n.to_string())
}

/// Put text on the clipboard. Nothing is said if the webview refuses.
pub fn copy_text(text: &str) {
    let _ = leptos::prelude::window().navigator().clipboard().write_text(text);
}

/// Milliseconds since the epoch for an ISO time, or `None` if it is not one.
pub fn parse_ms(iso: &str) -> Option<f64> {
    let t = js_sys::Date::new(&JsValue::from_str(iso)).get_time();
    t.is_finite().then_some(t)
}

/// "just now", "12m ago", "3d ago" — how long ago something was, briefly.
pub fn when_ago(iso: &str) -> String {
    if iso.is_empty() {
        return String::new();
    }
    let Some(then) = parse_ms(iso) else { return String::new() };
    let seconds = ((js_sys::Date::now() - then) / 1000.0).round().max(0.0);
    if seconds < 60.0 {
        return "just now".into();
    }
    let minutes = (seconds / 60.0).round();
    if minutes < 60.0 {
        return format!("{minutes}m ago");
    }
    let hours = (minutes / 60.0).round();
    if hours < 24.0 {
        return format!("{hours}h ago");
    }
    let days = (hours / 24.0).round();
    if days < 7.0 {
        return format!("{days}d ago");
    }
    localized(iso, &[("day", "numeric"), ("month", "short")])
}

/// A name for a conversation nobody named: its first few words.
pub fn auto_name(text: &str, words: usize) -> String {
    let all: Vec<&str> = text.split_whitespace().collect();
    let head = all.iter().take(words).copied().collect::<Vec<_>>().join(" ");
    let head = head.trim_end_matches([',', ';', ':', '.', '!', '?', '-']);
    if all.len() > words {
        format!("{head}…")
    } else {
        head.to_string()
    }
}

/// The djb2 hash the TypeScript used to give a name a stable colour or mark:
/// over UTF-16 units, wrapping at 32 bits, then made non-negative.
pub fn name_hash(name: &str) -> usize {
    let mut h: i32 = 5381;
    for unit in name.encode_utf16() {
        h = (h << 5).wrapping_add(h).wrapping_add(unit as i32);
    }
    (h as i64).unsigned_abs() as usize
}

/// A sum of money: three places under a dollar, two above.
pub fn dollars(n: f64) -> String {
    if n < 1.0 {
        format!("${n:.3}")
    } else {
        format!("${n:.2}")
    }
}

/// A part of a whole as a rounded percentage, or a dash when there is no whole.
pub fn pct(part: f64, whole: f64) -> String {
    if whole > 0.0 {
        format!("{}%", (part / whole * 100.0).round())
    } else {
        "—".to_string()
    }
}

/// A model's name as a person would say it.
///
/// A local model is identified by a path, and a hosted one by `vendor/name` —
/// fine as an identifier, unreadable in a button. The last part is the part
/// that distinguishes one model from another; a provider that reports a proper
/// name is left alone.
pub fn model_name(id: &str) -> String {
    let last = id.rsplit(['/', '\\']).next().unwrap_or(id);
    let stem = last.len().saturating_sub(5);
    if last.is_char_boundary(stem) && last[stem..].eq_ignore_ascii_case(".gguf") {
        last[..stem].to_string()
    } else {
        last.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dollars_switches_precision_at_one() {
        assert_eq!(dollars(0.5), "$0.500");
        assert_eq!(dollars(12.345), "$12.35");
    }

    #[test]
    fn pct_needs_a_whole() {
        assert_eq!(pct(1.0, 4.0), "25%");
        assert_eq!(pct(1.0, 0.0), "—");
    }

    #[test]
    fn model_name_keeps_the_last_part() {
        assert_eq!(model_name("gpt"), "gpt");
        assert_eq!(model_name("deepseek/deepseek-v4"), "deepseek-v4");
        assert_eq!(model_name(r"C:\models\qwen.GGUF"), "qwen");
    }
}
