// SPDX-License-Identifier: GPL-3.0-only
//! The agent's configuration: which pages may run what, and how.
//!
//! ```ini
//! pages = https://riscos.example.org
//!
//! [lilypond]
//! run = sandboxed
//!
//! [print]
//! run = direct
//! command = lp -o print-scaling=none
//! call = {file}
//!
//! [nmap]
//! run = direct
//! command = nmap --privileged
//! call = -oX - -sn {targets}
//! call = -oX - -sV [-6] {targets}
//! ```
//!
//! `pages` lists the origins that may ask, separated by spaces. A
//! sandboxed program takes any arguments: it sees nothing but itself and
//! the files that came with the request (see [`crate::sandbox`]). A
//! direct one runs as if the user had typed it, so only with arguments
//! that fit one of its `call` lines, where `{file}` is a file that came
//! along, `{targets}` one or more addresses, networks or host names, and
//! `[word]` may be missing. Words are split as a shell does. A `#` at
//! the start of a line starts a comment.

use std::collections::BTreeMap;

use wimp::program::{Program, Request};

use crate::sandbox;

/// What the agent allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pages: Vec<String>,
    programs: BTreeMap<String, Tool>,
}

/// A program and how it may be run.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tool {
    command: Vec<String>,
    run: Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Run {
    Sandboxed,
    Direct(Vec<Vec<Word>>),
}

/// A word of a `call` line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Word {
    Exactly(String),
    Maybe(String),
    File,
    Targets,
}

/// A section being read.
struct Section {
    name: String,
    line: usize,
    command: Vec<String>,
    run: Option<String>,
    calls: Vec<Vec<Word>>,
}

impl Config {
    /// The configuration in `text`, or every problem in it.
    pub fn parse(text: &str) -> Result<Config, Vec<String>> {
        let mut config = Config::default();
        let mut problems = Vec::new();
        let mut section: Option<Section> = None;
        for (n, line) in (1..).zip(text.lines().map(str::trim)) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                config.finish(section.replace(Section::new(name, n)), &mut problems);
                continue;
            }
            let read = match (line.split_once('='), section.as_mut()) {
                (Some((name, value)), Some(section)) => section.set(name.trim(), value.trim()),
                (Some((name, value)), None) if name.trim() == "pages" => config.set_pages(value),
                (Some(_), None) => Err("a setting before any [program]".into()),
                (None, _) => Err("neither [program] nor name = value".into()),
            };
            if let Err(problem) = read {
                problems.push(format!("line {n}: {problem}"));
            }
        }
        config.finish(section, &mut problems);
        if config.pages.is_empty() {
            problems.push("no pages may ask: pages = https://...".into());
        }
        if problems.is_empty() {
            Ok(config)
        } else {
            Err(problems)
        }
    }

    fn set_pages(&mut self, value: &str) -> Result<(), String> {
        for page in value.split_whitespace() {
            if !is_origin(page) {
                return Err(format!(
                    "{page} is no origin like https://riscos.example.org"
                ));
            }
            self.pages.push(page.into());
        }
        Ok(())
    }

    fn finish(&mut self, section: Option<Section>, problems: &mut Vec<String>) {
        let Some(section) = section else { return };
        let (name, line) = (section.name.clone(), section.line);
        match section.tool() {
            Ok(tool) => drop(self.programs.insert(name, tool)),
            Err(problem) => problems.push(format!("line {line}: [{name}] {problem}")),
        }
    }

    /// Whether a page from `origin` may ask for anything.
    pub fn trusts(&self, origin: &str) -> bool {
        self.pages.iter().any(|page| page == origin)
    }

    /// The names of the programs, for the page to show.
    pub fn programs(&self) -> Vec<String> {
        self.programs.keys().cloned().collect()
    }

    /// The program to start for `request`, or why there is none.
    pub fn allow(&self, request: Request) -> Result<Program, String> {
        let name = &request.name;
        let tool = self
            .programs
            .get(name)
            .ok_or_else(|| format!("wimp-agent is not set up to run {name}"))?;
        let command = match &tool.run {
            Run::Sandboxed => sandbox::around(&tool.command)?,
            Run::Direct(calls) => {
                let files: Vec<&str> = request.inputs.iter().map(|f| f.name.as_str()).collect();
                if !calls.iter().any(|call| fits(call, &request.args, &files)) {
                    return Err(format!(
                        "wimp-agent has no call line for {name} {}",
                        request.args.join(" ")
                    ));
                }
                tool.command.clone()
            }
        };
        Ok(request.into_program(command))
    }
}

impl Section {
    fn new(name: &str, line: usize) -> Section {
        let name = name.trim().to_owned();
        Section {
            command: vec![name.clone()],
            name,
            line,
            run: None,
            calls: Vec::new(),
        }
    }

    fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "command" => self.command = words(value)?,
            "run" => self.run = Some(value.into()),
            "call" => {
                let call = words(value)?.into_iter().map(Word::from);
                self.calls.push(call.collect());
            }
            _ => return Err(format!("{name} is not run, command or call")),
        }
        Ok(())
    }

    fn tool(self) -> Result<Tool, String> {
        if self.command.is_empty() {
            return Err("has an empty command".into());
        }
        let run = match (self.run.as_deref(), self.calls.is_empty()) {
            (Some("sandboxed"), true) => Run::Sandboxed,
            (Some("sandboxed"), false) => {
                return Err("is sandboxed and takes any arguments: call has no effect".into());
            }
            (Some("direct"), false) => Run::Direct(self.calls),
            (Some("direct"), true) => return Err("runs directly: which calls?".into()),
            _ => return Err("needs run = sandboxed or run = direct".into()),
        };
        Ok(Tool {
            command: self.command,
            run,
        })
    }
}

