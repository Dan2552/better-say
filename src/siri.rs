use std::io::Write;
use std::path::PathBuf;
use std::process::{self, ExitCode};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use crate::siri_service::{
    self, Audio, Chunk, Downloads, Offered, PCM_16_MONO_48K, Service, Voice,
};
use crate::{caf, exit_code, ssml, tool};

/// `say`'s default speaking rate, used to turn `-r <words per minute>` into
/// a multiple of the Siri voice's normal rate.
const DEFAULT_WPM: f32 = 175.0;

pub enum Error {
    /// Siri voices can't be used here; the message says why.
    Unavailable(String),
    Other(String),
}

impl From<String> for Error {
    fn from(e: String) -> Self {
        Error::Other(e)
    }
}

/// Is `voice` a request for a Siri voice: "siri" for the one matching your
/// language, or "siri:<name>" for a specific one, e.g. "siri:Martha".
pub fn is_siri(voice: &str) -> bool {
    let voice = voice.to_ascii_lowercase();
    voice == "siri" || voice.starts_with("siri:")
}

/// Speaks `text` with a Siri voice, or writes it to `output` like `say -o`.
pub fn speak(
    text: &str,
    voice: &str,
    rate: Option<&str>,
    output: Option<&str>,
) -> Result<ExitCode, Error> {
    let rate = rate
        .map(|r| match r.parse::<f32>() {
            Ok(wpm) if wpm > 0.0 => Ok(wpm / DEFAULT_WPM),
            _ => Err(format!("invalid rate: {r}")),
        })
        .transpose()?;
    let output = output.map(output_target).transpose()?;

    let backend = backend()?;
    let voices = backend.voices().map_err(Error::Unavailable)?;
    let wanted = voice.get(5..).filter(|_| voice.len() > 5);
    let voice = match (pick(&voices, wanted, &preferred_languages()), wanted) {
        (Some(voice), _) => voice.clone(),
        // A named voice that isn't installed yet is downloaded on first use.
        (None, Some(name)) => {
            install(&*backend, name, Duration::from_secs(10 * 60))
                .map_err(Error::Unavailable)?
                .0
        }
        (None, None) => return Err(Error::Unavailable("no Siri voice is installed".into())),
    };

    let ssml = ssml::from_say_text(text);
    let Some((path, format)) = output else {
        backend.speak(&voice, &ssml, rate)?;
        return Ok(ExitCode::SUCCESS);
    };

    let audio = backend.synthesize(&voice, &ssml, rate)?;
    let rendered = TempFile(env::temp_dir().join(format!("better-say-{}.caf", process::id())));
    caf::write(&rendered.0, &audio)?;
    let status = tool("afconvert")
        .args(format)
        .arg(&rendered.0)
        .arg(&path)
        .status()
        .map_err(|e| format!("failed to run afconvert: {e}"))?;
    Ok(exit_code(status))
}

/// A Siri voice offered for the user's languages, for `--siri-voices`.
#[derive(Debug, PartialEq)]
pub struct Listed {
    pub voice: Voice,
    pub installed: bool,
    /// Downloaded by better-say (as opposed to by Siri or Spoken Content).
    pub ours: bool,
    /// Download size in bytes, if it can be downloaded.
    pub size: Option<u64>,
}

/// Installed voices, plus downloadable ones in the user's languages (any
/// accent: English covers en-GB, en-US, en-AU and so on).
pub fn list() -> Result<Vec<Listed>, String> {
    let backend = backend().map_err(message)?;
    let offered = in_languages(backend.available()?, &preferred_languages());
    Ok(merge(backend.voices()?, offered, backend.subscribed()?))
}

fn in_languages(offered: Vec<Offered>, preferred: &[String]) -> Vec<Offered> {
    offered
        .into_iter()
        .filter(|o| {
            preferred
                .iter()
                .any(|l| primary(l) == primary(&o.voice.language))
        })
        .collect()
}

