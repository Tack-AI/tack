//! Markdown component: renders markdown to styled lines via pulldown-cmark.
//! Port of tack-tui's `markdown.ts` rendering semantics (headings, code blocks,
//! lists, quotes, tables, links); mermaid fences render via an optional hook.

use std::hash::{Hash, Hasher};
use std::path::{Component as PathComponent, Path, PathBuf};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::component::Component;
use crate::line::{Line, Span};
use crate::style::{Color, Style};

/// Theme slots for markdown rendering.
#[derive(Clone, Copy, Debug)]
pub struct MarkdownTheme {
    pub heading: Style,
    pub code: Style,
    pub code_block: Style,
    pub code_block_border: Style,
    pub quote: Style,
    pub quote_border: Style,
    pub link: Style,
    pub link_url: Style,
    pub list_bullet: Style,
    pub hr: Style,
    /// Indent (in cells) prepended to code-block lines (TS markdown.codeBlockIndent).
    pub code_block_indent: u8,
}

impl Default for MarkdownTheme {
    fn default() -> Self {
        Self::dark()
    }
}

impl MarkdownTheme {
    /// TS pi dark.json md* slots.
    pub fn dark() -> Self {
        MarkdownTheme {
            heading: Style::new().bold().fg(Color::Rgb(0xf0, 0xc6, 0x74)),
            code: Style::new().fg(Color::Rgb(0x8a, 0xbe, 0xb7)),
            code_block: Style::new().fg(Color::Rgb(0xb5, 0xbd, 0x68)),
            code_block_border: Style::new().fg(Color::Rgb(0x80, 0x80, 0x80)),
            quote: Style::new().italic().fg(Color::Rgb(0x80, 0x80, 0x80)),
            quote_border: Style::new().fg(Color::Rgb(0x80, 0x80, 0x80)),
            link: Style::new().underline().fg(Color::Rgb(0x81, 0xa2, 0xbe)),
            link_url: Style::new().fg(Color::Rgb(0x66, 0x66, 0x66)),
            list_bullet: Style::new().fg(Color::Rgb(0x8a, 0xbe, 0xb7)),
            hr: Style::new().fg(Color::Rgb(0x80, 0x80, 0x80)),
            code_block_indent: 0,
        }
    }

    /// TS pi light.json md* slots.
    pub fn light() -> Self {
        MarkdownTheme {
            heading: Style::new().bold().fg(Color::Rgb(0x9a, 0x73, 0x26)),
            code: Style::new().fg(Color::Rgb(0x5a, 0x80, 0x80)),
            code_block: Style::new().fg(Color::Rgb(0x58, 0x84, 0x58)),
            code_block_border: Style::new().fg(Color::Rgb(0x6c, 0x6c, 0x6c)),
            quote: Style::new().italic().fg(Color::Rgb(0x6c, 0x6c, 0x6c)),
            quote_border: Style::new().fg(Color::Rgb(0x6c, 0x6c, 0x6c)),
            link: Style::new().underline().fg(Color::Rgb(0x54, 0x7d, 0xa7)),
            link_url: Style::new().fg(Color::Rgb(0x76, 0x76, 0x76)),
            list_bullet: Style::new().fg(Color::Rgb(0x58, 0x84, 0x58)),
            hr: Style::new().fg(Color::Rgb(0x6c, 0x6c, 0x6c)),
            code_block_indent: 0,
        }
    }
}

/// Link behavior for Markdown rendering. This stays separate from
/// [`MarkdownTheme`], so themes remain cheap `Copy` values while callers can
/// provide the session cwd and terminal capabilities.
#[derive(Clone, Copy, Debug)]
pub struct MarkdownOptions<'a> {
    /// Resolve relative file links against this local session directory.
    /// `None` keeps only explicitly openable URL schemes, matching the TUI
    /// library's upstream default.
    pub cwd: Option<&'a Path>,
    /// Emit OSC 8 hyperlinks when the terminal supports them.
    pub hyperlinks: bool,
    /// Print targets after clickable links too (TS markdown.showLinkUrls).
    pub show_link_urls: bool,
}

impl Default for MarkdownOptions<'_> {
    fn default() -> Self {
        Self {
            cwd: None,
            hyperlinks: crate::terminal::Capabilities::detect().hyperlinks,
            show_link_urls: false,
        }
    }
}

impl MarkdownOptions<'_> {
    /// Identity used by incremental render caches. Filesystem existence is
    /// deliberately checked again only when a render is otherwise needed.
    pub fn cache_key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.cwd.hash(&mut hasher);
        self.hyperlinks.hash(&mut hasher);
        self.show_link_urls.hash(&mut hasher);
        hasher.finish()
    }
}

/// Markdown renderer component.
#[derive(Debug)]
pub struct Markdown<'a> {
    text: String,
    pub theme: MarkdownTheme,
    options: MarkdownOptions<'a>,
    cache: Option<(u16, u64, Vec<Line>)>,
}

impl<'a> Markdown<'a> {
    pub fn new(text: impl Into<String>, theme: MarkdownTheme) -> Self {
        Self::new_with_options(text, theme, MarkdownOptions::default())
    }

    pub fn new_with_options(
        text: impl Into<String>,
        theme: MarkdownTheme,
        options: MarkdownOptions<'a>,
    ) -> Self {
        Markdown {
            text: text.into(),
            theme,
            options,
            cache: None,
        }
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.invalidate();
    }

    pub fn set_options(&mut self, options: MarkdownOptions<'a>) {
        self.options = options;
        self.invalidate();
    }
}

impl Component for Markdown<'_> {
    fn render(&mut self, width: u16) -> Vec<Line> {
        let options_key = self.options.cache_key();
        if let Some((w, key, ref lines)) = self.cache
            && w == width
            && key == options_key
        {
            return lines.clone();
        }
        let lines = render_markdown_with_options(
            &self.text,
            width as usize,
            &self.theme,
            self.options,
            None,
        );
        self.cache = Some((width, options_key, lines.clone()));
        lines
    }

    fn invalidate(&mut self) {
        self.cache = None;
    }
}

