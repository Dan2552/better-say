use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{env, fs, io};

use serde::Deserialize;

use crate::substitute::Substitutions;

/// Substitutions that ship with better-say. Users can override any of these,
/// or turn them all off with `defaults = false`.
pub const DEFAULTS: &[(&str, &str)] = &[
    ("id", "I D"),
    ("ids", "I Ds"),
    ("uuid", "U U I D"),
    ("uuids", "U U I Ds"),
    ("e.g.", "for example"),
    ("i.e.", "that is"),
    ("here's", "here is"),
    ("into", "in to"),
    ("git", "ghit"),
    ("gitignore", "ghit ignore"),
    ("github", "Ghit Hub"),
    ("cwd", "current working directory"),
    ("api", "A P I"),
    ("apis", "A P Is"),
    ("ascii", "aski"),
    ("kubernetes", "koober-neteez"),
    ("k8s", "koober-neteez"),
    ("i18n", "internationalization"),
    ("json", "Jason"),
    ("database", "daytabase"),
    ("databases", "daytabases"),
    ("subagent", "sub agent"),
    ("subagents", "sub agents"),
    ("(a)", "(A)"),
];

/// Defaults that also match inside a word: "OpenAPI" -> "Open A P I".
const WITHIN_WORDS: &[&str] = &["api"];

pub const EXAMPLE: &str = r#"# better-say configuration
#
# Each entry replaces a whole word or phrase (case-insensitive) before the
# text is spoken. Keys can contain punctuation or spaces, e.g. "e.g." or
# "vs code". User entries override the built-in defaults.

# Set to false to ignore the built-in substitutions.
defaults = true

# "siri:<name>" uses that Siri voice (see `better-say --siri-voices`),
# downloading it the first time if needed; the default is "siri:Leona".
# "siri" uses an installed Siri voice for your language, "system" uses say's
# default voice, and anything else is passed to say as a voice name, e.g.
# "Daniel". A voice given with -v on the command line wins.
voice = "siri:Leona"

[substitutions]
# id = "I D"
# kubectl = "cube control"
# nginx = "engine x"
"#;

pub struct Config {
    pub substitutions: Substitutions,
    /// The voice to use when none is given with `-v`; `None` means say's
    /// default voice.
    pub voice: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    #[serde(default = "default_true")]
    defaults: bool,
    #[serde(default = "default_voice")]
    voice: String,
    #[serde(default)]
    substitutions: BTreeMap<String, String>,
}

fn default_true() -> bool {
    true
}

fn default_voice() -> String {
    "siri:Leona".to_string()
}

/// `$BETTER_SAY_CONFIG` if set, otherwise `~/.better-say.toml`.
pub fn path() -> Option<PathBuf> {
    if let Some(p) = env::var_os("BETTER_SAY_CONFIG") {
        return Some(PathBuf::from(p));
    }
    env::home_dir().map(|home| home.join(".better-say.toml"))
}

pub fn load() -> Result<Config, String> {
    let contents = match path() {
        Some(p) => match fs::read_to_string(&p) {
            Ok(s) => Some((p, s)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        },
        None => None,
    };

    match contents {
        Some((p, s)) => parse(&s).map_err(|e| format!("{}: {e}", p.display())),
        None => parse(""),
    }
}

fn parse(s: &str) -> Result<Config, String> {
    let file: ConfigFile = toml::from_str(s).map_err(|e| e.to_string())?;

    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    if file.defaults {
        for (k, v) in DEFAULTS {
            merged.insert(k.to_lowercase(), v.to_string());
        }
    }
    for (k, v) in file.substitutions {
        merged.insert(k.to_lowercase(), v);
    }

    Ok(Config {
        substitutions: Substitutions::new(merged)
            .within_words(WITHIN_WORDS.iter().filter(|_| file.defaults)),
        voice: match file.voice.as_str() {
            "system" => None,
            _ => Some(file.voice),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_uses_defaults() {
        let s = parse("").unwrap().substitutions;
        assert_eq!(s.apply("my id"), "my I D");
        assert_eq!(s.apply("Here's one"), "Here is one");
        assert_eq!(s.apply("look into it"), "look in to it");
        assert_eq!(s.apply("the OpenAPI spec"), "the Open A P I spec");
        assert_eq!(
            s.apply("k8s and Kubernetes"),
            "koober-neteez and Koober-neteez"
        );
        assert_eq!(s.apply("ASCII i18n"), "Aski internationalization");
        assert_eq!(s.apply("parse the JSON"), "parse the Jason");
        assert_eq!(
            s.apply("Database and databases"),
            "Daytabase and daytabases"
        );
        assert_eq!(
            s.apply("GitHub, github and GITHUB's"),
            "Ghit Hub, Ghit Hub and Ghit Hub's"
        );
        assert_eq!(
            s.apply("a Subagent spawns subagents"),
            "a Sub agent spawns sub agents"
        );
        assert_eq!(s.apply("(a) one, (b) two"), "(A) one, (b) two");
    }

    #[test]
    fn default_api_matches_inside_words_but_not_rapid() {
        let s = parse("").unwrap().substitutions;
        assert_eq!(s.apply("OpenAPI"), "Open A P I");
        assert_eq!(s.apply("APIKey"), "A P I Key");
        assert_eq!(s.apply("a rapid fix"), "a rapid fix");
    }

    #[test]
    fn user_entries_add_to_and_override_defaults() {
        let s = parse("[substitutions]\nID = \"identifier\"\nnginx = \"engine x\"\n")
            .unwrap()
            .substitutions;
        assert_eq!(s.apply("nginx id e.g."), "engine x identifier for example");
    }

    #[test]
    fn defaults_can_be_disabled() {
        let s = parse("defaults = false\n[substitutions]\nnginx = \"engine x\"\n")
            .unwrap()
            .substitutions;
        assert_eq!(s.apply("nginx id OpenAPI"), "engine x id OpenAPI");
    }

    #[test]
    fn voice_defaults_to_leona() {
        assert_eq!(parse("").unwrap().voice.as_deref(), Some("siri:Leona"));
        assert_eq!(parse("voice = \"system\"").unwrap().voice, None);
        assert_eq!(
            parse("voice = \"Daniel\"").unwrap().voice.as_deref(),
            Some("Daniel")
        );
    }

    #[test]
    fn example_config_is_valid() {
        parse(EXAMPLE).unwrap();
    }

    #[test]
    fn rejects_unknown_keys() {
        assert!(parse("substitution = 1\n").is_err());
    }
}
