//! Translate an Android Editable into edits for GPUI's one marked range.
//! All offsets passed to the text input handler are measured in UTF-16 units.
#[derive(Default)]
pub struct Text {
    committed: String,
    composing: Option<(String, usize, usize)>,
    depth: u32,
    done: bool,
}

impl Text {
    pub fn begin(&mut self) {
        self.depth = self.depth.saturating_add(1);
    }
    pub fn end(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    pub fn editing(&self) -> bool {
        self.depth != 0
    }
    pub fn done(&mut self) {
        self.done = true;
    }
    pub fn restart_input(&mut self) {
        // No further endBatchEdit belongs to the replacement connection.
        // The widget itself still holds its text.
        self.depth = 0;
        self.done = false;
    }

    pub fn observe(
        &mut self,
        value: &str,
        start: i32,
        end: i32,
        anchor: usize,
        cursor: usize,
        mut emit: impl FnMut(i32, String, usize, usize),
    ) {
        if self.editing() {
            return;
        }
        let mut preedit = None;
        let mut prefix = value;
        if start >= 0 && end > start {
            let (byte, units) = boundary(value, start as usize, false);
            if byte < value.len() {
                // setComposingRegion may leave a suffix after the composition.
                // Keep that suffix with the marked text until the IME commits.
                // Publishing it now would also commit the unfinished middle.
                prefix = &value[..byte];
                let marked = &value[byte..];
                let a = anchor.saturating_sub(units);
                let b = cursor.saturating_sub(units);
                let (_, lo) = boundary(marked, a.min(b), false);
                let (_, hi) = boundary(marked, a.max(b), a != b);
                preedit = Some((marked, lo, hi));
            }
        }
        if prefix != self.committed {
            let common = self
                .committed
                .chars()
                .zip(prefix.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum::<usize>();
            if common < self.committed.len() {
                if self.composing.take().is_some() {
                    emit(1, String::new(), 0, 0)
                }
                emit(
                    3,
                    String::new(),
                    self.committed[common..].chars().count(),
                    0,
                );
            }
            if common < prefix.len() {
                emit(1, prefix[common..].to_owned(), 0, 0)
            }
            self.composing = None;
            self.committed = prefix.to_owned();
        }
        let previous = self
            .composing
            .as_ref()
            .map(|(s, a, b)| (s.as_str(), *a, *b));
        if previous != preedit {
            match preedit {
                Some((text, a, b)) => emit(0, text.to_owned(), a, b),
                None => emit(1, String::new(), 0, 0),
            }
            self.composing = preedit.map(|(text, a, b)| (text.to_owned(), a, b));
        }
        // Dismissing the field can advance the session and invalidate every
        // remaining edit. It must follow the outer batch's final commit.
        if std::mem::take(&mut self.done) {
            emit(4, String::new(), 0, 0);
        }
    }
}

// Clamp to the string. A caret inside a surrogate pair moves to its start,
// and a non-empty selection rounds outwards to cover complete code points.
fn boundary(value: &str, offset: usize, round_up: bool) -> (usize, usize) {
    let mut units = 0;
    for (byte, ch) in value.char_indices() {
        let next = units + ch.len_utf16();
        if offset < next {
            return if round_up && offset > units {
                (byte + ch.len_utf8(), next)
            } else {
                (byte, units)
            };
        }
        units = next;
    }
    (value.len(), units)
}
