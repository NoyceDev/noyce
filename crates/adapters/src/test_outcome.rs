//! Reads a test runner's own summary out of a command's output. Pure: the output is dropped
//! afterwards, only counts and failing names are kept.

use noyce_core::TrustLevel;
use noyce_core::ledger::{MAX_FAILING, TestOutcome, bounded_redacted};

/// Longest test name kept.
const MAX_NAME: usize = 160;

/// Counts and failing names read from one runner's output.
#[derive(Default)]
struct Summary {
    passed: Option<u32>,
    failed: Option<u32>,
    failing: Vec<String>,
}

impl Summary {
    fn counts(passed: u32, failed: u32) -> Self {
        Self {
            passed: Some(passed),
            failed: Some(failed),
            failing: Vec::new(),
        }
    }

    fn naming(mut self, names: impl IntoIterator<Item = String>) -> Self {
        for name in names {
            if self.failing.len() < MAX_FAILING && !name.is_empty() && !self.failing.contains(&name)
            {
                self.failing.push(name);
            }
        }
        self
    }
}

/// The test runner `command` starts, if it is a test run. Looks through `cd x && ...`, pipes,
/// environment variables, launchers (`npx`, `uv run`, ...) and `bash -lc "..."`; a command that
/// only mentions a runner (`grep pytest`) is not one.
#[must_use]
pub fn is_test_command(command: &str) -> Option<&'static str> {
    segments(command).iter().find_map(|words| runner_of(words))
}

/// The outcome in `output` when `command` ran tests and the runner printed its summary.
#[must_use]
pub fn parse_test_outcome(command: &str, output: &str) -> Option<TestOutcome> {
    parse_runner_output(is_test_command(command)?, output)
}

/// The outcome in the output of a run of `runner`, a name [`is_test_command`] gave.
pub(crate) fn parse_runner_output(runner: &str, output: &str) -> Option<TestOutcome> {
    let clean = strip_ansi(output);
    let lines: Vec<&str> = clean.lines().map(str::trim).collect();
    let summary = match runner {
        "cargo test" => cargo(&lines),
        "cargo nextest" => nextest(&lines),
        "pytest" => pytest(&lines),
        "jest" => jest(&lines),
        "vitest" => vitest(&lines),
        "node --test" => node(&lines),
        "go test" => go(&lines),
        "dotnet test" => dotnet(&lines),
        "mvn test" => maven(&lines),
        "gradle test" => gradle(&lines),
        "rspec" => rspec(&lines),
        "phpunit" => phpunit(&lines),
        // A package script: whichever runner it wraps.
        _ => jest(&lines)
            .or_else(|| vitest(&lines))
            .or_else(|| node(&lines)),
    }?;
    Some(TestOutcome {
        runner: runner.to_owned(),
        passed: summary.passed,
        failed: summary.failed,
        failing: summary
            .failing
            .iter()
            .map(|name| bounded_redacted(name, MAX_NAME))
            .collect(),
        trust: TrustLevel::Estimated,
    })
}

/// A command line as the words of each command in it, split at `&&`, `||`, `;`, `|` and line
/// ends outside quotes.
fn segments(command: &str) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    let mut word = String::new();
    let mut quote = None;
    let end_word = |word: &mut String, all: &mut Vec<Vec<String>>| {
        if !word.is_empty()
            && let Some(last) = all.last_mut()
        {
            last.push(std::mem::take(word));
        }
    };
    for c in command.chars() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => word.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, '&' | '|' | ';' | '\n' | '(' | ')') => {
                end_word(&mut word, &mut all);
                all.push(Vec::new());
            }
            (None, _) if c.is_whitespace() => end_word(&mut word, &mut all),
            (None, _) => word.push(c),
        }
    }
    end_word(&mut word, &mut all);
    all
}

