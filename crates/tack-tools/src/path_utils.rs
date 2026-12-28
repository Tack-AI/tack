//! Path resolution helpers. A write uses the path exactly as supplied
//! (apart from `~` expansion); tools that need an existing entry may then
//! try a small, ordered set of macOS/Unicode compatibility spellings.

use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

const NARROW_NO_BREAK_SPACE: char = '\u{202F}';

/// Expand `~`, then resolve relative to `cwd`. A leading `@` and Unicode
/// spaces are part of the filename, not tool syntax to rewrite.
pub fn resolve_to_cwd(file_path: &str, cwd: &Path) -> PathBuf {
    let expanded = expand_path(file_path);
    let path = Path::new(&expanded);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

/// Expand `~` without changing any other part of the supplied path.
pub fn expand_path(file_path: &str) -> PathBuf {
    let expand_home = file_path == "~"
        || file_path.starts_with("~/")
        || (cfg!(windows) && file_path.starts_with("~\\"));
    if expand_home && let Some(home) = dirs::home_dir() {
        return home.join(&file_path[1..]);
    }
    if file_path.starts_with("file://") {
        return reqwest::Url::parse(file_path)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .unwrap_or_else(|| PathBuf::from(file_path));
    }
    PathBuf::from(file_path)
}

/// One spelling supplied to a file tool and the place it resolves to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathCandidate {
    /// Relative or absolute, as supplied or as changed for fallback lookup.
    pub spelling: String,
    pub absolute_path: PathBuf,
}

/// Candidates in lookup order: the path as written, its macOS variants, then
/// the same variants after replacing exotic Unicode spaces with plain ones.
/// Only the supplied spelling is varied; cwd and the expanded home directory
/// are never rewritten. NFD is a read-only fallback, never a write target.
fn read_candidates(file_path: &str, cwd: &Path) -> Vec<PathCandidate> {
    let mut candidates: Vec<PathCandidate> = Vec::new();
    let spellings = if file_path.starts_with("file://") {
        std::iter::once(file_path.to_string())
            .chain(file_url_forms(file_path))
            .collect::<Vec<_>>()
    } else {
        forms(file_path)
    };
    for spelling in spellings {
        let absolute_path = resolve_to_cwd(&spelling, cwd);
        if !candidates
            .iter()
            .any(|candidate| candidate.absolute_path == absolute_path)
        {
            candidates.push(PathCandidate {
                spelling,
                absolute_path,
            });
        }
    }
    candidates
}

fn forms(path: &str) -> Vec<String> {
    let mut forms = variants(path);
    let plain_spaces = path.replace(UNICODE_SPACES, " ");
    forms.extend(variants(&plain_spaces));
    forms
}

/// File-URL variants, generated per decoded path segment and written back
/// percent-encoded. The host, drive colon, query and fragment are preserved;
/// an encoded slash never becomes a path separator.
fn file_url_forms(href: &str) -> Vec<String> {
    let Ok(url) = reqwest::Url::parse(href) else {
        return Vec::new();
    };
    let normalized = url.as_str();
    let Some(after_scheme) = normalized.find("://").map(|index| index + 3) else {
        return Vec::new();
    };
    let Some(path_start) = normalized[after_scheme..]
        .find('/')
        .map(|index| after_scheme + index)
    else {
        return Vec::new();
    };
    let encoded_path = url.path();
    let path_end = path_start + encoded_path.len();
    let names: Option<Vec<Vec<String>>> = encoded_path
        .split('/')
        .map(|segment| percent_decode(segment).map(|decoded| forms(&decoded)))
        .collect();
    let Some(names) = names else {
        return Vec::new();
    };
    let mut changed = Vec::new();
    for form in 1..names[0].len() {
        if names.iter().all(|variants| variants[form] == variants[0]) {
            continue;
        }
        let path = names
            .iter()
            .map(|variants| percent_encode(&variants[form]))
            .collect::<Vec<_>>()
            .join("/");
        changed.push(format!(
            "{}{}{}",
            &normalized[..path_start],
            path,
            &normalized[path_end..]
        ));
    }
    changed
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'():".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    encoded
}

const UNICODE_SPACES: &[char] = &[
    '\u{00A0}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}',
    '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{202F}', '\u{205F}', '\u{3000}',
];

/// The path itself and the spellings macOS commonly gives names a model may
/// type differently. Keep this order in sync with pi's `path-utils.ts`.
fn variants(path: &str) -> Vec<String> {
    let decomposed = macos_nfd(path);
    vec![
        path.to_string(),
        narrow_no_break_am_pm(path),
        decomposed.clone(),
        path.replace('\'', "\u{2019}"),
        decomposed.replace('\'', "\u{2019}"),
    ]
}