fn primary(language: &str) -> String {
    language
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Asks macOS to download a Siri voice, then waits for it.
pub fn download(name: &str) -> Result<(), String> {
    let backend = backend().map_err(message)?;
    let (voice, already) = install(&*backend, name, Duration::from_secs(30 * 60))?;
    if already {
        println!("siri:{} is installed", voice.name);
    } else {
        println!("Installed siri:{}", voice.name);
    }
    Ok(())
}

/// Makes sure the voice called `name` is installed and subscribed to,
/// downloading it if needed (with progress dots on stderr). Returns the
/// installed voice and whether it was already installed.
fn install(backend: &dyn Backend, name: &str, timeout: Duration) -> Result<(Voice, bool), String> {
    let listed = merge(
        backend.voices()?,
        backend.available()?,
        backend.subscribed()?,
    );
    let voice = find(&listed, name)?;
    if !voice.installed && voice.size.is_none() {
        return Err(format!(
            "siri:{} can't be downloaded on this Mac",
            voice.voice.name
        ));
    }

    // Subscribing even to an installed voice stops macOS deleting it if
    // whatever installed it (such as Siri) stops using it.
    if !voice.ours {
        let mut subscribed = backend.subscribed()?;
        subscribed.push(Voice {
            language: voice.voice.language.clone(),
            name: catalog_name(&voice.voice.name),
        });
        backend.subscribe(&subscribed)?;
    }
    if voice.installed {
        return Ok((voice.voice.clone(), true));
    }

    eprint!(
        "better-say: downloading siri:{} ({})",
        voice.voice.name,
        voice.size.map_or("about 300 MB".into(), megabytes)
    );
    let started = Instant::now();
    loop {
        if let Some(installed) = backend
            .voices()?
            .into_iter()
            .find(|v| same(v, &voice.voice))
        {
            eprintln!();
            return Ok((installed, false));
        }
        if started.elapsed() > timeout {
            eprintln!();
            return Err(format!(
                "siri:{} still isn't ready; macOS will keep downloading it in the background",
                voice.voice.name
            ));
        }
        eprint!(".");
        let _ = io::stderr().flush();
        thread::sleep(backend.poll_interval());
    }
}

/// Withdraws better-say's request for a voice; macOS deletes it later unless
/// something else (such as Siri) still uses it.
pub fn remove(name: &str) -> Result<(), String> {
    let backend = backend().map_err(message)?;
    let subscribed = backend.subscribed()?;
    let listed = merge(backend.voices()?, backend.available()?, subscribed.clone());
    let voice = find(&listed, name)?;
    if !voice.ours {
        return Err(format!(
            "siri:{} wasn't downloaded by better-say, so it can't be removed here",
            voice.voice.name
        ));
    }
    let rest: Vec<_> = subscribed
        .into_iter()
        .filter(|v| !same(v, &voice.voice))
        .collect();
    backend.subscribe(&rest)?;
    println!(
        "Removed siri:{}; macOS will delete it unless something else uses it",
        voice.voice.name
    );
    Ok(())
}

fn message(e: Error) -> String {
    match e {
        Error::Unavailable(e) | Error::Other(e) => e,
    }
}

fn same(a: &Voice, b: &Voice) -> bool {
    a.language.eq_ignore_ascii_case(&b.language) && a.name.eq_ignore_ascii_case(&b.name)
}

/// Combines installed, downloadable and subscribed voices into one list,
/// using the installed voice's spelling of names ("Martha", not "martha").
fn merge(installed: Vec<Voice>, offered: Vec<Offered>, subscribed: Vec<Voice>) -> Vec<Listed> {
    let mut listed: Vec<Listed> = installed
        .into_iter()
        .map(|voice| Listed {
            voice,
            installed: true,
            ours: false,
            size: None,
        })
        .collect();
    let offered = offered.into_iter().map(|o| (o.voice, Some(o.size)));
    let subscribed_only = subscribed.iter().cloned().map(|v| (v, None));
    for (mut voice, size) in offered.chain(subscribed_only) {
        match listed.iter_mut().find(|l| same(&l.voice, &voice)) {
            Some(l) => l.size = l.size.or(size),
            None => {
                voice.name = capitalize(&voice.name);
                listed.push(Listed {
                    voice,
                    installed: false,
                    ours: false,
                    size,
                });
            }
        }
    }
    for l in &mut listed {
        l.ours = subscribed.iter().any(|v| same(v, &l.voice));
    }
    listed.sort_by(|a, b| {
        (&a.voice.language, &a.voice.name).cmp(&(&b.voice.language, &b.voice.name))
    });
    listed
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes + 500_000) / 1_000_000)
}

