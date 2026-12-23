//! A problem report: one text file with what the player wrote, the versions,
//! the mods and stations found, and the mod's log. Studio shows it, and sends
//! it (report-worker/ files it where only the author sees it) or saves it as
//! a file when the player says so, never by itself.
//!
//! No music and no pictures go in it, and the Windows account's name is
//! taken out of every path ([`without_account`]).

use std::fmt::Write as _;
use std::path::Path;

use crate::store;

/// The most of the log that goes in: its start (versions, hooks) and its end.
const LOG_START: usize = 100 * 1024;
const LOG_END: usize = 300 * 1024;
/// Where reports go: report-worker/, which checks them again.
const SEND_TO: &str = "https://slopcast-reports.santiagoissidro.workers.dev/report";

/// What a report can be about: the choices in ui/index.html.
const KINDS: [&str; 6] = [
    "My stations don't show in the game",
    "A station's picture is missing or wrong",
    "No sound, or the wrong sound",
    "The game crashes or won't start",
    "Something in Studio",
    "Something else",
];
/// The most characters of the description.
const TEXT_MAX: usize = 2000;

/// What the player wrote.
#[derive(serde::Deserialize)]
pub struct Said {
    /// The report's code, made by the window (`SC-4F7K`).
    pub code: String,
    pub kind: String,
    pub text: String,
    pub email: String,
}

impl Said {
    /// Checks what came from the window and cleans the description; or what
    /// to put right.
    pub fn checked(self) -> Result<Said, String> {
        if !is_code(&self.code) {
            return Err("The report's code is not one of Studio's.".into());
        }
        if !KINDS.contains(&self.kind.as_str()) && !self.kind.is_empty() {
            return Err("Choose what's wrong from the list.".into());
        }
        let email = self.email.trim().to_owned();
        if !email.is_empty() && !is_email(&email) {
            return Err("That isn't an email address.".into());
        }
        Ok(Said { text: clean(&self.text), email, ..self })
    }
}

