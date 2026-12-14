/// Words just before "live" that make it the verb, as in "we live here",
/// rather than the adjective in "we're live" or "go live". `AUXILIARIES` do
/// too: "it can't live there".
const VERB_BEFORE: &[&str] = &["i", "we", "you", "they", "who", "to"];

/// Words that can also come further back, in a question about where something
/// lives: "where does the config live?"
const AUXILIARIES: &[&str] = &[
    "do",
    "does",
    "did",
    "don't",
    "doesn't",
    "didn't",
    "will",
    "won't",
    "would",
    "wouldn't",
    "can",
    "can't",
    "cannot",
    "could",
    "couldn't",
    "should",
    "shouldn't",
    "must",
    "might",
    "may",
    "shall",
    "i'll",
    "we'll",
    "you'll",
    "they'll",
    "it'll",
    "i'd",
    "we'd",
    "you'd",
    "they'd",
    "where'd",
    "where'll",
    "how'd",
];

/// Words that start the subject after an auxiliary: "should this helper live".
const SUBJECTS: &[&str] = &[
    "the", "this", "that", "these", "those", "it", "a", "an", "my", "your", "our", "their", "his",
    "her", "its", "he", "she", "we", "they", "i", "you", "each", "every", "all", "some", "any",
];

/// Words that start a question without a subject word, e.g. a name: "where
/// does Foo live?"
const QUESTIONS: &[&str] = &[
    "where", "what", "which", "who", "whom", "whose", "how", "why", "when",
];

/// Words between the auxiliary and "live" that make "live" describe something
/// instead: "should we push it live?", "when will it be live?", "can you
/// watch it live?"
const NOT_VERB: &[&str] = &[
    "be",
    "been",
    "being",
    "is",
    "are",
    "was",
    "were",
    "it's",
    "that's",
    "we're",
    "they're",
    "you're",
    "go",
    "goes",
    "going",
    "went",
    "gone",
    "stay",
    "stays",
    "remain",
    "remains",
    "push",
    "put",
    "take",
    "make",
    "get",
    "set",
    "bring",
    "turn",
    "switch",
    "deploy",
    "ship",
    "roll",
    "flip",
    "move",
    "keep",
    "leave",
    "have",
    "has",
    "had",
    "run",
    "runs",
    "test",
    "stream",
    "broadcast",
    "play",
    "watch",
    "see",
    "show",
];

/// Words after "live" as a verb in a question: "where does it live in the
/// repo?" ("where does the live config live?" has one of each.)
const AFTER_VERB: &[&str] = &[
    "in",
    "on",
    "at",
    "under",
    "inside",
    "within",
    "alongside",
    "next",
    "near",
    "beside",
    "outside",
    "there",
    "here",
    "with",
];

/// Spells "live" as "lyve", which voices read as in "we're live on TV" rather
/// than "we live on Earth", unless the words around it make it the verb: "we
/// live", "it needs to live in src" and "where does the config live?" are
/// unchanged, but "it's live", "go live" and "a live demo" become "lyve".
pub fn spell(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;

    while i < chars.len() {
        if !is_word(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        let start = i;
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
        // Quotes around a word aren't part of it: 'live'.
        let quote = |c: &&char| is_apostrophe(**c);
        let lead = chars[start..i].iter().take_while(quote).count();
        let trail = chars[start + lead..i]
            .iter()
            .rev()
            .take_while(quote)
            .count();
        let word = &chars[start + lead..i - trail];

        out.extend(&chars[start..start + lead]);
        if word.iter().collect::<String>().eq_ignore_ascii_case("live")
            && !is_verb(&clause_before(&chars[..start]), &chars[i..])
        {
            out.push_str(match word {
                ['L', 'I', ..] => "LYVE",
                ['L', ..] => "Lyve",
                _ => "lyve",
            });
        } else {
            out.extend(word);
        }
        out.extend(&chars[i - trail..i]);
    }

    out
}

fn is_verb(before: &[String], after: &[char]) -> bool {
    let is = |list: &[&str], w: &String| list.contains(&w.as_str());
    let Some(previous) = before.last() else {
        return false;
    };
    if is(VERB_BEFORE, previous) || is(AUXILIARIES, previous) {
        return true;
    }

    // "where does the config live?", "should this helper live in utils?"
    let Some(aux) = before.iter().rposition(|w| is(AUXILIARIES, w)) else {
        return false;
    };
    let between = &before[aux + 1..];
    (is(SUBJECTS, &between[0]) || before[..aux].iter().any(|w| is(QUESTIONS, w)))
        && !between.iter().any(|w| is(NOT_VERB, w))
        && ends_clause_or(after, AFTER_VERB)
}

/// The lowercased words since the start of the clause, with quotes trimmed and
/// a typographic apostrophe (’) read as '.
fn clause_before(before: &[char]) -> Vec<String> {
    let start = (0..before.len())
        .rev()
        .find(|&j| is_boundary(before, j))
        .map_or(0, |j| j + 1);
    before[start..]
        .split(|&c| !is_word(c))
        .map(|w| {
            w.iter()
                .map(|&c| if c == '’' { '\'' } else { c })
                .collect::<String>()
                .trim_matches('\'')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether the clause ends straight after, or the next word is one of `words`.
fn ends_clause_or(after: &[char], words: &[&str]) -> bool {
    let gap = after.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    if gap == after.len() || is_boundary(after, gap) || after[gap] == ')' {
        return true;
    }
    let word: String = after[gap..].iter().take_while(|&&c| is_word(c)).collect();
    words.contains(&word.to_lowercase().as_str())
}

/// A new line, or punctuation ending a clause: "it's live. Where", but not
/// "main.rs".
fn is_boundary(chars: &[char], i: usize) -> bool {
    chars[i] == '\n'
        || (".!?;:,".contains(chars[i]) && chars.get(i + 1).is_none_or(|c| c.is_whitespace()))
}

/// Apostrophes are part of a word here, so "we're" isn't read as "re".
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || is_apostrophe(c)
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_the_adjective() {
        assert_eq!(
            spell("We're live on TV. Live now: a live demo, it's LIVE, go live-reload"),
            "We're lyve on TV. Lyve now: a lyve demo, it's LYVE, go lyve-reload"
        );
        assert_eq!(spell("the go-live, Go-Live"), "the go-lyve, Go-Lyve");
        assert_eq!(
            spell("we’re live, the 'live' flag"),
            "we’re lyve, the 'lyve' flag"
        );
    }

    #[test]
    fn leaves_the_verb_alone() {
        let text = "we live on Earth, I live, people who live, needs to live in src, \
                    they’ll live, can't live, You live";
        assert_eq!(spell(text), text);
    }

    #[test]
    fn leaves_the_verb_alone_in_questions() {
        let text = "Where does the config live? Where does Foo live in the repo? \
                    Should this helper live in utils, or where'd it live? \
                    I'm not sure where it should live.\nDoes it live here";
        assert_eq!(spell(text), text);
    }

    #[test]
    fn spells_the_adjective_in_questions() {
        assert_eq!(
            spell("Should we push it live? When will it be live? Can we test live today?"),
            "Should we push it lyve? When will it be lyve? Can we test lyve today?"
        );
        assert_eq!(
            spell("where does the live config live?"),
            "where does the lyve config live?"
        );
        assert_eq!(
            spell("Where does it live? Is it live? Yes, it's live."),
            "Where does it live? Is it lyve? Yes, it's lyve."
        );
    }

    #[test]
    fn leaves_other_words_alone() {
        let text = "lives, alive, livestream, deliver, olive, lived, live's, [[slnc 500]]";
        assert_eq!(spell(text), text);
    }
}
