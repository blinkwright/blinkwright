//! MISRA C with Cppcheck, which knows a part of the rules, and with two checks
//! of our own.
//!
//! All files go into one call, because some rules compare them with each other.

use std::{
    fs,
    path::Path,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use project::Analysis;
use roxmltree::Document;

use super::{
    CHECK, Finding, Report, Source, Unread,
    choice::{check_edition, is_on, misra_rules, newest},
    hints::hint,
    later,
};

/// For all files together.
const TIME_LIMIT: Duration = Duration::from_secs(900);
pub(super) const EDITIONS: [&str; 3] = ["2012", "2023", "2025"];
/// Rules that have another number in the newest edition. Cppcheck 2.23 still
/// uses the old one.
pub(super) const RENUMBERED: [(&str, &str); 2] = [("21.1", "20.15"), ("21.2", "5.10")];
/// The texts of the rules, from somebody who has bought them.
const TEXTS: &str = "misra-rules.txt";
/// Exceptions that the project allows, in the format of Cppcheck.
const EXCEPTIONS: &str = "misra-suppressions.txt";
pub(super) const MISSING: &str = "Cppcheck was not found. Install it, for example with \
    `brew install cppcheck`. It also needs Python.";

pub(super) struct Job<'a> {
    pub program: &'a Path,
    pub folder: &'a Path,
    /// Has the calls of the compiler, and goes away afterwards.
    pub work: &'a Path,
    pub sources: &'a [Source],
    pub wanted: &'a Analysis,
    /// The commercial one knows more rules.
    pub is_premium: bool,
}

impl Job<'_> {
    pub fn check(
        &self,
        stop: &(dyn Fn() -> bool + Sync),
        report: &mut Report,
    ) -> Result<(), String> {
        check_edition(&self.wanted.misra)?;
        let files = [TEXTS, EXCEPTIONS].map(|name| self.folder.join(name));
        report.rules = files.into_iter().find(|file| file.is_file());
        let output = self.call(stop)?;
        self.read(report, &output)?;
        if self.wanted.misra == "2025" && !self.is_premium {
            let files: Vec<_> = self.sources.iter().map(|s| s.path.as_path()).collect();
            let mut found = Vec::new();
            later::check(self.folder, &files, &mut found);
            found.retain(|(rule, _)| is_on(self.wanted, rule));
            report
                .findings
                .extend(found.into_iter().map(|(_, finding)| finding));
        }
        let place = |f: &Finding| (!f.error, f.file.clone(), f.line, f.column, f.rules.clone());
        report.findings.sort_by_key(place);
        report.findings.dedup();
        report.notes.push(self.note());
        Ok(())
    }

    fn note(&self) -> String {
        let edition = &self.wanted.misra;
        let on = misra_rules(self.wanted).iter().filter(|r| r.on).count();
        let all = if edition == "2025" { 201 } else { 200 };
        let what = match self.is_premium {
            true => format!("MISRA C:{edition} is checked"),
            false => format!(
                "{on} of the {all} rules of MISRA C:{edition} are checked, some only in part, \
                 and no directives"
            ),
        };
        format!("{what}. This is no proof that a program follows MISRA C.")
    }

    fn call(&self, stop: &(dyn Fn() -> bool + Sync)) -> Result<String, String> {
        let Self { folder, work, .. } = self;
        let cannot = |error: std::io::Error| format!("Cppcheck did not run: {error}");
        let known = work.join("known");
        fs::create_dir(&known).map_err(cannot)?;
        let log = work.join("found.txt");
        let file = fs::File::create(&log).map_err(cannot)?;
        let mut command = tools::background(self.program);
        let calls = work.join("compile_commands.json");
        command
            .arg(format!("--project={}", calls.display()))
            .arg(format!("--cppcheck-build-dir={}", known.display()))
            .arg(format!("--report-type=misra-c-{}", self.wanted.misra))
            .arg(format!("-j{}", super::jobs()))
            .args(["--quiet", "--enable=style", "--inline-suppr"])
            .args([
                "--suppress=missingIncludeSystem",
                "--suppress=missingInclude",
            ])
            .arg("--xml");
        if self.is_premium {
            command.arg(format!("--premium=misra-c-{}", self.wanted.misra));
        } else {
            let texts = folder.join(TEXTS);
            let texts = texts
                .is_file()
                .then(|| format!("--rule-texts={}", texts.display()));
            let addon = serde_json::json!({ "script": "misra.py", "args": Vec::from_iter(texts) });
            let file = work.join("misra.json");
            fs::write(&file, addon.to_string()).map_err(cannot)?;
            command.arg(format!("--addon={}", file.display()));
        }
        if let Some(platform) = platform(self.sources) {
            command.arg(format!("--platform={platform}"));
        }
        let macros = work.join("compiler.h");
        if macros.is_file() {
            command.arg(format!("--include={}", macros.display()));
        }
        let exceptions = folder.join(EXCEPTIONS);
        if exceptions.is_file() {
            command.arg(format!("--suppressions-list={}", exceptions.display()));
        }
        let mut child = command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(file.try_clone().map_err(cannot)?)
            .stderr(file)
            .spawn()
            .map_err(cannot)?;
        let end = Instant::now() + TIME_LIMIT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(cannot)? {
                break status;
            }
            let is_late = Instant::now() > end;
            if stop() || is_late {
                child.kill().ok();
                child.wait().ok();
                return Err(match is_late {
                    true => "Cppcheck took longer than 15 minutes. Name the files to check.".into(),
                    false => "The analysis was cancelled.".into(),
                });
            }
            thread::sleep(CHECK);
        };
        let text = fs::read(log).map_err(cannot)?;
        let text = String::from_utf8_lossy(&text).into_owned();
        if status.success() {
            return Ok(text);
        }
        Err(why_it_stopped(&text, &self.wanted.misra))
    }

    fn read(&self, report: &mut Report, output: &str) -> Result<(), String> {
        let cannot = || "The answer of Cppcheck could not be read. Try again.".to_owned();
        let begin = output.find("<?xml").ok_or_else(cannot)?;
        let results = Document::parse(output[begin..].trim_end()).map_err(|_| cannot())?;
        let before = report.unread.len();
        for error in results.descendants().filter(|n| n.has_tag_name("error")) {
            let text = |name: &str| error.attribute(name).unwrap_or_default();
            let (id, message) = (text("id"), text("msg"));
            let place = error.children().find(|n| n.has_tag_name("location"));
            let at = |name: &str| place.and_then(|n| n.attribute(name)).unwrap_or_default();
            let (file, line) = (at("file"), at("line").parse().unwrap_or(1));
            let real = dunce::canonicalize(self.folder.join(file)).unwrap_or_default();
            if ["internalError", "syntaxError", "preprocessorErrorDirective"].contains(&id) {
                if message.contains("addon") || message.contains("ython") {
                    return Err(format!(
                        "The MISRA addon of Cppcheck did not run: {message}"
                    ));
                }
                let source = self.sources.iter().find(|source| source.path == real);
                let name = source.map_or_else(|| file.to_owned(), |source| source.name.clone());
                let why = format!("line {line}: {message}");
                if !report.unread.iter().any(|unread| unread.file == name) {
                    report.unread.push(Unread { file: name, why });
                }
            } else if let Some((rule, class)) = self.rule(text("guideline"), text("classification"))
                && let Ok(name) = real.strip_prefix(self.folder)
                && !(rule == "17.3" && is_assembly(&real, line))
            {
                // Without the texts, all messages of the addon are the same.
                let own = hint(rule).filter(|_| message.starts_with("misra violation"));
                report.findings.push(Finding {
                    file: name.display().to_string(),
                    line,
                    column: at("column").parse().unwrap_or(1),
                    error: class == "Mandatory",
                    message: format!("MISRA {rule} ({class}): {}", own.unwrap_or(message)),
                    // The name that allows it in a comment or in the list.
                    rules: vec![id.to_owned()],
                });
            }
        }
        let unread = report.unread.len() - before;
        report.checked += self.sources.len().saturating_sub(unread);
        Ok(())
    }

    /// The number and the class of a rule, if it counts. Many findings of
    /// Cppcheck belong to no rule.
    fn rule<'a>(&self, number: &'a str, class: &'a str) -> Option<(&'a str, &'a str)> {
        let new = newest(number, &self.wanted.misra);
        let class = match class {
            "" if new != number => "Required",
            // The rule is not in this edition.
            "" => return None,
            class => class,
        };
        is_on(self.wanted, new).then_some((new, class))
    }
}