/// A plain address, `name@example.com`: nothing else fits in the field.
fn is_email(s: &str) -> bool {
    let Some((name, host)) = s.split_once('@') else { return false };
    let dots_ok = |s: &str| !s.starts_with('.') && !s.ends_with('.') && !s.contains("..");
    let labels: Vec<&str> = host.split('.').collect();
    s.len() <= 254
        && (1..=64).contains(&name.len())
        && dots_ok(name)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b))
        && labels.len() >= 2
        && labels.iter().all(|l| (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && labels.last().is_some_and(|l| l.len() >= 2 && l.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// The description as plain text: no links, no hidden or control
/// characters, no long gaps, at most [`TEXT_MAX`] characters.
fn clean(text: &str) -> String {
    let text = visible(text);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().map(|w| if is_link(w) { "[link removed]" } else { w }).collect();
        // One empty line in a row is enough.
        if !words.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(words.join(" "));
        }
    }
    lines.join("\n").trim().chars().take(TEXT_MAX).collect()
}

fn is_link(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    w.contains("://") || w.contains("www.") || ["data:", "javascript:", "mailto:", "discord.gg/", "t.me/", "bit.ly/"].iter().any(|p| w.contains(p))
}

/// `text` without control characters (line ends and tabs stay) and without
/// the characters nobody sees: zero-width ones and those that turn the
/// direction of the text around.
fn visible(text: &str) -> String {
    text.chars()
        .filter(|&c| matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')))
        .collect()
}

/// Sends the report; or a sentence on why it did not go.
pub async fn send(said: &Said, report: &str) -> Result<(), String> {
    let body = serde_json::json!({ "code": said.code, "kind": said.kind, "text": said.text, "email": said.email, "report": report });
    // As the updater does; an error means that it did already.
    #[allow(deprecated)] // the updater's, so that Studio carries one of them
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build().map_err(|e| e.to_string())?;
    let answer = client.post(SEND_TO).json(&body).send().await.map_err(|_| "Studio could not reach the server. Check your internet connection, or save the report as a file.")?;
    match answer.status().as_u16() {
        200 => Ok(()),
        status => {
            let why = answer.json::<serde_json::Value>().await.ok().and_then(|v| v.get("error")?.as_str().map(str::to_owned));
            Err(not_sent(status, why.as_deref()).into())
        }
    }
}

/// What to tell the player when the server did not take the report.
fn not_sent(status: u16, why: Option<&str>) -> &'static str {
    match (status, why) {
        (429, Some("person")) => "You've sent a few reports already. Try again later, or save this one as a file.",
        (429, _) => "Slopcast got too many reports today. Try again tomorrow, or save this one as a file.",
        (503, Some("off")) => "Slopcast isn't taking reports right now. Save this one as a file instead.",
        (413, _) => "The report is too big to send. Save it as a file instead.",
        _ => "The report could not be sent. Try again later, or save it as a file.",
    }
}

/// A code as the window makes it: it goes in the file's name.
fn is_code(code: &str) -> bool {
    code.strip_prefix("SC-").is_some_and(|c| c.len() == 4 && c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
}

/// The report's text, from what [`Said::checked`] let through.
pub fn make(said: &Said, mods: Option<&store::Mods>, mod_state: &str) -> String {
    let mut t = String::new();
    let _ = writeln!(t, "Slopcast problem report {}\n", said.code);
    let _ = writeln!(t, "Problem: {}", or(&said.kind, "not chosen yet"));
    let _ = writeln!(t, "Email: {}", or(&said.email, "none given"));
    let _ = writeln!(t, "\n{}", or(&said.text, "(no description)"));

    let _ = writeln!(t, "\n== Versions ==");
    let _ = writeln!(t, "Studio: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(t, "Mod in the mods folder: {mod_state}");
    if let Some(mods) = mods {
        let loader = store::loader_dir(&mods.dir);
        let _ = writeln!(t, "VODKA: {}", loader.as_deref().and_then(vodka_version).unwrap_or_else(|| "not known".into()));
        let _ = writeln!(t, "Mods folder: {} ({})", mods.dir.display(), mods.source);

        let _ = writeln!(t, "\n== Other mods ==");
        mod_files(&mut t, "mods", &mods.dir);
        if let Some(loader) = &loader {
            mod_files(&mut t, "beside vodka.exe", loader);
            mod_files(&mut t, "plugins", &loader.join("plugins"));
            // Their logs' first line names their version.
            for log in [mods.dir.join("ViceHook.log"), loader.join("vise.log")] {
                if let Some(line) = first_line(&log) {
                    let _ = writeln!(t, "{}: {line}", log.file_name().unwrap_or_default().to_string_lossy());
                }
            }
        }

        let _ = writeln!(t, "\n== Stations ==");
        stations(&mut t, &mods.radio_dir());

        match store::find_log(&mods.dir) {
            Some(log) => {
                let _ = writeln!(t, "\n== Log: {} ==", log.path.display());
                match std::fs::read(&log.path) {
                    Ok(bytes) => t.push_str(&shortened(&bytes, LOG_START, LOG_END)),
                    Err(e) => {
                        let _ = writeln!(t, "cannot be read: {e}");
                    }
                }
            }
            None => t.push_str("\n== Log ==\nThere is none: the mod has not run, or could not write it.\n"),
        }
    } else {
        t.push_str("Mods folder: not found\n");
    }
    // Names in the log and the stations are the player's own text too.
    without_account(&visible(&t))
}

fn or<'a>(text: &'a str, none: &'a str) -> &'a str {
    if text.trim().is_empty() { none } else { text.trim() }
}

/// VODKA's version: its changelog's first heading.
fn vodka_version(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("CHANGELOG.md")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("## ")).map(|l| l.split(" - ").next().unwrap_or(l).trim().to_owned())
}

/// The `.dll` and `.asi` files in `dir`, one line each.
fn mod_files(t: &mut String, place: &str, dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(String, u64)> = read
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dll") || x.eq_ignore_ascii_case("asi")))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map_or(0, |m| m.len())))
        .collect();
    files.sort();
    for (name, size) in files {
        let _ = writeln!(t, "{place}: {name} ({size} bytes)");
    }
}

fn first_line(file: &Path) -> Option<String> {
    use std::io::BufRead;
    let mut line = Vec::new();
    std::io::BufReader::new(std::io::Read::take(std::fs::File::open(file).ok()?, 500)).read_until(b'\n', &mut line).ok()?;
    let line = String::from_utf8_lossy(&line).trim().to_owned();
    (!line.is_empty()).then_some(line)
}

fn stations(t: &mut String, radio: &Path) {
    let list = store::list(radio);
    if list.is_empty() {
        t.push_str("none\n");
    }
    for s in list {
        let _ = writeln!(t, "{:?}: {} song(s), {}, picture: {}", s.name, s.tracks, if s.enabled { "on" } else { "off" }, picture(&radio.join(&s.folder)));
        for p in s.problems {
            let _ = writeln!(t, "  problem: {p}");
        }
    }
}

/// Whether the mod can read the station's picture, as the mod reads it.
fn picture(dir: &Path) -> String {
    let logo = std::fs::read_to_string(dir.join(radiopack::FILE))
        .ok()
        .and_then(|j| serde_json::from_str::<serde_json::Value>(j.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.get("logo")?.as_str().map(str::to_owned));
    let Some(path) = logo.and_then(|l| radiopack::path_of(dir, &l)) else { return "none".into() };
    match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| radiopack::logo::decode_png(&b)) {
        Ok(p) => format!("{}x{}", p.width, p.height),
        Err(e) => format!("not read ({e})"),
    }
}

/// The text of `bytes`; of a long one, its start and its end.
fn shortened(bytes: &[u8], start: usize, end: usize) -> String {
    if bytes.len() <= start + end {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let left_out = bytes.len() - start - end;
    format!("{}\n[... {left_out} bytes left out ...]\n{}", String::from_utf8_lossy(&bytes[..start]), String::from_utf8_lossy(&bytes[bytes.len() - end..]))
}

/// `text` with the account's name in every `C:\Users\<name>` path replaced
/// (`/` and doubled `\\` as well).
fn without_account(text: &str) -> String {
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

    #[test]
    fn a_long_log_keeps_its_start_and_end() {
        assert_eq!(shortened(b"abcdef", 3, 3), "abcdef");
        assert_eq!(shortened(b"abcdefgh", 3, 3), "abc\n[... 2 bytes left out ...]\nfgh");
    }

    #[test]
    fn every_refusal_offers_the_file() {
        assert!(not_sent(429, Some("person")).starts_with("You've sent"));
        assert!(not_sent(429, Some("all")).contains("tomorrow"));
        for (status, why) in [(429, Some("person")), (429, Some("all")), (503, Some("off")), (503, None), (413, None), (400, None), (502, None), (500, None)] {
            assert!(not_sent(status, why).contains("file"), "{status}");
        }
    }

    #[test]
    fn only_an_email_is_a_contact() {
        for good in ["ann@example.com", "a.b+c@mail.example.co.uk"] {
            assert!(is_email(good), "{good}");
        }
        for bad in ["ann", "ann#1234", "@ann", "ann@", "ann@host", "a@b@c.com", "a b@c.com", "ann@c.com, x", "https://a@c.com", "ann@c.c", "a..b@c.com", "ann@-c.com", "ann@c.com<br>", "é@c.com"] {
            assert!(!is_email(bad), "{bad}");
        }
    }

    #[test]
    fn the_description_is_plain_text() {
        assert_eq!(clean("  It   broke\r\n\r\n\r\n\r\nafter F11 "), "It broke\n\nafter F11");
        assert_eq!(clean("see https://x.io/a and WWW.x.io or discord.gg/abc now"), "see [link removed] and [link removed] or [link removed] now");
        assert_eq!(clean("a\u{202e}b\u{200b}c\u{7}\u{1b}[31m"), "abc[31m");
        assert_eq!(clean("Sin música: ¿por qué? 日本"), "Sin música: ¿por qué? 日本");
        assert_eq!(clean(&"é".repeat(5000)).chars().count(), TEXT_MAX);
    }

    #[test]
    fn the_windows_choices_are_the_ones_taken() {
        let page = include_str!("../ui/index.html");
        for k in KINDS {
            assert!(page.contains(&format!("<option>{k}</option>")), "{k}");
        }
        let said = |kind: &str, email: &str| Said { code: "SC-4F7K".into(), kind: kind.into(), text: String::new(), email: email.into() }.checked();
        assert!(said(KINDS[0], " ann@example.com ").is_ok_and(|s| s.email == "ann@example.com"));
        assert!(said("Buy now", "").is_err());
        assert!(said(KINDS[0], "ann#1234").is_err());
    }

    #[test]
    fn codes_are_safe_in_a_file_name() {
        assert!(is_code("SC-4F7K"));
        for bad in ["SC-4f7k", "SC-4F7", "SC-../X", "4F7K", ""] {
            assert!(!is_code(bad), "{bad}");
        }
    }

    #[test]
    fn a_report_says_what_was_found_and_carries_no_media() {
        let root = std::env::temp_dir().join(format!("slopcast-report-{}", std::process::id()));
        let mods = root.join("mods");
        let station = mods.join("slopcast/radio/Slop FM");
        std::fs::create_dir_all(station.join("tracks")).unwrap();
        std::fs::write(station.join("station.json"), r#"{"format":1,"name":"Slop FM","logo":"logo.png","tracks":[{"file":"tracks/001.wav"}]}"#).unwrap();
        std::fs::write(station.join("logo.png"), b"SECRETPICTURE").unwrap();
        std::fs::write(mods.join("ViceHook.dll"), b"1234").unwrap();
        let said = Said { code: "SC-4F7K".into(), kind: KINDS[1].into(), text: " It is blank ".into(), email: String::new() }.checked().unwrap();
        let t = make(&said, Some(&store::Mods { dir: mods, source: "chosen" }), "installed");
        std::fs::remove_dir_all(&root).unwrap();
        for part in ["SC-4F7K", "Problem: A station's picture is missing or wrong", "Email: none given", "\nIt is blank\n", "mods: ViceHook.dll (4 bytes)", "\"Slop FM\": 1 song(s), on, picture: not read (not a PNG file)", "tracks/001.wav is missing"] {
            assert!(t.contains(part), "{part} in:\n{t}");
        }
        assert!(!t.contains("SECRETPICTURE"));
    }
}
