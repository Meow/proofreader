use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const REFERENCE_READERS: &str = "Layout/LineLength,Layout/TrailingWhitespace";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn proofreader(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_proofreader"))
        .args(args)
        .current_dir(dir)
        .env_remove("NO_COLOR")
        .output()
        .expect("the binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 stderr")
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// `path` as proofreader prints it, with `/` between its directories.
fn slashed(path: &Path) -> String {
    path.display()
        .to_string()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn copy_fixture(name: &str, into: &Path) -> PathBuf {
    let target = into.join(name);
    fs::copy(fixtures().join(name), &target).expect("copy fixture");
    target
}

#[test]
fn clean_file_passes_with_all_readers() {
    let output = proofreader(&fixtures(), &["clean.lua"]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(
        stdout(&output),
        "Inspecting 1 file\n.\n\n1 file inspected, no offenses detected\n"
    );
}

#[test]
fn offenses_are_reported_clang_style() {
    let output = proofreader(&fixtures(), &["offenses.lua", "--only", REFERENCE_READERS]);
    assert_eq!(output.status.code(), Some(1));
    let long = format!("local message = '{}'", "x".repeat(118));
    let expected = format!(
        "Inspecting 1 file\nC\n\nOffenses:\n\n\
         offenses.lua:1:12: C: [Correctable] Layout/TrailingWhitespace: Trailing whitespace detected.\n\
         local a = 1  \n           ^^\n\
         offenses.lua:2:12: C: [Correctable] Layout/TrailingWhitespace: Trailing whitespace detected.\n\
         local b = 2\t\n           ^\n\
         offenses.lua:3:121: C: Layout/LineLength: Line is too long. [136/120]\n\
         {long}\n{}^^^^^^^^^^^^^^^^\n\
         offenses.lua:6:13: C: [Correctable] Layout/TrailingWhitespace: Trailing whitespace detected.\n\
         return a + b   \n            ^^^\n\n\
         1 file inspected, 4 offenses detected, 3 offenses autocorrectable\n",
        " ".repeat(120)
    );
    assert_eq!(stdout(&output), expected);
}

#[test]
fn quiet_format_omits_progress() {
    let output = proofreader(
        &fixtures(),
        &["offenses.lua", "--only", "Layout/LineLength", "-f", "quiet"],
    );
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.starts_with("Offenses:\n\noffenses.lua:3:121: C: Layout/LineLength"));
    assert!(text.ends_with("\n\n1 file inspected, 1 offense detected\n"));
    let clean = proofreader(&fixtures(), &["clean.lua", "-f", "quiet"]);
    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(stdout(&clean), "");
}

#[test]
fn offenses_format_counts_per_reader() {
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--only",
            REFERENCE_READERS,
            "--format",
            "offenses",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "3  Layout/TrailingWhitespace [Correctable]\n1  Layout/LineLength\n--\n4  Total in 1 file\n"
    );
}

#[test]
fn files_format_lists_offending_files() {
    let output = proofreader(&fixtures(), &["--only", REFERENCE_READERS, "-f", "files"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "nested/deep/inner.lua\nnested/long.lua\noffenses.lua\n"
    );
}

#[test]
fn json_format() {
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "clean.lua",
            "--only",
            REFERENCE_READERS,
            "-f",
            "json",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let json = stdout(&output);
    assert!(json.starts_with("{\"metadata\":{\"proofreader_version\":\""));
    assert!(json.contains("{\"path\":\"clean.lua\",\"offenses\":[]}"));
    assert!(json.contains(
        "{\"severity\":\"convention\",\"message\":\"Trailing whitespace detected.\",\
         \"reader_name\":\"Layout/TrailingWhitespace\",\"corrected\":false,\"correctable\":true,\
         \"unsafe_correction\":false,\"location\":{\"start_line\":1,\"start_column\":12,\"last_line\":1,\
         \"last_column\":13,\"length\":2,\"line\":1,\"column\":12,\"byte_column\":12}}"
    ));
    assert!(json.contains(
        "\"summary\":{\"offense_count\":4,\"target_file_count\":2,\"inspected_file_count\":2,\
         \"corrected_count\":0,\"correctable_count\":3}"
    ));
}

#[test]
fn nested_config_inherits_and_overrides() {
    let output = proofreader(
        &fixtures(),
        &["nested", "--only", REFERENCE_READERS, "-f", "quiet"],
    );
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(
        text.contains("nested/long.lua:2:41: C: Layout/LineLength: Line is too long. [50/40]\n")
    );
    assert!(
        text.contains("nested/deep/inner.lua:1:24: C: [Correctable] Layout/TrailingWhitespace")
    );
    assert!(
        !text.contains("long.lua:3:"),
        "comments are ignored through inherit_from"
    );
    assert!(!text.contains("legacy.lua"), "reader-level Exclude applies");
    assert!(!text.contains("vendor"), "AllReaders Exclude applies");
    assert!(text.ends_with("3 files inspected, 2 offenses detected, 1 offense autocorrectable\n"));
}

#[test]
fn lists_target_files() {
    let output = proofreader(&fixtures(), &["-L"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "clean.lua\nnested/deep/inner.lua\nnested/legacy.lua\nnested/long.lua\noffenses.lua\n"
    );
    let explicit = proofreader(
        &fixtures(),
        &["-L", "nested/vendor/third_party.lua", "nested/notes.txt"],
    );
    assert_eq!(
        stdout(&explicit),
        "nested/notes.txt\nnested/vendor/third_party.lua\n"
    );
}

#[test]
fn explicitly_given_files_are_always_inspected() {
    let output = proofreader(
        &fixtures(),
        &[
            "nested/vendor/third_party.lua",
            "--only",
            "Layout/TrailingWhitespace",
            "-f",
            "files",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "nested/vendor/third_party.lua\n");
}

#[test]
fn fix_writes_corrections_and_is_idempotent() {
    let dir = scratch("fix");
    let file = copy_fixture("offenses.lua", &dir);
    let output = proofreader(&dir, &["--fix", "--only", REFERENCE_READERS]);
    assert_eq!(output.status.code(), Some(1), "the long line remains");
    let text = stdout(&output);
    assert!(
        !text.contains("Layout/TrailingWhitespace"),
        "fixed offenses are not listed"
    );
    assert!(text.contains("offenses.lua:3:121: C: Layout/LineLength"));
    assert!(text.ends_with(
        "1 file inspected, 4 offenses detected, 3 offenses corrected, 1 offense remaining\n"
    ));
    let fixed = fs::read_to_string(&file).expect("fixed file");
    assert!(fixed.starts_with("local a = 1\nlocal b = 2\nlocal message"));
    assert!(fixed.ends_with("\n\nreturn a + b\n"));
    let again = proofreader(&dir, &["-a", "--only", REFERENCE_READERS]);
    assert!(stdout(&again).ends_with("1 file inspected, 1 offense detected\n"));
    assert_eq!(fs::read_to_string(&file).expect("file"), fixed);
    let passing = proofreader(&dir, &["--fix", "--only", "Layout/TrailingWhitespace"]);
    assert_eq!(passing.status.code(), Some(0));
}

#[test]
fn fix_with_diff_prints_without_writing() {
    let dir = scratch("diff");
    let file = copy_fixture("offenses.lua", &dir);
    let original = fs::read_to_string(&file).expect("file");
    let output = proofreader(
        &dir,
        &["--fix", "--diff", "--only", "Layout/TrailingWhitespace"],
    );
    let text = stdout(&output);
    assert!(text.contains("--- a/offenses.lua\n+++ b/offenses.lua\n@@ -1,6 +1,6 @@\n-local a = 1  \n-local b = 2\t\n+local a = 1\n+local b = 2\n"));
    assert!(text.contains("-return a + b   \n+return a + b\n"));
    assert_eq!(fs::read_to_string(&file).expect("file"), original);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn only_and_except_select_readers() {
    let except = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--only",
            "Layout",
            "--except",
            REFERENCE_READERS,
        ],
    );
    assert_eq!(except.status.code(), Some(0));
    assert!(stdout(&except).ends_with("1 file inspected, no offenses detected\n"));
    let short = proofreader(
        &fixtures(),
        &["offenses.lua", "--only", "linelength", "-f", "files"],
    );
    assert_eq!(short.status.code(), Some(1));
}

#[test]
fn inline_directives_disable_readers() {
    let dir = scratch("directives");
    let source = "local a = 1  \n\
                  local b = 2   -- proofreader-disable-line Layout/TrailingWhitespace\n\
                  -- proofreader-disable-next-line\n\
                  local c = 3  \n\
                  // proofreader-disable Layout\n\
                  local d = 4  \n\
                  // proofreader-enable\n\
                  local e = 5  \n";
    let file = dir.join("directives.lua");
    fs::write(&file, source).expect("write file");
    let args = ["--only", "Layout/TrailingWhitespace", "-f", "quiet"];
    let output = proofreader(&dir, &args);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains("directives.lua:1:12:"));
    assert!(text.contains("directives.lua:8:12:"));
    assert!(text.ends_with("1 file inspected, 2 offenses detected, 2 offenses autocorrectable\n"));
    let fixed = proofreader(&dir, &[&args[..], &["--fix"]].concat());
    assert_eq!(fixed.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&file).expect("file"),
        source.replace("1  \n", "1\n").replace("5  \n", "5\n")
    );
}

#[test]
fn fail_level_controls_the_exit_code() {
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--only",
            REFERENCE_READERS,
            "--fail-level",
            "warning",
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--only",
            REFERENCE_READERS,
            "--fail-level",
            "convention",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn config_option_forces_one_file() {
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--config",
            "nested/.proofreader.yml",
            "--only",
            "Layout/LineLength",
            "-f",
            "quiet",
        ],
    );
    let text = stdout(&output);
    assert!(text.contains("offenses.lua:3:41: C: Layout/LineLength: Line is too long. [136/40]"));
    assert!(
        !text.contains("offenses.lua:4:"),
        "IgnoreComments comes from the inherited file"
    );
}

