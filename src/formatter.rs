//! Report formatters: `progress` (default), `offenses`, `files`, `quiet`, `compact`, `github`,
//! `json` and `sarif`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::Mutex;

use clap::ValueEnum;
use owo_colors::OwoColorize;

use crate::offense::{Offense, Severity};
use crate::paths::PathStyle;
use crate::runner::FileReport;

/// Output format selected with `--format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// A progress line of per-file symbols, then every offense with its source line.
    Progress,
    /// Offense counts per reader.
    Offenses,
    /// Paths of the files with offenses.
    Files,
    /// Every offense with its source line, without progress; nothing for a clean run.
    Quiet,
    /// One `path:line:column: severity: Reader: message` line per offense; nothing for a clean
    /// run.
    Compact,
    /// GitHub Actions workflow commands, which annotate the offenses in pull requests.
    Github,
    /// Machine-readable JSON.
    Json,
    /// SARIF 2.1.0, for code scanning tools such as GitHub's.
    Sarif,
}

/// Totals over a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    /// Files inspected.
    pub files: usize,
    /// Offenses detected, corrected ones included.
    pub offenses: usize,
    /// Offenses corrected.
    pub corrected: usize,
    /// Offenses that could be corrected with `--fix` but were not.
    pub correctable: usize,
    /// Offenses that only `--fix-unsafe` corrects and that were not corrected.
    pub unsafe_correctable: usize,
    /// Offenses not corrected: the ones the human-readable formats list.
    pub remaining: usize,
}

impl Summary {
    /// Computes the totals of `reports`.
    pub fn new(reports: &[FileReport]) -> Self {
        let offenses = || reports.iter().flat_map(|report| &report.offenses);
        Summary {
            files: reports.len(),
            offenses: offenses().count(),
            corrected: offenses().filter(|offense| offense.corrected).count(),
            correctable: offenses()
                .filter(|offense| {
                    offense.correctable() && !offense.unsafe_fix && !offense.corrected
                })
                .count(),
            unsafe_correctable: offenses()
                .filter(|offense| offense.correctable() && offense.unsafe_fix && !offense.corrected)
                .count(),
            remaining: offenses().filter(|offense| !offense.corrected).count(),
        }
    }

    /// The summary sentence, such as `3 files inspected, 1 offense detected, 1 offense autocorrectable`;
    /// after corrections, also how many offenses remain
    /// (`1 file inspected, 4 offenses detected, 3 offenses corrected, 1 offense remaining`), and
    /// how many only `--fix-unsafe` corrects (`2 offenses autocorrectable with --fix-unsafe`).
    pub fn line(&self) -> String {
        let mut line = format!("{} inspected, ", plural(self.files, "file"));
        if self.offenses == 0 {
            line.push_str("no offenses detected");
        } else {
            let _ = write!(line, "{} detected", plural(self.offenses, "offense"));
        }
        if self.corrected > 0 {
            let _ = write!(line, ", {} corrected", plural(self.corrected, "offense"));
            if self.remaining > 0 {
                let _ = write!(line, ", {} remaining", plural(self.remaining, "offense"));
            }
        }
        if self.correctable > 0 {
            let _ = write!(
                line,
                ", {} autocorrectable",
                plural(self.correctable, "offense")
            );
        }
        if self.unsafe_correctable > 0 {
            let _ = write!(
                line,
                ", {} autocorrectable with --fix-unsafe",
                plural(self.unsafe_correctable, "offense")
            );
        }
        line
    }
}

/// `count` followed by `word`, pluralised with an `s`.
fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// Colours `text` by `severity` (green for `None`) when `color` is set.
fn paint(text: &str, severity: Option<Severity>, color: bool) -> String {
    if !color {
        return text.to_owned();
    }
    match severity {
        None => text.green().to_string(),
        Some(Severity::Info | Severity::Refactor) => text.cyan().to_string(),
        Some(Severity::Convention) => text.yellow().to_string(),
        Some(Severity::Warning) => text.magenta().to_string(),
        Some(Severity::Error | Severity::Fatal) => text.red().to_string(),
    }
}