/// Replace ordinary spaces before AM/PM with the narrow no-break space used
/// by macOS screenshot names. Matching AM/PM is ASCII-case-insensitive.
fn narrow_no_break_am_pm(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut replaced = String::new();
    let mut copied = 0;
    for i in 0..bytes.len().saturating_sub(3) {
        let am = matches!(bytes[i + 1], b'A' | b'a') && matches!(bytes[i + 2], b'M' | b'm');
        let pm = matches!(bytes[i + 1], b'P' | b'p') && matches!(bytes[i + 2], b'M' | b'm');
        if bytes[i] == b' ' && (am || pm) && bytes[i + 3] == b'.' {
            replaced.push_str(&path[copied..i]);
            replaced.push(NARROW_NO_BREAK_SPACE);
            copied = i + 1;
        }
    }
    if copied == 0 {
        return path.to_string();
    }
    replaced.push_str(&path[copied..]);
    replaced
}

/// Whether lookup should stop at this candidate. `symlink_metadata` makes a
/// directory or dangling link named as written win over another spelling.
/// Only an actual absence tries the next candidate; permission/I/O errors are
/// left for the tool to report on this path rather than touching a sibling.
fn names_entry_or_failed_check(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Resolve the first existing candidate, retaining the spelling that found it
/// for user-facing read/edit output. If none exists, return the path as written.
pub fn resolve_read_candidate(file_path: &str, cwd: &Path) -> PathCandidate {
    let candidates = read_candidates(file_path, cwd);
    let written = candidates[0].clone();
    candidates
        .into_iter()
        .find(|candidate| names_entry_or_failed_check(&candidate.absolute_path))
        .unwrap_or(written)
}

/// The first existing path candidate, else the original path.
pub fn resolve_read_path(file_path: &str, cwd: &Path) -> PathBuf {
    resolve_read_candidate(file_path, cwd).absolute_path
}

/// Unicode canonical decomposition for macOS filesystem spellings.
fn macos_nfd(path: &str) -> String {
    path.nfd().collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn written_at_and_unicode_spaces_are_not_rewritten() {
        assert_eq!(
            expand_path("@types/global.d.ts"),
            PathBuf::from("@types/global.d.ts")
        );
        assert_eq!(
            expand_path("会議\u{3000}メモ.md"),
            PathBuf::from("会議\u{3000}メモ.md")
        );
        #[cfg(unix)]
        assert_eq!(expand_path("~\\literal"), PathBuf::from("~\\literal"));
        #[cfg(windows)]
        assert!(expand_path("~\\literal").ends_with("\\literal"));
        assert_eq!(
            expand_path("my\u{00A0}notes.md"),
            PathBuf::from("my\u{00A0}notes.md")
        );

        let cwd = Path::new("/tmp/work");
        assert_eq!(
            resolve_to_cwd("@types/global.d.ts", cwd),
            cwd.join("@types/global.d.ts")
        );
        assert_eq!(
            resolve_to_cwd("会議\u{3000}メモ.md", cwd),
            cwd.join("会議\u{3000}メモ.md")
        );
    }

    #[test]
    fn file_urls_decode_for_writes_and_vary_per_url_segment() {
        assert_eq!(
            resolve_to_cwd("file:///tmp/a%20b.txt", Path::new("/work")),
            Path::new("/tmp/a b.txt")
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            assert_eq!(
                resolve_to_cwd("file:///tmp/bad-%FF.txt", Path::new("/work"))
                    .as_os_str()
                    .as_bytes(),
                b"/tmp/bad-\xff.txt"
            );
        }
        let candidates = read_candidates(
            "file:///tmp/Screenshot%2010.00.00%20AM.png",
            Path::new("/work"),
        );
        assert!(candidates.iter().any(|candidate| {
            candidate.spelling.contains("%E2%80%AFAM.png")
                && candidate.absolute_path == Path::new("/tmp/Screenshot 10.00.00\u{202F}AM.png")
        }));
    }

    #[test]
    fn file_url_variants_preserve_encoded_slashes_and_suffixes() {
        let forms = file_url_forms("file:///tmp/a%2Fb%C2%A0c.txt?x=1#part");
        assert!(!forms.is_empty());
        assert!(forms.iter().all(|href| href.contains("a%2Fb")));
        assert!(forms.iter().all(|href| href.ends_with("?x=1#part")));
        assert!(forms.iter().any(|href| href.contains("a%2Fb%20c.txt")));
    }

    #[test]
    fn candidate_order_is_written_variants_then_plain_space_variants() {
        let path = "d'é\u{3000}memo.txt";
        let nfd = "d'e\u{0301}\u{3000}memo.txt";
        let plain = "d'é memo.txt";
        let plain_nfd = "d'e\u{0301} memo.txt";
        let candidates = read_candidates(path, Path::new("/tmp/work"));
        let spellings = candidates
            .iter()
            .map(|candidate| candidate.spelling.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            spellings,
            vec![
                path,
                nfd,
                "d’é\u{3000}memo.txt",
                "d’e\u{0301}\u{3000}memo.txt",
                plain,
                plain_nfd,
                "d’é memo.txt",
                "d’e\u{0301} memo.txt",
            ]
        );
        assert_eq!(
            candidates[0].absolute_path,
            Path::new("/tmp/work").join(path)
        );
    }

    #[test]
    fn screenshot_variant_is_case_insensitive_and_ordered_second() {
        for suffix in ["AM", "am", "PM", "pm"] {
            let path = format!("Screenshot 10.00.00 {suffix}.png");
            let narrow = format!("Screenshot 10.00.00\u{202F}{suffix}.png");
            let candidates = read_candidates(&path, Path::new("/tmp"));
            assert_eq!(candidates[1].spelling, narrow);
        }
    }

    #[test]
    fn written_path_wins_over_existing_plain_space_sibling() {
        let tmp = tempfile::tempdir().unwrap();
        let written = "会議\u{3000}メモ.md";
        std::fs::write(tmp.path().join(written), "written").unwrap();
        std::fs::write(tmp.path().join("会議 メモ.md"), "sibling").unwrap();
        let found = resolve_read_candidate(written, tmp.path());
        assert_eq!(found.spelling, written);
        assert_eq!(found.absolute_path, tmp.path().join(written));
        assert_eq!(
            std::fs::read_to_string(found.absolute_path).unwrap(),
            "written"
        );
    }

    #[test]
    fn unicode_space_falls_back_to_plain_space_only_when_absent() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("my notes.md"), "plain").unwrap();
        let found = resolve_read_candidate("my\u{00A0}notes.md", tmp.path());
        assert_eq!(found.spelling, "my notes.md");
        assert_eq!(found.absolute_path, tmp.path().join("my notes.md"));

        let missing = resolve_read_candidate("会議\u{3000}メモ.md", tmp.path());
        assert_eq!(missing.spelling, "会議\u{3000}メモ.md");
        assert_eq!(
            missing.absolute_path,
            tmp.path().join("会議\u{3000}メモ.md")
        );
    }

    #[test]
    fn narrow_space_curly_apostrophe_and_nfd_fallbacks_find_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let narrow = "Screenshot 2024-01-01 at 10.00.00\u{202F}AM.png";
        std::fs::write(tmp.path().join(narrow), "narrow").unwrap();
        assert_eq!(
            resolve_read_path("Screenshot 2024-01-01 at 10.00.00 AM.png", tmp.path()),
            tmp.path().join(narrow)
        );

        let curly_nfc = "Capture d’écran.txt";
        let curly_nfd = "Capture d’e\u{0301}cran.txt";
        std::fs::write(tmp.path().join(curly_nfd), "curly nfd").unwrap();
        let found = resolve_read_candidate("Capture d'écran.txt", tmp.path());
        // APFS may treat NFC/NFD as the same directory entry, in which case
        // the earlier curly-only candidate finds it. On filesystems that
        // distinguish them, the combined NFD + curly fallback must win.
        assert_eq!(
            std::fs::read_to_string(&found.absolute_path).unwrap(),
            "curly nfd"
        );
        assert!(
            ["Capture d'écran.txt", curly_nfc, curly_nfd].contains(&found.spelling.as_str()),
            "unexpected spelling: {}",
            found.spelling
        );
    }

    #[test]
    fn nfd_fallback_covers_non_latin_names() {
        let tmp = tempfile::tempdir().unwrap();
        let decomposed = "\u{1100}\u{1161}.txt";
        std::fs::write(tmp.path().join(decomposed), "hangul").unwrap();
        let found = resolve_read_candidate("\u{AC00}.txt", tmp.path());
        assert_eq!(
            std::fs::read_to_string(found.absolute_path).unwrap(),
            "hangul"
        );
    }

    #[test]
    fn lookup_never_rewrites_the_working_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().join("O'Brien café");
        let other = tmp.path().join("O’Brien café");
        std::fs::create_dir(&cwd).unwrap();
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("plan.md"), "other").unwrap();
        let found = resolve_read_candidate("plan.md", &cwd);
        assert_eq!(found.absolute_path, cwd.join("plan.md"));
        assert!(!found.absolute_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_link_named_as_written_wins_over_a_real_sibling() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        symlink("missing", tmp.path().join("a\u{00A0}b")).unwrap();
        std::fs::write(tmp.path().join("a b"), "sibling").unwrap();
        let found = resolve_read_candidate("a\u{00A0}b", tmp.path());
        assert_eq!(found.absolute_path, tmp.path().join("a\u{00A0}b"));
    }
}