#[test]
fn show_readers_lists_and_describes() {
    let list = proofreader(&fixtures(), &["--show-readers"]);
    assert_eq!(list.status.code(), Some(0));
    let text = stdout(&list);
    assert!(text.contains("Layout/LineLength"));
    assert!(text.contains("Layout/TrailingWhitespace"));
    assert!(text.contains("Checks for trailing whitespace."));
    let nested = proofreader(
        &fixtures().join("nested"),
        &["--show-readers", "LineLength"],
    );
    assert_eq!(
        stdout(&nested),
        "Layout/LineLength:\n  Description: Checks that lines are not longer than the configured maximum.\n  \
         Enabled: true\n  Severity: convention\n  AutoCorrect: true\n  Max: 40\n  AllowURI: true\n  IgnoreComments: true\n  IndentationWidth: 2\n"
    );
    let unknown = proofreader(&fixtures(), &["--show-readers", "Nope"]);
    assert_eq!(unknown.status.code(), Some(2));
}

#[test]
fn usage_and_io_errors_exit_with_two() {
    let missing = proofreader(&fixtures(), &["does-not-exist.lua"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(stderr(&missing).contains("does-not-exist.lua does not exist"));
    let unknown = proofreader(&fixtures(), &["--only", "Style/Nope"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("unrecognized reader or department: Style/Nope"));
    let bad_flag = proofreader(&fixtures(), &["--frobnicate"]);
    assert_eq!(bad_flag.status.code(), Some(2));
    let typo = proofreader(&fixtures(), &["--show-readers", "Style/Nott"]);
    assert_eq!(typo.status.code(), Some(2));
    assert!(stderr(&typo).contains("Style/Nott; did you mean Style/Not?"));
}

#[test]
fn diff_alone_is_a_dry_run() {
    let dir = scratch("dry-run");
    let file = copy_fixture("offenses.lua", &dir);
    let original = fs::read_to_string(&file).expect("file");
    let output = proofreader(&dir, &["--diff", "--only", "Layout/TrailingWhitespace"]);
    assert!(
        stdout(&output).contains("-local a = 1  \n-local b = 2\t\n+local a = 1\n+local b = 2\n")
    );
    assert_eq!(fs::read_to_string(&file).expect("file"), original);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn unsafe_corrections_need_fix_unsafe() {
    let dir = scratch("unsafe");
    let file = dir.join("a.lua");
    let text = "--- @module helpers\nlocal function helper(a)\n  return a\nend\n";
    fs::write(&file, text).expect("write");
    let safe = proofreader(
        &dir,
        &["--fix", "-f", "quiet", "--only", "Lint/UnusedVariable"],
    );
    assert_eq!(safe.status.code(), Some(1));
    assert!(stdout(&safe).contains("[Unsafe Correctable] Lint/UnusedVariable"));
    assert_eq!(fs::read_to_string(&file).expect("file"), text);
    let all = proofreader(
        &dir,
        &["-A", "-f", "quiet", "--only", "Lint/UnusedVariable"],
    );
    assert_eq!(all.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&file).expect("file"),
        "--- @module helpers\n"
    );
}

#[test]
fn force_exclusion_skips_excluded_files_given_explicitly() {
    let dir = scratch("exclusion");
    fs::create_dir_all(dir.join("vendor")).expect("dir");
    fs::write(
        dir.join(".proofreader.yml"),
        "AllReaders:\n  Exclude: ['vendor/**']\n",
    )
    .expect("write");
    fs::write(dir.join("vendor/x.lua"), "x = 1   \n").expect("write");
    let explicit = proofreader(&dir, &["-f", "quiet", "vendor/x.lua"]);
    assert_eq!(explicit.status.code(), Some(1));
    let forced = proofreader(&dir, &["-f", "quiet", "--force-exclusion", "vendor/x.lua"]);
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(stdout(&forced), "");
    let mut child = Command::new(env!("CARGO_BIN_EXE_proofreader"))
        .args(["--stdin", "vendor/x.lua", "--fix", "--force-exclusion"])
        .current_dir(&dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), b"x = 1   \n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("output");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "x = 1   \n");
}

#[test]
fn init_writes_a_style_once() {
    let dir = scratch("init");
    let output = proofreader(&dir, &["--init", "--style", "gmod"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Wrote .proofreader.yml (gmod style)\n");
    let written = fs::read_to_string(dir.join(".proofreader.yml")).expect("written");
    assert!(written.ends_with(include_str!("../examples/gmod/.proofreader.yml")));
    let again = proofreader(&dir, &["--init"]);
    assert_eq!(again.status.code(), Some(2));
    assert!(stderr(&again).contains(".proofreader.yml already exists"));
    let defaults = scratch("init-defaults");
    assert_eq!(proofreader(&defaults, &["--init"]).status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(defaults.join(".proofreader.yml")).expect("written"),
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/.proofreader.yml"))
            .expect("example")
    );
}

#[test]
fn show_config_names_the_configuration_in_effect() {
    let dir = scratch("show-config");
    fs::write(dir.join("base.yml"), "Layout/LineLength:\n  Max: 90\n").expect("write");
    fs::write(
        dir.join(".proofreader.yml"),
        "inherit_from: base.yml\nAllReaders:\n  Exclude: ['vendor/**']\n",
    )
    .expect("write");
    let output = proofreader(&dir, &["--show-config", "a.lua"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.starts_with(&format!(
        "# Configuration of a.lua: {}\n# Inherits from: {}\n\nAllReaders:\n  \
         Include: ['**/*.lua', '**/*.lumen']\n  Exclude: ['vendor/**']\n",
        slashed(&dir.join(".proofreader.yml")),
        slashed(&dir.join("base.yml"))
    )));
    assert!(text.contains("Layout/LineLength:\n"));
    assert!(text.contains("  Max: 90\n"));
}

#[test]
fn strict_turns_configuration_warnings_into_errors() {
    let dir = scratch("strict");
    fs::write(dir.join("a.lua"), "local a = 1\nprint(a)\n").expect("write");
    fs::write(
        dir.join(".proofreader.yml"),
        "Style/StringLiterals:\n  EnforcedStlye: single_quotes\n",
    )
    .expect("write");
    let lenient = proofreader(&dir, &["-f", "quiet"]);
    assert_eq!(lenient.status.code(), Some(0));
    assert!(
        stderr(&lenient).contains("Warning: unknown option Style/StringLiterals.EnforcedStlye in ")
    );
    assert!(stderr(&lenient).contains("; did you mean EnforcedStyle?"));
    let strict = proofreader(&dir, &["-f", "quiet", "--strict"]);
    assert_eq!(strict.status.code(), Some(2));
}

#[test]
fn unsettled_corrections_exit_with_two() {
    let dir = scratch("unsettled");
    fs::write(dir.join("a.lua"), "local a = 1\nlocal bbb = 2\n").expect("write");
    fs::write(
        dir.join(".proofreader.yml"),
        "Layout/ExtraSpacing:\n  ForceEqualSignAlignment: true\n\
         Layout/SpaceAroundOperators:\n  AllowForAlignment: false\n",
    )
    .expect("write");
    let output = proofreader(&dir, &["--fix", "-f", "quiet", "--max-passes", "4"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains(
        "Warning: autocorrection did not settle in a.lua: Layout/ExtraSpacing, \
         Layout/SpaceAroundOperators undo each other"
    ));
    assert!(stdout(&output).contains("a.lua:1:"));
}

#[test]
fn compact_format_is_one_line_per_offense() {
    let output = proofreader(
        &fixtures(),
        &[
            "offenses.lua",
            "--only",
            "Layout/TrailingWhitespace",
            "-f",
            "compact",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).starts_with(
        "offenses.lua:1:12: convention: Layout/TrailingWhitespace: Trailing whitespace detected.\n\
         offenses.lua:2:12: convention: Layout/TrailingWhitespace: Trailing whitespace detected.\n"
    ));
}

#[test]
fn broken_configs_are_errors_and_unknown_readers_warn() {
    let dir = scratch("configs");
    fs::write(dir.join("a.lua"), "local a = 1\n").expect("write");
    fs::write(dir.join(".proofreader.yml"), "Foo/Bar:\n  Enabled: false\n").expect("write");
    let warned = proofreader(&dir, &["--only", REFERENCE_READERS]);
    assert_eq!(warned.status.code(), Some(0));
    assert!(stderr(&warned).contains("Warning: unrecognized reader Foo/Bar found in "));
    fs::write(
        dir.join(".proofreader.yml"),
        "Layout/LineLength:\n  Severity: loud\n",
    )
    .expect("write");
    let broken = proofreader(&dir, &[]);
    assert_eq!(broken.status.code(), Some(2));
    assert!(stderr(&broken).contains("unknown severity `loud`"));
}

#[test]
fn version_flag() {
    let output = proofreader(&fixtures(), &["-v"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        format!("proofreader {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn lumen_templates_are_found_and_lexed_as_markup() {
    let dir = scratch("lumen");
    fs::create_dir_all(dir.join("views")).expect("views dir");
    fs::write(dir.join("init.lua"), "return 1\n").expect("lua file");
    fs::write(dir.join("notes.txt"), "text\n").expect("text file");
    fs::write(
        dir.join("views/card.lumen"),
        "local title = \"Card\"\n\nreturn <view color=\"red\">\n  {title}\n</view>\n",
    )
    .expect("template");
    let listed = proofreader(&dir, &["-L"]);
    assert_eq!(stdout(&listed), "init.lua\nviews/card.lumen\n");
    let output = proofreader(
        &dir,
        &[
            "--fix",
            "--diff",
            "--only",
            "Style/StringLiterals",
            "--no-color",
        ],
    );
    let text = stdout(&output);
    assert!(
        text.contains("-local title = \"Card\"\n+local title = 'Card'\n"),
        "{text}"
    );
    assert!(!text.contains("color='red'"), "{text}");
}

fn proofreader_stdin(dir: &Path, args: &[&str], input: &str) -> Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_proofreader"))
        .args(args)
        .current_dir(dir)
        .env_remove("NO_COLOR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("the binary finishes")
}

#[test]
fn stdin_is_inspected_as_the_given_path() {
    let dir = scratch("stdin_report");
    let output = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            "lib/x.lua",
            "--only",
            "Layout/TrailingWhitespace",
            "-f",
            "quiet",
        ],
        "local a = 1  \n",
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stdout(&output).starts_with(
            "Offenses:\n\nlib/x.lua:1:12: C: [Correctable] Layout/TrailingWhitespace: Trailing whitespace detected.\n"
        ),
        "{}",
        stdout(&output)
    );
    let clean = proofreader_stdin(&dir, &["--stdin", "x.lua"], "local a = 1\n\nreturn a\n");
    assert_eq!(clean.status.code(), Some(0), "{}", stdout(&clean));
    assert_eq!(
        stdout(&clean),
        "Inspecting 1 file\n.\n\n1 file inspected, no offenses detected\n"
    );
}

#[test]
fn stdin_fix_prints_only_the_corrected_source() {
    let dir = scratch("stdin_fix");
    let output = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            "x.lua",
            "--fix",
            "--only",
            "Layout/TrailingWhitespace,Layout/LineLength",
        ],
        "local a = 1  \nlocal b = 2\n",
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "local a = 1\nlocal b = 2\n");
    assert!(!dir.join("x.lua").exists());
    let unchanged = proofreader_stdin(
        &dir,
        &["--stdin", "x.lua", "-a", "--only", "Layout/LineLength"],
        &format!("x = '{}'\n", "y".repeat(130)),
    );
    assert_eq!(unchanged.status.code(), Some(1));
    assert_eq!(stdout(&unchanged), format!("x = '{}'\n", "y".repeat(130)));
    let diff = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            "x.lua",
            "--fix",
            "--diff",
            "--only",
            "Layout/TrailingWhitespace",
            "-f",
            "quiet",
        ],
        "a = 1 \n",
    );
    assert_eq!(diff.status.code(), Some(0));
    assert!(
        stdout(&diff).starts_with("--- a/x.lua\n+++ b/x.lua\n@@ -1 +1 @@\n-a = 1 \n+a = 1\n"),
        "{}",
        stdout(&diff)
    );
}

#[test]
fn stdin_uses_the_configuration_and_language_of_the_path() {
    let dir = scratch("stdin_config");
    fs::create_dir_all(dir.join("sub")).expect("sub dir");
    fs::write(
        dir.join("sub/.proofreader.yml"),
        "Layout/TrailingWhitespace:\n  Enabled: false\n",
    )
    .expect("config");
    let args = ["--only", "Layout", "-f", "files"];
    let outside = proofreader_stdin(
        &dir,
        &[&["--stdin", "missing/a.lua"], &args[..]].concat(),
        "a = 1 \n",
    );
    assert_eq!(stdout(&outside), "missing/a.lua\n");
    let inside = proofreader_stdin(
        &dir,
        &[&["--stdin", "sub/deep/a.lua"], &args[..]].concat(),
        "a = 1 \n",
    );
    assert_eq!(inside.status.code(), Some(0));
    assert_eq!(stdout(&inside), "");
    let lumen = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            "card.lumen",
            "--only",
            "Lint/Syntax",
            "-f",
            "files",
        ],
        "return <view a={1}/>\n",
    );
    assert_eq!(lumen.status.code(), Some(0), "{}", stdout(&lumen));
    let lua = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            "card.lua",
            "--only",
            "Lint/Syntax",
            "-f",
            "files",
        ],
        "return <view a={1}/>\n",
    );
    assert_eq!(lua.status.code(), Some(1));
}

