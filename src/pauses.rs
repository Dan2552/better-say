/// Voices run list items and paragraphs together, especially when a line
/// doesn't end in punctuation, so this puts a pause before each list item and
/// each new paragraph. The list markers themselves ("- ", "* ", "1. ") are
/// dropped.
const PAUSE: &str = "[[slnc 500]] ";

pub fn add(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_blank = false;
    let mut seen_text = false;

    for line in text.split_inclusive('\n') {
        let blank = line.trim().is_empty();
        if let Some(item) = list_item(line) {
            out.push_str(PAUSE);
            out.push_str(item);
        } else if seen_text && after_blank && !blank {
            out.push_str(PAUSE);
            out.push_str(line);
        } else {
            out.push_str(line);
        }
        after_blank = blank;
        seen_text |= !blank;
    }

    out
}

/// The text of a list item, without its indent and marker.
fn list_item(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches([' ', '\t']);
    if let Some(item) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        return Some(item);
    }

    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=3).contains(&digits) {
        let after = &rest[digits..];
        return after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(") "));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_before_list_items() {
        assert_eq!(
            add("Merged: a link\n- first\n- second\n"),
            "Merged: a link\n[[slnc 500]] first\n[[slnc 500]] second\n"
        );
    }

    #[test]
    fn handles_other_markers_and_indents() {
        assert_eq!(
            add("* a\n  + b\n1. c\n12) d"),
            "[[slnc 500]] a\n[[slnc 500]] b\n[[slnc 500]] c\n[[slnc 500]] d"
        );
    }

    #[test]
    fn pauses_once_before_paragraphs() {
        assert_eq!(
            add("One\n\n- item\n\nTwo\nstill two\n"),
            "One\n\n[[slnc 500]] item\n\n[[slnc 500]] Two\nstill two\n"
        );
    }

    #[test]
    fn leaves_other_lines_alone() {
        assert_eq!(
            add("a - b\n-not a list\n2024 was\n1.5 x"),
            "a - b\n-not a list\n2024 was\n1.5 x"
        );
        assert_eq!(add("\n\nstart"), "\n\nstart");
    }
}
