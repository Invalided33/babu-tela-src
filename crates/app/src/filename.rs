//! Names others chose for files, made safe to save under here (Windows'
//! rules, which are the strictest; the phone uses them too).

/// A name someone else chose for a file, made fit to offer as its name on
/// this PC: only its last part (never a folder), without what Windows
/// refuses in a name, the invisible characters that turn text around
/// ("foto\u{202E}gnp.exe" reads as "fotoexe.png"), the dots and spaces
/// Windows drops from the end (which can change the extension) and the
/// device names (CON, NUL, COM1…). An empty one becomes `fallback`.
pub fn safe_file_name(name: &str, fallback: &str) -> String {
    const MAX: usize = 180;
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .filter(|c| !invisible(*c))
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut s = cleaned
        .trim_start_matches(' ')
        .trim_end_matches(['.', ' '])
        .to_owned();
    if s.is_empty() {
        s = fallback.to_owned();
    }
    if s.chars().count() > MAX {
        let (base, ext) = match s.rfind('.') {
            Some(i) if i > 0 && s.len() - i <= 16 => (&s[..i], &s[i..]),
            _ => (s.as_str(), ""),
        };
        let base: String = base.chars().take(MAX - ext.chars().count()).collect();
        s = format!("{}{ext}", base.trim_end_matches(['.', ' ']));
    }
    // "con.txt" opens the console, not a file.
    let stem = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            let mut n = n.chars();
            matches!((n.next(), n.next()), (Some(d), None) if d.is_ascii_digit() || "¹²³".contains(d))
        })
    };
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
    {
        s.insert(0, '_');
    }
    s
}

/// Characters that show nothing but change how the text around them reads.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}
