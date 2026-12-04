use std::ffi::OsString;
use std::path::PathBuf;

/// Where the text to speak comes from.
#[derive(Debug, PartialEq)]
pub enum Input {
    Words(Vec<String>),
    File(PathBuf),
    Stdin,
}

/// The `say` options that affect how text is spoken. Options better-say
/// doesn't need to understand are kept in `other` and forwarded untouched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SayOptions {
    pub voice: Option<String>,
    pub rate: Option<String>,
    pub output: Option<String>,
    pub other: Vec<OsString>,
}

impl SayOptions {
    pub fn to_say_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        for (flag, value) in [
            ("-v", &self.voice),
            ("-r", &self.rate),
            ("-o", &self.output),
        ] {
            if let Some(v) = value {
                args.push(flag.into());
                args.push(v.into());
            }
        }
        args.extend(self.other.iter().cloned());
        args
    }
}

/// What better-say should do once the arguments are parsed.
#[derive(Debug, PartialEq)]
pub enum Command {
    Speak {
        options: SayOptions,
        input: Input,
        dry_run: bool,
    },
    /// A `say` query such as `-v '?'` that speaks nothing: hand over as-is.
    Passthrough,
    Help,
    ConfigPath,
    InitConfig,
    SiriVoices,
    DownloadVoice(String),
    RemoveVoice(String),
}

// say's options that take a value, short and long forms.
const SHORT_WITH_VALUE: &[char] = &['v', 'r', 'o', 'n', 'a', 'f'];
const LONG_WITH_VALUE: &[&str] = &[
    "voice",
    "rate",
    "output-file",
    "network-send",
    "audio-device",
    "input-file",
    "file-format",
    "data-format",
    "channels",
    "bit-rate",
    "quality",
];