/// Ubuntu 24.04 has Cppcheck 2.13, which does not know `--report-type`. It came
/// with 2.17, and the edition of 2025 with 2.18.
fn why_it_stopped(output: &str, edition: &str) -> String {
    let why = output.lines().find(|line| !line.trim().is_empty());
    let why = why.unwrap_or("no reason given");
    if ["report-type", "report type"]
        .iter()
        .any(|t| why.contains(t))
    {
        return format!(
            "This Cppcheck is too old for MISRA C:{edition}. Install version 2.18 or later. If \
             your system has only an older package, get it from https://cppcheck.sourceforge.io."
        );
    }
    format!("Cppcheck stopped: {why}")
}

/// Cppcheck takes `__asm volatile(...)` for a call of a function.
fn is_assembly(file: &Path, line: u32) -> bool {
    let text = fs::read(file).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().nth((line as usize).saturating_sub(1));
    line.is_some_and(|line| {
        let words = line.split(|c: char| !c.is_alphanumeric() && c != '_');
        words
            .into_iter()
            .any(|word| word.trim_matches('_') == "asm")
    })
}

/// The sizes of the types.
fn platform(sources: &[Source]) -> Option<&'static str> {
    let call = sources.first()?.entry["arguments"].as_array()?;
    let target = call.iter().filter_map(|part| part.as_str());
    let mut target = target.filter_map(|part| part.strip_prefix("--target="));
    match target.next_back()? {
        "arm-none-eabi" => Some("arm32-wchar_t4"),
        "riscv32-unknown-elf" => Some("riscv32"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::why_it_stopped;

    #[test]
    fn tells_that_cppcheck_is_too_old() {
        let old = "cppcheck: error: unrecognized command line option: \
            \"--report-type=misra-c-2025\".\n";
        let said = why_it_stopped(old, "2025");
        assert!(said.contains("too old for MISRA C:2025"), "{said}");
        assert!(said.contains("2.18 or later"), "{said}");
        let other = why_it_stopped("\ncppcheck: error: no files\n", "2025");
        assert_eq!(other, "Cppcheck stopped: cppcheck: error: no files");
    }
}
