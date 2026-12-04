/// Reads ranges such as "1..10", "main..feature" or "a21b3c4..b33c4d5" as
/// "1 to 10". Three dots ("a21b3c4...b33c4d5") only count between words with
/// digits in, so that "wait...what" stays an ellipsis.
pub fn describe(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'.' {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i] == b'.' {
            i += 1;
        }
        let mut end = i;
        // Rust's inclusive ranges: 1..=10
        if i - start == 2 && bytes.get(i) == Some(&b'=') {
            end += 1;
        }

        let (before, after) = (&text[..start], &text[end..]);
        let joined = before
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
            && after.chars().next().is_some_and(char::is_alphanumeric);
        let is_range = joined
            && match i - start {
                2 => true,
                3 => has_digit(last_word(before)) && has_digit(first_word(after)),
                _ => false,
            };

        if is_range {
            out.push_str(&text[last..start]);
            out.push_str(" to ");
            last = end;
        }
    }

    out.push_str(&text[last..]);
    out
}

fn last_word(text: &str) -> &str {
    text.rsplit(char::is_whitespace).next().unwrap_or("")
}

fn first_word(text: &str) -> &str {
    text.split(char::is_whitespace).next().unwrap_or("")
}

fn has_digit(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_with_to() {
        assert_eq!(
            describe("lines 1..10, 1..=5, main..feature and v1.2..v1.3."),
            "lines 1 to 10, 1 to 5, main to feature and v1.2 to v1.3."
        );
        assert_eq!(describe("a21b3c4..b33c4d5"), "a21b3c4 to b33c4d5");
    }

    #[test]
    fn three_dots_need_digits() {
        assert_eq!(
            describe("a21b3c4...b33c4d5 but wait...what"),
            "a21b3c4 to b33c4d5 but wait...what"
        );
    }

    #[test]
    fn leaves_other_dots_alone() {
        let text = "../up, foo/../bar, so.. ok, end..., a....b, 1. 2.";
        assert_eq!(describe(text), text);
    }
}
