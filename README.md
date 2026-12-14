# better-say

A drop-in replacement for macOS `say` that fixes pronunciation by substituting
words before they're spoken, and speaks with a Siri voice. For example,
`say id` pronounces "id" like the start of "idiot"; `better-say id` says "I D".

## Install

Installs better-say as `say` in `/usr/local/bin`, in front of macOS's own
`say` (needs [Rust](https://rustup.rs)):

```sh
tmp=$(mktemp -d) && git clone --depth 1 https://github.com/Dan2552/better-say.git "$tmp" && "$tmp/bin/install"; rm -rf "$tmp"
```

From a checkout, run `bin/install`. It asks for your password if
`/usr/local/bin` isn't writable, and adds `/usr/local/bin` to `PATH` in
`~/.zshrc` if it isn't already ahead of `/usr/bin`. To install as
`better-say` instead, use `cargo install --path .`.

## Usage

```sh
better-say "what is your user id"
better-say -r 220 -o notes.m4a -f notes.txt  # say's options work
better-say -v Samantha "hello"               # -v uses one of say's voices
echo "list the ids" | better-say
better-say --dry-run "e.g. the session ID"   # prints: for example the session I D
```

## Siri voice

`say` can't use Siri voices, and Apple's public speech API only offers them to
Apple-signed programs (and truncates long Siri speech written to a buffer).
better-say instead talks to `sirittsd`, the daemon Siri itself uses, through
the private SiriTTSService framework. Being a private API, a macOS update
could break it; if it does, better-say falls back to `say` with a warning.

- The default voice is `siri:Leona` (South African English); `-v siri:Nora`
  or `voice = "siri:Nora"` picks another, and `voice = "siri"` uses whichever
  installed Siri voice matches your language. A named voice that isn't
  installed yet is downloaded (~250–300 MB) the first time it's used.
- Speaks at 210 words per minute by default, 20% faster than `say`'s normal
  175. Set `rate` in the config to change it; `-r` still wins.
- Supports `-r` (approximate) and `-o` to `.aiff`, `.aifc`, `.wav`, `.caf` or
  `.m4a`. `[[slnc N]]` pauses work; other `say` embedded commands are dropped.
- Ctrl-C stops the speech, as with `say`.
- Other `say` options (`-a`, `-n`, `-i`, `--progress`, audio format options)
  fall back to `say`'s default voice with a warning, as does a Mac with no Siri
  voice installed.

### More Siri voices

```sh
better-say --siri-voices              # installed and downloadable voices
better-say --download-voice Arthur    # ~300 MB, downloads in the background
better-say -v siri:Arthur "hello"
better-say --remove-voice Arthur
```

Downloads go through `sirittsd` too: better-say subscribes to voices under
its own client id (`com.dan2552.better-say`), separately from Siri's voice,
and macOS downloads them. `--remove-voice` drops the subscription; macOS
deletes the files later unless something else (such as Siri) uses the voice.

## Configuration

Substitutions live in `~/.better-say.toml` (or the path in
`$BETTER_SAY_CONFIG`). Run `better-say --init-config` to create an example.

```toml
# Set to false to ignore the built-in substitutions.
defaults = true

# "siri:<name>" (default "siri:Leona"), "siri" for any installed Siri voice
# in your language, "system" for say's default voice, or a say voice name.
voice = "siri:Leona"

# Words per minute, like say's -r (default 210; say's normal rate is 175).
# Also used for say's voices. A rate given with -r wins.
rate = 210

[substitutions]
kubectl = "cube control"
nginx = "engine x"
"vs code" = "V S code"
```

- Matching is whole-word and case-insensitive: `id` matches `ID` and `user-id`,
  but not `idle`. Underscores are read as spaces first, so `my_token_id`
  becomes "my token I D".
- Keys can contain spaces and punctuation (`"e.g."`, `"vs code"`).
- Longer keys win, so `ids` is used before `id`.
- The built-in `api` and `uri` also match inside a word when they're in
  capitals and the word isn't: `OpenAPI` becomes "Open A P I", `APIKey` "A P I
  Key" and `redirectURI` "redirect U R I", but `rapid` is left alone.
- A typographic apostrophe (`’`) matches a plain one (`'`).
- `say` embedded commands such as `[[slnc 200]]` are left untouched.
- Links are replaced first with a short description instead of being read out:
  a GitHub pull request becomes "here's a link to P R 988", an issue "a link
  to issue 7", other GitHub pages "a GitHub link", and anything else "a link".
  "Here's" is added when the link follows a colon or starts a sentence.
  A GitHub commit link becomes "a link to commit starting with A 2 1".
- Ranges are read with "to": `1..10`, `1..=10` and `main..feature` become
  "1 to 10" and "main to feature". Three dots (`a21b3c4...b33c4d5`) only count
  when there's a digit on both sides, so "wait...what" stays an ellipsis.
- Numbers ending in `s` are read as seconds or a plural. Decimals (`1.5s`)
  and one or two digit numbers that aren't a multiple of ten (`5s`, `45s`) are
  always seconds: "5 seconds". Other numbers are seconds next to a word about
  time, before them (`wait 30s`, `timeout of 120s`, `after at least 300s`) or
  just after (`30s later`, and `a 30s timeout` becomes "a 30 second
  timeout"). Otherwise they're a plural and get an
  apostrophe: `403s` and `the 90s` become "403's" and "the 90's", which the
  Siri voice reads as "four hundred and threes" instead of "four hundred and
  three S". Only a whole word of digits and a lowercase `s` counts.
- "No" before a number is spelled "know", since voices read `no 429` as
  "number 429". `No. 5` is left alone.
- "live" is spelled "lyve", so it's read as in "we're live on TV" rather
  than "we live on Earth", unless the words around it make it the verb: a
  pronoun (`we live`), `to`, `who`, or a word like `can`, `should` or
  `don't` just before it, or a question about where something lives
  ("where does the config live?", "should this helper live in utils?"). It
  stays "lyve" after words like `be`, `go`, `push` or `watch` ("when will it
  be live?", "should we push it live?"). A `live` substitution of your own,
  or `defaults = false`, turns this off.
- Commit hashes are read by their first three characters: "fixed in a21b3c4"
  becomes "fixed in commit starting with A 2 1". A hash is a lowercase hex
  word of 7–40 characters with at least one digit and one letter. A full
  40-character hash always counts; a shortened one only inside a git
  repository that has the commit.
- UUIDs (`550e8400-e29b-41d4-a716-446655440000`) are read the same way: "UUID
  starting with 5 5 0". "Commit" or "UUID" is left out when the text already
  says it, e.g. "user id 550e8400-…" becomes "user I D starting with 5 5 0".
- Inside a git repository, the handles of recent commit authors (on any
  branch) are read as their first names: "thanks Dan2552" becomes "thanks
  Daniel". A handle is an author name with no spaces, or the start of an
  author's email address (including GitHub's `12345+Dan2552@users.noreply.github.com`),
  and the first name comes from a commit with a full name and the same email
  address. Handles that are dictionary words, such as `builder`, are left
  alone.
- List items (`- `, `* `, `+ `, `1. `) and new paragraphs get a short pause
  (`[[slnc 500]]`) before them, and the list markers are dropped.

Built-in defaults: `id`, `ids`, `uuid`, `uuids`, `e.g.`, `i.e.`, `here's`, `into`, `git`, `gitignore`, `github`, `cwd`, `api`, `apis`, `ascii`, `kubernetes`, `k8s`, `i18n`, `json`, `database`, `databases`, `subagent`, `subagents`, `(a)`. Your entries
override them.
