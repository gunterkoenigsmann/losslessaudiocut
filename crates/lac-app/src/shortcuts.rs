//! Menu shortcuts that a text field needs while the user types in it
//! (issue #43).
//!
//! Every shortcut of the program belongs to a menu item (issue #99). Some
//! of them are keys that also type or edit text: Space plays, Del deletes
//! the selection, Home moves the cursor, Ctrl+C copies tags. Whether such a
//! key reaches a focused text field or the menu first differs between
//! wxGTK, wxMSW and wxOSX. So while the user edits a cell of the track
//! list, the front end takes these shortcuts off their menu items
//! ([`while_typing`]) and puts them back when the editor closes. The
//! commands stay in the menus; only their keys go to the text field.

/// Splits a menu label into its text and its shortcut, the part after
/// `\t` (`"&Play/Stop\tSpace"` becomes `("&Play/Stop", Some("Space"))`).
pub fn split_label(label: &str) -> (&str, Option<&str>) {
    match label.split_once('\t') {
        Some((text, accel)) if !accel.is_empty() => (text, Some(accel)),
        Some((text, _)) => (text, None),
        None => (label, None),
    }
}

/// Whether shortcut `accel` (as written after a menu label's `\t`, e.g.
/// `"Ctrl+Shift+K"`) is a key that a single-line text field uses:
///
/// - any key without Ctrl or Alt (letters, Space, Del, Home, Esc, ",", …),
///   with or without Shift, except the function keys F1 to F24;
/// - Ctrl with a clipboard, undo or select-all letter (A, C, V, X, Y, Z),
///   or with a key that moves or deletes by word or line (Left, Right,
///   Home, End, Del, Back, Insert);
/// - Ctrl+Shift with Z (redo on some systems) or with those movement keys,
///   which extend the text selection.
///
/// Shortcuts with Alt and all others with Ctrl (Ctrl+K, Ctrl+Up, Ctrl+1)
/// are not text keys; they keep working while the user types.
pub fn is_text_key(accel: &str) -> bool {
    // "Ctrl++" is Ctrl and the plus key.
    let (mods, key) = match accel.strip_suffix("++") {
        Some(m) => (m, "+"),
        None => accel.rsplit_once('+').unwrap_or(("", accel)),
    };
    let has = |m: &str| mods.split('+').any(|p| p.eq_ignore_ascii_case(m));
    let (ctrl, alt, shift) = (has("Ctrl"), has("Alt"), has("Shift"));
    let key = key.to_ascii_uppercase();
    const MOVES: [&str; 8] = [
        "LEFT", "RIGHT", "HOME", "END", "DEL", "DELETE", "BACK", "INSERT",
    ];
    if alt {
        return false;
    }
    if !ctrl {
        return !is_function_key(&key);
    }
    if shift {
        key == "Z" || MOVES.contains(&key.as_str())
    } else {
        ["A", "C", "V", "X", "Y", "Z"].contains(&key.as_str()) || MOVES.contains(&key.as_str())
    }
}

/// Whether `key` (upper case) is one of F1 to F24.
fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

/// The label a menu item shows while a text field has the keyboard: the
/// label without its shortcut if that is a text key ([`is_text_key`]),
/// else `None` (the item keeps its label).
pub fn while_typing(label: &str) -> Option<&str> {
    match split_label(label) {
        (text, Some(accel)) if is_text_key(accel) => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_split_at_the_tab() {
        assert_eq!(
            split_label("&Play/Stop\tSpace"),
            ("&Play/Stop", Some("Space"))
        );
        assert_eq!(split_label("&Open…"), ("&Open…", None));
        assert_eq!(split_label("Odd\t"), ("Odd", None));
    }

    /// The plain keys of the menus (issue #43) and typing in general.
    #[test]
    fn plain_keys_are_text_keys() {
        for k in [
            "Space",
            "Del",
            "Home",
            "Esc",
            ",",
            ".",
            "A",
            "Shift+End",
            "Back",
        ] {
            assert!(is_text_key(k), "{k}");
        }
    }

    #[test]
    fn function_keys_are_not() {
        for k in ["F1", "F2", "F12", "Shift+F3", "f24"] {
            assert!(!is_text_key(k), "{k}");
        }
        // Not a function key, just a letter F with a number-like tail.
        assert!(is_text_key("F25"));
    }

    #[test]
    fn editing_shortcuts_are_text_keys() {
        for k in [
            "Ctrl+Z",
            "Ctrl+Y",
            "Ctrl+C",
            "Ctrl+V",
            "Ctrl+X",
            "Ctrl+A",
            "Ctrl+Left",
            "Ctrl+Del",
            "Ctrl+Shift+Z",
            "Ctrl+Shift+Right",
            "ctrl+c",
            "Shift+Ctrl+End",
        ] {
            assert!(is_text_key(k), "{k}");
        }
    }

    #[test]
    fn command_shortcuts_are_not() {
        for k in [
            "Ctrl+K",
            "Ctrl+O",
            "Ctrl+Up",
            "Ctrl+Shift+Up",
            "Ctrl+Shift+A",
            "Ctrl+1",
            "Ctrl++",
            "Ctrl+-",
            "Ctrl+Alt+E",
            "Alt+X",
            "Ctrl+,",
        ] {
            assert!(!is_text_key(k), "{k}");
        }
    }

    #[test]
    fn typing_drops_only_text_keys() {
        assert_eq!(while_typing("&Play/Stop\tSpace"), Some("&Play/Stop"));
        assert_eq!(while_typing("&Undo\tCtrl+Z"), Some("&Undo"));
        assert_eq!(while_typing("S&plit track here\tCtrl+K"), None);
        assert_eq!(while_typing("Re&name track…\tF2"), None);
        assert_eq!(while_typing("&Open…"), None);
    }
}
