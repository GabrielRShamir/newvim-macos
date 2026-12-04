//! What the playground remembers about the keys you pressed. No window needed.

/// What a key press turned out to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The keys are bound to an action.
    Action {
        /// Registered action name, e.g. `editor::MoveDown`.
        name: String,
        /// Where the binding comes from, in words.
        source: &'static str,
    },
    /// The key inserted text, as in any text field.
    Typed,
    /// The key did nothing: no binding, no text.
    Unbound,
}

/// One row of the log: the keys of a press (or of the whole sequence) and what they did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub keys: String,
    pub outcome: Outcome,
}

/// The most recent key presses, newest first.
#[derive(Default)]
pub struct KeyLog {
    entries: Vec<Entry>,
}

impl KeyLog {
    const CAPACITY: usize = 30;

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn record(&mut self, keys: String, outcome: Outcome) {
        // Typing a sentence should not push every binding you tried out of view.
        if outcome == Outcome::Typed
            && let Some(Entry {
                keys: typed,
                outcome: Outcome::Typed,
            }) = self.entries.first_mut()
        {
            typed.push_str(&keys);
            return;
        }
        self.entries.insert(0, Entry { keys, outcome });
        self.entries.truncate(Self::CAPACITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(name: &str) -> Outcome {
        Outcome::Action {
            name: name.into(),
            source: "built in",
        }
    }

    #[test]
    fn newest_first() {
        let mut log = KeyLog::default();
        log.record("cmd-s".into(), action("workspace::Save"));
        log.record("g g".into(), action("vim::StartOfDocument"));
        let keys: Vec<&str> = log
            .entries()
            .iter()
            .map(|entry| entry.keys.as_str())
            .collect();
        assert_eq!(keys, ["g g", "cmd-s"]);
    }

    #[test]
    fn typed_text_collects_into_one_row() {
        let mut log = KeyLog::default();
        log.record("cmd-s".into(), action("workspace::Save"));
        log.record("h".into(), Outcome::Typed);
        log.record("i".into(), Outcome::Typed);
        assert_eq!(log.entries().len(), 2);
        assert_eq!(
            log.entries()[0],
            Entry {
                keys: "hi".into(),
                outcome: Outcome::Typed
            }
        );
        log.record("escape".into(), Outcome::Unbound);
        log.record("!".into(), Outcome::Typed);
        assert_eq!(
            log.entries()[0].keys,
            "!",
            "a new run of typing starts a new row"
        );
    }

    #[test]
    fn bounded() {
        let mut log = KeyLog::default();
        for i in 0..40 {
            log.record(format!("f{i}"), action("a::B"));
        }
        assert_eq!(log.entries().len(), KeyLog::CAPACITY);
        assert_eq!(log.entries()[0].keys, "f39");
    }
}
