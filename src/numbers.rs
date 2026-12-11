/// Reads numbers ending in "s" as either seconds or a plural.
///
/// Seconds: "wait 5s" -> "wait 5 seconds", "took 1.5s", "a 30s timeout",
/// "timeout of 120s". A decimal, or a one or two digit number that isn't a
/// multiple of ten, is always seconds; any other number only next to a word
/// about time.
///
/// Otherwise it's a plural: "403s" -> "403's", which the Siri voice says as
/// "four hundred and threes" rather than "four hundred and three S".
///
/// Only a whole word of digits and a lowercase "s" counts, so "a21b3c4s",
/// "v1.2s" and "403S" are left alone.
pub fn describe(text: &str) -> String {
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
        // Dots between word characters are part of the word: "1.5s", "v1.2s".
        while i < chars.len()
            && (is_word(chars[i])
                || (chars[i] == '.' && chars.get(i + 1).copied().is_some_and(is_word)))
        {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();

        match word.strip_suffix('s').filter(|n| is_number(n)) {
            Some(n) if is_seconds(n, &chars[..start], &chars[i..]) => {
                out.push_str(n);
                // "a 30 second timeout", but "30 seconds later".
                let noun = next_word(&chars[i..]).is_some_and(|w| NOUNS.contains(&w.as_str()));
                out.push_str(if n == "1" || noun {
                    " second"
                } else {
                    " seconds"
                });
            }
            Some(n) => {
                out.push_str(n);
                out.push_str("'s");
            }
            None => out.push_str(&word),
        }
    }

    out
}

/// Reads "no" before a number as the word, rather than the "No." that voices
/// read as "number": "no 429" -> "know 429". "No. 5" is left alone.
pub fn spell_no(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;

    while i < chars.len() {
        let word = &chars[i..chars.len().min(i + 2)];
        let gap = chars[i + word.len()..]
            .iter()
            .take_while(|c| c.is_whitespace())
            .count();
        if word.iter().collect::<String>().eq_ignore_ascii_case("no")
            && (i == 0 || !is_word(chars[i - 1]))
            && gap > 0
            && chars.get(i + 2 + gap).is_some_and(char::is_ascii_digit)
        {
            out.push_str(match word {
                ['N', 'O'] => "KNOW",
                ['N', _] => "Know",
                _ => "know",
            });
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

/// Words that make a number before them seconds: "30s later".
const BEFORE: &[&str] = &["ago", "later"];

/// Like `BEFORE`, but the number describes them: "a 30s timeout" is "a 30
/// second timeout".
const NOUNS: &[&str] = &[
    "backoff",
    "cooldown",
    "delay",
    "delays",
    "interval",
    "intervals",
    "latency",
    "pause",
    "sleep",
    "timeout",
    "timeouts",
    "ttl",
    "wait",
    "window",
];

/// Words that make a number after them seconds: "wait 30s".
const AFTER: &[&str] = &[
    "after", "backoff", "delay", "delayed", "elapsed", "every", "interval", "last", "lasted",
    "lasts", "latency", "pause", "pauses", "poll", "polls", "sleep", "sleeps", "slept", "take",
    "takes", "taking", "timeout", "took", "ttl", "wait", "waited", "waiting", "waits", "within",
];

/// Words skipped when looking back for one of `AFTER`: "wait at least 30s".
const FILLER: &[&str] = &[
    "about", "almost", "another", "around", "at", "for", "just", "least", "less", "more", "most",
    "of", "only", "over", "roughly", "than", "to", "under", "up",
];

fn is_seconds(n: &str, before: &[char], after: &[char]) -> bool {
    if n.contains('.') || n.len() == 1 || (n.len() == 2 && !n.ends_with('0')) {
        return true;
    }

    if next_word(after).is_some_and(|w| BEFORE.contains(&w.as_str()) || NOUNS.contains(&w.as_str()))
    {
        return true;
    }

    let before: String = before.iter().collect();
    before
        .split(|c: char| !is_word(c))
        .rev()
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .find(|w| !FILLER.contains(&w.as_str()))
        .is_some_and(|w| AFTER.contains(&w.as_str()))
}

/// The lowercased word straight after a number, if only a space or hyphen
/// comes between them.
fn next_word(after: &[char]) -> Option<String> {
    let gap = after
        .iter()
        .take_while(|c| c.is_whitespace() || **c == '-')
        .count();
    let word: String = after[gap..].iter().take_while(|c| is_word(**c)).collect();
    (gap > 0 && !word.is_empty()).then(|| word.to_lowercase())
}

/// Digits, with at most one decimal point between them.
fn is_number(s: &str) -> bool {
    let mut parts = s.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let digits = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
    digits(whole) && parts.next().is_none_or(digits)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_an_apostrophe_to_plural_numbers() {
        assert_eq!(
            describe("403s, the 1990s and (500s)"),
            "403's, the 1990's and (500's)"
        );
        assert_eq!(
            describe("back in the 90s, after the 80s, in their 20s"),
            "back in the 90's, after the 80's, in their 20's"
        );
        assert_eq!(describe("404s"), "404's");
    }

    #[test]
    fn reads_short_numbers_and_decimals_as_seconds() {
        assert_eq!(
            describe("5s, 1s, 45s, 0s, 1.5s and 0.25s"),
            "5 seconds, 1 second, 45 seconds, 0 seconds, 1.5 seconds and 0.25 seconds"
        );
    }

    #[test]
    fn reads_numbers_next_to_time_words_as_seconds() {
        assert_eq!(
            describe("Wait 30s, a 30s timeout, a 120s-delay, timeout of 120s"),
            "Wait 30 seconds, a 30 second timeout, a 120 second-delay, timeout of 120 seconds"
        );
        assert_eq!(
            describe("sleep: 60s, after at least 300s, retry every 10s"),
            "sleep: 60 seconds, after at least 300 seconds, retry every 10 seconds"
        );
    }

    #[test]
    fn a_number_describing_a_time_is_singular() {
        assert_eq!(
            describe("a 5s delay, 30s later, 10s ago, 1s"),
            "a 5 second delay, 30 seconds later, 10 seconds ago, 1 second"
        );
    }

    #[test]
    fn time_words_must_be_next_to_the_number() {
        assert_eq!(
            describe("after the 90s; 500s. Later"),
            "after the 90's; 500's. Later"
        );
    }

    #[test]
    fn spells_no_before_a_number() {
        assert_eq!(
            spell_no("no 429, No 5 and NO  3"),
            "know 429, Know 5 and KNOW  3"
        );
    }

    #[test]
    fn leaves_other_nos_alone() {
        let text = "no. 5, No.5, no way, piano 3, nos 4, no5, no -1, no ";
        assert_eq!(spell_no(text), text);
    }

    #[test]
    fn leaves_other_words_alone() {
        let text = "403's 403S 403 s 403so a21b3c4s v2s v1.2s 1st 3sec 1.2.3s [[slnc 500]]s";
        assert_eq!(describe(text), text);
    }
}
