mod args;
mod authors;
mod caf;
mod config;
mod git;
mod hashes;
mod heteronyms;
mod links;
mod numbers;
mod pauses;
mod ranges;
mod siri;
mod siri_service;
mod ssml;
mod substitute;

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, ExitCode, ExitStatus, Stdio};
use std::{env, fs};

use args::{Command, Input, SayOptions};

const HELP: &str = "\
better-say: a drop-in replacement for macOS `say` that fixes pronunciation

Usage: better-say [say options] [-f file | string ...]

Links are read as a short description, e.g. \"here's a link to P R 988\" for
a GitHub pull request; ranges like 1..10 as \"1 to 10\"; numbers like 5s as
seconds and 403s as a plural; \"no 429\" as the word no rather than
\"number\"; \"live\" as in \"we're live\" unless it's the verb, as in \"we live\" or
\"where does it live?\"; underscores as spaces; and commit hashes and UUIDs by their start, e.g.
\"commit starting with A 2 1\". In a git repository, commit authors' handles
(e.g. Dan2552) are read as their first names. Then words are replaced (whole word,
case-insensitive) using the built-in defaults plus your own entries in
~/.better-say.toml (or $BETTER_SAY_CONFIG), and the text is spoken with a Siri voice: Leona, unless
you choose another with -v siri:<name> or voice = \"siri:<name>\" in the
config. A Siri voice that isn't installed is downloaded the first time it's
used. Speech is 20% faster than say's normal rate (210 words per minute rather
than 175); change it with -r or rate = <words per minute> in the config. All
of say's options are supported; see `man say`.

The Siri voice supports -r and -o (.aiff, .aifc, .wav, .caf or .m4a). Other
say options, or -v <voice>, use say's own voices instead. Set
voice = \"system\" in the config to always use say's default voice.

Extra options:
  --dry-run       Print the text that would be spoken instead of speaking it
  --siri-voices   List Siri voices, installed and available to download
  --download-voice <name>
                  Download a Siri voice, e.g. --download-voice Arthur
  --remove-voice <name>
                  Remove a voice downloaded with --download-voice
  --init-config   Write an example config file
  --config-path   Print the config file location
  -h, --help      Show this help
