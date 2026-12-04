use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

// Fakes for the macOS tools better-say runs. Each records what it was given
// as <tool>.args (one per line) and, where relevant, <tool>.stdin.
const FAKE_SAY: &str = "#!/bin/sh
d=$(dirname \"$0\")
printf '%s\\n' \"$@\" > \"$d/say.args\"
cat > \"$d/say.stdin\"
";
const FAKE_AF: &str = "#!/bin/sh
d=$(dirname \"$0\")
printf '%s\\n' \"$@\" > \"$d/$(basename \"$0\").args\"
";

struct Harness {
    dir: TempDir,
}

impl Harness {
    fn new(config: Option<&str>) -> Self {
        let h = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        h.tool("say", FAKE_SAY);
        h.tool("afconvert", FAKE_AF);
        h.siri_voices(&["en-GB Martha", "en-ZA Leona"]);
        if let Some(c) = config {
            fs::write(h.path("config.toml"), c).unwrap();
        }
        h
    }

    fn tool(&self, name: &str, script: &str) {
        let path = self.path(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The Siri voices the fake Siri backend reports as installed.
    fn siri_voices(&self, voices: &[&str]) {
        self.siri_list("voices", voices);
    }

    /// Sets one of the fake Siri backend's voice lists: "voices" (installed),
    /// "available" or "subscribed".
    fn siri_list(&self, list: &str, voices: &[&str]) {
        let lines: Vec<_> = voices.iter().map(|v| format!("{v}\n")).collect();
        fs::write(self.path(list), lines.concat()).unwrap();
    }

    /// What was sent to the fake Siri backend: [kind, voice, rate, text].
    fn siri_request(&self) -> Option<Vec<String>> {
        let request = fs::read_to_string(self.path("siri.request")).ok()?;
        Some(request.splitn(4, '\n').map(String::from).collect())
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_better-say"))
            .args(args)
            .env("BETTER_SAY_TOOLS_DIR", self.dir.path())
            .env("BETTER_SAY_FAKE_SIRI", self.dir.path())
            .env("BETTER_SAY_CONFIG", self.path("config.toml"))
            .current_dir(self.dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn stdin_of(&self, tool: &str) -> String {
        read(&self.path(&format!("{tool}.stdin")))
    }

    /// The args `tool` was run with, or `None` if it wasn't run.
    fn args_of(&self, tool: &str) -> Option<Vec<String>> {
        let path = self.path(&format!("{tool}.args"));
        path.exists()
            .then(|| read(&path).lines().map(String::from).collect())
    }
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_default()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const SYSTEM_VOICE: &str = "voice = \"system\"\n";

#[test]
fn speaks_with_siri_by_default() {
    let h = Harness::new(None);
    let out = h.run(&["what", "is", "your", "id"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        h.siri_request().unwrap(),
        [
            "speak",
            "en-ZA Leona",
            "",
            "<speak>what is your I D</speak>"
        ]
    );
    assert_eq!(h.args_of("say"), None);
}

#[test]
fn siri_writes_output_files_with_rate() {
    let h = Harness::new(None);
    let out = h.run(&["-o", "out.m4a", "-r", "350", "[[slnc 100]]", "id"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        h.siri_request().unwrap(),
        [
            "synthesize",
            "en-ZA Leona",
            "2",
            "<speak><break time=\"100ms\"/> I D</speak>"
        ]
    );

    // The audio is converted to the requested format, then cleaned up.
    let afconvert = h.args_of("afconvert").unwrap();
    assert_eq!(afconvert[..4], ["-f", "m4af", "-d", "aac"]);
    assert_eq!(afconvert[5], "out.m4a");
    assert!(!Path::new(&afconvert[4]).exists());
}

#[test]
fn picks_a_siri_voice_by_name() {
    let h = Harness::new(None);
    h.siri_voices(&["en-GB Martha", "en-US Quinn"]);
    h.run(&["-v", "siri:quinn", "hi"], "");
    assert_eq!(h.siri_request().unwrap()[1], "en-US Quinn");

    let h = Harness::new(Some("voice = \"siri:Quinn\"\n"));
    h.siri_voices(&["en-GB Martha", "en-US Quinn"]);
    h.run(&["hi"], "");
    assert_eq!(h.siri_request().unwrap()[1], "en-US Quinn");
}

#[test]
fn lists_siri_voices() {
    let h = Harness::new(None);
    h.siri_voices(&["en-GB Martha", "en-US Aaron"]);
    h.siri_list(
        "available",
        &["en-GB martha", "en-GB arthur", "en-US aaron"],
    );
    h.siri_list("subscribed", &["en-US aaron"]);
    let out = h.run(&["--siri-voices"], "");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "en-GB    siri:Arthur      300 MB\n\
         en-GB    siri:Martha      installed\n\
         en-US    siri:Aaron       installed (by better-say)\n"
    );
    assert!(stderr(&out).contains("--download-voice"));
}

#[test]
fn downloads_and_removes_voices() {
    let h = Harness::new(None);
    h.siri_list("available", &["en-GB martha", "en-GB arthur"]);

    let out = h.run(&["--download-voice", "Arthur"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Installed siri:Arthur\n"
    );
    assert_eq!(read(&h.path("subscribed")), "en-GB arthur\n");

    h.run(&["-v", "siri:Arthur", "hi"], "");
    assert_eq!(h.siri_request().unwrap()[1], "en-GB Arthur");

    let out = h.run(&["--remove-voice", "siri:arthur"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(read(&h.path("subscribed")), "");
}

#[test]
fn downloading_an_installed_voice_keeps_it() {
    let h = Harness::new(None);
    h.siri_list("available", &["en-GB martha"]);
    let out = h.run(&["--download-voice", "martha"], "");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "siri:Martha is installed\n"
    );
    assert_eq!(read(&h.path("subscribed")), "en-GB martha\n");
}

#[test]
fn only_removes_voices_better_say_downloaded() {
    let h = Harness::new(None);
    let out = h.run(&["--remove-voice", "Martha"], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("wasn't downloaded by better-say"));

    let out = h.run(&["--download-voice", "Bob"], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("no Siri voice named Bob"));
}

#[test]
fn refuses_voices_that_cannot_be_downloaded() {
    let h = Harness::new(None);
    h.siri_list("subscribed", &["en-US en-US-G"]);
    let out = h.run(&["--download-voice", "en-US-G"], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("can't be downloaded on this Mac"));
}

#[test]
fn missing_voice_is_downloaded_on_first_use() {
    let h = Harness::new(None);
    h.siri_voices(&["en-GB Martha"]);
    h.siri_list("available", &["en-ZA Leona"]);
    let out = h.run(&["my", "id"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stderr(&out).contains("downloading siri:Leona (300 MB)"));
    assert!(out.stdout.is_empty());
    assert_eq!(read(&h.path("subscribed")), "en-ZA leona\n");
    assert_eq!(h.siri_request().unwrap()[1], "en-ZA Leona");
}

#[test]
fn missing_siri_voice_falls_back_to_say() {
    let h = Harness::new(Some("voice = \"siri\"\n"));
    h.siri_voices(&[]);
    let out = h.run(&["my", "id"], "");
    assert!(out.status.success());
    assert_eq!(h.stdin_of("say"), "my I D");
    assert!(stderr(&out).contains("no Siri voice is installed"));

    // Not installed and not downloadable.
    let h = Harness::new(None);
    let out = h.run(&["-v", "siri:Arthur", "hi"], "");
    assert_eq!(h.stdin_of("say"), "hi");
    assert!(stderr(&out).contains("no Siri voice named Arthur"));
}

#[test]
fn explicit_voice_uses_say() {
    let h = Harness::new(None);
    h.run(&["hello", "id", "-v", "Alex", "--rate=250"], "");
    assert_eq!(h.stdin_of("say"), "hello I D");
    assert_eq!(
        h.args_of("say").unwrap(),
        ["-v", "Alex", "-r", "250", "-f", "-"]
    );
    assert_eq!(h.siri_request(), None);
}

#[test]
fn config_can_choose_system_or_named_voice() {
    let h = Harness::new(Some(SYSTEM_VOICE));
    h.run(&["hi"], "");
    assert_eq!(h.args_of("say").unwrap(), ["-f", "-"]);

    let h = Harness::new(Some("voice = \"Daniel\"\n"));
    h.run(&["hi"], "");
    assert_eq!(h.args_of("say").unwrap(), ["-v", "Daniel", "-f", "-"]);
}

#[test]
fn options_siri_cant_handle_fall_back_to_say() {
    let h = Harness::new(None);
    let out = h.run(&["-a", "2", "hi"], "");
    assert_eq!(h.args_of("say").unwrap(), ["-a", "2", "-f", "-"]);
    assert_eq!(h.siri_request(), None);
    assert!(stderr(&out).contains("doesn't support -a 2"));
}

#[test]
fn reads_piped_stdin() {
    let h = Harness::new(Some(SYSTEM_VOICE));
    h.run(&[], "user ids\n");
    assert_eq!(h.stdin_of("say"), "user I Ds\n");
}

#[test]
fn reads_input_file() {
    let h = Harness::new(Some(SYSTEM_VOICE));
    fs::write(h.path("in.txt"), "an id, e.g. 42").unwrap();
    h.run(&["-f", "in.txt"], "");
    assert_eq!(h.stdin_of("say"), "an I D, for example 42");
}

#[test]
fn uses_user_substitutions() {
    let h = Harness::new(Some("[substitutions]\nnginx = \"engine x\"\n"));
    h.run(&["restart", "nginx", "id"], "");
    assert_eq!(
        h.siri_request().unwrap()[3],
        "<speak>restart engine x I D</speak>"
    );
}

#[test]
fn dry_run_prints_instead_of_speaking() {
    let h = Harness::new(None);
    let out = h.run(&["--dry-run", "my", "ID"], "");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "my I D\n");
    assert_eq!(h.siri_request(), None);
    assert_eq!(h.args_of("say"), None);
}

#[test]
fn links_are_described_before_substitutions() {
    let h = Harness::new(None);
    let out = h.run(
        &[
            "--dry-run",
            "Both changes are merged: https://github.com/Dan2552/potato/pull/988",
        ],
        "",
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Both changes are merged: here is a link to P R 988\n"
    );
}

#[test]
fn list_items_get_a_pause() {
    let h = Harness::new(None);
    h.run(&[], "Merged:\n- one\n- two\n");
    assert_eq!(
        h.siri_request().unwrap()[3],
        "<speak>Merged:\n<break time=\"500ms\"/> one\n<break time=\"500ms\"/> two\n</speak>"
    );
}

#[test]
fn queries_go_straight_to_say() {
    let h = Harness::new(None);
    h.run(&["-v", "?"], "");
    assert_eq!(h.args_of("say").unwrap(), ["-v", "?"]);
}

#[test]
fn bad_config_is_reported() {
    let h = Harness::new(Some("[substitutions\n"));
    let out = h.run(&["hi"], "");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("config.toml"));
}

#[test]
fn exit_codes_are_propagated() {
    let h = Harness::new(Some(SYSTEM_VOICE));
    h.tool("say", "#!/bin/sh\ncat >/dev/null\nexit 3\n");
    assert_eq!(h.run(&["hi"], "").status.code(), Some(3));

    let h = Harness::new(None);
    h.tool("afconvert", "#!/bin/sh\nexit 4\n");
    assert_eq!(h.run(&["-o", "x.aiff", "hi"], "").status.code(), Some(4));
}
