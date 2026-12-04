/// A set of whole-word, case-insensitive substitutions applied to text before
/// it is handed to `say`.
pub struct Substitutions {
    // Sorted longest key first so that e.g. "ids" wins over "id".
    entries: Vec<(Vec<char>, String)>,
}

impl Substitutions {
    pub fn new<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        let mut entries: Vec<(Vec<char>, String)> = pairs
            .into_iter()
            .map(|(k, v)| (k.as_ref().chars().collect::<Vec<_>>(), v.into()))
            .filter(|(k, _)| !k.is_empty())
            .collect();
        entries.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
        Self { entries }
    }

    pub fn apply(&self, text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;

        while i < chars.len() {
            // Leave say's embedded commands, e.g. [[slnc 200]], untouched.
            if chars[i] == '[' && chars.get(i + 1) == Some(&'[') {
                let end = find_command_end(&chars, i + 2);
                out.extend(&chars[i..end]);
                i = end;
                continue;
            }

            if let Some((len, replacement)) = self.match_at(&chars, i) {
                // Keep a capital at the start of a sentence: "Here's" -> "Here is".
                let mut replacement = replacement.chars();
                if let Some(first) = replacement.next() {
                    if chars[i].is_uppercase() {
                        out.extend(first.to_uppercase());
                    } else {
                        out.push(first);
                    }
                }
                out.extend(replacement);
                i += len;
                continue;
            }

            out.push(chars[i]);
            i += 1;
        }

        out
    }

    fn match_at(&self, chars: &[char], start: usize) -> Option<(usize, &str)> {
        let prev = start.checked_sub(1).map(|p| chars[p]);

        for (key, replacement) in &self.entries {
            let end = start + key.len();
            if end > chars.len() {
                continue;
            }
            if is_word(key[0]) && prev.is_some_and(is_word) {
                continue;
            }
            if !key
                .iter()
                .zip(&chars[start..end])
                .all(|(&a, &b)| eq_ignore_case(a, b))
            {
                continue;
            }
            if is_word(key[key.len() - 1]) && chars.get(end).copied().is_some_and(is_word) {
                continue;
            }
            return Some((key.len(), replacement));
        }

        None
    }
}

fn find_command_end(chars: &[char], from: usize) -> usize {
    (from..chars.len().saturating_sub(1))
        .find(|&j| chars[j] == ']' && chars[j + 1] == ']')
        .map(|j| j + 2)
        .unwrap_or(chars.len())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Case-insensitive, and treating a typographic apostrophe (’) as '.
fn eq_ignore_case(a: char, b: char) -> bool {
    let (a, b) = (straighten(a), straighten(b));
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn straighten(c: char) -> char {
    if c == '\u{2019}' { '\'' } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subs(pairs: &[(&str, &str)]) -> Substitutions {
        Substitutions::new(pairs.iter().copied())
    }

    #[test]
    fn replaces_whole_words_case_insensitively() {
        let s = subs(&[("id", "I D")]);
        assert_eq!(s.apply("the id is ID 4, Id."), "the I D is I D 4, I D.");
    }

    #[test]
    fn ignores_words_containing_the_key() {
        let s = subs(&[("id", "I D")]);
        assert_eq!(s.apply("idiot did idle"), "idiot did idle");
    }

    #[test]
    fn treats_punctuation_and_underscores_correctly() {
        let s = subs(&[("id", "I D")]);
        assert_eq!(s.apply("user-id (id) ID's"), "user-I D (I D) I D's");
        assert_eq!(s.apply("user_id"), "user_id");
    }

    #[test]
    fn prefers_longest_key() {
        let s = subs(&[("id", "I D"), ("ids", "I Ds")]);
        assert_eq!(s.apply("ids and id"), "I Ds and I D");
    }

    #[test]
    fn supports_keys_with_punctuation() {
        let s = subs(&[("e.g.", "for example")]);
        assert_eq!(s.apply("fruit, e.g. apples"), "fruit, for example apples");
        assert_eq!(s.apply("E.G. pears"), "For example pears");
    }

    #[test]
    fn treats_curly_apostrophes_as_straight() {
        let s = subs(&[("here's", "here is")]);
        assert_eq!(
            s.apply("Here’s one, here's two"),
            "Here is one, here is two"
        );
        let s = subs(&[("here’s", "here is")]);
        assert_eq!(s.apply("here's"), "here is");
    }

    #[test]
    fn keeps_a_leading_capital() {
        let s = subs(&[("e.g.", "for example"), ("id", "I D")]);
        assert_eq!(
            s.apply("E.g. this, e.g. that, Id"),
            "For example this, for example that, I D"
        );
    }

    #[test]
    fn supports_multi_word_keys() {
        let s = subs(&[("vs code", "V S code")]);
        assert_eq!(s.apply("open VS Code now"), "open V S code now");
    }

    #[test]
    fn leaves_embedded_commands_alone() {
        let s = subs(&[("slnc", "silence"), ("id", "I D")]);
        assert_eq!(s.apply("id [[slnc 200]] id"), "I D [[slnc 200]] I D");
        assert_eq!(s.apply("id [[slnc"), "I D [[slnc");
    }

    #[test]
    fn handles_non_ascii_text() {
        let s = subs(&[("café", "cafe")]);
        assert_eq!(s.apply("Le CAFÉ, naïve"), "Le Cafe, naïve");
    }
}