/// The offenses of `report` that were not corrected, which the human-readable formats list:
/// with `--fix`, offenses fixed during the run are only counted in the summary.
fn open_offenses(report: &FileReport) -> impl Iterator<Item = &Offense> {
    report.offenses.iter().filter(|offense| !offense.corrected)
}

/// The progress symbol of a file: the letter of the worst severity among its offenses that were
/// not corrected, `E` for an I/O error, or `.`.
pub fn progress_symbol(report: &FileReport, color: bool) -> String {
    if report.error.is_some() {
        return paint("E", Some(Severity::Error), color);
    }
    match open_offenses(report).map(|offense| offense.severity).max() {
        Some(severity) => paint(&severity.symbol().to_string(), Some(severity), color),
        None => paint(".", None, color),
    }
}

/// Prints progress symbols in target order as files finish, from any thread.
pub struct Progress<W: Write + Send> {
    state: Mutex<ProgressState<W>>,
    color: bool,
}

/// Mutable part of [`Progress`].
struct ProgressState<W> {
    writer: W,
    next: usize,
    pending: Vec<Option<String>>,
}

impl<W: Write + Send> Progress<W> {
    /// Prints the `Inspecting N files` header and prepares for `total` files.
    pub fn start(mut writer: W, total: usize, color: bool) -> io::Result<Self> {
        writeln!(writer, "Inspecting {}", plural(total, "file"))?;
        writer.flush()?;
        Ok(Progress {
            state: Mutex::new(ProgressState {
                writer,
                next: 0,
                pending: vec![None; total],
            }),
            color,
        })
    }

    /// Records that file `index` finished; prints every symbol that is now in order.
    pub fn file_done(&self, index: usize, report: &FileReport) {
        let symbol = progress_symbol(report, self.color);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if let Some(slot) = state.pending.get_mut(index) {
            *slot = Some(symbol);
        }
        let mut ready = String::new();
        while let Some(Some(symbol)) = state.pending.get(state.next) {
            ready.push_str(symbol);
            state.next += 1;
        }
        if !ready.is_empty() {
            let _ = state.writer.write_all(ready.as_bytes());
            let _ = state.writer.flush();
        }
    }

    /// Ends the progress line and returns the writer.
    pub fn finish(self) -> io::Result<W> {
        let mut state = self
            .state
            .into_inner()
            .map_err(|_| io::Error::other("progress state poisoned"))?;
        writeln!(state.writer)?;
        Ok(state.writer)
    }
}

/// Renders the final report of a run in `format`.
pub fn render(format: Format, reports: &[FileReport], color: bool) -> String {
    match format {
        Format::Progress => render_clang(reports, color, true),
        Format::Quiet => render_clang(reports, color, false),
        Format::Compact => render_compact(reports),
        Format::Github => render_github(reports),
        Format::Offenses => render_counts(reports),
        Format::Files => render_files(reports),
        Format::Json => render_json(reports),
        Format::Sarif => render_sarif(reports),
    }
}

/// Clang-style listing of the offenses that were not corrected, followed by the summary. `quiet`
/// (without `progress`) prints nothing when no offense remains.
fn render_clang(reports: &[FileReport], color: bool, progress: bool) -> String {
    let summary = Summary::new(reports);
    let mut out = String::new();
    if summary.remaining == 0 {
        if progress {
            let _ = writeln!(out, "\n{}", summary.line());
        }
        return out;
    }
    if progress {
        out.push('\n');
    }
    out.push_str("Offenses:\n\n");
    for report in reports {
        for offense in open_offenses(report) {
            write_offense(&mut out, &report.path.display().to_string(), offense, color);
        }
    }
    let _ = writeln!(out, "\n{}", summary.line());
    out
}

/// The marker of an offense that `--fix` (`[Correctable] `) or only `--fix-unsafe`
/// (`[Unsafe Correctable] `) can correct, or nothing.
fn correctable_marker(offense: &Offense) -> &'static str {
    match (offense.correctable(), offense.unsafe_fix) {
        (false, _) => "",
        (true, false) => "[Correctable] ",
        (true, true) => "[Unsafe Correctable] ",
    }
}

