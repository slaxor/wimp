// SPDX-License-Identifier: GPL-3.0-only
//! The rules: which programs the agent runs, and how. Those in the file
//! `rules` come with it; applications and the user add to them.
//!
//! ```ini
//! [objdump]
//! why = to disassemble a program
//! run = sandboxed
//!
//! [nmap]
//! why = to find the devices on your network
//! does = it contacts the addresses this page names.
//! run = direct
//! command = nmap --privileged
//! call = -oX - -sn {targets}
//! call = -oX - -sV [-6] {targets}
//! ```
//!
//! A sandboxed program takes any arguments: it sees nothing but itself
//! and the files that came with the request (see [`crate::sandbox`]). A
//! direct one runs as if the user had typed it, so only with arguments
//! that fit one of its `call` lines, where `{file}` is a file that came
//! along, `{targets}` one or more addresses, networks or host names, and
//! `[word]` may be missing. Words are split as a shell does. `run =
//! never` takes a program away. `title`, `why` and `does` are what the
//! user reads when asked: its name, what a page wants it for, and what
//! it does beyond the page's files. A `#` at the start of a line starts
//! a comment.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use wimp::program::{Program, Request};

use crate::sandbox;

/// The rules that come with the agent, as text.
pub const RULES: &str = include_str!("rules");

/// The rules in force.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    programs: BTreeMap<String, Tool>,
}

/// A program and how it may be run.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tool {
    title: String,
    why: Option<String>,
    does: Option<String>,
    command: Vec<String>,
    run: Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Run {
    Never,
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
    title: Option<String>,
    why: Option<String>,
    does: Option<String>,
    command: Vec<String>,
    run: Option<String>,
    calls: Vec<Vec<Word>>,
}

impl Config {
    /// The rules that come with the agent, then those in `files`, each
    /// adding to and replacing the ones before. An error names the file.
    pub fn load(files: &[PathBuf]) -> Result<Config, String> {
        let mut config = Config::parse(RULES).map_err(|p| p.join("\n"))?;
        for file in files {
            let named = |problem: String| format!("{}: {problem}", file.display());
            let text = fs::read_to_string(file).map_err(|e| named(e.to_string()))?;
            let more = Config::parse(&text).map_err(|p| named(p.join("\n  ")))?;
            config.programs.extend(more.programs);
        }
        Ok(config)
    }