fn runner_of(words: &[String]) -> Option<&'static str> {
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    loop {
        let first = program(words.first()?);
        let second = words.get(1).copied().unwrap_or("");
        let skip = match (first.as_str(), second) {
            ("bash" | "sh" | "zsh" | "powershell" | "pwsh" | "cmd", _) => {
                let script = words.iter().position(|w| {
                    matches!(
                        w.to_ascii_lowercase().as_str(),
                        "-c" | "-lc" | "-command" | "/c"
                    )
                })?;
                return is_test_command(&words.get(script + 1..)?.join(" "));
            }
            ("npx" | "bunx" | "sudo" | "time" | "command" | "env" | "nice", _) => 1,
            ("timeout", _) => 2,
            ("uv" | "poetry" | "pipenv" | "hatch", "run")
            | ("bundle" | "pnpm" | "yarn", "exec")
            | ("python" | "python3" | "py", "-m") => 2,
            ("pnpm" | "yarn", "jest" | "vitest") => 1,
            (assignment, _) if assignment.contains('=') => 1,
            _ => break,
        };
        words = words.get(skip..)?.to_vec();
    }
    // `cargo +nightly test`, `mvn -q test`: the first word that is not an option.
    let task = |wanted: &str| words.iter().skip(1).any(|w| *w == wanted);
    let sub = words
        .iter()
        .skip(1)
        .find(|w| !w.starts_with(['+', '-']))
        .copied()
        .unwrap_or("");
    Some(match program(words.first()?).as_str() {
        "cargo" if matches!(sub, "test" | "t") => "cargo test",
        "cargo" if sub == "nextest" => "cargo nextest",
        "pytest" => "pytest",
        "jest" => "jest",
        "vitest" => "vitest",
        "node" if task("--test") => "node --test",
        "go" if sub == "test" => "go test",
        "dotnet" if sub == "test" => "dotnet test",
        "mvn" | "mvnw" if task("test") || task("verify") => "mvn test",
        "gradle" | "gradlew" if task("test") || task("check") => "gradle test",
        "rspec" => "rspec",
        "phpunit" => "phpunit",
        "npm" | "pnpm" | "yarn"
            if matches!(sub, "test" | "t")
                || (sub == "run" && words.iter().any(|w| w.starts_with("test"))) =>
        {
            "npm test"
        }
        _ => return None,
    })
}

/// `./vendor/bin/phpunit` or `C:\x\pytest.exe` as the bare program name.
fn program(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.to_ascii_lowercase();
    [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(&name)
        .to_owned()
}

/// Removes terminal colour sequences (`ESC [ ... letter`).
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next() == Some('[') {
                chars.by_ref().find(char::is_ascii_alphabetic);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A count of tests. Past a million it is not one, and sums of several must not overflow.
fn count(digits: &str) -> Option<u32> {
    digits.parse().ok().filter(|count| *count <= 1_000_000)
}

/// The number written just before `word` (`3 failed`).
fn before(line: &str, word: &str) -> Option<u32> {
    let mut previous = "";
    for part in line.split(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | ';' | '.')) {
        if part == word {
            return count(previous);
        }
        if !part.is_empty() {
            previous = part;
        }
    }
    None
}

/// The number written just after `label` (`Failed:   3`).
fn after(line: &str, label: &str) -> Option<u32> {
    let rest = line.split_once(label)?.1.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    count(&rest[..end])
}

/// The last line `matches` accepts.
fn last<'a>(lines: &[&'a str], matches: impl Fn(&str) -> bool) -> Option<&'a str> {
    lines.iter().rev().find(|line| matches(line)).copied()
}

/// What follows `prefix` on every line that starts with it.
fn named(lines: &[&str], prefix: &str) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| line.strip_prefix(prefix))
        .map(|name| name.trim().to_owned())
        .collect()
}

fn cargo(lines: &[&str]) -> Option<Summary> {
    // One result line per test binary.
    let results: Vec<&&str> = lines
        .iter()
        .filter(|line| line.starts_with("test result:"))
        .collect();
    if results.is_empty() {
        return None;
    }
    let total = |word| {
        results
            .iter()
            .filter_map(|line| before(line, word))
            .fold(0, u32::saturating_add)
    };
    Some(
        Summary::counts(total("passed"), total("failed")).naming(lines.iter().filter_map(|line| {
            line.strip_prefix("test ")?
                .strip_suffix(" ... FAILED")
                .map(str::to_owned)
        })),
    )
}

fn nextest(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| {
        l.starts_with("Summary [") && l.contains("tests run:")
    })?;
    Some(
        Summary::counts(
            before(line, "passed").unwrap_or(0),
            before(line, "failed").unwrap_or(0),
        )
        .naming(
            named(lines, "FAIL [")
                .iter()
                .filter_map(|rest| rest.split_once(']'))
                .map(|(_, name)| name.trim().to_owned()),
        ),
    )
}

fn pytest(lines: &[&str]) -> Option<Summary> {
    let words = ["passed", "failed", "error", "errors"];
    let line = last(lines, |l| {
        l.contains(" in ") && words.iter().any(|word| before(l, word).is_some())
    })?;
    let count = |word| before(line, word).unwrap_or(0);
    let names = lines.iter().filter_map(|line| {
        let rest = line
            .strip_prefix("FAILED ")
            .or_else(|| line.strip_prefix("ERROR "))?;
        Some(rest.split(" - ").next()?.trim().to_owned())
    });
    Some(
        Summary::counts(
            count("passed"),
            count("failed") + count("error") + count("errors"),
        )
        .naming(names),
    )
}