/// Writes one clang-style offense: header, source line and carets.
fn write_offense(out: &mut String, path: &str, offense: &Offense, color: bool) {
    let marker = correctable_marker(offense);
    let letter = paint(
        &format!("{}:", offense.severity.symbol()),
        Some(offense.severity),
        color,
    );
    let _ = writeln!(
        out,
        "{path}:{}:{}: {letter} {marker}{}: {}",
        offense.line, offense.char_col, offense.reader, offense.message
    );
    let line = offense.source_line.trim_end_matches('\r');
    if line.trim().is_empty() {
        return;
    }
    let mut start = (offense.col as usize)
        .saturating_sub(1)
        .saturating_sub(offense.excerpt_start as usize)
        .min(line.len());
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    let indent: String = line[..start]
        .chars()
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect();
    let mut end = (start + offense.range.len()).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    let width = line[start..end].chars().count().max(1);
    let _ = writeln!(out, "{line}\n{indent}{}", "^".repeat(width));
}

/// One `path:line:column: severity: Reader: message` line per offense that was not corrected,
/// with the column in characters.
fn render_compact(reports: &[FileReport]) -> String {
    let mut out = String::new();
    for report in reports {
        for offense in open_offenses(report) {
            let _ = writeln!(
                out,
                "{}:{}:{}: {}: {}: {}",
                report.path.display(),
                offense.line,
                offense.char_col,
                offense.severity,
                offense.reader,
                offense.message
            );
        }
    }
    out
}

/// Escapes the message of a GitHub workflow command; with `property`, also for a property value.
fn github_escape(text: &str, property: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '%' => out.push_str("%25"),
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            ':' if property => out.push_str("%3A"),
            ',' if property => out.push_str("%2C"),
            c => out.push(c),
        }
    }
    out
}

/// GitHub Actions workflow commands: `::warning file=...,line=...,col=...,endLine=...,
/// endColumn=...,title=Reader::message` for every offense that was not corrected (`error` for
/// the error and fatal severities, `warning` for warnings, `notice` otherwise, columns in
/// characters), and `::error file=...::message` for every file that could not be read or
/// written.
fn render_github(reports: &[FileReport]) -> String {
    let mut out = String::new();
    for report in reports {
        let file = github_escape(&report.path.display().to_string(), true);
        if let Some(error) = &report.error {
            let _ = writeln!(out, "::error file={file}::{}", github_escape(error, false));
        }
        for offense in open_offenses(report) {
            let level = match offense.severity {
                Severity::Error | Severity::Fatal => "error",
                Severity::Warning => "warning",
                Severity::Info | Severity::Refactor | Severity::Convention => "notice",
            };
            let _ = writeln!(
                out,
                "::{level} file={file},line={},col={},endLine={},endColumn={},title={}::{}",
                offense.line,
                offense.char_col,
                offense.last_line,
                offense.last_char_col,
                github_escape(offense.reader, true),
                github_escape(&offense.message, false)
            );
        }
    }
    out
}

/// Counts per reader of the offenses that were not corrected, most frequent first, plus a total.
fn render_counts(reports: &[FileReport]) -> String {
    let mut counts: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
    for offense in reports.iter().flat_map(open_offenses) {
        let entry = counts.entry(offense.reader).or_insert((0, ""));
        entry.0 += 1;
        let marker = correctable_marker(offense).trim_end();
        if entry.1.is_empty() || marker == "[Correctable]" {
            entry.1 = marker;
        }
    }
    let total: usize = counts.values().map(|(count, _)| count).sum();
    let files = reports
        .iter()
        .filter(|report| open_offenses(report).next().is_some())
        .count();
    let width = total.to_string().len() + 2;
    let mut rows: Vec<(&str, usize, &str)> = counts
        .into_iter()
        .map(|(reader, (count, marker))| (reader, count, marker))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut out = String::new();
    for (reader, count, marker) in rows {
        let suffix = if marker.is_empty() {
            String::new()
        } else {
            format!(" {marker}")
        };
        let _ = writeln!(out, "{count:<width$}{reader}{suffix}");
    }
    let _ = writeln!(out, "--");
    let _ = writeln!(out, "{total:<width$}Total in {}", plural(files, "file"));
    out
}

/// One line per file with offenses that were not corrected.
fn render_files(reports: &[FileReport]) -> String {
    reports
        .iter()
        .filter(|report| open_offenses(report).next().is_some())
        .map(|report| format!("{}\n", report.path.display()))
        .collect()
}