    /// The rules in `text`, or every problem in it.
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
                (Some(_), None) => Err("a setting before any [program]".into()),
                (None, _) => Err("neither [program] nor name = value".into()),
            };
            if let Err(problem) = read {
                problems.push(format!("line {n}: {problem}"));
            }
        }
        config.finish(section, &mut problems);
        if problems.is_empty() {
            Ok(config)
        } else {
            Err(problems)
        }
    }

    fn finish(&mut self, section: Option<Section>, problems: &mut Vec<String>) {
        let Some(section) = section else { return };
        let (name, line) = (section.name.clone(), section.line);
        match section.tool() {
            Ok(tool) => drop(self.programs.insert(name, tool)),
            Err(problem) => problems.push(format!("line {line}: [{name}] {problem}")),
        }
    }

    /// The names and titles of the programs, and whether they are
    /// installed.
    pub fn programs(&self) -> Vec<(&str, &str, bool)> {
        self.programs
            .iter()
            .filter(|(_, tool)| tool.run != Run::Never)
            .map(|(name, tool)| (name.as_str(), tool.title.as_str(), tool.is_installed()))
            .collect()
    }

    fn tool(&self, name: &str) -> Result<&Tool, String> {
        self.programs
            .get(name)
            .filter(|tool| tool.run != Run::Never)
            .ok_or_else(|| format!("wimp-agent has no rule for {name}"))
    }

    /// What the user has to know before `page` may run `program`, or
    /// why it cannot.
    pub fn question(&self, page: &str, program: &str) -> Result<String, String> {
        let tool = self.tool(program)?;
        let title = &tool.title;
        if !tool.is_installed() {
            return Err(format!(
                "{} is not installed on this computer",
                tool.command[0]
            ));
        }
        let why = tool.why.as_deref().unwrap_or("and does not say what for");
        let does = tool
            .does
            .as_deref()
            .unwrap_or("it runs as if you had started it.");
        let reach = if tool.run == Run::Sandboxed {
            "What it sees: only the files this page sends it. None of yours, and no network."
                .to_owned()
        } else {
            format!("What happens: {does}")
        };
        Ok(format!(
            "{page}\nwants to use {title} on this computer, {why}.\n \n\
             Why you are asked: pages in a browser cannot start programs. \
             wimp-agent does it for them, if you agree.\n \n\
             {reach}\n \n\
             What the page gets: what comes out of it. wimp-agent sends that \
             nowhere else, but it cannot know what the page does with it: \
             allow only pages you trust.\n \n\
             You are asked once. wimp-agent in your computer's menu shows \
             what you allowed and takes it back."
        ))
    }

    /// The program to start for `request`, or why there is none.
    pub fn allow(&self, request: Request) -> Result<Program, String> {
        let name = &request.name;
        let tool = self.tool(name)?;
        let command = match &tool.run {
            Run::Never => return Err(format!("wimp-agent has no rule for {name}")),
            Run::Sandboxed => sandbox::around(&tool.command)?,
            Run::Direct(calls) => {
                let files: Vec<&str> = request.inputs.iter().map(|f| f.name.as_str()).collect();
                if !calls.iter().any(|call| fits(call, &request.args, &files)) {
                    return Err(format!(
                        "wimp-agent has no rule for {name} {}",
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
            title: None,
            why: None,
            does: None,
            run: None,
            calls: Vec::new(),
        }
    }

    fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "title" => self.title = Some(value.into()),
            "why" => self.why = Some(value.into()),
            "does" => self.does = Some(value.into()),
            "command" => self.command = words(value)?,
            "run" => self.run = Some(value.into()),
            "call" => {
                let call = words(value)?.into_iter().map(Word::from);
                self.calls.push(call.collect());
            }
            _ => return Err(format!("{name} is no part of a rule")),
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
            (Some("never"), _) => Run::Never,
            _ => return Err("needs run = sandboxed, direct or never".into()),
        };
        Ok(Tool {
            title: self.title.unwrap_or(self.name),
            why: self.why,
            does: self.does,
            command: self.command,
            run,
        })
    }
}

impl Tool {
    fn is_installed(&self) -> bool {
        sandbox::find(&self.command[0]).is_some()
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
    fn later_files_add_replace_and_take_away() {
        let texts = [
            ("app", "[objdump]\nrun = sandboxed\n[lilypond]\nrun = never"),
            (
                "own",
                "[nmap]\nrun = never\n[lilypond]\ncommand = sh\nrun = sandboxed",
            ),
        ];
        let files = texts.map(|(name, text)| {
            let name = format!("wimp-agent-rules-{}-{name}", std::process::id());
            let file = std::env::temp_dir().join(name);
            fs::write(&file, text).expect("written");
            file
        });
        let config = Config::load(&files).expect("valid");
        let names: Vec<_> = config.programs().iter().map(|(name, ..)| *name).collect();
        assert_eq!(names, ["lilypond", "objdump", "print"]);
        let gone = config.allow(request("nmap", &["-sn", "10.0.0.1"]));
        assert_eq!(gone, Err("wimp-agent has no rule for nmap".into()));
        assert_eq!(config.programs["lilypond"].command, ["sh"]);

        fs::write(&files[1], "run = direct").expect("written");
        let problem = Config::load(&files).expect_err("not valid");
        let want = format!("{}: line 1: a setting before", files[1].display());
        assert!(problem.starts_with(&want), "{problem}");
        for file in &files {
            fs::remove_file(file).expect("cleanup");
        }
    }

    #[test]
    fn the_question_says_who_what_and_why() {
        let config = Config::parse(
            "[score]\ntitle = Scores\nwhy = to print\ncommand = sh\nrun = sandboxed\n\
             [scan]\nwhy = to look around\ndoes = it looks around.\ncommand = sh\n\
             run = direct\ncall = now\n\
             [gone]\ncommand = no-such-program\nrun = sandboxed",
        )
        .expect("valid");
        let page = "https://a.example";
        let cases: [(&str, Result<&[&str], &str>); 4] = [
            (
                "score",
                Ok(&[page, "use Scores on", "to print", "None of yours"]),
            ),
            (
                "scan",
                Ok(&[page, "use scan on", "What happens: it looks around."]),
            ),
            (
                "gone",
                Err("no-such-program is not installed on this computer"),
            ),
            ("sh", Err("wimp-agent has no rule for sh")),
        ];
        for (program, want) in cases {
            match (config.question(page, program), want) {
                (Ok(question), Ok(parts)) => {
                    for part in parts {
                        assert!(question.contains(part), "{part:?} in {question}");
                    }
                }
                (got, want) => assert_eq!(got.err().as_deref(), want.err(), "{program}"),
            }
        }
    }

    #[test]
    fn problems_name_their_line() {
        let cases = [
            ("run = direct", "line 1: a setting before any"),
            ("[sh]", "line 1: [sh] needs run ="),
            ("[sh]\nrun = direct", "line 1: [sh] runs directly"),
            (
                "[sh]\nrun = sandboxed\ncall = x",
                "line 1: [sh] is sandboxed",
            ),
            ("[sh]\nshell = yes", "line 2: shell is no part"),
            ("[sh]\ncall = \"x", "line 2: unfinished quotes"),
        ];
        for (text, want) in cases {
            let problems = Config::parse(text).expect_err(text).join("\n");
            assert!(problems.contains(want), "{text:?}: {problems}");
        }
    }
}