/// URL a terminal can open for a Markdown href, resolving file paths against
/// the session cwd. Line/column suffixes commonly emitted by agents are not
/// part of the filesystem name and are removed before the existence check.
///
/// Generated file URLs are host-less URLs for the local TUI filesystem only.
/// Remote sessions must not reinterpret a remote cwd as a local file host.
pub fn resolve_link_url(href: &str, cwd: &Path) -> Option<String> {
    if is_openable_url(href) {
        return terminal_safe_url(href).then(|| href.to_string());
    }
    let file_path = strip_line_suffix(href);
    if file_path.is_empty() {
        return None;
    }
    let file_path = expand_tilde(file_path);
    let absolute = if file_path.is_absolute() {
        file_path
    } else {
        let base = if cwd.is_absolute() {
            cwd.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(cwd)
        };
        base.join(file_path)
    };
    let absolute = normalize_path(&absolute);
    absolute.exists().then(|| path_to_file_url(&absolute))
}

fn default_link_url(href: &str, options: MarkdownOptions<'_>) -> Option<String> {
    if is_openable_url(href) {
        terminal_safe_url(href).then(|| href.to_string())
    } else {
        options.cwd.and_then(|cwd| resolve_link_url(href, cwd))
    }
}

fn is_openable_url(href: &str) -> bool {
    let Some((scheme, _)) = href.split_once(':') else {
        return false;
    };
    ["http", "https", "mailto", "file"]
        .iter()
        .any(|candidate| scheme.eq_ignore_ascii_case(candidate))
}

fn terminal_safe_url(url: &str) -> bool {
    !url.chars().any(char::is_control)
}

fn strip_line_suffix(href: &str) -> &str {
    if let Some(index) = href.rfind("#L")
        && valid_line_range(&href[index + 2..])
    {
        return &href[..index];
    }
    let Some((base, first)) = href.rsplit_once(':') else {
        return href;
    };
    if first.is_empty() || !first.bytes().all(|b| b.is_ascii_digit()) {
        return href;
    }
    if let Some((base, second)) = base.rsplit_once(':')
        && !second.is_empty()
        && second.bytes().all(|b| b.is_ascii_digit())
    {
        return base;
    }
    base
}

fn valid_line_range(suffix: &str) -> bool {
    let (line, range) = suffix
        .split_once('-')
        .map_or((suffix, None), |(line, end)| (line, Some(end)));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    digits(line) && range.is_none_or(|end| digits(end.strip_prefix('L').unwrap_or(end)))
}

fn expand_tilde(path: &str) -> PathBuf {
    let home = || {
        #[cfg(windows)]
        {
            std::env::var_os("USERPROFILE").map(PathBuf::from)
        }
        #[cfg(not(windows))]
        {
            std::env::var_os("HOME").map(PathBuf::from)
        }
    };
    if path == "~" {
        return home().unwrap_or_else(|| PathBuf::from(path));
    }
    let rest = path.strip_prefix("~/");
    #[cfg(windows)]
    let rest = rest.or_else(|| path.strip_prefix("~\\"));
    if let Some(rest) = rest
        && let Some(home) = home()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            PathComponent::CurDir => {}
            PathComponent::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(unix)]
fn file_url_path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt as _;

    path.as_os_str().as_bytes().to_vec()
}

#[cfg(not(unix))]
fn file_url_path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().replace('\\', "/").into_bytes()
}

fn path_to_file_url(path: &Path) -> String {
    let path = file_url_path_bytes(path);
    // A Windows UNC path already carries its host; do not turn it into a
    // host-less local path with extra slashes.
    let unc = cfg!(windows) && path.starts_with(b"//");
    let mut url = if unc {
        String::from("file:")
    } else {
        String::from("file://")
    };
    if !unc && !path.starts_with(b"/") {
        url.push('/');
    }
    for byte in path {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                url.push(byte as char)
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(url, "%{byte:02X}");
            }
        }
    }
    url
}

fn bare_url_start(text: &str) -> Option<usize> {
    text.char_indices()
        .find(|(index, _)| {
            let rest = &text[*index..];
            if !rest.starts_with("http://") && !rest.starts_with("https://") {
                return false;
            }
            text[..*index].chars().next_back().is_none_or(|previous| {
                previous.is_whitespace()
                    || "([{<'\"，。、！？：；「」【】（）《》".contains(previous)
            })
        })
        .map(|(index, _)| index)
}

fn bare_url_end(text: &str) -> usize {
    let mut end = text.len();
    for (index, c) in text.char_indices() {
        if c.is_whitespace()
            || matches!(
                c,
                '<' | '>'
                    | '"'
                    | '\''
                    | '，'
                    | '。'
                    | '、'
                    | '！'
                    | '？'
                    | '：'
                    | '；'
                    | '「'
                    | '」'
                    | '【'
                    | '】'
                    | '（'
                    | '）'
                    | '《'
                    | '》'
                    | '〈'
                    | '〉'
            )
        {
            end = index;
            break;
        }
    }
    while end > 0 {
        let c = text[..end].chars().next_back().expect("nonempty url");
        let trim = matches!(c, '.' | ',' | '!' | '?' | ';' | ':')
            || (matches!(c, ')' | ']' | '}') && {
                let (open, close) = match c {
                    ')' => ('(', ')'),
                    ']' => ('[', ']'),
                    '}' => ('{', '}'),
                    _ => unreachable!(),
                };
                text[..end].matches(close).count() > text[..end].matches(open).count()
            });
        if !trim {
            break;
        }
        end -= c.len_utf8();
    }
    end
}

