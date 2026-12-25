use crate::search::searcher::{SearchHit, SearchMode, StatsSnapshot};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Agent mode shortens lines longer than this many characters around the
/// match, so minified files cannot flood an agent's context window.
pub const AGENT_MAX_LINE_CHARS: usize = 200;

pub struct Renderer<W: Write> {
    out: W,
    json: bool,
    agent: bool,
    mode: SearchMode,
    max_tokens: Option<usize>,
    tokens_used: usize,
    stopped: bool,
    write_error: Option<io::Error>,
    matches: usize,
    files: usize,
    last_line_path: Option<PathBuf>,
    last_line_num: usize,
    wrote_line: bool,
}

impl<W: Write> Renderer<W> {
    pub fn new(
        out: W,
        json: bool,
        agent: bool,
        mode: SearchMode,
        max_tokens: Option<usize>,
    ) -> Self {
        Renderer {
            out,
            json,
            agent,
            mode,
            max_tokens,
            tokens_used: 0,
            stopped: false,
            write_error: None,
            matches: 0,
            files: 0,
            last_line_path: None,
            last_line_num: 0,
            wrote_line: false,
        }
    }

    /// True once the token budget is exhausted or writing failed. Callers use
    /// this to stop workers instead of scanning results that will not be shown.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    pub fn render(&mut self, hit: &SearchHit) {
        if self.stopped {
            return;
        }

