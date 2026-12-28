//! Reads `settings.letter`, which says which model an agent uses.

use crate::diagnostic::{Diagnostic, Result};
use crate::syntax::cursor::Cursor;

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub model: String,
    /// How much the model thinks before it replies. Without it, the model's
    /// own default applies.
    pub effort: Option<String>,
}

impl Settings {
    pub fn parse(source: &str) -> Result<Settings> {
        let mut c = Cursor::new(source)?;
        let (mut model, mut effort) = (None, None);
        while !c.at_end() {
            let name = c.word("a setting")?;
            let setting = match name.text.as_str() {
                "model" => &mut model,
                "effort" => &mut effort,
                other => {
                    let message = format!("`{other}` isn't a setting");
                    return Err(Diagnostic::new(
                        name.span,
                        message,
                        "use `model` or `effort`",
                    ));
                }
            };
            c.expect("=")?;
            let value = c.plain_text("a value")?;
            c.end_line()?;
            if name.text == "effort" && !EFFORTS.contains(&value.text.as_str()) {
                let message = format!("`{}` isn't an effort", value.text);
                let fix = format!("use one of: {}", EFFORTS.join(", "));
                return Err(Diagnostic::new(value.span, message, fix));
            }
            if setting.replace(value.text).is_some() {
                let message = format!("`{}` is set twice", name.text);
                return Err(Diagnostic::new(name.span, message, "keep one of them"));
            }
        }
        let model = model.ok_or_else(|| {
            let fix = "add a line such as: model = \"claude-opus-5-6\"";
            Diagnostic::new(c.span(), "this file doesn't name a model", fix)
        })?;
        Ok(Settings { model, effort })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_settings() {
        let settings = Settings::parse("model = \"some-model\"\neffort = \"low\"\n").unwrap();
        assert_eq!(settings.model, "some-model");
        assert_eq!(settings.effort.as_deref(), Some("low"));
        let settings = Settings::parse("model = \"some-model\"\n").unwrap();
        assert_eq!(settings.effort, None);
    }

    #[test]
    fn rejects_unclear_settings() {
        let cases = [
            ("", "doesn't name a model"),
            ("effort = \"low\"\n", "doesn't name a model"),
            ("modle = \"a\"\n", "`modle` isn't a setting"),
            ("model = \"a\"\nmodel = \"b\"\n", "set twice"),
            (
                "model = \"a\"\neffort = \"huge\"\n",
                "`huge` isn't an effort",
            ),
            ("model = \"{a}\"\n", "plain text"),
        ];
        for (source, expected) in cases {
            let message = Settings::parse(source).unwrap_err().message;
            assert!(message.contains(expected), "{source:?} gave {message}");
        }
    }
}