/// marked tokenizes bare HTTP(S) URLs before inline emphasis. pulldown-cmark
/// leaves them as text, so recognize them at the same rendering boundary.
fn push_inline_text(
    inline: &mut Line,
    text: &str,
    base: Style,
    theme: &MarkdownTheme,
    markdown_options: MarkdownOptions<'_>,
) {
    let mut rest = text;
    while let Some(start) = bare_url_start(rest) {
        inline.push(Span::styled(&rest[..start], base));
        let url_text = &rest[start..];
        let end = bare_url_end(url_text);
        if end == 0 {
            break;
        }
        let url = &url_text[..end];
        let clickable = markdown_options.hyperlinks && terminal_safe_url(url);
        if clickable {
            inline.push(Span::raw(osc8_open(url)));
        }
        inline.push(Span::styled(url, theme.link));
        if clickable {
            inline.push(Span::raw(OSC8_CLOSE));
        }
        rest = &url_text[end..];
    }
    inline.push(Span::styled(rest, base));
}

const OSC8_CLOSE: &str = "\x1b]8;;\x1b\\";

fn osc8_open(url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\")
}

fn osc8_marker(span: &Span) -> Option<Option<&str>> {
    if !span.zero_width {
        return None;
    }
    if span.text.as_ref() == OSC8_CLOSE {
        return Some(None);
    }
    span.text
        .strip_prefix("\x1b]8;;")
        .and_then(|text| text.strip_suffix("\x1b\\"))
        .map(Some)
}

/// Close and reopen OSC 8 links at physical row boundaries. Raw spans ride
/// through the generic wrapper unchanged; without this pass an opener can be
/// left on the previous row when a long link label wraps.
fn balance_hyperlinks(lines: Vec<Line>) -> Vec<Line> {
    if lines.len() <= 1 {
        return lines;
    }
    let mut active: Option<String> = None;
    let mut balanced = Vec::with_capacity(lines.len());
    for line in lines {
        let mut row = Line::new();
        if let Some(url) = active.as_deref() {
            row.push(Span::raw(osc8_open(url)));
        }
        for span in line.spans {
            if let Some(url) = osc8_marker(&span) {
                active = url.map(str::to_string);
            }
            row.push(span);
        }
        if active.is_some() {
            row.push(Span::raw(OSC8_CLOSE));
        }
        balanced.push(row);
    }
    balanced
}

/// pulldown-cmark is CommonMark-strict: an ordered list may only interrupt a
/// paragraph when it starts at 1. TS pi's `marked` interrupts on any start
/// number, and models routinely emit grouped lists like
/// "**Section:**\n4. ...\n5. ..." (no blank line before the first item).
/// Insert a blank line before such items so they parse as lists — the list
/// keeps its start number, so items render with their original numbering.
pub fn normalize_list_interruptions(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut in_fence: Option<char> = None; // '`' or '~'
    let mut prev: Option<&str> = None;
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        // Track fenced code blocks (``` or ~~~) so list-looking lines inside
        // them are left alone.
        if let Some(marker) = trimmed.chars().next().filter(|c| *c == '`' || *c == '~') {
            let run = trimmed.chars().take_while(|c| *c == marker).count();
            if run >= 3 {
                match in_fence {
                    None => in_fence = Some(marker),
                    Some(m) if m == marker => in_fence = None,
                    _ => {}
                }
            }
        }
        if in_fence.is_none()
            && ordered_item_number(trimmed).is_some_and(|n| n != 1)
            && prev.is_some_and(|p| {
                let p = p.trim_start();
                !p.trim().is_empty() && ordered_item_number(p).is_none() && !is_bullet_item(p)
            })
        {
            out.push('\n'); // blank line so the list may interrupt the paragraph
        }
        out.push_str(line);
        if lines.peek().is_some() {
            out.push('\n');
        }
        prev = Some(line);
    }
    out
}

/// Parse an ordered-list item marker ("4. ", "12) ") from a trimmed line.
fn ordered_item_number(trimmed: &str) -> Option<u64> {
    let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 9 {
        return None;
    }
    let rest = &trimmed[digits.len()..];
    let mut chars = rest.chars();
    match chars.next() {
        Some('.') | Some(')') => {}
        _ => return None,
    }
    match chars.next() {
        None => {}
        Some(c) if c.is_whitespace() => {}
        _ => return None,
    }
    digits.parse().ok()
}

fn is_bullet_item(trimmed: &str) -> bool {
    let mut chars = trimmed.chars();
    matches!(chars.next(), Some('-' | '+' | '*')) && chars.next().is_some_and(char::is_whitespace)
}

/// Render markdown text into styled lines (used standalone too).
pub fn render_markdown(text: &str, width: usize, theme: &MarkdownTheme) -> Vec<Line> {
    render_markdown_with_options(text, width, theme, MarkdownOptions::default(), None)
}

/// Mermaid hook: called with the diagram source and content width for
/// ```mermaid code blocks; returning `Some` replaces the code block with
/// custom lines (e.g. a rendered image), `None` falls back to plain
/// code-block rendering.
pub type MermaidHook<'a> = &'a mut dyn FnMut(&str, usize) -> Option<Vec<Line>>;

/// Closed-ness of every mermaid fence in `text`, in document order. While a
/// mermaid fence is still streaming (unclosed), rendering its partial source
/// as an image would morph the image on every delta — the hook must only
/// fire for closed fences (partial source renders as plain code).
fn mermaid_fences_closed(text: &str) -> Vec<bool> {
    let mut states = Vec::new();
    let mut open: Option<bool> = None; // Some(true) if the open fence is mermaid
    for line in text.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if !is_fence {
            continue;
        }
        match open {
            None => {
                let lang = trimmed[3..].trim();
                let is_mermaid = lang.eq_ignore_ascii_case("mermaid");
                if is_mermaid {
                    states.push(false);
                }
                open = Some(is_mermaid);
            }
            Some(is_mermaid) => {
                if is_mermaid && let Some(last) = states.last_mut() {
                    *last = true;
                }
                open = None;
            }
        }
    }
    states
}

/// Render markdown with an optional mermaid hook (see [`MermaidHook`]).
pub fn render_markdown_with(
    text: &str,
    width: usize,
    theme: &MarkdownTheme,
    mermaid: Option<MermaidHook<'_>>,
) -> Vec<Line> {
    render_markdown_with_options(text, width, theme, MarkdownOptions::default(), mermaid)
}

