use std::collections::{HashMap, HashSet};
use std::fs;

use crate::substitute::Substitutions;

/// Handles that are shared addresses or everyday words, which aren't worth
/// replacing even when someone commits with them.
const COMMON: &[&str] = &[
    "admin", "bot", "build", "ci", "code", "contact", "dev", "git", "github", "hello", "hi",
    "info", "mail", "me", "noreply", "no-reply", "root", "support", "team", "user",
];

/// Replaces the handles of commit authors with their first names, so that
/// "thanks Dan2552" is spoken as "thanks Daniel". A handle is an author name
/// with no spaces ("Dan2552") or the start of an email address
/// ("dan2552@gmail.com"), and the first name comes from a commit with a full
/// name and the same email address ("Daniel Inkpen <dan2552@gmail.com>").
///
/// `log` is "Name\tEmail" for each commit, newest first.
pub fn substitutions(log: &str) -> Substitutions {
    substitutions_with(log, dictionary_words)
}

fn substitutions_with(
    log: &str,
    dictionary_words: impl FnOnce(&HashSet<&str>) -> HashSet<String>,
) -> Substitutions {
    let commits: Vec<(&str, String)> = log
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, email)| (name.trim(), email.trim().to_lowercase()))
        .collect();

    let mut first_names: HashMap<&str, &str> = HashMap::new();
    for (name, email) in &commits {
        if let Some((first, _)) = name.split_once(char::is_whitespace) {
            first_names.entry(email).or_insert(first);
        }
    }

    let mut by_handle: HashMap<String, &str> = HashMap::new();
    for (name, email) in &commits {
        let Some(&first) = first_names.get(email.as_str()) else {
            continue;
        };
        for handle in handles(name, email) {
            if handle.chars().count() >= 3
                && !COMMON.contains(&handle.as_str())
                && handle != first.to_lowercase()
            {
                by_handle.entry(handle).or_insert(first);
            }
        }
    }

    // A handle of plain letters might be a word ("builder"), so those that
    // are in the dictionary are left alone.
    let plain: HashSet<&str> = by_handle
        .keys()
        .map(String::as_str)
        .filter(|h| h.chars().all(char::is_alphabetic))
        .collect();
    let words = if plain.is_empty() {
        HashSet::new()
    } else {
        dictionary_words(&plain)
    };

    Substitutions::new(
        by_handle
            .into_iter()
            .filter(|(handle, _)| !words.contains(handle))
            .flat_map(|(handle, first)| [(format!("@{handle}"), first), (handle, first)]),
    )
}

fn handles(name: &str, email: &str) -> Vec<String> {
    let mut handles = Vec::new();
    if !name.is_empty() && !name.contains(char::is_whitespace) {
        handles.push(name.to_lowercase());
    }
    if let Some((local, domain)) = email.rsplit_once('@') {
        // GitHub's private addresses: 12345+Dan2552@users.noreply.github.com
        let local = match domain {
            "users.noreply.github.com" => local.split_once('+').map_or(local, |(_, user)| user),
            _ => local,
        };
        handles.push(local.to_string());
    }
    handles
}

/// Which of `candidates` are in macOS's word list.
fn dictionary_words(candidates: &HashSet<&str>) -> HashSet<String> {
    let words = fs::read_to_string("/usr/share/dict/words").unwrap_or_default();
    words
        .lines()
        .map(str::to_lowercase)
        .filter(|word| candidates.contains(word.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subs(log: &str) -> Substitutions {
        substitutions_with(log, |_| ["builder".to_string()].into())
    }

    #[test]
    fn replaces_handles_with_first_names() {
        let s = subs("Daniel Inkpen\tdan2552@gmail.com\n");
        assert_eq!(
            s.apply("Thanks Dan2552 and @dan2552, from dan2552x"),
            "Thanks Daniel and Daniel, from dan2552x"
        );
    }

    #[test]
    fn uses_names_without_spaces_and_github_addresses() {
        let s = subs(
            "Dan2552\tdaniel@example.com\n\
             Daniel Inkpen\tDaniel@Example.com\n\
             Ann Lee\t123+ann-lee@users.noreply.github.com\n",
        );
        assert_eq!(s.apply("Dan2552 and ann-lee"), "Daniel and Ann");
    }

    #[test]
    fn needs_a_full_name() {
        let s = subs("Dan2552\tdan2552@gmail.com\ndependabot[bot]\tbot@github.com\n");
        assert_eq!(
            s.apply("Dan2552 and dependabot[bot]"),
            "Dan2552 and dependabot[bot]"
        );
    }

    #[test]
    fn prefers_the_newest_full_name() {
        let s = subs("Dan Inkpen\tdan2552@gmail.com\nDaniel Inkpen\tdan2552@gmail.com\n");
        assert_eq!(s.apply("Dan2552"), "Dan");
    }

    #[test]
    fn leaves_words_alone() {
        let s = subs(
            "Bob Jones\tbuilder@example.com\n\
             Ci Bot\tci@example.com\n\
             Linus Torvalds\ttorvalds@example.com\n",
        );
        assert_eq!(
            s.apply("the builder and ci, and torvalds"),
            "the builder and ci, and Linus"
        );
    }
}