";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("better-say: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let raw: Vec<OsString> = env::args_os().skip(1).collect();

    match args::parse(raw.clone())? {
        Command::Help => print!("{HELP}"),
        Command::ConfigPath => println!("{}", config_path()?.display()),
        Command::InitConfig => {
            let path = config_path()?;
            if path.exists() {
                return Err(format!("{} already exists", path.display()));
            }
            fs::write(&path, config::EXAMPLE).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("Wrote {}", path.display());
        }
        Command::SiriVoices => {
            let listed = siri::list()?;
            for l in &listed {
                let status = match (l.installed, l.ours, l.size) {
                    (true, true, _) => "installed (by better-say)".to_string(),
                    (true, false, _) => "installed".to_string(),
                    (false, true, Some(_)) => "downloading".to_string(),
                    (false, true, None) => "requested, but not downloadable".to_string(),
                    (false, false, size) => size.map(siri::megabytes).unwrap_or_default(),
                };
                let name = format!("siri:{}", l.voice.name);
                let line = format!("{:<8} {name:<16} {status}", l.voice.language);
                println!("{}", line.trim_end());
            }
            if listed.iter().any(|l| !l.installed) {
                eprintln!("\nDownload one with: better-say --download-voice <name>");
            }
        }
        Command::DownloadVoice(name) => siri::download(&name)?,
        Command::RemoveVoice(name) => siri::remove(&name)?,
        Command::Passthrough => {
            let err = tool("say").args(raw).exec();
            return Err(format!("failed to run say: {err}"));
        }
        Command::Speak {
            options,
            input,
            dry_run,
        } => {
            let config = config::load()?;
            let voice = options.voice.clone().or(config.voice);
            let options = SayOptions {
                rate: options.rate.or_else(|| Some(config.rate.to_string())),
                ..options
            };
            let repo = git::Repo::find();
            let authors = repo
                .as_ref()
                .map(|repo| authors::substitutions(&repo.authors()));
            let out = |text: &str| {
                // Underscores join words, so "my_token_id" is read as "my token
                // id" and the other rules see its words.
                let text = links::describe(text).replace('_', " ");
                let text = numbers::spell_no(&hashes::describe_uuids(&numbers::describe(
                    &ranges::describe(&text),
                )));
                let mut text = describe_commits(&text, repo.as_ref());
                if let Some(authors) = &authors {
                    text = authors.apply(&text);
                }
                if config.heteronyms {
                    text = heteronyms::spell(&text);
                }
                let text = config.substitutions.apply(&pauses::add(&text));
                if dry_run {
                    println!("{text}");
                    Ok(ExitCode::SUCCESS)
                } else {
                    speak(&options, voice.as_deref(), &text)
                }
            };

            return match input {
                Input::Words(words) => out(&words.join(" ")),
                Input::File(path) => {
                    out(&fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?)
                }
                // say speaks a terminal's input line by line as it's typed.
                Input::Stdin if io::stdin().is_terminal() => {
                    for line in io::stdin().lock().lines() {
                        let line = line.map_err(|e| e.to_string())?;
                        let code = out(&line)?;
                        if code != ExitCode::SUCCESS {
                            return Ok(code);
                        }
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Input::Stdin => {
                    let mut text = String::new();
                    io::stdin()
                        .read_to_string(&mut text)
                        .map_err(|e| e.to_string())?;
                    out(&text)
                }
            };
        }
    }

    Ok(ExitCode::SUCCESS)
}

/// A full hash is always read as a commit, but an abbreviated one only inside
/// a repository where git knows it.
fn describe_commits(text: &str, repo: Option<&git::Repo>) -> String {
    let known = repo
        .map(|repo| repo.commits(&hashes::candidates(text)))
        .unwrap_or_default();
    hashes::describe_commits(text, |hash| hash.len() == 40 || known.contains(hash))
}

fn config_path() -> Result<std::path::PathBuf, String> {
    config::path().ok_or_else(|| "could not determine home directory".to_string())
}

/// A macOS tool from /usr/bin. Tests point `$BETTER_SAY_TOOLS_DIR` at fakes.
pub fn tool(name: &str) -> process::Command {
    let dir = env::var_os("BETTER_SAY_TOOLS_DIR").unwrap_or_else(|| "/usr/bin".into());
    process::Command::new(Path::new(&dir).join(name))
}

pub fn exit_code(status: ExitStatus) -> ExitCode {
    match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(code as u8),
        None => ExitCode::FAILURE,
    }
}

fn speak(options: &SayOptions, voice: Option<&str>, text: &str) -> Result<ExitCode, String> {
    let Some(voice) = voice.filter(|v| siri::is_siri(v)) else {
        return say(options, voice, text);
    };

    if !options.other.is_empty() {
        let other: Vec<_> = options.other.iter().map(|a| a.to_string_lossy()).collect();
        eprintln!(
            "better-say: the Siri voice doesn't support {}; using say's default voice",
            other.join(" ")
        );
        return say(options, None, text);
    }

    match siri::speak(
        text,
        voice,
        options.rate.as_deref(),
        options.output.as_deref(),
    ) {
        Ok(code) => Ok(code),
        Err(siri::Error::Other(e)) => Err(e),
        Err(siri::Error::Unavailable(why)) => {
            eprintln!("better-say: {why}; using say's default voice");
            say(options, None, text)
        }
    }
}

fn say(options: &SayOptions, voice: Option<&str>, text: &str) -> Result<ExitCode, String> {
    let options = SayOptions {
        voice: voice.map(String::from),
        ..options.clone()
    };
    let mut child = tool("say")
        .args(options.to_say_args())
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run say: {e}"))?;

    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(text.as_bytes())
        .map_err(|e| format!("failed to send text to say: {e}"))?;

    let status = child.wait().map_err(|e| e.to_string())?;
    Ok(exit_code(status))
}
