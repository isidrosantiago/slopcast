//! The Windows account's name out of text that players share: the mod's log
//! and Studio's problem reports.

/// `text` with the name after every `\Users\` (either slash, doubled or
/// not) replaced by `<you>`.
pub fn without_account(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut from = 0;
    while let Some(i) = lower[from..].find("users").map(|i| i + from) {
        from = i + 5;
        let slash = |b: Option<&u8>| matches!(b, Some(b'\\' | b'/'));
        let bytes = text.as_bytes();
        if i == 0 || !slash(bytes.get(i - 1)) || !slash(bytes.get(from)) {
            continue;
        }
        while slash(bytes.get(from)) {
            from += 1;
        }
        let name = text[from..].find(|c: char| "\\/:*?\"<>|\r\n".contains(c)).map_or(text.len(), |n| from + n);
        if name > from {
            out.push_str(&text[done..from]);
            out.push_str("<you>");
            done = name;
            from = name;
        }
    }
    out.push_str(&text[done..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_is_taken_out_of_paths() {
        assert_eq!(without_account(r"at C:\Users\Ann Lee\AppData\x (ok)"), r"at C:\Users\<you>\AppData\x (ok)");
        assert_eq!(without_account(r#""C:\\users\\ann\\x" and d:/Users/ann/y"#), r#""C:\\users\\<you>\\x" and d:/Users/<you>/y"#);
        assert_eq!(without_account("C:\\Users\\ann\nnext é"), "C:\\Users\\<you>\nnext é");
        assert_eq!(without_account("two users \\ here, é"), "two users \\ here, é");
    }
}