/// Escapes `text` as a JSON string literal.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// JSON report in the spirit of RuboCop's `json` formatter.
fn render_json(reports: &[FileReport]) -> String {
    let summary = Summary::new(reports);
    let files: Vec<String> = reports
        .iter()
        .map(|report| {
            let offenses: Vec<String> = report
                .offenses
                .iter()
                .map(|offense| {
                    format!(
                        "{{\"severity\":{},\"message\":{},\"reader_name\":{},\"corrected\":{},\"correctable\":{},\
                         \"unsafe_correction\":{},\"location\":{{\"start_line\":{},\"start_column\":{},\"last_line\":{},\"last_column\":{},\
                         \"length\":{},\"line\":{},\"column\":{},\"byte_column\":{}}}}}",
                        json_string(offense.severity.name()),
                        json_string(&offense.message),
                        json_string(offense.reader),
                        offense.corrected,
                        offense.correctable(),
                        offense.correctable() && offense.unsafe_fix,
                        offense.line,
                        offense.char_col,
                        offense.last_line,
                        offense.last_char_col,
                        offense.range.len(),
                        offense.line,
                        offense.char_col,
                        offense.col
                    )
                })
                .collect();
            let diff = report
                .diff
                .as_deref()
                .map_or_else(String::new, |diff| format!(",\"diff\":{}", json_string(diff)));
            let error = report
                .error
                .as_deref()
                .map_or_else(String::new, |error| {
                    format!(",\"error\":{}", json_string(error))
                });
            format!(
                "{{\"path\":{},\"offenses\":[{}]{diff}{error}}}",
                json_string(&report.path.display().to_string()),
                offenses.join(",")
            )
        })
        .collect();
    format!(
        "{{\"metadata\":{{\"proofreader_version\":{}}},\"files\":[{}],\"summary\":{{\"offense_count\":{},\
         \"target_file_count\":{},\"inspected_file_count\":{},\"corrected_count\":{},\"correctable_count\":{}}}}}\n",
        json_string(env!("CARGO_PKG_VERSION")),
        files.join(","),
        summary.offenses,
        summary.files,
        summary.files,
        summary.corrected,
        summary.correctable
    )
}

/// The SARIF level of `severity`.
fn sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error | Severity::Fatal => "error",
        Severity::Warning => "warning",
        Severity::Info | Severity::Refactor | Severity::Convention => "note",
    }
}

/// The report path `path`, which separates directories with `/`, as a relative URI reference
/// or, when absolute, a `file:` URI.
fn sarif_uri(path: &std::path::Path) -> String {
    sarif_uri_text(&path.to_string_lossy(), PathStyle::NATIVE)
}

