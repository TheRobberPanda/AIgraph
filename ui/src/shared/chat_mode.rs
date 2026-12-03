//! What the chat's box does with what is typed in it: talk, ask about the open
//! note, or change it.
//!
//! Only the chosen mode and its words live here; drawing the menu is
//! `components/mode_menu.rs` and acting on a send is `app/chat.rs`. The mode is
//! the window's (`Shell::mode`), kept while the person moves between
//! conversations and not remembered across restarts: every start is a chat.
//! Only Ask hands the open note to the model (`shared::chat_context`); Chat
//! gives it nothing but what is typed.

/// One of the box's three uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatMode {
    /// The conversation: what is typed is said to the model, and nothing else.
    #[default]
    Chat,
    /// The conversation too, with the open note sent along with the message.
    Ask,
    /// An instruction for the open note. It is not a turn.
    Edit,
}

/// The modes in the order the menu lists them, which is also the order of
/// their number keys.
pub const ALL: [ChatMode; 3] = [ChatMode::Chat, ChatMode::Ask, ChatMode::Edit];

impl ChatMode {
    /// The name the backend knows it by (`record_chat_mode`, `session_modes`).
    pub fn wire(self) -> &'static str {
        match self {
            ChatMode::Chat => "chat",
            ChatMode::Ask => "ask",
            ChatMode::Edit => "edit",
        }
    }

    /// The string-table key of its name.
    pub fn name_key(self) -> &'static str {
        match self {
            ChatMode::Chat => "chat_mode_chat",
            ChatMode::Ask => "chat_mode_ask",
            ChatMode::Edit => "chat_mode_edit",
        }
    }

    /// The string-table key of its one-line description.
    pub fn tip_key(self) -> &'static str {
        match self {
            ChatMode::Chat => "chat_mode_chat_tip",
            ChatMode::Ask => "chat_mode_ask_tip",
            ChatMode::Edit => "chat_mode_edit_tip",
        }
    }

    /// Where it sits in `ALL`.
    pub fn index(self) -> usize {
        ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    /// The number key that picks it while the menu is open: 1, 2, 3.
    pub fn number(self) -> usize {
        self.index() + 1
    }

    /// The mode a key picks, when it is one of the number keys.
    pub fn from_key(key: &str) -> Option<ChatMode> {
        let n: usize = key.parse().ok()?;
        ALL.get(n.checked_sub(1)?).copied()
    }

    /// The mode one row down (or up), wrapping round the ends.
    pub fn step(self, down: bool) -> ChatMode {
        let n = ALL.len();
        let at = self.index();
        ALL[if down { (at + 1) % n } else { (at + n - 1) % n }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_starts_as_a_chat() {
        assert_eq!(ChatMode::default(), ChatMode::Chat);
    }

    #[test]
    fn the_number_keys_pick_the_modes_in_the_order_listed() {
        assert_eq!(ChatMode::from_key("1"), Some(ChatMode::Chat));
        assert_eq!(ChatMode::from_key("2"), Some(ChatMode::Ask));
        assert_eq!(ChatMode::from_key("3"), Some(ChatMode::Edit));
        for mode in ALL {
            assert_eq!(ChatMode::from_key(&mode.number().to_string()), Some(mode));
        }
    }

    #[test]
    fn other_keys_pick_nothing() {
        for key in ["0", "4", "a", "", "Enter", "-1", "10"] {
            assert_eq!(ChatMode::from_key(key), None, "{key:?}");
        }
    }

    #[test]
    fn stepping_wraps_round_the_ends() {
        assert_eq!(ChatMode::Chat.step(true), ChatMode::Ask);
        assert_eq!(ChatMode::Ask.step(true), ChatMode::Edit);
        assert_eq!(ChatMode::Edit.step(true), ChatMode::Chat);
        assert_eq!(ChatMode::Chat.step(false), ChatMode::Edit);
        assert_eq!(ChatMode::Edit.step(false), ChatMode::Ask);
    }

    #[test]
    fn the_backend_names_are_the_three_it_is_told() {
        let names: Vec<&str> = ALL.iter().map(|m| m.wire()).collect();
        assert_eq!(names, vec!["chat", "ask", "edit"]);
    }
}