pub fn parse(args: Vec<OsString>) -> Result<Command, String> {
    let mut options = SayOptions::default();
    let mut words = Vec::new();
    let mut file = None;
    let mut dry_run = false;
    let mut query = false;

    let mut args = args.into_iter().map(|a| a.to_string_lossy().into_owned());

    while let Some(arg) = args.next() {
        if arg == "--" {
            words.extend(args.by_ref());
            break;
        }

        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };

            match name {
                "help" => return Ok(Command::Help),
                "config-path" => return Ok(Command::ConfigPath),
                "init-config" => return Ok(Command::InitConfig),
                "siri-voices" => return Ok(Command::SiriVoices),
                "download-voice" | "remove-voice" => {
                    let voice = match inline {
                        Some(v) => v,
                        None => args
                            .next()
                            .ok_or(format!("option --{name} requires a voice name"))?,
                    };
                    return Ok(if name == "download-voice" {
                        Command::DownloadVoice(voice)
                    } else {
                        Command::RemoveVoice(voice)
                    });
                }
                "dry-run" => dry_run = true,
                _ if LONG_WITH_VALUE.contains(&name) => {
                    let value = match inline {
                        Some(v) => v,
                        None => args
                            .next()
                            .ok_or(format!("option --{name} requires a value"))?,
                    };
                    query |= value == "?";
                    match name {
                        "voice" => options.voice = Some(value),
                        "rate" => options.rate = Some(value),
                        "output-file" => options.output = Some(value),
                        "input-file" => file = Some(value),
                        _ => options.other.push(format!("--{name}={value}").into()),
                    }
                }
                // --progress, --interactive[=markup] and anything newer say
                // learns go straight through.
                _ => options.other.push(arg.into()),
            }
            continue;
        }

        if arg.len() > 1 && arg.starts_with('-') {
            for (idx, flag) in arg[1..].char_indices() {
                if SHORT_WITH_VALUE.contains(&flag) {
                    let rest = &arg[1 + idx + flag.len_utf8()..];
                    let value = if rest.is_empty() {
                        args.next()
                            .ok_or(format!("option -{flag} requires a value"))?
                    } else {
                        rest.to_string()
                    };
                    query |= value == "?";
                    match flag {
                        'v' => options.voice = Some(value),
                        'r' => options.rate = Some(value),
                        'o' => options.output = Some(value),
                        'f' => file = Some(value),
                        _ => {
                            options.other.push(format!("-{flag}").into());
                            options.other.push(value.into());
                        }
                    }
                    break;
                }
                if flag == 'h' {
                    return Ok(Command::Help);
                }
                options.other.push(format!("-{flag}").into());
            }
            continue;
        }

        words.push(arg);
    }

    if query {
        return Ok(Command::Passthrough);
    }

    let input = match file {
        Some(f) if f == "-" => Input::Stdin,
        Some(f) => Input::File(f.into()),
        None if words.is_empty() => Input::Stdin,
        None => Input::Words(words),
    };

    Ok(Command::Speak {
        options,
        input,
        dry_run,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from).collect()).unwrap()
    }

    /// The args that would be forwarded to `say`, and where the text comes from.
    fn speak(args: &[&str]) -> (Vec<String>, Input) {
        let Command::Speak { options, input, .. } = run(args) else {
            panic!("expected Speak for {args:?}");
        };
        let say_args = options
            .to_say_args()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        (say_args, input)
    }

    fn words(w: &[&str]) -> Input {
        Input::Words(w.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn plain_words() {
        assert_eq!(speak(&["hello", "id"]), (vec![], words(&["hello", "id"])));
    }

    #[test]
    fn options_anywhere_like_say() {
        assert_eq!(
            speak(&["hello", "-v", "Alex", "world", "--rate=300", "-a", "2"]),
            (
                vec![
                    "-v".into(),
                    "Alex".into(),
                    "-r".into(),
                    "300".into(),
                    "-a".into(),
                    "2".into()
                ],
                words(&["hello", "world"])
            )
        );
    }

    #[test]
    fn voice_rate_and_output_are_understood() {
        let Command::Speak { options, .. } =
            run(&["--voice", "Alex", "-r300", "--output-file=x.m4a", "hi"])
        else {
            panic!()
        };
        assert_eq!(options.voice.as_deref(), Some("Alex"));
        assert_eq!(options.rate.as_deref(), Some("300"));
        assert_eq!(options.output.as_deref(), Some("x.m4a"));
        assert!(options.other.is_empty());
    }

    #[test]
    fn attached_and_clustered_short_options() {
        assert_eq!(
            speak(&["-vAlex", "-ir", "200", "hi"]),
            (
                vec![
                    "-v".into(),
                    "Alex".into(),
                    "-r".into(),
                    "200".into(),
                    "-i".into()
                ],
                words(&["hi"])
            )
        );
    }

    #[test]
    fn other_long_options_pass_through() {
        assert_eq!(
            speak(&["--progress", "--interactive=green", "--channels", "2", "hi"]),
            (
                vec![
                    "--progress".into(),
                    "--interactive=green".into(),
                    "--channels=2".into()
                ],
                words(&["hi"])
            )
        );
    }

    #[test]
    fn input_file_is_read_by_us() {
        assert_eq!(
            speak(&["-f", "notes.txt"]),
            (vec![], Input::File("notes.txt".into()))
        );
        assert_eq!(
            speak(&["--input-file=notes.txt"]),
            (vec![], Input::File("notes.txt".into()))
        );
        assert_eq!(speak(&["-f", "-"]), (vec![], Input::Stdin));
    }

    #[test]
    fn no_text_means_stdin() {
        assert_eq!(speak(&["-v", "Alex"]).1, Input::Stdin);
    }

    #[test]
    fn double_dash_ends_options() {
        assert_eq!(
            speak(&["--", "-v", "is", "a", "flag"]),
            (vec![], words(&["-v", "is", "a", "flag"]))
        );
    }

    #[test]
    fn queries_are_passed_through() {
        assert_eq!(run(&["-v", "?"]), Command::Passthrough);
        assert_eq!(run(&["--file-format=?"]), Command::Passthrough);
    }

    #[test]
    fn own_options() {
        assert_eq!(run(&["--help"]), Command::Help);
        assert_eq!(run(&["--config-path"]), Command::ConfigPath);
        assert_eq!(run(&["--init-config"]), Command::InitConfig);
        assert_eq!(run(&["--siri-voices"]), Command::SiriVoices);
        assert_eq!(
            run(&["--download-voice", "Arthur"]),
            Command::DownloadVoice("Arthur".into())
        );
        assert_eq!(
            run(&["--remove-voice=Arthur"]),
            Command::RemoveVoice("Arthur".into())
        );
        assert!(matches!(
            run(&["--dry-run", "hi"]),
            Command::Speak { dry_run: true, .. }
        ));
    }

    #[test]
    fn missing_value_is_an_error() {
        assert!(parse(vec!["-v".into()]).is_err());
        assert!(parse(vec!["--rate".into()]).is_err());
    }
}