/// The path `text`, written in `style` with `/` between its directories, as a relative URI
/// reference or, when absolute, a `file:` URI: `file:///abs/a.lua`, `file:///D:/a/x.lua`, or
/// `file://server/share/x.lua` for a Windows share. Bytes that a URI path does not allow are
/// percent-encoded, the `\` of a Unix file name among them.
fn sarif_uri_text(text: &str, style: PathStyle) -> String {
    let mut uri = String::with_capacity(text.len());
    if style.is_absolute(text) {
        uri.push_str(match style {
            PathStyle::Windows if text.starts_with("//") => "file:",
            _ if text.starts_with('/') => "file://",
            _ => "file:///",
        });
    }
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

/// The SARIF region of `offense`: lines and code point columns, the end column exclusive. An
/// offense spanning lines ends at the end of its last line.
fn sarif_region(offense: &Offense) -> String {
    let start_column = offense.char_col;
    if offense.last_line == offense.line {
        let end_column = if offense.range.is_empty() {
            start_column
        } else {
            offense.last_char_col.saturating_add(1).max(start_column)
        };
        format!(
            "{{\"startLine\":{},\"startColumn\":{start_column},\"endLine\":{},\"endColumn\":{end_column}}}",
            offense.line, offense.line
        )
    } else {
        format!(
            "{{\"startLine\":{},\"startColumn\":{start_column},\"endLine\":{}}}",
            offense.line, offense.last_line
        )
    }
}

/// SARIF 2.1.0 log with one run: a rule per reader that reported, a result per uncorrected
/// offense and a notification per file that could not be inspected or written.
fn render_sarif(reports: &[FileReport]) -> String {
    let remaining = || {
        reports.iter().flat_map(|report| {
            report
                .offenses
                .iter()
                .filter(|offense| !offense.corrected)
                .map(move |offense| (report, offense))
        })
    };
    let rule_names: Vec<&str> = remaining()
        .map(|(_, offense)| offense.reader)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let rules: Vec<String> = rule_names
        .iter()
        .map(|name| {
            let description = crate::reader::reader_named(name)
                .map_or("An error occurred while a reader was running.", |reader| {
                    reader.description()
                });
            format!(
                "{{\"id\":{},\"shortDescription\":{{\"text\":{}}}}}",
                json_string(name),
                json_string(description)
            )
        })
        .collect();
    let results: Vec<String> = remaining()
        .map(|(report, offense)| {
            let index = rule_names
                .iter()
                .position(|name| *name == offense.reader)
                .unwrap_or(0);
            format!(
                "{{\"ruleId\":{},\"ruleIndex\":{index},\"level\":{},\"message\":{{\"text\":{}}},\
                 \"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":{}}},\"region\":{}}}}}],\
                 \"properties\":{{\"severity\":{},\"correctable\":{}}}}}",
                json_string(offense.reader),
                json_string(sarif_level(offense.severity)),
                json_string(&offense.message),
                json_string(&sarif_uri(&report.path)),
                sarif_region(offense),
                json_string(offense.severity.name()),
                offense.correctable()
            )
        })
        .collect();
    let notifications: Vec<String> = reports
        .iter()
        .filter_map(|report| report.error.as_deref())
        .map(|error| {
            format!(
                "{{\"level\":\"error\",\"message\":{{\"text\":{}}}}}",
                json_string(error)
            )
        })
        .collect();
    format!(
        "{{\"$schema\":\"https://json.schemastore.org/sarif-2.1.0.json\",\"version\":\"2.1.0\",\"runs\":[{{\
         \"tool\":{{\"driver\":{{\"name\":\"proofreader\",\"version\":{},\"rules\":[{}]}}}},\
         \"invocations\":[{{\"executionSuccessful\":{},\"toolExecutionNotifications\":[{}]}}],\
         \"columnKind\":\"unicodeCodePoints\",\"results\":[{}]}}]}}\n",
        json_string(env!("CARGO_PKG_VERSION")),
        rules.join(","),
        notifications.is_empty(),
        notifications.join(","),
        results.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offense::Edit;
    use std::path::PathBuf;

    fn offense(line: u32, col: u32, len: usize, source_line: &str, correctable: bool) -> Offense {
        let column = |byte: usize| {
            let mut end = byte.min(source_line.len());
            while !source_line.is_char_boundary(end) {
                end -= 1;
            }
            u32::try_from(source_line[..end].chars().count() + 1).expect("short line")
        };
        let start = (col as usize).saturating_sub(1);
        Offense {
            reader: "Layout/Thing",
            severity: Severity::Convention,
            message: "Bad thing.".to_owned(),
            range: 0..len,
            line,
            col,
            char_col: column(start),
            last_line: line,
            last_col: col,
            last_char_col: column((start + len).saturating_sub(1).max(start)),
            source_line: source_line.to_owned(),
            excerpt_start: 0,
            unsafe_fix: false,
            fix: correctable.then(|| vec![Edit::remove(0..len)]),
            corrected: false,
        }
    }

    fn report(path: &str, offenses: Vec<Offense>) -> FileReport {
        FileReport {
            path: PathBuf::from(path),
            offenses,
            diff: None,
            error: None,
            unsettled: Vec::new(),
        }
    }

    #[test]
    fn summary_pluralises() {
        assert_eq!(
            Summary::default().line(),
            "0 files inspected, no offenses detected"
        );
        let summary = Summary {
            files: 1,
            offenses: 1,
            corrected: 0,
            correctable: 1,
            unsafe_correctable: 0,
            remaining: 1,
        };
        assert_eq!(
            summary.line(),
            "1 file inspected, 1 offense detected, 1 offense autocorrectable"
        );
        let summary = Summary {
            files: 3,
            offenses: 4,
            corrected: 2,
            correctable: 0,
            unsafe_correctable: 0,
            remaining: 2,
        };
        assert_eq!(
            summary.line(),
            "3 files inspected, 4 offenses detected, 2 offenses corrected, 2 offenses remaining"
        );
        let summary = Summary {
            remaining: 0,
            ..summary
        };
        assert_eq!(
            summary.line(),
            "3 files inspected, 4 offenses detected, 2 offenses corrected"
        );
    }

    #[test]
    fn clang_style_listing() {
        let reports = vec![
            report("a.lua", vec![offense(2, 5, 3, "  x = abc", true)]),
            report("b.lua", vec![]),
        ];
        let expected = "\nOffenses:\n\na.lua:2:5: C: [Correctable] Layout/Thing: Bad thing.\n  x = abc\n    ^^^\n\n\
                        2 files inspected, 1 offense detected, 1 offense autocorrectable\n";
        assert_eq!(render(Format::Progress, &reports, false), expected);
        assert_eq!(render(Format::Quiet, &reports, false), &expected[1..]);
    }

    #[test]
    fn clean_runs() {
        let reports = vec![report("a.lua", vec![])];
        assert_eq!(
            render(Format::Progress, &reports, false),
            "\n1 file inspected, no offenses detected\n"
        );
        assert_eq!(render(Format::Quiet, &reports, false), "");
        assert_eq!(render(Format::Files, &reports, false), "");
    }

    #[test]
    fn carets_follow_tabs_and_clip_to_the_line() {
        let mut out = String::new();
        write_offense(
            &mut out,
            "t.lua",
            &offense(1, 3, 50, "\tx\u{e9}y", false),
            false,
        );
        assert_eq!(
            out,
            "t.lua:1:3: C: Layout/Thing: Bad thing.\n\tx\u{e9}y\n\t ^^\n"
        );
        let mut blank = String::new();
        write_offense(&mut blank, "t.lua", &offense(1, 1, 2, "  ", true), false);
        assert_eq!(
            blank,
            "t.lua:1:1: C: [Correctable] Layout/Thing: Bad thing.\n"
        );
    }

    #[test]
    fn compact_and_github_formats() {
        let mut warning = offense(2, 5, 3, "\u{e9}\u{e9}x = abc", false);
        warning.reader = "Lint/Syntax";
        warning.severity = Severity::Warning;
        warning.message = "Bad: 100%, really.\nYes".to_owned();
        let mut fixed = offense(1, 1, 1, "x", true);
        fixed.corrected = true;
        let mut failed = report("b,c.lua", vec![]);
        failed.error = Some("cannot read b,c.lua".to_owned());
        let reports = vec![
            report("a.lua", vec![fixed, warning, offense(3, 1, 1, "y", true)]),
            failed,
        ];
        assert_eq!(
            render(Format::Compact, &reports, false),
            "a.lua:2:3: warning: Lint/Syntax: Bad: 100%, really.\nYes\n\
             a.lua:3:1: convention: Layout/Thing: Bad thing.\n"
        );
        assert_eq!(
            render(Format::Github, &reports, false),
            "::warning file=a.lua,line=2,col=3,endLine=2,endColumn=5,title=Lint/Syntax::\
             Bad: 100%25, really.%0AYes\n\
             ::notice file=a.lua,line=3,col=1,endLine=3,endColumn=1,title=Layout/Thing::Bad thing.\n\
             ::error file=b%2Cc.lua::cannot read b,c.lua\n"
        );
        assert_eq!(
            render(Format::Compact, &[report("a.lua", vec![])], false),
            ""
        );
        let json = render(Format::Json, &reports, false);
        assert!(
            json.contains(
                "{\"path\":\"b,c.lua\",\"offenses\":[],\"error\":\"cannot read b,c.lua\"}"
            )
        );
    }

    #[test]
    fn unsafe_corrections_are_marked() {
        let mut deletion = offense(1, 1, 1, "x", true);
        deletion.unsafe_fix = true;
        let reports = vec![report("a.lua", vec![deletion])];
        assert_eq!(
            render(Format::Quiet, &reports, false),
            "Offenses:\n\na.lua:1:1: C: [Unsafe Correctable] Layout/Thing: Bad thing.\nx\n^\n\n\
             1 file inspected, 1 offense detected, 1 offense autocorrectable with --fix-unsafe\n"
        );
        assert_eq!(
            render(Format::Offenses, &reports, false),
            "1  Layout/Thing [Unsafe Correctable]\n--\n1  Total in 1 file\n"
        );
        assert!(render(Format::Json, &reports, false).contains("\"unsafe_correction\":true"));
    }

    #[test]
    fn columns_count_characters() {
        let reports = vec![report(
            "a.lua",
            vec![offense(1, 6, 1, "\u{e9}\u{e9} = x", false)],
        )];
        assert!(render(Format::Quiet, &reports, false).starts_with(
            "Offenses:\n\na.lua:1:4: C: Layout/Thing: Bad thing.\n\u{e9}\u{e9} = x\n   ^\n"
        ));
        let json = render(Format::Json, &reports, false);
        assert!(json.contains(
            "\"location\":{\"start_line\":1,\"start_column\":4,\"last_line\":1,\"last_column\":4,\
             \"length\":1,\"line\":1,\"column\":4,\"byte_column\":6}"
        ));
    }

    #[test]
    fn excerpts_keep_the_carets_under_the_offense() {
        let mut cut = offense(1, 1001, 3, "abc def", false);
        cut.excerpt_start = 996;
        cut.char_col = 1001;
        let mut out = String::new();
        write_offense(&mut out, "t.lua", &cut, false);
        assert_eq!(
            out,
            "t.lua:1:1001: C: Layout/Thing: Bad thing.\nabc def\n    ^^^\n"
        );
    }

    #[test]
    fn corrected_offenses_are_only_counted() {
        let mut fixed = offense(1, 1, 1, "x", true);
        fixed.corrected = true;
        let mut other = fixed.clone();
        other.reader = "Style/Other";
        let open = offense(2, 1, 1, "y", false);
        let reports = vec![
            report("a.lua", vec![fixed.clone(), open]),
            report("b.lua", vec![fixed, other]),
        ];
        let expected = "\nOffenses:\n\na.lua:2:1: C: Layout/Thing: Bad thing.\ny\n^\n\n\
                        2 files inspected, 4 offenses detected, 3 offenses corrected, 1 offense remaining\n";
        assert_eq!(render(Format::Progress, &reports, false), expected);
        assert_eq!(render(Format::Quiet, &reports, false), &expected[1..]);
        assert_eq!(
            render(Format::Offenses, &reports, false),
            "1  Layout/Thing\n--\n1  Total in 1 file\n"
        );
        assert_eq!(render(Format::Files, &reports, false), "a.lua\n");
        assert_eq!(progress_symbol(&reports[0], false), "C");
        assert_eq!(progress_symbol(&reports[1], false), ".");
        let json = render(Format::Json, &reports, false);
        assert_eq!(json.matches("\"corrected\":true").count(), 3);
    }

    #[test]
    fn fully_corrected_runs() {
        let mut fixed = offense(1, 1, 1, "x", true);
        fixed.corrected = true;
        let reports = vec![report("a.lua", vec![fixed])];
        assert_eq!(
            render(Format::Progress, &reports, false),
            "\n1 file inspected, 1 offense detected, 1 offense corrected\n"
        );
        assert_eq!(render(Format::Quiet, &reports, false), "");
        assert_eq!(
            render(Format::Offenses, &reports, false),
            "--\n0  Total in 0 files\n"
        );
    }

    #[test]
    fn offense_counts() {
        let mut other = offense(1, 1, 1, "x", false);
        other.reader = "Style/Other";
        let reports = vec![
            report("a.lua", vec![offense(1, 1, 1, "x", true), other.clone()]),
            report(
                "b.lua",
                vec![offense(1, 1, 1, "x", true), other.clone(), other],
            ),
            report("c.lua", vec![]),
        ];
        assert_eq!(
            render(Format::Offenses, &reports, false),
            "3  Style/Other\n2  Layout/Thing [Correctable]\n--\n5  Total in 2 files\n"
        );
        assert_eq!(render(Format::Files, &reports, false), "a.lua\nb.lua\n");
    }

    #[test]
    fn json_output() {
        let reports = vec![report("a\"b.lua", vec![offense(1, 2, 3, "x", false)])];
        let json = render(Format::Json, &reports, false);
        assert!(json.contains("\"path\":\"a\\\"b.lua\""));
        assert!(json.contains("\"reader_name\":\"Layout/Thing\""));
        assert!(json.contains("\"location\":{\"start_line\":1,\"start_column\":2"));
        assert!(json.contains("\"summary\":{\"offense_count\":1,\"target_file_count\":1"));
        assert_eq!(json_string("a\u{1}\n"), "\"a\\u0001\\n\"");
    }

    #[test]
    fn sarif_output() {
        let mut fixed = offense(1, 1, 1, "x", true);
        fixed.corrected = true;
        let mut warning = offense(2, 5, 3, "\u{e9}\u{e9}x = abc", false);
        warning.reader = "Lint/Syntax";
        warning.severity = Severity::Warning;
        let mut multiline = offense(3, 2, 10, "a b", false);
        multiline.last_line = 4;
        let mut failed = report("dir\\x y.lua", vec![]);
        failed.error = Some("cannot read x".to_owned());
        let reports = vec![report("lib/a.lua", vec![fixed, warning, multiline]), failed];
        let sarif = render(Format::Sarif, &reports, false);
        assert!(sarif.starts_with(
            "{\"$schema\":\"https://json.schemastore.org/sarif-2.1.0.json\",\"version\":\"2.1.0\""
        ));
        assert!(sarif.contains(
            "\"rules\":[{\"id\":\"Layout/Thing\",\"shortDescription\":{\"text\":\"An error occurred while a reader was running.\"}},\
             {\"id\":\"Lint/Syntax\",\"shortDescription\":{\"text\":"
        ));
        assert!(sarif.contains(
            "{\"ruleId\":\"Lint/Syntax\",\"ruleIndex\":1,\"level\":\"warning\",\"message\":{\"text\":\"Bad thing.\"},\
             \"locations\":[{\"physicalLocation\":{\"artifactLocation\":{\"uri\":\"lib/a.lua\"},\
             \"region\":{\"startLine\":2,\"startColumn\":3,\"endLine\":2,\"endColumn\":6}}}]"
        ));
        assert!(sarif.contains("\"region\":{\"startLine\":3,\"startColumn\":2,\"endLine\":4}"));
        assert_eq!(sarif.matches("\"ruleId\"").count(), 2);
        assert!(sarif.contains("\"executionSuccessful\":false,\"toolExecutionNotifications\":[{\"level\":\"error\",\"message\":{\"text\":\"cannot read x\"}}]"));
        assert_eq!(
            sarif_uri(std::path::Path::new("dir/x y#1.lua")),
            "dir/x%20y%231.lua"
        );
        assert_eq!(
            sarif_uri_text("/abs/a.lua", PathStyle::Unix),
            "file:///abs/a.lua"
        );
        assert_eq!(
            sarif_uri_text(r"lib/a\b.lua", PathStyle::Unix),
            "lib/a%5Cb.lua"
        );
        assert_eq!(
            sarif_uri_text("lib/x y.lua", PathStyle::Windows),
            "lib/x%20y.lua"
        );
        assert_eq!(
            sarif_uri_text("D:/a/x y.lua", PathStyle::Windows),
            "file:///D:/a/x%20y.lua"
        );
        assert_eq!(
            sarif_uri_text("//server/share/x.lua", PathStyle::Windows),
            "file://server/share/x.lua"
        );
        assert_eq!(sarif_level(Severity::Fatal), "error");
        assert_eq!(sarif_level(Severity::Convention), "note");
    }

    #[test]
    fn progress_prints_in_order() {
        let progress = Progress::start(Vec::new(), 3, false).expect("start");
        let clean = report("a.lua", vec![]);
        let dirty = report("b.lua", vec![offense(1, 1, 1, "x", false)]);
        progress.file_done(1, &dirty);
        progress.file_done(2, &clean);
        progress.file_done(0, &clean);
        let out = progress.finish().expect("finish");
        assert_eq!(
            String::from_utf8(out).expect("utf-8"),
            "Inspecting 3 files\n.C.\n"
        );
    }
}
