/// Reads plural numbers such as "403s" as "403's", which the Siri voice says
/// as "four hundred and threes" rather than "four hundred and three S".
/// Only a whole word of digits and a lowercase "s" counts, so "a21b3c4s" and
/// "403S" are left alone.
pub fn describe_plurals(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;

    while i < chars.len() {
        let starts_word = i == 0 || !is_word(chars[i - 1]);
        if !(starts_word && chars[i].is_ascii_digit()) {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        out.extend(&chars[start..i]);
        if chars.get(i) == Some(&'s') && !chars.get(i + 1).copied().is_some_and(is_word) {
            out.push('\'');
        }
    }

    out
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
            describe_plurals("403s, the 1990s and (500s)"),
            "403's, the 1990's and (500's)"
        );
        assert_eq!(describe_plurals("404s"), "404's");
    }

    #[test]
    fn leaves_other_words_alone() {
        let text = "403's 403S 403 s 403so a21b3c4s v2s 1st 3sec [[slnc 500]]s";
        assert_eq!(describe_plurals(text), text);
    }
}