/// Render markdown with explicit link behavior and an optional mermaid hook.
pub fn render_markdown_with_options(
    text: &str,
    width: usize,
    theme: &MarkdownTheme,
    markdown_options: MarkdownOptions<'_>,
    mut mermaid: Option<MermaidHook<'_>>,
) -> Vec<Line> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let normalized = normalize_list_interruptions(text);
    let mermaid_closed = if mermaid.is_some() {
        mermaid_fences_closed(&normalized)
    } else {
        Vec::new()
    };
    let mut mermaid_block_index = 0usize;
    let parser = Parser::new_ext(&normalized, options);
    let mut out: Vec<Line> = Vec::new();
    let mut inline: Line = Line::new();
    let mut style_stack: Vec<Style> = vec![Style::default()];
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_text = String::new();
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut quote_depth = 0usize;
    struct ActiveLink {
        href: String,
        text: String,
        url: Option<String>,
        clickable: bool,
        in_table: bool,
    }
    let mut active_link: Option<ActiveLink> = None;
    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut table_row: Vec<String> = Vec::new();
    let mut table_cell = String::new();
    // Span index where a pending bullet marker goes: TaskListMarker arrives
    // AFTER Start(Item), so the checkbox state can't be known at item start.
    let mut pending_bullet: Option<usize> = None;

    let flush_inline =
        |out: &mut Vec<Line>, inline: &mut Line, quote_depth: usize, theme: &MarkdownTheme| {
            if inline.is_empty() {
                return;
            }
            let mut line = std::mem::take(inline);
            if quote_depth > 0 {
                line.spans.insert(
                    0,
                    Span::styled("│ ".repeat(quote_depth), theme.quote_border),
                );
                for span in &mut line.spans {
                    span.style = span.style.merged_with(&theme.quote);
                }
            }
            out.extend(balance_hyperlinks(line.wrap(width.max(1))));
        };

    for event in parser {
        // A bullet item with no TaskListMarker gets the default "• " marker,
        // flushed before its first content/structural event.
        if !matches!(event, Event::TaskListMarker(_))
            && let Some(idx) = pending_bullet.take()
        {
            inline
                .spans
                .insert(idx, Span::styled("• ", theme.list_bullet));
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { .. } => {
                    style_stack.push(theme.heading);
                }
                Tag::CodeBlock(kind) => {
                    in_code_block = true;
                    code_lang = match kind {
                        pulldown_cmark::CodeBlockKind::Fenced(lang) => lang.to_string(),
                        pulldown_cmark::CodeBlockKind::Indented => String::new(),
                    };
                }
                Tag::List(start) => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    list_stack.push(start);
                }
                Tag::Item => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    let depth = list_stack.len() - 1;
                    inline.push(Span::plain("  ".repeat(depth)));
                    match list_stack.last_mut().expect("list stack") {
                        Some(n) => {
                            let marker = format!("{n}. ");
                            *n += 1;
                            inline.push(Span::styled(marker, theme.list_bullet));
                        }
                        None => {
                            // Bullet/task marker deferred: TaskListMarker
                            // (when present) is emitted after Start(Item).
                            pending_bullet = Some(inline.spans.len());
                        }
                    }
                }
                Tag::BlockQuote(_) => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    quote_depth += 1;
                }
                Tag::Strong => style_stack.push(Style::new().bold()),
                Tag::Emphasis => style_stack.push(Style::new().italic()),
                Tag::Strikethrough => {
                    style_stack.push(Style {
                        strikethrough: true,
                        ..Style::default()
                    });
                }
                Tag::Link { dest_url, .. } => {
                    let href = dest_url.to_string();
                    let url = default_link_url(&href, markdown_options);
                    let clickable = url.is_some() && markdown_options.hyperlinks && !in_table;
                    let base = if url.is_some() {
                        theme.link
                    } else {
                        // An unresolved target must not look clickable.
                        *style_stack.last().expect("style stack")
                    };
                    style_stack.push(base);
                    if clickable {
                        inline.push(Span::raw(osc8_open(url.as_deref().expect("link url"))));
                    }
                    active_link = Some(ActiveLink {
                        href,
                        text: String::new(),
                        url,
                        clickable,
                        in_table,
                    });
                }
                Tag::Table(_) => {
                    in_table = true;
                    table_rows.clear();
                }
                Tag::TableHead => {
                    in_table_head = true;
                    table_row = Vec::new();
                }
                Tag::TableRow => {
                    table_row = Vec::new();
                }
                Tag::TableCell => {
                    table_cell = String::new();
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    out.push(Line::new());
                }
                TagEnd::Heading(_) => {
                    style_stack.pop();
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    out.push(Line::new());
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    let indent = " ".repeat(theme.code_block_indent as usize);
                    let mermaid_lines = if code_lang.trim().eq_ignore_ascii_case("mermaid") {
                        let index = mermaid_block_index;
                        mermaid_block_index += 1;
                        // Only closed fences render as images (see
                        // mermaid_fences_closed): an unclosed fence is still
                        // streaming and its partial source must stay a plain
                        // code block until it completes.
                        if mermaid_closed.get(index).copied().unwrap_or(true) {
                            mermaid.as_deref_mut().and_then(|hook| {
                                hook(code_text.trim_end_matches('\n'), width.saturating_sub(4))
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(image) = mermaid_lines {
                        out.extend(image);
                    } else {
                        for spans in crate::syntax::highlight_block(
                            code_text.trim_end_matches('\n'),
                            &code_lang,
                        ) {
                            let mut rendered = Line::new();
                            rendered.push(Span::plain(indent.clone()));
                            rendered.push(Span::styled("│ ", theme.code_block_border));
                            rendered.push(Span::plain(" "));
                            for mut span in spans {
                                span.style = span.style.merged_with(&theme.code_block);
                                rendered.push(span);
                            }
                            out.push(rendered);
                        }
                    }
                    code_text.clear();
                    out.push(Line::new());
                }
                TagEnd::List(_) => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    list_stack.pop();
                    if list_stack.is_empty() {
                        out.push(Line::new());
                    }
                }
                TagEnd::Item => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                }
                TagEnd::BlockQuote(_) => {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    quote_depth = quote_depth.saturating_sub(1);
                    if quote_depth == 0 {
                        out.push(Line::new());
                    }
                }
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough => {
                    style_stack.pop();
                }
                TagEnd::Link => {
                    if let Some(link) = active_link.take() {
                        if link.clickable {
                            inline.push(Span::raw(OSC8_CLOSE));
                        }
                        // Show the original target when it cannot be clicked, or
                        // when requested, unless the label already displays it.
                        let show_target = (!link.clickable || markdown_options.show_link_urls)
                            && link.text != link.href
                            && format!("mailto:{}", link.text) != link.href;
                        if show_target {
                            let target = format!(" ({})", link.href);
                            if link.in_table {
                                table_cell.push_str(&target);
                            } else {
                                inline.push(Span::styled(target, theme.link_url));
                            }
                        }
                    }
                    style_stack.pop();
                }
                TagEnd::TableHead => {
                    in_table_head = false;
                    table_rows.push(std::mem::take(&mut table_row));
                }
                TagEnd::TableRow => {
                    if !in_table_head {
                        table_rows.push(std::mem::take(&mut table_row));
                    }
                }
                TagEnd::TableCell => {
                    table_row.push(std::mem::take(&mut table_cell));
                }
                TagEnd::Table => {
                    in_table = false;
                    render_table(&table_rows, width, theme, &mut out);
                    table_rows.clear();
                    out.push(Line::new());
                }
                _ => {}
            },
            Event::Text(text) => {
                if in_code_block {
                    code_text.push_str(&text);
                } else if in_table {
                    table_cell.push_str(&text);
                    if let Some(link) = &mut active_link {
                        link.text.push_str(&text);
                    }
                } else {
                    let base = *style_stack.last().expect("style stack");
                    if let Some(link) = &mut active_link {
                        link.text.push_str(&text);
                        inline.push(Span::styled(text.to_string(), base));
                    } else {
                        push_inline_text(&mut inline, &text, base, theme, markdown_options);
                    }
                }
            }
            Event::Code(code) => {
                if let Some(link) = &mut active_link {
                    link.text.push_str(&code);
                }
                if in_table {
                    table_cell.push_str(&code);
                } else {
                    inline.push(Span::styled(format!("`{code}`"), theme.code));
                }
            }
            Event::SoftBreak => {
                if let Some(link) = &mut active_link {
                    link.text.push(' ');
                }
                inline.push(Span::plain(" "));
            }
            Event::HardBreak => {
                let reopen = active_link
                    .as_ref()
                    .filter(|link| link.clickable)
                    .and_then(|link| link.url.clone());
                if let Some(url) = reopen {
                    inline.push(Span::raw(OSC8_CLOSE));
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                    inline.push(Span::raw(osc8_open(&url)));
                } else {
                    flush_inline(&mut out, &mut inline, quote_depth, theme);
                }
            }
            Event::Rule => {
                flush_inline(&mut out, &mut inline, quote_depth, theme);
                out.push(Line::styled("─".repeat(width.max(4)), theme.hr));
                out.push(Line::new());
            }
            Event::TaskListMarker(checked) => {
                if let Some(idx) = pending_bullet.take() {
                    let marker = if checked { "☑ " } else { "☐ " };
                    inline
                        .spans
                        .insert(idx, Span::styled(marker, theme.list_bullet));
                }
            }
            _ => {}
        }
    }
    flush_inline(&mut out, &mut inline, quote_depth, theme);
    // Trim trailing blank lines.
    while out.last().is_some_and(Line::is_empty) {
        out.pop();
    }
    let _ = code_lang;
    out
}