fn jest(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| l.starts_with("Tests:") && l.contains(" total"))?;
    Some(
        Summary::counts(
            before(line, "passed").unwrap_or(0),
            before(line, "failed").unwrap_or(0),
        )
        .naming(named(lines, "\u{25cf} ")),
    )
}

fn vitest(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| {
        l.starts_with("Tests ") && (l.contains(" passed") || l.contains(" failed"))
    })?;
    Some(
        Summary::counts(
            before(line, "passed").unwrap_or(0),
            before(line, "failed").unwrap_or(0),
        )
        .naming(named(lines, "FAIL ")),
    )
}

fn node(lines: &[&str]) -> Option<Summary> {
    let count = |word: &str| {
        lines.iter().rev().find_map(|line| {
            line.strip_prefix(['#', '\u{2139}'])?
                .trim()
                .strip_prefix(word)?
                .trim()
                .parse()
                .ok()
        })
    };
    let failing = lines.iter().filter_map(|line| {
        let name = line.strip_prefix("not ok ")?.split_once(" - ")?.1;
        Some(name.trim().to_owned())
    });
    Some(Summary::counts(count("pass ")?, count("fail ")?).naming(failing))
}

fn go(lines: &[&str]) -> Option<Summary> {
    let ran = |l: &&str| l.starts_with("ok  ") || l.starts_with("FAIL\t");
    if !lines.iter().any(ran) {
        return None;
    }
    let name = |rest: &String| rest.split(" (").next().unwrap_or("").to_owned();
    let failing: Vec<String> = named(lines, "--- FAIL: ").iter().map(name).collect();
    let passed = named(lines, "--- PASS: ").len();
    Some(
        Summary {
            // Without `-v` only failures are listed, so how many passed is not known.
            passed: (passed > 0).then(|| u32::try_from(passed).unwrap_or(u32::MAX)),
            failed: Some(u32::try_from(failing.len()).unwrap_or(u32::MAX)),
            failing: Vec::new(),
        }
        .naming(failing),
    )
}

fn dotnet(lines: &[&str]) -> Option<Summary> {
    // One result line per test project.
    let results: Vec<&&str> = lines
        .iter()
        .filter(|l| l.contains("Failed:") && l.contains("Passed:"))
        .collect();
    if results.is_empty() {
        return None;
    }
    let total = |label| {
        results
            .iter()
            .filter_map(|line| after(line, label))
            .fold(0, u32::saturating_add)
    };
    let names = named(lines, "Failed ")
        .into_iter()
        .filter_map(|rest| Some(rest.split_once(" [")?.0.to_owned()));
    Some(Summary::counts(total("Passed:"), total("Failed:")).naming(names))
}

fn maven(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| l.contains("Tests run:"))?;
    let count = |label| after(line, label).unwrap_or(0);
    let failed = count("Failures:") + count("Errors:");
    let names = lines.iter().filter_map(|line| {
        // `[ERROR]   AppTest.addsTax:12 expected ...`
        let (name, place) = line
            .strip_prefix("[ERROR]")?
            .split_whitespace()
            .next()?
            .split_once(':')?;
        (name.contains('.') && place.starts_with(|c: char| c.is_ascii_digit()))
            .then(|| name.to_owned())
    });
    let passed = count("Tests run:").saturating_sub(failed + count("Skipped:"));
    Some(Summary::counts(passed, failed).naming(names))
}

fn gradle(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| {
        l.contains(" tests completed") || l.contains(" test completed")
    })?;
    let ran = before(line, "tests").or_else(|| before(line, "test"))?;
    let failed = before(line, "failed").unwrap_or(0);
    let skipped = before(line, "skipped").unwrap_or(0);
    let names = lines.iter().filter_map(|line| {
        let name = line.strip_suffix(" FAILED")?;
        (name.contains(" > ") && !name.starts_with('>')).then(|| name.to_owned())
    });
    Some(Summary::counts(ran.saturating_sub(failed + skipped), failed).naming(names))
}

fn rspec(lines: &[&str]) -> Option<Summary> {
    let line = last(lines, |l| l.contains(" example") && l.contains(" failure"))?;
    let ran = before(line, "examples").or_else(|| before(line, "example"))?;
    let failed = before(line, "failures").or_else(|| before(line, "failure"))?;
    let names = named(lines, "rspec ")
        .into_iter()
        .filter_map(|rest| Some(rest.split_once("# ")?.1.to_owned()));
    let pending = before(line, "pending").unwrap_or(0);
    Some(Summary::counts(ran.saturating_sub(failed + pending), failed).naming(names))
}