/// On Windows `\` and `/` both separate the directories of the path given to `--stdin`, which
/// is shown with `/`.
#[cfg(windows)]
#[test]
fn stdin_paths_take_either_separator_on_windows() {
    let dir = scratch("stdin_separators");
    for given in [r"lib\x.lua", "lib/x.lua"] {
        let output = proofreader_stdin(
            &dir,
            &[
                "--stdin",
                given,
                "--only",
                "Layout/TrailingWhitespace",
                "-f",
                "compact",
            ],
            "local a = 1  \n",
        );
        assert_eq!(
            stdout(&output),
            "lib/x.lua:1:12: convention: Layout/TrailingWhitespace: Trailing whitespace detected.\n",
            "{given}"
        );
    }
}

/// On Unix `\` is a character of a file name, which the path given to `--stdin` keeps.
#[cfg(unix)]
#[test]
fn stdin_paths_keep_a_backslash_on_unix() {
    let dir = scratch("stdin_backslash");
    let output = proofreader_stdin(
        &dir,
        &[
            "--stdin",
            r"lib\x.lua",
            "--only",
            "Layout/TrailingWhitespace",
            "-f",
            "compact",
        ],
        "local a = 1  \n",
    );
    assert_eq!(
        stdout(&output),
        "lib\\x.lua:1:12: convention: Layout/TrailingWhitespace: Trailing whitespace detected.\n"
    );
}

