//! Zap command strings: `NAME [arg]` calls joined by `:`, e.g.
//! `DELLINE:PASTE:UP:PASTE`, `DELETE "PREV"`, `FFLAGS_TOGGLE &DD1B`.

use std::fmt;

/// The single optional parameter of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    Int(i64),
    Str(String),
}

/// One command invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub name: String,
    pub arg: Option<Arg>,
}

impl Call {
    /// Integer argument, if there is one.
    pub fn int(&self) -> Option<i64> {
        match self.arg {
            Some(Arg::Int(n)) => Some(n),
            _ => None,
        }
    }

    /// String argument, if there is one.
    pub fn str(&self) -> Option<&str> {
        match &self.arg {
            Some(Arg::Str(s)) => Some(s),
            _ => None,
        }
    }
}

/// Command text as it would be written in a keys or menus file.
impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.arg {
            None => write!(f, "{}", self.name),
            Some(Arg::Int(n)) => write!(f, "{} {n}", self.name),
            Some(Arg::Str(s)) => write!(f, "{} \"{s}\"", self.name),
        }
    }
}

/// Command text for a sequence of calls, joined with `:`.
pub fn render(calls: &[Call]) -> String {
    calls
        .iter()
        .map(Call::to_string)
        .collect::<Vec<_>>()
        .join(":")
}

/// Why a command string could not be parsed.
#[derive(Debug, PartialEq, Eq)]
pub struct CommandError(pub String);

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "command: {}", self.0)
    }
}

impl std::error::Error for CommandError {}

/// Parses a `:`-separated sequence of calls; an empty string gives none.
pub fn parse(src: &str) -> Result<Vec<Call>, CommandError> {
    split_calls(src)?
        .iter()
        .map(|part| parse_call(part))
        .collect()
}

fn split_calls(src: &str) -> Result<Vec<&str>, CommandError> {
    let (mut parts, mut start, mut quoted) = (Vec::new(), 0, false);
    for (i, c) in src.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                parts.push(&src[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if quoted {
        return Err(CommandError(format!("unterminated string in {src:?}")));
    }
    parts.push(&src[start..]);
    Ok(parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect())
}

fn parse_call(part: &str) -> Result<Call, CommandError> {
    let (name, rest) = part.split_once(char::is_whitespace).unwrap_or((part, ""));
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(CommandError(format!("bad command name {name:?}")));
    }
    let name = name.to_ascii_uppercase();
    let rest = rest.trim();
    let arg = if rest.is_empty() {
        None
    } else {
        Some(parse_arg(rest)?)
    };
    Ok(Call { name, arg })
}

fn parse_arg(s: &str) -> Result<Arg, CommandError> {
    if let Some(inner) = s.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        return Ok(Arg::Str(inner.to_string()));
    }
    let n = match s.strip_prefix('&') {
        Some(hex) => i64::from_str_radix(hex, 16),
        None => s.parse(),
    };
    n.map(Arg::Int)
        .map_err(|_| CommandError(format!("bad argument {s:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arg: Option<Arg>) -> Call {
        Call {
            name: name.into(),
            arg,
        }
    }

    fn s(v: &str) -> Option<Arg> {
        Some(Arg::Str(v.into()))
    }

    #[test]
    fn parses_sequences() {
        let cases = [
            ("", vec![]),
            ("SAVE", vec![call("SAVE", None)]),
            ("linenos 2", vec![call("LINENOS", Some(Arg::Int(2)))]),
            (
                "FFLAGS_TOGGLE &DD1B",
                vec![call("FFLAGS_TOGGLE", Some(Arg::Int(0xDD1B)))],
            ),
            ("DELETE \"PREV\"", vec![call("DELETE", s("PREV"))]),
            (
                "DELLINE:PASTE:UP:PASTE",
                vec![
                    call("DELLINE", None),
                    call("PASTE", None),
                    call("UP", None),
                    call("PASTE", None),
                ],
            ),
            (
                "FILTERSEL \"sed -f ZF:removelf\"",
                vec![call("FILTERSEL", s("sed -f ZF:removelf"))],
            ),
            (" UP : DOWN ", vec![call("UP", None), call("DOWN", None)]),
        ];
        for (src, want) in cases {
            assert_eq!(parse(src), Ok(want), "{src:?}");
        }
    }

    #[test]
    fn renders_back() {
        let cases = ["SAVE", "LINENOS 2", "DELETE \"PREV\"", "DELLINE:UP"];
        for src in cases {
            assert_eq!(render(&parse(src).expect("valid")), src);
        }
    }

    #[test]
    fn rejects_malformed() {
        let cases = [
            ("DELETE \"PREV", "unterminated string"),
            ("LINENOS two", "bad argument"),
            ("LINE-NOS", "bad command name"),
        ];
        for (src, want) in cases {
            let err = parse(src).expect_err("must be rejected");
            assert!(err.0.contains(want), "{src:?}: {err}");
        }
    }
}
