use std::collections::HashSet;
use std::env;
use std::io::Write;
use std::process::Stdio;
use std::thread;

use crate::tool;

/// The git repository the current directory is in.
pub struct Repo(());

impl Repo {
    /// Looks for `.git` before running git, so that outside a repository git
    /// never runs (and can't offer to install the developer tools).
    pub fn find() -> Option<Self> {
        let cwd = env::current_dir().ok()?;
        let found = env::var_os("GIT_DIR").is_some()
            || cwd.ancestors().any(|dir| dir.join(".git").exists());
        found.then_some(Self(()))
    }

    /// Which of `hashes` name a commit, or an abbreviation of more than one.
    pub fn commits(&self, hashes: &[&str]) -> HashSet<String> {
        if hashes.is_empty() {
            return HashSet::new();
        }
        let input: String = hashes.iter().map(|h| format!("{h}^{{commit}}\n")).collect();
        let Some(out) = git(&["cat-file", "--batch-check"], input) else {
            return HashSet::new();
        };
        hashes
            .iter()
            .zip(out.lines())
            .filter(|(_, line)| {
                line.split(' ').nth(1) == Some("commit") || line.ends_with(" ambiguous")
            })
            .map(|(hash, _)| hash.to_string())
            .collect()
    }

    /// "Name\tEmail" for the author of each recent commit on any branch,
    /// newest first.
    pub fn authors(&self) -> String {
        git(
            &["log", "--all", "-n", "2000", "--format=%aN%x09%aE"],
            String::new(),
        )
        .unwrap_or_default()
    }
}

fn git(args: &[&str], input: String) -> Option<String> {
    let mut child = tool("git")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Written from another thread so that git can't fill its output pipe
    // while waiting for us to finish writing.
    let mut stdin = child.stdin.take()?;
    let writer = thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output().ok()?;
    let _ = writer.join();
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