impl From<String> for Word {
    fn from(word: String) -> Word {
        let optional = word.strip_prefix('[').and_then(|w| w.strip_suffix(']'));
        match (word.as_str(), optional) {
            ("{file}", _) => Word::File,
            ("{targets}", _) => Word::Targets,
            (_, Some(word)) => Word::Maybe(word.into()),
            _ => Word::Exactly(word),
        }
    }
}

fn words(text: &str) -> Result<Vec<String>, String> {
    shlex::split(text).ok_or_else(|| "unfinished quotes".into())
}

fn is_origin(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, host)| {
        matches!(scheme, "http" | "https") && !host.is_empty() && !host.contains(['/', '*'])
    })
}

/// Whether `args` are what `call` describes.
fn fits(call: &[Word], args: &[String], files: &[&str]) -> bool {
    let Some((word, call_rest)) = call.split_first() else {
        return args.is_empty();
    };
    let first_and_rest = args.split_first();
    let takes = |ok: &dyn Fn(&str) -> bool| first_and_rest.is_some_and(|(first, _)| ok(first));
    let rest = first_and_rest.map_or(args, |(_, rest)| rest);
    match word {
        Word::Exactly(want) => takes(&|arg| arg == want) && fits(call_rest, rest, files),
        Word::Maybe(want) => {
            fits(call_rest, args, files)
                || (takes(&|arg| arg == want) && fits(call_rest, rest, files))
        }
        Word::File => takes(&|arg| files.contains(&arg)) && fits(call_rest, rest, files),
        Word::Targets => {
            takes(&is_target) && (fits(call_rest, rest, files) || fits(call, rest, files))
        }
    }
}

/// An address, network, range or host name: no option, nothing a shell
/// on the way (`ssh taz nmap`) would act on.
fn is_target(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:/,-_%".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wimp::program::File;

    const CONFIG: &str = r#"
# a comment
pages = https://riscos.example.org http://localhost:8080

[print]
run = direct
command = lp -o print-scaling=none
call = {file}

[nmap]
run = direct
call = -sn [-6] {targets}
call = --script "vuln and not external" {targets}

[lilypond]
run = sandboxed
"#;

    fn request(name: &str, args: &[&str]) -> Request {
        Request {
            name: name.into(),
            args: args.iter().map(|&a| a.into()).collect(),
            inputs: vec![File {
                name: "score.pdf".into(),
                bytes: Vec::new(),
            }],
            outputs: Vec::new(),
        }
    }

    #[test]
    fn direct_programs_run_only_as_listed() {
        let config = Config::parse(CONFIG).expect("valid");
        let cases: [(&str, &[&str], bool); 14] = [
            ("nmap", &["-sn", "10.0.0.0/24"], true),
            (
                "nmap",
                &["-sn", "10.0.0.0/24", "nas.lan", "10.0.0-3.1"],
                true,
            ),
            ("nmap", &["-sn", "-6", "fe80::1%eth0"], true),
            (
                "nmap",
                &["--script", "vuln and not external", "10.0.0.1"],
                true,
            ),
            ("nmap", &["-sn"], false),
            ("nmap", &["-sn", ""], false),
            ("nmap", &["-sV", "10.0.0.1"], false),
            ("nmap", &["-sn", "10.0.0.1", "-oN", "x"], false),
            ("nmap", &["-sn", "$(reboot)"], false),
            ("nmap", &["--script", "vuln", "10.0.0.1"], false),
            ("print", &["score.pdf"], true),
            ("print", &["/etc/passwd"], false),
            ("print", &["-o", "score.pdf"], false),
            ("sh", &["-c", "id"], false),
        ];
        for (name, args, want) in cases {
            let allowed = config.allow(request(name, args));
            assert_eq!(allowed.is_ok(), want, "{name} {args:?}: {allowed:?}");
        }
    }

    #[test]
    fn pages_are_whole_origins() {
        let config = Config::parse(CONFIG).expect("valid");
        let cases = [
            ("https://riscos.example.org", true),
            ("http://localhost:8080", true),
            ("http://riscos.example.org", false),
            ("https://riscos.example.org.evil.example", false),
            ("https://example.org", false),
            ("null", false),
            ("", false),
        ];
        for (origin, want) in cases {
            assert_eq!(config.trusts(origin), want, "{origin:?}");
        }
    }

    #[test]
    fn problems_name_their_line() {
        let page = "pages = https://a.example\n";
        let cases = [
            ("", "no pages may ask"),
            ("pages = *", "line 1: * is no origin"),
            (
                "pages = https://a.example/",
                "line 1: https://a.example/ is no",
            ),
            ("run = direct", "line 1: a setting before any"),
            (&format!("{page}[sh]"), "line 2: [sh] needs run ="),
            (
                &format!("{page}[sh]\nrun = direct"),
                "line 2: [sh] runs directly",
            ),
            (
                &format!("{page}[sh]\nrun = sandboxed\ncall = x"),
                "line 2: [sh] is sandboxed",
            ),
            (&format!("{page}[sh]\nshell = yes"), "line 3: shell is not"),
            (
                &format!("{page}[sh]\ncall = \"x"),
                "line 3: unfinished quotes",
            ),
        ];
        for (text, want) in cases {
            let problems = Config::parse(text).expect_err(text).join("\n");
            assert!(problems.contains(want), "{text:?}: {problems}");
        }
    }
}
