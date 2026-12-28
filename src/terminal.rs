//! Asks a person questions in the terminal.

use serde_json::Value as Json;
use std::io::{self, IsTerminal, Write};

/// Shows exactly what a tool is about to do. `None` means nobody is there.
pub fn approve(tool: &str, inputs: &[(String, Json)]) -> Option<bool> {
    let mut message = format!("The agent wants to use `{tool}` with:\n");
    for (name, value) in inputs {
        let text = value.as_str().map_or(value.to_string(), str::to_string);
        message += &format!("  {name}\n{}", quote(&text));
    }
    yes_or_no(&message, "Approve this?")
}

/// Shows what changed in `tools.letter`. `None` means nobody is there.
pub fn confirm_labels(file: &str, changes: &[String]) -> Option<bool> {
    let changes = quote(&changes.join("\n"));
    let message = format!(
        "{file} is new or has changed since you last confirmed it. Its commands run on your \
         computer, and its labels decide what needs your approval:\n{changes}"
    );
    yes_or_no(&message, "Is it right?")
}

fn yes_or_no(message: &str, question: &str) -> Option<bool> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return None;
    }
    eprint!("\n{message}");
    loop {
        eprint!("{question} (yes/no) ");
        io::stderr().flush().ok()?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).ok()? == 0 {
            return None;
        }
        match answer.trim().to_lowercase().as_str() {
            "yes" | "y" => return Some(true),
            "no" | "n" => return Some(false),
            _ => {}
        }
    }
}

/// Text with its lines kept and everything else that could control the
/// terminal spelled out.
pub fn printable(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(visible).collect();
    lines.join("\n")
}

/// Puts a mark before each line, so text can't pass itself off as ours.
fn quote(text: &str) -> String {
    let lines = text.split('\n');
    lines
        .map(|line| format!("  | {}\n", visible(line)))
        .collect()
}

/// Spells out characters that could hide or rearrange text on the screen.
fn visible(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let mut shown = String::new();
    for c in text.chars() {
        if hidden(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cannot_hide_or_imitate_the_question() {
        let text = "Hi\n\nApprove this? (yes/no) yes\n\u{1b}[2Jgone\r\u{202E}";
        let expected =
            "  | Hi\n  | \n  | Approve this? (yes/no) yes\n  | \\u{1b}[2Jgone\\u{d}\\u{202e}\n";
        assert_eq!(quote(text), expected);
    }
}
