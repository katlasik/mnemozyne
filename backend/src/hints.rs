//! Pronunciation hints in a question, its answer and the sentences generated from them: a word followed by how it
//! sounds between slashes, `Carmen /Karmen/` (ADR 0046, 0058). Before speech the word is replaced by its hint (ADR
//! 0056), so neither the speech rewrite nor Piper ever sees the markup; the judge and Whisper get the answer without
//! them. Like hiding hints in the frontend (`frontend/src/hints.ts`, same definition of a hint),
//! this handles fixed markup, the one exception to "no text processing" (AGENTS.md).

/// `text` with each hinted word replaced by its hint: `Miami /Majami/?` → `Majami?`. The hint takes the place of the
/// run of non-space characters directly before it; text without hints comes back unchanged.
pub fn with_spoken_hints(text: &str) -> String {
    let mut spoken = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(hint) = next_hint(rest) {
        let before = &rest[..hint.start];
        let word_start = before.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
        spoken.push_str(&before[..word_start]);
        spoken.push_str(hint.sound);
        rest = &rest[hint.end..];
    }
    spoken.push_str(rest);
    spoken
}

/// `text` without its hints, as written for the eye: `Bruno Schulz /Szulc/` → `Bruno Schulz`. Like the frontend's
/// `withoutHints`, the whitespace before a hint goes with it.
pub fn without_hints(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(hint) = next_hint(rest) {
        written.push_str(&rest[..hint.start]);
        rest = &rest[hint.end..];
    }
    written.push_str(rest);
    written
}

/// A hint found in a text: the byte range of the whitespace, slashes and sound, and the sound between the slashes.
struct Hint<'a> {
    start: usize,
    end: usize,
    sound: &'a str,
}

/// The first hint in `text`: whitespace, then a slash right before a character that is neither whitespace nor a
/// slash, up to the next slash, which isn't followed by a letter or digit. So `km/h`, `1 / 2` and `i/lub` are no
/// hints.
fn next_hint(text: &str) -> Option<Hint<'_>> {
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if !c.is_whitespace() {
            continue;
        }
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let Some(&(slash, '/')) = chars.peek() else { continue };
        let open = slash + '/'.len_utf8();
        let after_open = &text[open..];
        if after_open.chars().next().is_none_or(|c| c.is_whitespace() || c == '/') {
            continue;
        }
        // no closing slash: nothing after this point can be a hint either
        let len = after_open.find('/')?;
        let end = open + len + '/'.len_utf8();
        if text[end..].chars().next().is_some_and(char::is_alphanumeric) {
            continue;
        }
        return Some(Hint { start, end, sound: &after_open[..len] });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{with_spoken_hints, without_hints};

    #[test]
    fn a_hint_replaces_the_word_before_it() {
        assert_eq!(with_spoken_hints("Opera Carmen /Karmen/ jest czyja"), "Opera Karmen jest czyja");
        assert_eq!(with_spoken_hints("Gdzie leży Worcester /ˈwʊstə/"), "Gdzie leży ˈwʊstə");
    }

    #[test]
    fn punctuation_after_the_hint_stays() {
        assert_eq!(with_spoken_hints("Policjanci z Miami /Majami/?"), "Policjanci z Majami?");
        assert_eq!(with_spoken_hints("Skąd glögg /glegg/, napój?"), "Skąd glegg, napój?");
    }

    #[test]
    fn a_hyphenated_word_is_replaced_whole() {
        assert_eq!(with_spoken_hints("Maria Skłodowska-Curie /Skłodowska-Kiri/ odkryła"), "Maria Skłodowska-Kiri odkryła");
    }

    #[test]
    fn every_hint_in_a_text_is_replaced() {
        let text = "Czy Beatlesi /Bitelsi/ grali w Worcesterze /Łusterze/?";
        assert_eq!(with_spoken_hints(text), "Czy Bitelsi grali w Łusterze?");
    }

    #[test]
    fn a_hint_may_have_several_words() {
        assert_eq!(with_spoken_hints("W XXI /dwudziestym pierwszym/ wieku"), "W dwudziestym pierwszym wieku");
    }

    #[test]
    fn a_text_without_hints_is_unchanged() {
        for text in ["Kto napisał Pana Tadeusza?", "", " ", "Zdanie / bez / wskazówek"] {
            assert_eq!(with_spoken_hints(text), text);
        }
    }

    #[test]
    fn slashes_that_are_no_hints_stay() {
        for text in ["Jechał 50 km/h", "Ile to 1/2 i 1 / 2?", "tak i/lub nie", "a /b/c d", "a /b", "a // b", "a / b/"] {
            assert_eq!(with_spoken_hints(text), text);
        }
    }

    #[test]
    fn without_hints_keeps_the_written_words() {
        assert_eq!(without_hints("Bruno Schulz /Szulc/"), "Bruno Schulz");
        let text = "Czy Beatlesi /Bitelsi/ grali w Worcesterze /Łusterze/?";
        assert_eq!(without_hints(text), "Czy Beatlesi grali w Worcesterze?");
        for text in ["Kto napisał Pana Tadeusza?", "", "Jechał 50 km/h", "Ile to 1 / 2?"] {
            assert_eq!(without_hints(text), text);
        }
    }
}