/// The spelling sirittsd's catalog uses: "martha", but "en-US-F".
fn catalog_name(name: &str) -> String {
    if name.chars().all(|c| c.is_ascii_alphabetic()) {
        name.to_ascii_lowercase()
    } else {
        name.to_string()
    }
}

fn capitalize(name: &str) -> String {
    if !name.chars().all(|c| c.is_ascii_lowercase()) {
        return name.to_string();
    }
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

fn find<'a>(listed: &'a [Listed], name: &str) -> Result<&'a Listed, String> {
    let name = name.strip_prefix("siri:").unwrap_or(name);
    let matches: Vec<_> = listed
        .iter()
        .filter(|l| l.voice.name.eq_ignore_ascii_case(name))
        .collect();
    match matches[..] {
        [one] => Ok(one),
        [] => Err(format!(
            "no Siri voice named {name}; see `better-say --siri-voices`"
        )),
        _ => Err(format!("more than one Siri voice is named {name}")),
    }
}

/// The voice named `wanted`, or else the best match for the user's
/// preferred languages, or else any voice.
fn pick<'a>(voices: &'a [Voice], wanted: Option<&str>, preferred: &[String]) -> Option<&'a Voice> {
    if let Some(name) = wanted {
        return voices.iter().find(|v| v.name.eq_ignore_ascii_case(name));
    }
    let primary = |lang: &str| {
        lang.split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    for lang in preferred {
        if let Some(v) = voices
            .iter()
            .find(|v| v.language.eq_ignore_ascii_case(lang))
        {
            return Some(v);
        }
    }
    for lang in preferred {
        if let Some(v) = voices
            .iter()
            .find(|v| primary(&v.language) == primary(lang))
        {
            return Some(v);
        }
    }
    voices.first()
}

fn preferred_languages() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages()
        .iter()
        .map(|l| l.to_string())
        .collect()
}

