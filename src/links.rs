use crate::hashes;

/// Replaces URLs with a short spoken description, so that
/// "Merged: https://github.com/o/r/pull/988" is spoken as
/// "Merged: here's a link to P R 988" rather than letter by letter.
pub fn describe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = find_url(rest) {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let url = &from[..url_len(from)];
        out.push_str(lead_in(&out));
        out.push_str(&description(url));
        rest = &from[url.len()..];
    }

    out.push_str(rest);
    out
}

fn find_url(text: &str) -> Option<usize> {
    text.char_indices()
        .find(|&(i, _)| {
            let rest = &text[i..];
            (starts_with_ignore_case(rest, "https://") || starts_with_ignore_case(rest, "http://"))
                && !text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
        })
        .map(|(i, _)| i)
}

/// The URL runs to the next space, minus any punctuation that ends the
/// sentence or closes brackets around it.
fn url_len(text: &str) -> usize {
    let end = text
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(text.len());
    text[..end]
        .trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '’', '”', ')', ']', '}'])
        .len()
}

/// "Here's" on its own or after a colon; otherwise the link just reads as
/// part of the sentence: "see a link to P R 988 for details".
fn lead_in(before: &str) -> &'static str {
    let trimmed = before.trim_end_matches([' ', '\t']);
    match trimmed.chars().next_back() {
        None | Some('.' | '!' | '?' | '\n') => "Here's ",
        Some(':') => "here's ",
        _ => "",
    }
}

fn description(url: &str) -> String {
    let after_scheme = &url[url.find("://").map_or(0, |i| i + 3)..];
    let (host, path) = after_scheme.split_once('/').unwrap_or((after_scheme, ""));
    let host = host.split(':').next().unwrap_or(host).to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);

    if host != "github.com" {
        return "a link".into();
    }

    let path = path.split(['?', '#']).next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if let [_owner, _repo, kind, id, ..] = segments[..] {
        let number = id.chars().all(|c| c.is_ascii_digit());
        let hash = id.len() >= 7 && id.chars().all(|c| c.is_ascii_hexdigit());
        match kind {
            "pull" if number => return format!("a link to P R {id}"),
            "issues" if number => return format!("a link to issue {id}"),
            "commit" if hash => {
                return format!("a link to commit starting with {}", hashes::spell(&id[..3]));
            }
            _ => {}
        }
    }

    "a GitHub link".into()
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_pull_requests() {
        assert_eq!(
            describe("Both changes are merged: https://github.com/Dan2552/potato/pull/988"),
            "Both changes are merged: here's a link to P R 988"
        );
        assert_eq!(
            describe("https://github.com/o/r/pull/12/files#diff-1"),
            "Here's a link to P R 12"
        );
    }

    #[test]
    fn describes_commits() {
        assert_eq!(
            describe("Pushed https://github.com/o/r/commit/a21b3c4d5e6f"),
            "Pushed a link to commit starting with A 2 1"
        );
    }

    #[test]
    fn describes_issues() {
        assert_eq!(
            describe("Fixed. https://www.github.com/o/r/issues/7?x=1"),
            "Fixed. Here's a link to issue 7"
        );
    }

    #[test]
    fn describes_other_github_links() {
        assert_eq!(
            describe("Repo: https://github.com/Dan2552/better-say"),
            "Repo: here's a GitHub link"
        );
        assert_eq!(
            describe("see https://github.com/o/r/pull/new/branch"),
            "see a GitHub link"
        );
    }

    #[test]
    fn describes_other_links() {
        assert_eq!(
            describe("Docs at https://docs.rs/toml, and http://example.com."),
            "Docs at a link, and a link."
        );
    }

    #[test]
    fn reads_mid_sentence_links_as_part_of_the_sentence() {
        assert_eq!(
            describe("See https://github.com/o/r/pull/3 for details"),
            "See a link to P R 3 for details"
        );
    }

    #[test]
    fn handles_several_links() {
        assert_eq!(
            describe("Merged: https://github.com/o/r/pull/1 and https://github.com/o/r/pull/2"),
            "Merged: here's a link to P R 1 and a link to P R 2"
        );
    }

    #[test]
    fn leaves_surrounding_punctuation() {
        assert_eq!(
            describe("(https://github.com/o/r/pull/5), done"),
            "(a link to P R 5), done"
        );
        assert_eq!(describe("Opened <https://example.com>"), "Opened <a link>");
    }

    #[test]
    fn leaves_text_without_links_alone() {
        assert_eq!(describe("no links here: https"), "no links here: https");
        assert_eq!(describe("xhttps://example.com"), "xhttps://example.com");
        assert_eq!(describe("naïve café"), "naïve café");
    }
}