        match hit {
            SearchHit::File(path) => {
                self.files += 1;
                let record = if self.json {
                    serde_json::json!({
                        "path": path.to_string_lossy(),
                        "type": "file",
                    })
                    .to_string()
                } else {
                    path.display().to_string()
                };
                self.write_record(&record);
            }
            SearchHit::Count { path, count } => {
                self.files += 1;
                self.matches += count;
                let record = if self.json {
                    serde_json::json!({
                        "path": path.to_string_lossy(),
                        "count": count,
                        "type": "count",
                    })
                    .to_string()
                } else {
                    format!("{}:{}", path.display(), count)
                };
                self.write_record(&record);
            }
            SearchHit::Line {
                path,
                line_num,
                text,
                match_offset,
                is_context,
            } => {
                if !is_context {
                    self.matches += 1;
                }

                if self.json {
                    let record = serde_json::json!({
                        "path": path.to_string_lossy(),
                        "line": line_num,
                        "text": text,
                        "type": if *is_context { "context" } else { "match" },
                    });
                    self.write_record(&record.to_string());
                } else if self.agent {
                    let separator = if *is_context { '-' } else { ':' };
                    let snippet = agent_snippet(text, *match_offset);
                    let record = format!("{}:{}{}{}", path.display(), line_num, separator, snippet);
                    self.write_record(&record);
                } else {
                    let separator = if *is_context { '-' } else { ':' };
                    let line = format!(
                        "{}{}{}{} {}",
                        path.display(),
                        separator,
                        line_num,
                        separator,
                        text
                    );
                    // Keep a group separator and its line atomic, so a token
                    // budget can never leave a dangling `--` at the end.
                    let record = if self.needs_separator(path, *line_num) {
                        format!("--\n{line}")
                    } else {
                        line
                    };
                    self.write_record(&record);
                }

                self.last_line_path = Some(path.clone());
                self.last_line_num = *line_num;
                self.wrote_line = true;
            }
            SearchHit::ShapedLine {
                path,
                line_num,
                text,
                match_offset,
                symbol,
                similar,
                low_signal,
                group,
            } => {
                self.matches += 1 + similar.len();

                if self.json {
                    let mut object = serde_json::Map::new();
                    object.insert("path".into(), path.to_string_lossy().into_owned().into());
                    object.insert("line".into(), (*line_num).into());
                    object.insert("text".into(), text.clone().into());
                    object.insert("type".into(), "match".into());
                    object.insert("group".into(), group.as_str().into());
                    if let Some(symbol) = symbol {
                        let mut symbol_object = serde_json::Map::new();
                        symbol_object.insert("kind".into(), symbol.kind.into());
                        if let Some(name) = &symbol.name {
                            symbol_object.insert("name".into(), name.clone().into());
                        }
                        symbol_object
                            .insert("signature".into(), symbol.signature.text.clone().into());
                        symbol_object.insert("start_line".into(), symbol.span.start.into());
                        symbol_object.insert("end_line".into(), symbol.span.end.into());
                        object.insert("symbol".into(), serde_json::Value::Object(symbol_object));
                    }
                    if !similar.is_empty() {
                        object.insert("similar_count".into(), similar.len().into());
                        let locations: Vec<serde_json::Value> = similar
                            .iter()
                            .map(|location| {
                                serde_json::json!({
                                    "path": location.path.to_string_lossy(),
                                    "line": location.line,
                                })
                            })
                            .collect();
                        object.insert("similar".into(), serde_json::Value::Array(locations));
                    }
                    if *low_signal {
                        object.insert("low_signal".into(), true.into());
                    }
                    self.write_record(&serde_json::Value::Object(object).to_string());
                } else {
                    let base = if self.agent {
                        let snippet = agent_snippet(text, *match_offset);
                        format!("{}:{}{}{}", path.display(), line_num, ':', snippet)
                    } else {
                        format!("{}:{}: {}", path.display(), line_num, text)
                    };
                    self.write_record(&base);

                    if let Some(symbol) = symbol {
                        let name = symbol
                            .name
                            .as_deref()
                            .map(|name| format!(" {name}"))
                            .unwrap_or_default();
                        let annotation = format!(
                            "  in {}{} L{}-{}: {}",
                            symbol.kind,
                            name,
                            symbol.span.start,
                            symbol.span.end,
                            symbol.signature.text
                        );
                        self.write_record(&annotation);
                    }

                    if !similar.is_empty() {
                        const MAX_LOCATIONS: usize = 12;
                        let shown = similar
                            .iter()
                            .take(MAX_LOCATIONS)
                            .map(|location| {
                                format!("{}:{}", location.path.display(), location.line)
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        let extra = similar.len().saturating_sub(MAX_LOCATIONS);
                        let more = if extra > 0 {
                            format!(", ... (+{extra} more)")
                        } else {
                            String::new()
                        };
                        self.write_record(&format!("  + {} similar: {shown}{more}", similar.len()));
                    }

                    if *low_signal {
                        self.write_record("  (low-signal: repetitive or generated snippet)");
                    }
                }

                self.last_line_path = Some(path.clone());
                self.last_line_num = *line_num;
                self.wrote_line = true;
            }
            SearchHit::GroupSummary { group, hits, files } => {
                if self.json {
                    let record = serde_json::json!({
                        "type": "group_summary",
                        "group": group.as_str(),
                        "hits": hits,
                        "files": files,
                    });
                    self.write_record(&record.to_string());
                } else {
                    self.write_record(&format!(
                        "\n{}: {} hits in {} files",
                        group.label(),
                        hits,
                        files
                    ));
                }
            }
        }
    }

    pub fn finish(&mut self, elapsed_ms: f64) -> io::Result<()> {
        if let Some(err) = self.write_error.take() {
            return Err(err);
        }
        // A token budget is a hard output promise, so the human footer is
        // suppressed rather than risking an overrun.
        if !self.agent && !self.json && self.max_tokens.is_none() {
            match self.mode {
                SearchMode::FileNames
                | SearchMode::FilesWithMatches
                | SearchMode::FilesWithoutMatch => {
                    writeln!(
                        self.out,
                        "\n{} files found in {:.2} ms",
                        self.files, elapsed_ms
                    )?;
                }
                SearchMode::Count => {
                    writeln!(
                        self.out,
                        "\n{} matches found in {} files in {:.2} ms",
                        self.matches, self.files, elapsed_ms
                    )?;
                }
                SearchMode::Content => {
                    writeln!(
                        self.out,
                        "\n{} matches found in {:.2} ms",
                        self.matches, elapsed_ms
                    )?;
                }
            }
        }
        self.out.flush()
    }

    /// Write a complete record only if it fits the remaining budget. Records
    /// are never split, so JSONL and line-oriented output stay parseable.
    pub(crate) fn write_record(&mut self, record: &str) -> bool {
        if self.stopped {
            return false;
        }

        let tokens = estimate_tokens(record);
        if let Some(budget) = self.max_tokens {
            if self.tokens_used.saturating_add(tokens) > budget {
                self.stopped = true;
                return false;
            }
        }

        if let Err(err) = writeln!(self.out, "{record}") {
            self.write_error = Some(err);
            self.stopped = true;
            return false;
        }

        self.tokens_used += tokens;
        if self
            .max_tokens
            .is_some_and(|budget| self.tokens_used >= budget)
        {
            self.stopped = true;
        }
        true
    }

    fn needs_separator(&self, path: &Path, line_num: usize) -> bool {
        if !self.wrote_line {
            return false;
        }
        match self.last_line_path.as_deref() {
            Some(previous) if previous == path => line_num > self.last_line_num + 1,
            Some(_) => true,
            None => false,
        }
    }
}

/// Approximate a record's token count at four characters per token, counting
/// the trailing newline. The estimate deliberately errs on the safe side.
fn estimate_tokens(record: &str) -> usize {
    let chars = record.chars().count() + 1;
    chars.div_ceil(4)
}

/// Trim an agent line and, when it is longer than `AGENT_MAX_LINE_CHARS`,
/// return a window centered on the match with `...` markers on truncated ends.
fn agent_snippet(text: &str, match_offset: Option<usize>) -> String {
    let trimmed = text.trim();
    let total_chars = trimmed.chars().count();
    if total_chars <= AGENT_MAX_LINE_CHARS {
        return trimmed.to_string();
    }

    let leading_bytes = text.len() - text.trim_start().len();
    let match_byte = match_offset
        .unwrap_or(0)
        .saturating_sub(leading_bytes)
        .min(trimmed.len());
    let match_char = if trimmed.is_char_boundary(match_byte) {
        trimmed[..match_byte].chars().count()
    } else {
        0
    };

    let window = AGENT_MAX_LINE_CHARS;
    let start_char = match_char
        .saturating_sub(window / 2)
        .min(total_chars - window);
    let end_char = start_char + window;

    let snippet: String = trimmed.chars().skip(start_char).take(window).collect();
    let mut rendered = String::with_capacity(snippet.len() + 6);
    if start_char > 0 {
        rendered.push_str("...");
    }
    rendered.push_str(&snippet);
    if end_char < total_chars {
        rendered.push_str("...");
    }
    rendered
}

/// Render scan counters as text so callers can capture them instead of
/// writing to stderr.
pub fn stats_text(stats: &StatsSnapshot, elapsed_ms: f64) -> String {
    format!(
        "files scanned: {}\nfiles matched: {}\nmatching lines: {}\nbytes searched: {} ({} bytes)\nelapsed: {:.2} ms\n",
        stats.files_scanned,
        stats.files_matched,
        stats.total_matches,
        format_bytes(stats.bytes_searched),
        stats.bytes_searched,
        elapsed_ms
    )
}

/// Print scan counters to stderr so stdout stays machine-parseable.
pub fn print_stats(stats: &StatsSnapshot, elapsed_ms: f64) {
    let stderr = io::stderr();
    let mut out = stderr.lock();
    let _ = out.write_all(stats_text(stats, elapsed_ms).as_bytes());
    let _ = out.flush();
}

/// Format a byte count with binary units.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::{agent_snippet, estimate_tokens, format_bytes, AGENT_MAX_LINE_CHARS};

