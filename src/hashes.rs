/// Reads git commit hashes by their first few characters, so that
/// "Fixed in a21b3c4" is spoken as "Fixed in commit starting with A 2 1"
/// rather than character by character.
pub fn describe_commits(text: &str, is_commit: impl Fn(&str) -> bool) -> String {
    let found = commit_hashes(text).filter(|(_, hash)| is_commit(hash));
    describe(text, found, "commit", &["commit", "commits"])
}

/// Reads UUIDs by their first few characters: "UUID starting with 5 5 0".
pub fn describe_uuids(text: &str) -> String {
    describe(text, uuids(text), "UUID", &["uuid", "uuids", "id", "ids"])
}

/// Words in `text` that look like commit hashes.
pub fn candidates(text: &str) -> Vec<&str> {
    commit_hashes(text).map(|(_, hash)| hash).collect()
}

/// Spelled out as separate characters, e.g. "a21" as "A 2 1".
pub fn spell(chars: &str) -> String {
    let spelled: Vec<String> = chars.chars().map(|c| c.to_uppercase().collect()).collect();
    spelled.join(" ")
}

/// Replaces each of `found` with "<noun> starting with ...", leaving out the
/// noun when the text already says it, or something like it ("commit
/// `a21b3c4`", "user id 550e8400-...").
fn describe<'a>(
    text: &'a str,
    found: impl Iterator<Item = (usize, &'a str)>,
    noun: &str,
    already: &[&str],
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;

    for (start, hash) in found {
        out.push_str(&text[last..start]);
        if !already.iter().any(|word| ends_with_word(&out, word)) {
            if starts_sentence(&out) {
                let mut chars = noun.chars();
                out.extend(chars.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(chars.as_str());
            } else {
                out.push_str(noun);
            }
            out.push(' ');
        }
        out.push_str("starting with ");
        out.push_str(&spell(&hash[..3]));
        last = start + hash.len();
    }

    out.push_str(&text[last..]);
    out
}

/// Lowercase hex words of 7 to 40 characters, with at least one digit and one
/// letter so that numbers and words like "defaced" aren't mistaken for them.
fn commit_hashes(text: &str) -> impl Iterator<Item = (usize, &str)> {
    hex_words(text).filter(|(_, word)| {
        (7..=40).contains(&word.len())
            && word.bytes().all(|b| !b.is_ascii_uppercase())
            && word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// UUIDs such as 550e8400-e29b-41d4-a716-446655440000, in either case.
fn uuids(text: &str) -> impl Iterator<Item = (usize, &str)> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let bytes = text.as_bytes();
    (0..bytes.len()).filter_map(move |start| {
        let end = start + 36;
        let candidate = bytes.get(start..end)?;
        let mut groups = candidate.split(|&b| b == b'-');
        let is_uuid = GROUPS.iter().all(|&len| {
            groups
                .next()
                .is_some_and(|g| g.len() == len && g.iter().all(u8::is_ascii_hexdigit))
        }) && groups.next().is_none();
        (is_uuid
            && !text[..start].chars().next_back().is_some_and(joins)
            && !text[end..].chars().next().is_some_and(joins))
        .then(|| (start, &text[start..end]))
    })
}

/// Runs of hex digits that aren't part of a longer word.
fn hex_words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < bytes.len() {
            if !bytes[i].is_ascii_hexdigit() {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            if !text[..start].chars().next_back().is_some_and(joins)
                && !text[i..].chars().next().is_some_and(joins)
            {
                return Some((start, &text[start..i]));
            }
        }
        None
    })
}

/// Characters that make a hex word part of something longer, such as
/// "0x1f2e3d4c", "#aabbccdd" or "fix-a21b3c4".
fn joins(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '#')
}

/// Whether `before` ends with `word`, ignoring quotes and brackets after it.
fn ends_with_word(before: &str, word: &str) -> bool {
    let trimmed = before.trim_end_matches([' ', '\t', '`', '"', '\'', '(']);
    let Some(start) = trimmed.len().checked_sub(word.len()) else {
        return false;
    };
    trimmed.is_char_boundary(start)
        && trimmed[start..].eq_ignore_ascii_case(word)
        && !trimmed[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
}

/// At the start of the text or a line, or after the end of a sentence.
fn starts_sentence(before: &str) -> bool {
    let quoted = before.trim_end_matches(['`', '"', '\'', '(']);
    let trimmed = quoted.trim_end_matches([' ', '\t']);
    match trimmed.chars().next_back() {
        None | Some('\n') => true,
        Some('.' | '!' | '?') => trimmed.len() < quoted.len(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> String {
        describe_commits(text, |_| true)
    }

    #[test]
    fn reads_hashes_by_their_start() {
        assert_eq!(
            all("Fixed in a21b3c4, and 9f8e7d6c5b4a39281706f5e4d3c2b1a098765432."),
            "Fixed in commit starting with A 2 1, and commit starting with 9 F 8."
        );
        assert_eq!(
            all("a21b3c4 fixes it. b33c4d5 too.c44d5e6"),
            "Commit starting with A 2 1 fixes it. Commit starting with B 3 3 too.commit starting with C 4 4"
        );
    }

    #[test]
    fn doesnt_repeat_commit() {
        assert_eq!(
            all("Commit a21b3c4 and commit `b33c4d5`"),
            "Commit starting with A 2 1 and commit `starting with B 3 3`"
        );
        assert_eq!(
            all("the commits a21b3c4"),
            "the commits starting with A 2 1"
        );
        assert_eq!(
            all("recommit a21b3c4"),
            "recommit commit starting with A 2 1"
        );
    }

    #[test]
    fn only_asks_about_hash_like_words() {
        assert_eq!(
            candidates("defaced 1234567 abc123 A21B3C4D a21b3c4 0x1a2b3c4d #aabbcc11"),
            ["a21b3c4"]
        );
        assert_eq!(
            candidates("550e8400-e29b-41d4-a716-446655440000 v1.2-3-gabc1234 ab12cd34é"),
            Vec::<&str>::new()
        );
        assert_eq!(candidates(&"a1".repeat(21)), Vec::<&str>::new());
    }

    #[test]
    fn leaves_hashes_that_arent_commits() {
        assert_eq!(
            describe_commits("a21b3c4 and b33c4d5", |hash| hash == "b33c4d5"),
            "a21b3c4 and commit starting with B 3 3"
        );
    }

    #[test]
    fn reads_uuids_by_their_start() {
        assert_eq!(
            describe_uuids(
                "550e8400-e29b-41d4-a716-446655440000 is the UUID for (AB0E8400-E29B-41D4-A716-446655440000)."
            ),
            "UUID starting with 5 5 0 is the UUID for (UUID starting with A B 0)."
        );
    }

    #[test]
    fn doesnt_repeat_uuid_or_id() {
        assert_eq!(
            describe_uuids(
                "uuid 550e8400-e29b-41d4-a716-446655440000, user ID `650e8400-e29b-41d4-a716-446655440000`"
            ),
            "uuid starting with 5 5 0, user ID `starting with 6 5 0`"
        );
    }

    #[test]
    fn leaves_things_that_arent_quite_uuids() {
        let text = "550e8400e29b41d4a716446655440000 550e8400-e29b-41d4-a716-44665544000 \
                    550e8400-e29b-41d4-a716-4466554400001 x550e8400-e29b-41d4-a716-446655440000 \
                    550e8400-e29b-41d4-a716-44665544000g";
        assert_eq!(describe_uuids(text), text);
    }
}
