//! Key chords for user bindings: `"ctrl+shift+s"`, `"Print"`, `"super+F5"`. Names map to Linux evdev key codes
//! (linux/input-event-codes.h). Kept here, not in facetd, so the config is validated the same way by the service
//! and by the settings app.

/// (name, evdev code). Names are matched case-insensitively.
const NAMED: &[(&str, u16)] = &[
    ("ctrl", 29), ("control", 29), ("shift", 42), ("alt", 56), ("super", 125), ("meta", 125), ("win", 125),
    ("esc", 1), ("escape", 1), ("tab", 15), ("enter", 28), ("return", 28), ("space", 57), ("backspace", 14),
    ("delete", 111), ("insert", 110), ("home", 102), ("end", 107), ("pageup", 104), ("pagedown", 109),
    ("up", 103), ("down", 108), ("left", 105), ("right", 106), ("print", 99), ("printscreen", 99),
    ("minus", 12), ("equal", 13), ("plus", 13), ("comma", 51), ("period", 52), ("slash", 53),
    ("volumeup", 115), ("volumedown", 114), ("mute", 113), ("playpause", 164), ("next", 163), ("previous", 165),
];
const LETTERS: [u16; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
const DIGITS: [u16; 10] = [11, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const F1_TO_F12: [u16; 12] = [59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88];

fn key(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if let Some((_, c)) = NAMED.iter().find(|(k, _)| *k == n) {
        return Some(*c);
    }
    let b = n.as_bytes();
    match b {
        [c @ b'a'..=b'z'] => Some(LETTERS[(c - b'a') as usize]),
        [c @ b'0'..=b'9'] => Some(DIGITS[(c - b'0') as usize]),
        [b'f', rest @ ..] => match std::str::from_utf8(rest).ok()?.parse::<usize>().ok()? {
            f @ 1..=12 => Some(F1_TO_F12[f - 1]),
            f @ 13..=24 => Some(183 + (f as u16 - 13)),
            _ => None,
        },
        _ => None,
    }
}

/// Parse `"ctrl+shift+s"` into key codes, in press order. `Err` names the part that is not a key.
pub fn parse_chord(s: &str) -> Result<Vec<u16>, String> {
    let parts: Vec<&str> = s.split('+').collect();
    if s.trim().is_empty() || parts.len() > 6 {
        return Err(s.to_string());
    }
    parts.iter().map(|p| key(p).ok_or_else(|| p.trim().to_string())).collect()
}

/// Every key code a chord can contain: what facetd's virtual keyboard must declare.
pub fn all_codes() -> Vec<u16> {
    let mut v: Vec<u16> = NAMED.iter().map(|(_, c)| *c).collect();
    v.extend(LETTERS);
    v.extend(DIGITS);
    v.extend(F1_TO_F12);
    v.extend(183..=194);
    v.sort_unstable();
    v.dedup();
    v
}
