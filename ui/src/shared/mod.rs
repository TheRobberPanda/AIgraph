//! The frontend half of each feature: command wrappers, types the backend
//! sends, and logic with no drawing in it. Was `src/lib/`.

pub mod categories;
pub mod chat;
pub mod chat_context;
pub mod chat_mode;
pub mod compose;
pub mod document;
pub mod downloads;
pub mod escape;
pub mod folders;
pub mod forks;
pub mod graph;
pub mod helper;
pub mod hierarchy;
pub mod history;
pub mod hooks;
pub mod i18n;
mod i18n_table;
pub mod ideas;
pub mod imports;
pub mod labels;
pub mod live_read;
pub mod minimap;
pub mod note_convs;
pub mod note_questions;
pub mod notes;
pub mod notice;
pub mod polish;
pub mod word_diff;
pub mod recall;
pub mod settings;
pub mod similarity;
pub mod small;
pub mod talks;
pub mod views;
pub mod voice;
