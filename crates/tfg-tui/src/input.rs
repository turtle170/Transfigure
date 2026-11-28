//! A single-line text input with a cursor.

/// Editable text; the cursor is a char index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    text: String,
    cursor: usize,
}

impl Input {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            cursor: text.chars().count(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn byte(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.text.len())
    }

    pub fn set(&mut self, text: &str) {
        *self = Self::new(text);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn insert(&mut self, c: char) {
        let b = self.byte(self.cursor);
        self.text.insert(b, c);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars().filter(|c| !c.is_control()) {
            self.insert(c);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let b = self.byte(self.cursor);
            self.text.remove(b);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let b = self.byte(self.cursor);
            self.text.remove(b);
        }
    }

    /// Delete the word before the cursor (Ctrl+W).
    pub fn delete_word(&mut self) {
        while self.cursor > 0 && self.char_before().is_some_and(char::is_whitespace) {
            self.backspace();
        }
        while self.cursor > 0 && self.char_before().is_some_and(|c| !c.is_whitespace()) {
            self.backspace();
        }
    }

    fn char_before(&self) -> Option<char> {
        self.text.chars().nth(self.cursor.checked_sub(1)?)
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.chars().count();
    }

    /// The whitespace-separated token the cursor is in or just after, with its char range.
    pub fn current_token(&self) -> (usize, usize, String) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut start = self.cursor;
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let mut end = self.cursor;
        while end < chars.len() && !chars[end].is_whitespace() {
            end += 1;
        }
        (start, end, chars[start..end].iter().collect())
    }

    /// Replace the chars in `start..end` with `with`, leaving the cursor after it.
    pub fn replace_range(&mut self, start: usize, end: usize, with: &str) {
        let (b0, b1) = (self.byte(start), self.byte(end));
        self.text.replace_range(b0..b1, with);
        self.cursor = start + with.chars().count();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_unicode_safely() {
        let mut i = Input::new("héllo");
        i.left();
        i.backspace();
        assert_eq!(i.text(), "hélo");
        i.home();
        i.insert('→');
        assert_eq!(i.text(), "→hélo");
        i.end();
        i.delete();
        assert_eq!(i.text(), "→hélo");
    }

    #[test]
    fn delete_word_and_tokens() {
        let mut i = Input::new("convert @pho");
        assert_eq!(i.current_token(), (8, 12, "@pho".into()));
        i.replace_range(8, 12, "photo.png");
        assert_eq!(i.text(), "convert photo.png");
        i.delete_word();
        assert_eq!(i.text(), "convert ");
        i.delete_word();
        assert_eq!(i.text(), "");
    }
}
