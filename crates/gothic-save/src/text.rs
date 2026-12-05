/// Zero-width and bidi controls: invisible, and can make printed text read differently.
fn is_format(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Approximates Python's `str.isprintable`.
pub(crate) fn is_printable(c: char) -> bool {
    !c.is_control() && !is_format(c) && (c == ' ' || !c.is_whitespace())
}

/// Escapes control and bidi characters so text from a save or edit file can't drive
/// the terminal. Newlines and tabs are kept.
pub fn printable(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '\n' || c == '\t' || !(c.is_control() || is_format(c)) {
            out.push(c);
        } else {
            out.extend(c.escape_unicode());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_terminal_sequences() {
        assert_eq!(printable("a\x1b[31mb"), "a\\u{1b}[31mb");
        assert_eq!(printable("x\u{202e}y"), "x\\u{202e}y");
        assert_eq!(printable("line\nnext\ttab"), "line\nnext\ttab");
    }

    #[test]
    fn printable_matches_python_on_common_cases() {
        assert!("Mod.OBJ_Find 1".chars().all(is_printable));
        assert!(!is_printable('\0'));
        assert!(!is_printable('\n'));
        assert!(!is_printable('\u{a0}'));
    }
}
