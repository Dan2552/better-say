/// Converts text meant for `say` into SSML for the Siri voice.
///
/// `say`'s embedded `[[slnc N]]` pauses become SSML breaks; its other embedded
/// commands have no equivalent and are dropped.
pub fn from_say_text(text: &str) -> String {
    let mut body = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find("[[") {
        escape_into(&mut body, &rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            rest = "";
            break;
        };
        for command in after[..end].split(';') {
            let mut parts = command.split_whitespace();
            if parts.next() == Some("slnc")
                && let Some(ms) = parts.next().and_then(|n| n.parse::<u32>().ok())
            {
                body.push_str(&format!("<break time=\"{ms}ms\"/>"));
            }
        }
        rest = &after[end + 2..];
    }
    escape_into(&mut body, rest);

    format!("<speak>{body}</speak>")
}

fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_and_escapes_text() {
        assert_eq!(
            from_say_text("Tom & Jerry's <tag>"),
            "<speak>Tom &amp; Jerry&apos;s &lt;tag&gt;</speak>"
        );
    }

    #[test]
    fn converts_silences_and_drops_other_commands() {
        assert_eq!(
            from_say_text("a [[slnc 200]] b [[rate 300; slnc 50]] c [[emph +]]d"),
            "<speak>a <break time=\"200ms\"/> b <break time=\"50ms\"/> c d</speak>"
        );
    }

    #[test]
    fn drops_unterminated_command() {
        assert_eq!(from_say_text("a [[slnc 200"), "<speak>a </speak>");
    }
}