fn render_table(rows: &[Vec<String>], width: usize, theme: &MarkdownTheme, out: &mut Vec<Line>) {
    if rows.is_empty() {
        return;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    // Natural column widths, capped so one wide cell can't starve the others.
    let mut col_widths = vec![0usize; cols];
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            col_widths[i] = col_widths[i].max(crate::line::grapheme_width(cell));
        }
    }
    // Chrome: "│ " + (cols - 1) × " │ " + " │" = 3 × cols + 1 (TS pi
    // borderOverhead) — cells are padded with a space on BOTH sides.
    let chrome = cols * 3 + 1;
    let available = width.saturating_sub(chrome).max(cols * 3);
    let natural: usize = col_widths.iter().sum();
    if natural > available {
        // Fair share first (small columns keep their natural width), then
        // distribute the leftover to the widest columns. Floor of 3 cells
        // keeps content readable instead of collapsing to "…".
        let base = (available / cols).max(3);
        let mut widths: Vec<usize> = col_widths.iter().map(|w| (*w).min(base)).collect();
        let mut leftover = available.saturating_sub(widths.iter().sum()) as i64;
        while leftover > 0 {
            // Give one cell to each column that's below its natural width,
            // widest deficit first.
            let Some((best, _)) = widths
                .iter()
                .enumerate()
                .filter(|(i, w)| **w < col_widths[*i])
                .max_by_key(|(i, w)| col_widths[*i] - **w)
            else {
                break;
            };
            widths[best] += 1;
            leftover -= 1;
        }
        col_widths = widths;
    }
    // Cells wrap at width >= 1; keep borders aligned with padded cells.
    for w in &mut col_widths {
        *w = (*w).max(1);
    }

    // Box-drawing borders like TS pi: ┌─┬─┐ / ├─┼─┤ / └─┴─┘, with a
    // horizontal separator under the header and between every body row.
    let border = |left: char, junction: char, right: char| -> Line {
        let mut s = String::new();
        s.push(left);
        for (i, w) in col_widths.iter().enumerate() {
            s.push_str(&"─".repeat(w + 2));
            s.push(if i + 1 < cols { junction } else { right });
        }
        Line::styled(s, theme.quote_border)
    };
    let push_row = |out: &mut Vec<Line>, row: &[String], header: bool| {
        // Wrap each cell into its column; the row takes as many visual lines
        // as its tallest cell.
        let wrapped: Vec<Vec<Line>> = (0..cols)
            .map(|i| {
                let cell = row.get(i).map(String::as_str).unwrap_or("");
                let w = col_widths[i];
                let mut pieces = Line::plain(cell.to_string()).wrap(w);
                for piece in &mut pieces {
                    piece.pad_right(w, Style::default());
                }
                pieces
            })
            .collect();
        let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        for sub in 0..height {
            let mut line = Line::new();
            line.push(Span::styled("│ ", theme.quote_border));
            for (i, cell_lines) in wrapped.iter().enumerate() {
                let style = if header {
                    Style::new().bold()
                } else {
                    Style::default()
                };
                match cell_lines.get(sub) {
                    Some(piece) => {
                        let mut piece = piece.clone();
                        for span in &mut piece.spans {
                            span.style = span.style.merged_with(&style);
                        }
                        for span in piece.spans {
                            line.push(span);
                        }
                    }
                    None => line.push(Span::plain(" ".repeat(col_widths[i]))),
                }
                line.push(Span::styled(
                    if i + 1 < cols { " │ " } else { " │" },
                    theme.quote_border,
                ));
            }
            out.push(line);
        }
    };

    out.push(border('┌', '┬', '┐'));
    push_row(out, &rows[0], true);
    out.push(border('├', '┼', '┤'));
    for (i, row) in rows.iter().enumerate().skip(1) {
        if i > 1 {
            out.push(border('├', '┼', '┤'));
        }
        push_row(out, row, false);
    }
    out.push(border('└', '┴', '┘'));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn visible_text(lines: &[Line]) -> String {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .filter(|span| !span.zero_width)
                    .map(|span| span.text.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn raw_controls(lines: &[Line]) -> String {
        lines
            .iter()
            .flat_map(|line| &line.spans)
            .filter(|span| span.zero_width)
            .map(|span| span.text.as_ref())
            .collect()
    }

    fn link_options(hyperlinks: bool, show_link_urls: bool) -> MarkdownOptions<'static> {
        MarkdownOptions {
            cwd: None,
            hyperlinks,
            show_link_urls,
        }
    }

    #[test]
    fn renders_basics() {
        let lines = render_markdown(
            "# Title\n\nSome **bold** and `code`.\n\n- a\n- b\n",
            40,
            &MarkdownTheme::default(),
        );
        let texts: Vec<String> = lines.iter().map(Line::text).collect();
        assert!(texts.iter().any(|t| t.contains("Title")));
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Some **bold") || t.contains("bold"))
        );
        assert!(texts.iter().any(|t| t.contains("• a")));
        assert!(texts.iter().any(|t| t.contains("• b")));
    }

    #[test]
    fn renders_code_block_with_border() {
        let lines = render_markdown(
            "```rust\nfn main() {}\n```\n",
            40,
            &MarkdownTheme::default(),
        );
        assert!(lines.iter().any(|l| l.text().contains("│  fn main() {}")));
    }

    #[test]
    fn mermaid_hook_fires_only_for_closed_fences() {
        let mut calls: Vec<String> = Vec::new();
        let mut hook = |source: &str, _w: usize| -> Option<Vec<Line>> {
            calls.push(source.to_string());
            Some(vec![Line::plain("IMAGE")])
        };
        // Closed fence: hook fires, image replaces the code block.
        let closed = render_markdown_with(
            "```mermaid\nflowchart LR; A-->B\n```\n",
            40,
            &MarkdownTheme::default(),
            Some(&mut hook),
        );
        assert_eq!(calls.len(), 1);
        assert!(closed.iter().any(|l| l.text() == "IMAGE"));

        // Unclosed fence (still streaming): hook must NOT fire; the partial
        // source stays a plain code block.
        let mut calls2: Vec<String> = Vec::new();
        let mut hook2 = |source: &str, _w: usize| -> Option<Vec<Line>> {
            calls2.push(source.to_string());
            Some(vec![Line::plain("IMAGE")])
        };
        let open = render_markdown_with(
            "```mermaid\nflowchart LR; A-->\n",
            40,
            &MarkdownTheme::default(),
            Some(&mut hook2),
        );
        assert!(calls2.is_empty());
        assert!(!open.iter().any(|l| l.text() == "IMAGE"));
        assert!(open.iter().any(|l| l.text().contains("flowchart LR; A-->")));
    }

    #[test]
    fn task_list_markers_track_their_own_item() {
        // Regression: TaskListMarker arrives after Start(Item), but the
        // marker was chosen at item start — every item rendered the
        // PREVIOUS item's checkbox state (first always "•").
        let lines = render_markdown(
            "- [x] done\n- [ ] todo\n- plain\n",
            40,
            &MarkdownTheme::default(),
        );
        let texts: Vec<String> = lines.iter().map(Line::text).collect();
        assert!(texts.iter().any(|t| t.contains("☑ done")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("☐ todo")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("• plain")), "{texts:?}");
    }

    #[test]
    fn table_draws_box_borders() {
        // TS pi parity: full box with horizontal lines — top border, header
        // separator, a separator between body rows, and a bottom border.
        let lines = render_markdown(
            "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n",
            40,
            &MarkdownTheme::default(),
        );
        let texts: Vec<String> = lines.iter().map(Line::text).collect();
        assert!(texts.iter().any(|t| t == "┌───┬───┐"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "│ a │ b │"), "{texts:?}");
        assert_eq!(
            texts.iter().filter(|t| *t == "├───┼───┤").count(),
            2,
            "header + inter-row separators: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "└───┴───┘"), "{texts:?}");
        // Border junctions align with the interior "│" of data rows
        // (compare char positions, not bytes: "─" is 3 bytes, " " is 1).
        let data = texts.iter().find(|t| t.contains('a')).unwrap();
        let top = texts.iter().find(|t| t.starts_with('┌')).unwrap();
        let data_bar = data
            .chars()
            .enumerate()
            .filter(|(_, c)| *c == '│')
            .nth(1)
            .map(|(i, _)| i)
            .unwrap();
        let top_junction = top.chars().position(|c| c == '┬').unwrap();
        assert_eq!(data_bar, top_junction, "{data} vs {top}");
    }

    #[test]
    fn renders_table() {
        let lines = render_markdown(
            "| a | b |\n|---|---|\n| 1 | 2 |\n",
            40,
            &MarkdownTheme::default(),
        );
        assert!(lines.iter().any(|l| l.text().contains('│')));
    }

    #[test]
    fn table_keeps_all_content_when_narrow() {
        // Wide cells in a narrow viewport: wrap instead of truncating to "…".
        let md = "| Name | Description |\n|---|---|\n| alpha | a fairly long description of the thing |\n| beta | short |\n";
        let lines = render_markdown(md, 30, &MarkdownTheme::default());
        let text: String = lines.iter().map(Line::text).collect::<Vec<_>>().join("\n");
        assert!(!text.contains('…'), "no truncation expected:\n{text}");
        // Content survives across wrapped sub-rows (never lost or "…"ed).
        assert!(text.contains("alph"), "{text}");
        assert!(text.contains("beta"), "{text}");
        assert!(text.contains("fairly long"), "{text}");
        assert!(text.contains("description of the"), "{text}");
        // Rows wrap: more visual lines than table rows.
        let row_lines = lines.iter().filter(|l| l.text().starts_with('│')).count();
        assert!(row_lines > 4, "expected wrapped sub-rows:\n{text}");
    }

    #[test]
    fn table_body_first_cell_not_dropped() {
        // Regression: the first body cell used to leak out of the table.
        let lines = render_markdown(
            "| h1 | h2 |\n|---|---|\n| body1 | body2 |\n",
            40,
            &MarkdownTheme::default(),
        );
        let text: String = lines.iter().map(Line::text).collect::<Vec<_>>().join("\n");
        assert!(text.contains("body1"), "{text}");
        assert!(text.contains("body2"), "{text}");
    }

    #[test]
    fn ordered_list_starting_above_one_after_paragraph_gets_own_lines() {
        // Regression (marked parity): "**Section:**\n4. ...\n5. ..." without a
        // blank line — CommonMark absorbs the items into the paragraph; TS
        // pi's marked renders each item on its own line with its number.
        let md = "1. first\n2. second\n3. third\n\n**Section A:**\n4. fourth\n5. fifth\n\n**Section B:**\n9. ninth\n";
        let lines = render_markdown(md, 120, &MarkdownTheme::default());
        let texts: Vec<String> = lines.iter().map(Line::text).collect();
        let find = |needle: &str| texts.iter().position(|t| t.contains(needle));
        let (a, b, c) = (find("Section A:"), find("4. fourth"), find("5. fifth"));
        assert!(a.is_some() && b.is_some() && c.is_some(), "{texts:?}");
        assert!(
            a < b && b < c,
            "items must follow the heading, one per line: {texts:?}"
        );
        assert!(
            find("9. ninth").is_some(),
            "start number preserved: {texts:?}"
        );
    }

    #[test]
    fn normalize_skips_fenced_code_and_continuing_lists() {
        // List-looking lines inside fences are untouched.
        let md = "```\n2. not a list\n```\n";
        assert_eq!(normalize_list_interruptions(md), md);
        // Consecutive items (3. → 4.) stay in one list — no blank inserted.
        let md = "3. a\n4. b\n";
        assert_eq!(normalize_list_interruptions(md), md);
        // After a blank line nothing to do.
        let md = "para\n\n2. item\n";
        assert_eq!(normalize_list_interruptions(md), md);
        // Paragraph interrupted by a "4." item gets the blank line.
        let md = "**Head:**\n4. item\n5. next\n";
        assert_eq!(
            normalize_list_interruptions(md),
            "**Head:**\n\n4. item\n5. next\n"
        );
    }

    #[test]
    fn openable_links_emit_osc8_and_hide_redundant_targets() {
        let lines = render_markdown_with_options(
            "[Pi](https://pi.dev/) [mail](mailto:a@b.c) [file](file:///tmp/a)",
            100,
            &MarkdownTheme::default(),
            link_options(true, false),
            None,
        );
        let controls = raw_controls(&lines);
        assert!(
            controls.contains("\x1b]8;;https://pi.dev/\x1b\\"),
            "{controls:?}"
        );
        assert!(
            controls.contains("\x1b]8;;mailto:a@b.c\x1b\\"),
            "{controls:?}"
        );
        assert!(
            controls.contains("\x1b]8;;file:///tmp/a\x1b\\"),
            "{controls:?}"
        );
        assert_eq!(controls.matches(OSC8_CLOSE).count(), 3);
        assert_eq!(visible_text(&lines), "Pi mail file");
    }

    #[test]
    fn show_link_urls_prints_targets_even_when_clickable() {
        let lines = render_markdown_with_options(
            "[Pi](https://pi.dev/)",
            100,
            &MarkdownTheme::default(),
            link_options(true, true),
            None,
        );
        assert!(raw_controls(&lines).contains("\x1b]8;;https://pi.dev/\x1b\\"));
        assert_eq!(visible_text(&lines), "Pi (https://pi.dev/)");
    }

    #[test]
    fn bare_http_urls_emit_osc8_without_repeating_the_target() {
        let lines = render_markdown_with_options(
            "[Pi](https://pi.dev/) https://example.com",
            100,
            &MarkdownTheme::default(),
            link_options(true, true),
            None,
        );
        let controls = raw_controls(&lines);
        assert!(controls.contains("\x1b]8;;https://pi.dev/\x1b\\"));
        assert!(controls.contains("\x1b]8;;https://example.com\x1b\\"));
        assert_eq!(
            visible_text(&lines),
            "Pi (https://pi.dev/) https://example.com"
        );
    }

    #[test]
    fn bare_urls_leave_sentence_punctuation_outside_the_link() {
        let lines = render_markdown_with_options(
            "Visit https://example.com/a(b), next.",
            100,
            &MarkdownTheme::default(),
            link_options(true, false),
            None,
        );
        assert!(raw_controls(&lines).contains("\x1b]8;;https://example.com/a(b)\x1b\\"));
        assert_eq!(
            visible_text(&lines),
            "Visit https://example.com/a(b), next."
        );
    }

    #[test]
    fn unsupported_capability_prints_target_without_osc8() {
        let lines = render_markdown_with_options(
            "[Pi](https://pi.dev/)",
            100,
            &MarkdownTheme::default(),
            link_options(false, false),
            None,
        );
        assert!(raw_controls(&lines).is_empty());
        assert_eq!(visible_text(&lines), "Pi (https://pi.dev/)");
    }

    #[test]
    fn unresolved_links_are_plain_text_with_the_original_target() {
        let theme = MarkdownTheme::default();
        let dir = tempfile::tempdir().unwrap();
        let lines = render_markdown_with_options(
            "[notes](_trash/notes.md) and […](…) [x](vscode://file/x)",
            100,
            &theme,
            MarkdownOptions {
                cwd: Some(dir.path()),
                ..link_options(true, false)
            },
            None,
        );
        assert!(raw_controls(&lines).is_empty());
        assert_eq!(
            visible_text(&lines),
            "notes (_trash/notes.md) and … x (vscode://file/x)"
        );
        let notes = lines
            .iter()
            .flat_map(|line| &line.spans)
            .find(|span| !span.zero_width && span.text.as_ref() == "notes")
            .unwrap();
        assert_ne!(notes.style, theme.link);
        assert!(!notes.style.underline);
    }

    #[test]
    fn autolinked_email_does_not_repeat_its_mailto_target() {
        let lines = render_markdown_with_options(
            "<a@b.c>",
            100,
            &MarkdownTheme::default(),
            link_options(false, false),
            None,
        );
        assert_eq!(visible_text(&lines), "a@b.c");
    }

    #[test]
    fn file_links_resolve_existing_paths_and_strip_line_suffixes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "notes").unwrap();
        let expected = path_to_file_url(&file);
        for href in [
            "notes.md",
            "notes.md:12",
            "notes.md:12:7",
            "notes.md#L3",
            "notes.md#L3-L5",
            "notes.md#L3-5",
        ] {
            assert_eq!(
                resolve_link_url(href, dir.path()).as_deref(),
                Some(expected.as_str()),
                "{href}"
            );
        }
        assert_eq!(
            resolve_link_url(&file.to_string_lossy(), Path::new("/elsewhere")).as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(resolve_link_url("missing.md", dir.path()), None);
        assert_eq!(resolve_link_url("#section", dir.path()), None);
        assert_eq!(resolve_link_url("vscode://file/x", dir.path()), None);
        assert_eq!(
            resolve_link_url("HTTP://example.com/a", dir.path()).as_deref(),
            Some("HTTP://example.com/a")
        );
    }

    #[cfg(unix)]
    #[test]
    fn generated_file_urls_percent_encode_path_characters() {
        assert_eq!(
            path_to_file_url(Path::new("/tmp/a b#c%.md")),
            "file:///tmp/a%20b%23c%25.md"
        );
        assert_eq!(
            path_to_file_url(Path::new(r"/tmp/a\b")),
            "file:///tmp/a%5Cb"
        );
        use std::os::unix::ffi::OsStringExt as _;
        let non_utf8 = std::ffi::OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0x80]);
        assert_eq!(path_to_file_url(Path::new(&non_utf8)), "file:///tmp/%80");
    }

    #[test]
    fn wrapped_links_reopen_osc8_on_each_physical_row() {
        let lines = render_markdown_with_options(
            "before [a very long link label](https://example.com) after",
            12,
            &MarkdownTheme::default(),
            link_options(true, false),
            None,
        );
        assert!(lines.len() > 2);
        for line in &lines {
            let raw = raw_controls(std::slice::from_ref(line));
            let opens = raw.matches("\x1b]8;;https://example.com\x1b\\").count();
            let closes = raw.matches(OSC8_CLOSE).count();
            assert_eq!(opens, closes, "unbalanced row: {line:?}");
        }
    }

    #[test]
    fn hard_broken_links_close_and_reopen_osc8() {
        let lines = render_markdown_with_options(
            "[foo  \nbar](https://example.com)",
            80,
            &MarkdownTheme::default(),
            link_options(true, false),
            None,
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        for line in &lines {
            let raw = raw_controls(std::slice::from_ref(line));
            assert_eq!(raw.matches("\x1b]8;;https://example.com\x1b\\").count(), 1);
            assert_eq!(raw.matches(OSC8_CLOSE).count(), 1);
        }
    }

    #[test]
    fn markdown_component_cache_includes_link_options() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "notes").unwrap();
        let mut markdown = Markdown::new_with_options(
            "[notes](notes.md)",
            MarkdownTheme::default(),
            MarkdownOptions {
                cwd: Some(dir.path()),
                hyperlinks: true,
                show_link_urls: false,
            },
        );
        let first = markdown.render(80);
        assert!(!raw_controls(&first).is_empty());

        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("notes.md"), "other").unwrap();
        markdown.set_options(MarkdownOptions {
            cwd: Some(other.path()),
            hyperlinks: true,
            show_link_urls: false,
        });
        let second = markdown.render(80);
        assert_ne!(raw_controls(&first), raw_controls(&second));

        markdown.set_options(MarkdownOptions {
            cwd: Some(other.path()),
            hyperlinks: true,
            show_link_urls: true,
        });
        let third = markdown.render(80);
        assert_eq!(visible_text(&third), "notes (notes.md)");
    }
}