fn phpunit(lines: &[&str]) -> Option<Summary> {
    if let Some(line) = last(lines, |l| l.starts_with("OK (")) {
        return Some(Summary::counts(after(line, "OK (")?, 0));
    }
    let line = last(lines, |l| {
        l.starts_with("Tests:") && l.contains("Assertions:")
    })?;
    let count = |label| after(line, label).unwrap_or(0);
    let failed = count("Failures:") + count("Errors:");
    let names = lines.iter().filter_map(|line| {
        // `1) AppTest::testAddsTax`
        let (number, name) = line.split_once(") ")?;
        (number.parse::<u32>().is_ok() && name.contains("::")).then(|| name.to_owned())
    });
    let passed = count("Tests:").saturating_sub(failed + count("Skipped:"));
    Some(Summary::counts(passed, failed).naming(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(path: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/test-output")
                .join(path),
        )
        .expect("fixture")
        .replace("\r\n", "\n")
    }

    /// `(runner, passed, failed, failing names)`.
    type Expected = (
        &'static str,
        Option<u32>,
        Option<u32>,
        &'static [&'static str],
    );

    #[test]
    fn every_runner_reports_its_counts_and_failing_names() {
        let cases: &[(&str, &str, Expected)] = &[
            (
                "cargo test --workspace",
                "cargo-test/pass.txt",
                ("cargo test", Some(3), Some(0), &[]),
            ),
            (
                "cd x && RUST_LOG=off cargo +nightly test -p app 2>&1 | tail -20",
                "cargo-test/fail.txt",
                (
                    "cargo test",
                    Some(1),
                    Some(2),
                    &["parse::skips_blank", "parse::counts"],
                ),
            ),
            (
                "cargo nextest run",
                "cargo-nextest/pass.txt",
                ("cargo nextest", Some(2), Some(0), &[]),
            ),
            (
                "cargo nextest run",
                "cargo-nextest/fail.txt",
                (
                    "cargo nextest",
                    Some(1),
                    Some(1),
                    &["app parse::skips_blank"],
                ),
            ),
            (
                "pytest",
                "pytest/pass.txt",
                ("pytest", Some(12), Some(0), &[]),
            ),
            (
                "python3 -m pytest tests",
                "pytest/fail.txt",
                (
                    "pytest",
                    Some(2),
                    Some(2),
                    &[
                        "tests/test_app.py::test_total",
                        "tests/test_app.py::test_db",
                    ],
                ),
            ),
            (
                "uv run pytest -q",
                "pytest/quiet.txt",
                (
                    "pytest",
                    Some(2),
                    Some(1),
                    &["tests/test_app.py::test_total"],
                ),
            ),
            ("npx jest", "jest/pass.txt", ("jest", Some(5), Some(0), &[])),
            (
                "npm test",
                "jest/fail.txt",
                ("npm test", Some(5), Some(1), &["total › adds tax"]),
            ),
            (
                "pnpm vitest run",
                "vitest/pass.txt",
                ("vitest", Some(3), Some(0), &[]),
            ),
            (
                "npx vitest run",
                "vitest/fail.txt",
                (
                    "vitest",
                    Some(2),
                    Some(1),
                    &["src/app.test.ts > total > adds tax"],
                ),
            ),
            (
                "go test -v ./...",
                "go-test/pass.txt",
                ("go test", Some(2), Some(0), &[]),
            ),
            (
                "go test ./...",
                "go-test/fail.txt",
                ("go test", None, Some(1), &["TestTax"]),
            ),
            (
                "dotnet test",
                "dotnet-test/pass.txt",
                ("dotnet test", Some(7), Some(0), &[]),
            ),
            (
                "dotnet test",
                "dotnet-test/fail.txt",
                (
                    "dotnet test",
                    Some(6),
                    Some(1),
                    &["App.Tests.Total.AddsTax"],
                ),
            ),
            (
                "mvn -q test",
                "maven/pass.txt",
                ("mvn test", Some(3), Some(0), &[]),
            ),
            (
                "./mvnw test",
                "maven/fail.txt",
                (
                    "mvn test",
                    Some(2),
                    Some(2),
                    &["AppTest.addsTax", "AppTest.opens"],
                ),
            ),
            (
                "./gradlew test",
                "gradle/fail.txt",
                ("gradle test", Some(3), Some(1), &["AppTest > addsTax()"]),
            ),
            (
                "bundle exec rspec",
                "rspec/pass.txt",
                ("rspec", Some(4), Some(0), &[]),
            ),
            (
                "rspec",
                "rspec/fail.txt",
                ("rspec", Some(3), Some(1), &["Total adds tax"]),
            ),
            (
                "vendor/bin/phpunit",
                "phpunit/pass.txt",
                ("phpunit", Some(4), Some(0), &[]),
            ),
            (
                "phpunit",
                "phpunit/fail.txt",
                ("phpunit", Some(3), Some(2), &["AppTest::testAddsTax"]),
            ),
        ];
        for (command, path, (runner, passed, failed, failing)) in cases {
            let text = fixture(path);
            let outcome = parse_test_outcome(command, &text).expect(path);
            assert_eq!(outcome.runner, *runner, "{path}");
            assert_eq!(
                (outcome.passed, outcome.failed),
                (*passed, *failed),
                "{path}"
            );
            assert_eq!(outcome.failing, *failing, "{path}");
            assert_eq!(outcome.trust, TrustLevel::Estimated, "{path}");
            let windows = parse_test_outcome(command, &text.replace('\n', "\r\n"));
            assert_eq!(windows.as_ref(), Some(&outcome), "{path} with CRLF");
        }
    }

    #[test]
    fn only_a_test_run_with_a_summary_has_an_outcome() {
        let summary = fixture("cargo-test/pass.txt");
        for command in [
            "echo test",
            "cargo build",
            "cat tests/pytest.txt",
            "grep 'cargo test' x",
            "git commit -m 'cargo test'",
        ] {
            assert_eq!(parse_test_outcome(command, &summary), None, "{command}");
        }
        assert_eq!(
            parse_test_outcome("cargo test", "error: could not compile `app`"),
            None
        );
        // Gradle prints no count when everything passed: nothing to report but its exit code.
        assert_eq!(
            parse_test_outcome("gradle test", &fixture("gradle/pass.txt")),
            None
        );
    }

    #[test]
    fn a_shell_wrapper_and_node_tests_are_read_too() {
        assert_eq!(
            is_test_command("bash -lc 'cd web && npm run test:unit'"),
            Some("npm test")
        );
        assert_eq!(
            is_test_command("powershell.exe -Command \"cargo test\""),
            Some("cargo test")
        );
        let tap = "not ok 2 - adds tax\n# tests 3\n# pass 2\n# fail 1\n";
        let outcome = parse_test_outcome("npm test", tap).expect("outcome");
        assert_eq!((outcome.passed, outcome.failed), (Some(2), Some(1)));
        assert_eq!(outcome.failing, ["adds tax"]);
    }

    #[test]
    fn absurd_counts_do_not_overflow() {
        let max = u32::MAX;
        for (command, output) in [
            ("pytest", format!("== {max} failed, 1 error in 0.01s ==")),
            (
                "mvn test",
                format!("Tests run: 1, Failures: {max}, Errors: {max}, Skipped: 1"),
            ),
            (
                "cargo test",
                format!(
                    "test result: FAILED. 1 passed; {max} failed;\ntest result: FAILED. 1 passed; {max} failed;"
                ),
            ),
            (
                "dotnet test",
                format!("Failed! - Failed: {max}, Passed: 1\nFailed! - Failed: {max}, Passed: 1"),
            ),
            (
                "vendor/bin/phpunit",
                format!("Tests: 3, Assertions: 3, Failures: {max}, Errors: {max}, Skipped: {max}."),
            ),
        ] {
            let _ = parse_test_outcome(command, &output);
        }
    }

    #[test]
    fn colour_codes_are_ignored() {
        let coloured = "\u{1b}[2m      Tests \u{1b}[22m \u{1b}[1m\u{1b}[31m1 failed\u{1b}[39m\u{1b}[22m\u{1b}[2m | \u{1b}[22m\u{1b}[32m2 passed\u{1b}[39m (3)\n";
        let outcome = parse_test_outcome("vitest", coloured).expect("outcome");
        assert_eq!((outcome.passed, outcome.failed), (Some(2), Some(1)));
    }

    #[test]
    fn failing_names_are_bounded_and_redacted() {
        let mut output =
            String::from("FAILED t.py::sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 - x\n");
        for n in 0..30 {
            output.push_str(&format!("FAILED t.py::test_{n} - x\n"));
        }
        output.push_str("31 failed in 0.1s\n");
        let outcome = parse_test_outcome("pytest", &output).expect("outcome");
        assert_eq!(outcome.failing.len(), 10);
        assert_eq!(outcome.failed, Some(31));
    }
}