    #[test]
    fn byte_formatting_uses_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1536), "1.50 KiB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.00 MiB");
    }

    #[test]
    fn token_estimates_round_up() {
        assert_eq!(estimate_tokens(""), 1);
        assert_eq!(estimate_tokens("abc"), 1);
        assert_eq!(estimate_tokens("abcd"), 2);
        assert_eq!(estimate_tokens("abcdefg"), 2);
    }

    #[test]
    fn short_agent_lines_are_trimmed_but_not_truncated() {
        assert_eq!(agent_snippet("  fn main() {}  ", Some(2)), "fn main() {}");
    }

    #[test]
    fn long_agent_lines_center_on_the_match() {
        let text = format!("{}needle{}", "a".repeat(300), "b".repeat(300));
        let snippet = agent_snippet(&text, Some(300));
        assert!(snippet.starts_with("..."), "{snippet}");
        assert!(snippet.ends_with("..."), "{snippet}");
        assert!(snippet.contains("needle"), "{snippet}");
        assert!(
            snippet.chars().count() <= AGENT_MAX_LINE_CHARS + 6,
            "{} chars",
            snippet.chars().count()
        );

        let visible = snippet.trim_matches('.');
        let match_index = visible.find("needle").expect("match in snippet");
        let before = visible[..match_index].chars().count();
        let after = visible[match_index + "needle".len()..].chars().count();
        assert!(
            (90..=110).contains(&before) && (90..=110).contains(&after),
            "match should be near the center: {before} before, {after} after"
        );
    }
}