#[test]
fn stdin_rejects_paths() {
    let output = proofreader_stdin(&fixtures(), &["--stdin", "x.lua", "clean.lua"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn sarif_format() {
    let output = proofreader(
        &fixtures(),
        &["offenses.lua", "--only", REFERENCE_READERS, "-f", "sarif"],
    );
    assert_eq!(output.status.code(), Some(1));
    let sarif = stdout(&output);
    assert!(sarif.starts_with(
        "{\"$schema\":\"https://json.schemastore.org/sarif-2.1.0.json\",\"version\":\"2.1.0\""
    ));
    assert!(sarif.contains(
        "\"rules\":[{\"id\":\"Layout/LineLength\",\"shortDescription\":{\"text\":\"Checks that lines are not longer than the configured maximum.\"}},{\"id\":\"Layout/TrailingWhitespace\""
    ), "{sarif}");
    assert!(sarif.contains(
        "{\"ruleId\":\"Layout/TrailingWhitespace\",\"ruleIndex\":1,\"level\":\"note\",\"message\":{\"text\":\"Trailing whitespace detected.\"},\
         \"locations\":[{\"physicalLocation\":{\"artifactLocation\":{\"uri\":\"offenses.lua\"},\
         \"region\":{\"startLine\":1,\"startColumn\":12,\"endLine\":1,\"endColumn\":14}}}]"
    ), "{sarif}");
    assert_eq!(sarif.matches("\"ruleId\"").count(), 4);
    assert!(sarif.ends_with("]}]}\n"));
}

/// `examples/.proofreader.yml` lists every setting with its default; regenerate it with
/// `PROOFREADER_BLESS=1 cargo test --test cli`.
#[test]
fn example_configuration_lists_every_default() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/.proofreader.yml");
    let expected = proofreader::config::default_configuration();
    if std::env::var_os("PROOFREADER_BLESS").is_some() {
        std::fs::write(&path, &expected).expect("write the example");
    }
    let actual = std::fs::read_to_string(&path).expect("read the example");
    assert_eq!(
        actual, expected,
        "examples/.proofreader.yml is out of date; run PROOFREADER_BLESS=1 cargo test --test cli"
    );
    let config = proofreader::config::Config::load(&path).expect("the example loads");
    assert!(config.warnings().is_empty(), "{:?}", config.warnings());
}