/// Where to write `say -o <path>` output, and the afconvert flags for its
/// format. Like say, a path without an extension gets ".aiff".
fn output_target(path: &str) -> Result<(PathBuf, [&'static str; 4]), String> {
    let mut path = PathBuf::from(path);
    let ext = match path.extension() {
        Some(ext) => ext.to_string_lossy().to_lowercase(),
        None => {
            path.set_extension("aiff");
            "aiff".to_string()
        }
    };
    let format = match ext.as_str() {
        "aiff" | "aif" => ["-f", "AIFF", "-d", "BEI16"],
        "aifc" => ["-f", "AIFC", "-d", "BEI16"],
        "wav" => ["-f", "WAVE", "-d", "LEI16"],
        "caf" => ["-f", "caff", "-d", "LEI16"],
        "m4a" => ["-f", "m4af", "-d", "aac"],
        _ => {
            return Err(format!(
                "can't write .{ext} with the Siri voice; use .aiff, .aifc, .wav, .caf or .m4a"
            ));
        }
    };
    Ok((path, format))
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

trait Backend {
    /// Installed voices.
    fn voices(&self) -> Result<Vec<Voice>, String>;
    /// Voices that can be downloaded, in any language.
    fn available(&self) -> Result<Vec<Offered>, String>;
    /// Voices better-say has asked to be downloaded.
    fn subscribed(&self) -> Result<Vec<Voice>, String>;
    fn subscribe(&self, voices: &[Voice]) -> Result<(), String>;
    fn poll_interval(&self) -> Duration {
        Duration::from_secs(2)
    }
    fn speak(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<(), String>;
    fn synthesize(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<Audio, String>;
}

impl Backend for Service {
    fn voices(&self) -> Result<Vec<Voice>, String> {
        Service::voices(self)
    }
    fn available(&self) -> Result<Vec<Offered>, String> {
        siri_service::downloadable()
    }
    fn subscribed(&self) -> Result<Vec<Voice>, String> {
        Downloads::connect()?.subscribed()
    }
    fn subscribe(&self, voices: &[Voice]) -> Result<(), String> {
        Downloads::connect()?.subscribe(voices)
    }
    fn speak(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<(), String> {
        Service::speak(self, voice, text, rate)
    }
    fn synthesize(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<Audio, String> {
        Service::synthesize(self, voice, text, rate)
    }
}

/// Tests set `$BETTER_SAY_FAKE_SIRI` to a directory standing in for the
/// daemon. Voices are listed one per line as "<language> <name>" in its
/// `voices` (installed), `available` and `subscribed` files; subscribing
/// "downloads" instantly; speech requests are recorded in `siri.request`.
fn backend() -> Result<Box<dyn Backend>, Error> {
    match env::var_os("BETTER_SAY_FAKE_SIRI") {
        Some(dir) => Ok(Box::new(Fake(dir.into()))),
        None => Ok(Box::new(Service::connect().map_err(Error::Unavailable)?)),
    }
}

struct Fake(PathBuf);

impl Fake {
    fn record(
        &self,
        kind: &str,
        voice: &Voice,
        text: &str,
        rate: Option<f32>,
    ) -> Result<(), String> {
        let rate = rate.map(|r| r.to_string()).unwrap_or_default();
        fs::write(
            self.0.join("siri.request"),
            format!("{kind}\n{} {}\n{rate}\n{text}", voice.language, voice.name),
        )
        .map_err(|e| e.to_string())
    }
}

impl Fake {
    fn read(&self, file: &str) -> Vec<Voice> {
        let list = fs::read_to_string(self.0.join(file)).unwrap_or_default();
        list.lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(language, name)| Voice {
                language: language.into(),
                name: name.into(),
            })
            .collect()
    }

    fn write(&self, file: &str, voices: &[Voice]) -> Result<(), String> {
        let lines: Vec<_> = voices
            .iter()
            .map(|v| format!("{} {}\n", v.language, v.name))
            .collect();
        fs::write(self.0.join(file), lines.concat()).map_err(|e| e.to_string())
    }
}

impl Backend for Fake {
    fn voices(&self) -> Result<Vec<Voice>, String> {
        Ok(self.read("voices"))
    }
    fn available(&self) -> Result<Vec<Offered>, String> {
        Ok(self
            .read("available")
            .into_iter()
            .map(|voice| Offered {
                voice,
                size: 300_000_000,
            })
            .collect())
    }
    fn subscribed(&self) -> Result<Vec<Voice>, String> {
        Ok(self.read("subscribed"))
    }
    fn subscribe(&self, voices: &[Voice]) -> Result<(), String> {
        self.write("subscribed", voices)?;
        let mut installed = self.read("voices");
        for v in voices {
            if !installed.iter().any(|i| same(i, v)) {
                installed.push(Voice {
                    language: v.language.clone(),
                    name: capitalize(&v.name),
                });
            }
        }
        self.write("voices", &installed)
    }
    fn poll_interval(&self) -> Duration {
        Duration::from_millis(10)
    }
    fn speak(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<(), String> {
        self.record("speak", voice, text, rate)
    }
    fn synthesize(&self, voice: &Voice, text: &str, rate: Option<f32>) -> Result<Audio, String> {
        self.record("synthesize", voice, text, rate)?;
        Ok(Audio {
            format: Some(PCM_16_MONO_48K),
            chunks: vec![Chunk {
                data: vec![0; 960],
                packets: vec![],
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(language: &str, name: &str) -> Voice {
        Voice {
            language: language.into(),
            name: name.into(),
        }
    }

    fn offered(language: &str, name: &str, size: u64) -> Offered {
        Offered {
            voice: voice(language, name),
            size,
        }
    }

    #[test]
    fn lists_voices_in_preferred_languages_any_accent() {
        let all = vec![
            offered("en-AU", "Catherine", 1),
            offered("fr-FR", "Marie", 1),
        ];
        let kept = in_languages(all, &langs(&["en-GB"]));
        assert_eq!(kept, [offered("en-AU", "Catherine", 1)]);
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(megabytes(286_719_730), "287 MB");
    }

    fn langs(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn recognises_siri_voices() {
        assert!(is_siri("siri"));
        assert!(is_siri("Siri"));
        assert!(is_siri("siri:Martha"));
        assert!(!is_siri("Daniel"));
        assert!(!is_siri("sirius"));
    }

    #[test]
    fn picks_voice_by_name() {
        let voices = [voice("en-GB", "Martha"), voice("en-US", "Quinn")];
        assert_eq!(
            pick(&voices, Some("quinn"), &langs(&["en-GB"])),
            Some(&voices[1])
        );
        assert_eq!(pick(&voices, Some("Arthur"), &langs(&["en-GB"])), None);
    }

    #[test]
    fn picks_voice_by_preferred_language() {
        let voices = [
            voice("en-US", "Quinn"),
            voice("en-GB", "Martha"),
            voice("fr-FR", "Marie"),
        ];
        assert_eq!(
            pick(&voices, None, &langs(&["en-GB", "fr-FR"])),
            Some(&voices[1])
        );
        assert_eq!(pick(&voices, None, &langs(&["fr-CA"])), Some(&voices[2]));
        assert_eq!(pick(&voices, None, &langs(&["de-DE"])), Some(&voices[0]));
        assert_eq!(pick(&[], None, &langs(&["en-GB"])), None);
    }

    #[test]
    fn merges_installed_available_and_subscribed_voices() {
        let listed = merge(
            vec![voice("en-GB", "Martha"), voice("en-US", "Aaron")],
            vec![
                offered("en-GB", "Martha", 1),
                offered("en-GB", "Arthur", 2),
                offered("en-AU", "en-AU-D", 3),
            ],
            vec![voice("en-US", "aaron"), voice("en-US", "en-US-G")],
        );
        let rows: Vec<_> = listed
            .iter()
            .map(|l| {
                let v = &l.voice;
                (
                    v.language.as_str(),
                    v.name.as_str(),
                    l.installed,
                    l.ours,
                    l.size,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("en-AU", "en-AU-D", false, false, Some(3)),
                ("en-GB", "Arthur", false, false, Some(2)),
                ("en-GB", "Martha", true, false, Some(1)),
                ("en-US", "Aaron", true, true, None),
                ("en-US", "en-US-G", false, true, None),
            ]
        );
    }

    #[test]
    fn finds_voices_by_name() {
        let listed = merge(
            vec![voice("en-GB", "Martha")],
            vec![offered("en-GB", "arthur", 1)],
            vec![],
        );
        assert_eq!(find(&listed, "arthur").unwrap().voice.name, "Arthur");
        assert_eq!(find(&listed, "siri:Martha").unwrap().voice.name, "Martha");
        assert!(find(&listed, "Nobody").is_err());
    }

    #[test]
    fn uses_catalog_spelling_for_subscriptions() {
        assert_eq!(catalog_name("Arthur"), "arthur");
        assert_eq!(catalog_name("en-US-F"), "en-US-F");
    }

    #[test]
    fn output_format_follows_extension() {
        let (path, format) = output_target("out.m4a").unwrap();
        assert_eq!(path, PathBuf::from("out.m4a"));
        assert_eq!(format, ["-f", "m4af", "-d", "aac"]);
        assert_eq!(output_target("a.WAV").unwrap().1[1], "WAVE");
    }

    #[test]
    fn output_without_extension_is_aiff() {
        let (path, format) = output_target("dir/hi").unwrap();
        assert_eq!(path, PathBuf::from("dir/hi.aiff"));
        assert_eq!(format[1], "AIFF");
    }

    #[test]
    fn unsupported_output_format_is_an_error() {
        assert!(output_target("out.mp3").is_err());
    }
}
