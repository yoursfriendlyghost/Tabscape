//! Recording a new shortcut: "Change" in Settings (and on the welcome page), then the keys
//! pressed become the shortcut. While recording, the current shortcut is let go so pressing it
//! again doesn't open the overview.

use crate::Shared;

/// What a key press while recording means
pub enum Outcome {
    /// Modifiers held so far ("Ctrl + Alt + …")
    Live(String),
    /// Esc: stop, keep the old shortcut
    Cancel,
    /// A new shortcut, registered and saved ("Ctrl+Alt+Space")
    Done(String),
    /// Not usable (keep recording)
    Error(String),
}

/// "Alt+`" → ["Alt", "`"] (for the key caps)
pub fn keys(hotkey: &str) -> Vec<slint::SharedString> {
    hotkey.split('+').map(str::trim).filter(|k| !k.is_empty()).map(Into::into).collect()
}

/// Recording starts: let go of the current shortcut.
pub fn start(app: &Shared) {
    let mut a = app.borrow_mut();
    if let Some(h) = a.hotkey.take() {
        let _ = a.hotkeys.unregister(h);
    }
    crate::alttab::set(false);
    crate::alttab::recording(true);
}

/// Recording stops without a new one: take the old shortcut back.
pub fn cancel(app: &Shared) {
    crate::alttab::recording(false);
    let text = app.borrow().config.hotkey.clone();
    if crate::register_hotkey(app, &text).is_err() {
        let _ = crate::register_hotkey(app, "Alt+Tab");
    }
}

/// A key while recording: its text (as Slint gives it) and the modifiers held.
pub fn key(app: &Shared, text: &str, alt: bool, ctrl: bool, shift: bool, win: bool) -> Outcome {
    let mut mods: Vec<&str> = Vec::new();
    // the modifier being pressed right now isn't in the flags yet
    let (ctrl, alt, shift, win) = (
        ctrl || matches!(text, "\u{11}" | "\u{16}"),
        alt || matches!(text, "\u{12}" | "\u{13}"),
        shift || matches!(text, "\u{10}" | "\u{15}"),
        win || matches!(text, "\u{17}" | "\u{18}"),
    );
    if ctrl {
        mods.push("Ctrl");
    }
    if alt {
        mods.push("Alt");
    }
    if shift {
        mods.push("Shift");
    }
    if win {
        mods.push("Win");
    }
    let modifier_only = text.is_empty() || matches!(text, "\u{10}" | "\u{11}" | "\u{12}" | "\u{13}" | "\u{14}" | "\u{15}" | "\u{16}" | "\u{17}" | "\u{18}");
    if modifier_only {
        return Outcome::Live(if mods.is_empty() { String::new() } else { format!("{} + …", mods.join(" + ")) });
    }
    if text == "\u{1b}" && mods.is_empty() {
        return Outcome::Cancel;
    }
    let Some(name) = key_name(text) else {
        return Outcome::Error("That key can't be used for a shortcut.".into());
    };
    if mods.is_empty() {
        return Outcome::Error(format!("Add Ctrl, Alt, Shift or Win to {name}, so it doesn't get in the way of typing."));
    }
    let combo = format!("{}+{name}", mods.join("+"));
    if let Err(e) = crate::register_hotkey(app, &combo) {
        return Outcome::Error(e);
    }
    crate::alttab::recording(false);
    let mut a = app.borrow_mut();
    a.config.hotkey = combo.clone();
    if let Err(e) = a.config.save() {
        crate::config::log(&format!("saving the shortcut: {e}"));
    }
    if let Some(t) = &a.tray {
        let _ = t.icon.set_tooltip(Some(crate::tooltip(&combo)));
    }
    Outcome::Done(combo)
}

/// The key's name as shortcuts are written ("A", "F5", "Space", "`"), from what Slint gives.
fn key_name(text: &str) -> Option<String> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let n = c as u32;
    // Slint's function keys: F1 = U+F704 … F24 = U+F71B
    if (0xF704..=0xF71B).contains(&n) {
        return Some(format!("F{}", n - 0xF704 + 1));
    }
    let base = match c {
        ' ' => return Some("Space".into()),
        '\t' => return Some("Tab".into()),
        '\n' | '\r' => return Some("Enter".into()),
        // with Shift held, the key's other character: back to the key itself
        '~' => '`',
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        c => c,
    };
    if base.is_ascii_alphabetic() {
        Some(base.to_ascii_uppercase().to_string())
    } else if base.is_ascii_digit() || "`-=[]\\;',./".contains(base) {
        Some(base.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(key_name("`").as_deref(), Some("`"));
        assert_eq!(key_name("~").as_deref(), Some("`"));
        assert_eq!(key_name("w").as_deref(), Some("W"));
        assert_eq!(key_name("!").as_deref(), Some("1"));
        assert_eq!(key_name(" ").as_deref(), Some("Space"));
        assert_eq!(key_name("\u{F708}").as_deref(), Some("F5"));
        assert_eq!(key_name("\u{F700}"), None);
        // and they're all understood as shortcuts
        for k in ["`", "W", "1", "Space", "F5", "-", "/"] {
            assert!(crate::config::parse_hotkey(&format!("Ctrl+Alt+{k}")).is_some(), "{k}");
        }
    }
}
