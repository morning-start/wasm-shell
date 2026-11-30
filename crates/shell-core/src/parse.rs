//! Bash syntax front-end.
//!
//! Parsing is delegated to Rable (see docs/adr/0003-bash-parser-rable.md).
//! This module narrows the AST to what the executor supports today: pipelines
//! of simple commands. Everything else fails loudly instead of being silently
//! mis-executed.

use std::fmt;

use rable::{Node, NodeKind, PipeSep};

/// One redirection attached to a simple command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub fd: u32,
    pub op: RedirectOp,
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectOp {
    Read,
    Write,
    Append,
    /// `2>&1`: send fd `fd` to the fd named by `target`.
    Dup,
}

/// A command that can be dispatched to a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleCommand {
    /// Full argv; `argv[0]` is the program name.
    pub argv: Vec<String>,
    pub redirects: Vec<Redirect>,
}

/// A pipeline: one or more commands connected by `|`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    pub commands: Vec<SimpleCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Syntax(String),
    Unsupported(String),
    Empty,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Syntax(message) => write!(f, "syntax error: {message}"),
            ParseError::Unsupported(what) => write!(f, "{what} is not supported yet"),
            ParseError::Empty => write!(f, "empty command"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse a command line into pipelines.
///
/// Newline-separated commands are accepted; `;`, `&&`, `||`, `|&`,
/// redirections, assignments and expansions are rejected for now (see
/// docs/05-compatibility.md).
pub fn parse_line(line: &str) -> Result<Vec<Pipeline>, ParseError> {
    let nodes = rable::parse(line, false)
        .map_err(|err| ParseError::Syntax(format!("line {}: {}", err.line(), err.message())))?;

    let mut pipelines = Vec::with_capacity(nodes.len());
    for node in &nodes {
        pipelines.push(pipeline(node)?);
    }
    Ok(pipelines)
}

fn pipeline(node: &Node) -> Result<Pipeline, ParseError> {
    match &node.kind {
        NodeKind::Command { .. } => Ok(Pipeline {
            commands: vec![simple_command(node)?],
        }),
        NodeKind::Pipeline {
            commands,
            separators,
        } => {
            if separators
                .iter()
                .any(|sep| matches!(sep, PipeSep::PipeBoth))
            {
                return Err(ParseError::Unsupported("'|&'".into()));
            }
            if commands.is_empty() {
                return Err(ParseError::Empty);
            }
            let mut parsed = Vec::with_capacity(commands.len());
            for command in commands {
                parsed.push(simple_command(command)?);
            }
            Ok(Pipeline { commands: parsed })
        }
        NodeKind::List { .. } => Err(ParseError::Unsupported(
            "command list (';', '&&', '||')".into(),
        )),
        other => Err(ParseError::Unsupported(format!(
            "this construct ({})",
            node_kind_name(other)
        ))),
    }
}

fn simple_command(node: &Node) -> Result<SimpleCommand, ParseError> {
    match &node.kind {
        NodeKind::Command {
            assignments,
            words,
            redirects,
        } => {
            if !assignments.is_empty() {
                return Err(ParseError::Unsupported("variable assignment".into()));
            }
            if words.is_empty() {
                return Err(ParseError::Empty);
            }
            let mut argv = Vec::with_capacity(words.len());
            for word in words {
                argv.push(word_to_arg(word)?);
            }
            Ok(SimpleCommand {
                argv,
                redirects: parse_redirects(redirects)?,
            })
        }
        other => Err(ParseError::Unsupported(format!(
            "this construct in a pipeline ({})",
            node_kind_name(other)
        ))),
    }
}

fn parse_redirects(nodes: &[Node]) -> Result<Vec<Redirect>, ParseError> {
    let mut out = Vec::with_capacity(nodes.len());

    for node in nodes {
        let NodeKind::Redirect {
            op,
            target,
            fd,
            varfd,
        } = &node.kind
        else {
            return Err(ParseError::Unsupported(
                "non-redirect node in a redirect list".into(),
            ));
        };
        if varfd.is_some() {
            return Err(ParseError::Unsupported("{name}> redirects".into()));
        }

        let target = redirect_target(target)?;
        let fd = if *fd < 0 { default_fd(op) } else { *fd as u32 };

        match op.as_str() {
            "<" => {
                if fd != 0 {
                    return Err(ParseError::Unsupported(
                        "input redirect on non-zero fd".into(),
                    ));
                }
                out.push(Redirect {
                    fd,
                    op: RedirectOp::Read,
                    target,
                });
            }
            ">" | ">|" => {
                if fd != 1 && fd != 2 {
                    return Err(ParseError::Unsupported(format!("redirect on fd {fd}")));
                }
                out.push(Redirect {
                    fd,
                    op: RedirectOp::Write,
                    target,
                });
            }
            ">>" => {
                if fd != 1 && fd != 2 {
                    return Err(ParseError::Unsupported(format!("redirect on fd {fd}")));
                }
                out.push(Redirect {
                    fd,
                    op: RedirectOp::Append,
                    target,
                });
            }
            ">&" => {
                if target != "1" && target != "2" {
                    return Err(ParseError::Unsupported(
                        "dup redirect target must be 1 or 2".into(),
                    ));
                }
                out.push(Redirect {
                    fd,
                    op: RedirectOp::Dup,
                    target,
                });
            }
            "&>" | "&>>" => {
                let op = if op == "&>" {
                    RedirectOp::Write
                } else {
                    RedirectOp::Append
                };
                out.push(Redirect {
                    fd: 1,
                    op,
                    target: target.clone(),
                });
                out.push(Redirect { fd: 2, op, target });
            }
            _ => {
                return Err(ParseError::Unsupported(format!(
                    "redirection operator '{op}'"
                )))
            }
        }
    }

    Ok(out)
}

fn redirect_target(node: &Node) -> Result<String, ParseError> {
    match &node.kind {
        NodeKind::WordLiteral { value } => Ok(value.clone()),
        NodeKind::Word { .. } => word_to_arg(node),
        _ => Err(ParseError::Unsupported(
            "non-word redirection target".into(),
        )),
    }
}

fn default_fd(op: &str) -> u32 {
    match op {
        "<" | "<>" => 0,
        _ => 1,
    }
}

/// Turn one Word node into a single argv element.
///
/// Only fully literal words and fully quoted words are accepted. Mixed quoting
/// and expansions need the expansion engine, which does not exist yet; guessing
/// would produce wrong arguments, so they are rejected.
fn word_to_arg(word: &Node) -> Result<String, ParseError> {
    let NodeKind::Word { value, parts, .. } = &word.kind else {
        return Err(ParseError::Unsupported("non-word argument".into()));
    };

    for part in parts {
        if !matches!(part.kind, NodeKind::WordLiteral { .. }) {
            return Err(ParseError::Unsupported(
                "parameter/command/arithmetic expansion".into(),
            ));
        }
    }

    if let Some(inner) = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        if !inner.contains('\'') {
            return Ok(inner.to_string());
        }
    }
    if let Some(inner) = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return unescape_double_quoted(inner);
    }
    if value
        .chars()
        .any(|c| matches!(c, '"' | '\'' | '\\' | '$' | '`' | '*' | '?'))
    {
        return Err(ParseError::Unsupported(
            "mixed quoting, escape or glob".into(),
        ));
    }
    Ok(value.clone())
}

fn unescape_double_quoted(input: &str) -> Result<String, ParseError> {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('$') => out.push('$'),
                Some('`') => out.push('`'),
                Some('\n') => {}
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return Err(ParseError::Syntax("trailing backslash".into())),
            },
            '$' | '`' => {
                return Err(ParseError::Unsupported(
                    "expansion inside double quotes".into(),
                ))
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

fn node_kind_name(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::If { .. } => "if",
        NodeKind::While { .. } => "while",
        NodeKind::Until { .. } => "until",
        NodeKind::For { .. } => "for",
        NodeKind::ForArith { .. } => "C-style for",
        NodeKind::Case { .. } => "case",
        NodeKind::Function { .. } => "function definition",
        NodeKind::Subshell { .. } => "subshell",
        _ => "construct",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(line: &str) -> Vec<String> {
        parse_line(line)
            .expect("parses")
            .remove(0)
            .commands
            .remove(0)
            .argv
    }

    #[test]
    fn parses_simple_command() {
        assert_eq!(argv("cat a.txt"), vec!["cat", "a.txt"]);
    }

    #[test]
    fn strips_quotes() {
        assert_eq!(argv("echo \"hello world\""), vec!["echo", "hello world"]);
        assert_eq!(argv("grep 'a b' f"), vec!["grep", "a b", "f"]);
    }

    #[test]
    fn parses_pipeline() {
        let pipelines = parse_line("cat a | grep b | cat").expect("parses");
        assert_eq!(pipelines.len(), 1);
        let commands = &pipelines[0].commands;
        assert_eq!(commands.len(), 3);
        assert_eq!(commands[1].argv, vec!["grep", "b"]);
    }

    #[test]
    fn accepts_newline_separated_commands() {
        let pipelines = parse_line("echo a\necho b").expect("parses");
        assert_eq!(pipelines.len(), 2);
        assert_eq!(pipelines[1].commands[0].argv, vec!["echo", "b"]);
    }

    #[test]
    fn rejects_pipe_both() {
        assert!(matches!(
            parse_line("cat a |& cat"),
            Err(ParseError::Unsupported(_))
        ));
    }

    #[test]
    fn parses_redirections() {
        let command = parse_line("echo hi > out.txt").expect("parses");
        let redirect = &command[0].commands[0].redirects[0];
        assert_eq!(redirect.fd, 1);
        assert_eq!(redirect.op, RedirectOp::Write);
        assert_eq!(redirect.target, "out.txt");

        let command = parse_line("grep x f 2>&1").expect("parses");
        let redirect = &command[0].commands[0].redirects[0];
        assert_eq!(redirect.fd, 2);
        assert_eq!(redirect.op, RedirectOp::Dup);
        assert_eq!(redirect.target, "1");

        let command = parse_line("cat < in.txt").expect("parses");
        assert_eq!(command[0].commands[0].redirects[0].op, RedirectOp::Read);

        let command = parse_line("cat a &> both.txt").expect("parses");
        assert_eq!(command[0].commands[0].redirects.len(), 2);
    }

    #[test]
    fn rejects_lists() {
        assert!(matches!(
            parse_line("echo a; echo b"),
            Err(ParseError::Unsupported(_))
        ));
    }

    #[test]
    fn rejects_expansion() {
        assert!(matches!(
            parse_line("echo $HOME"),
            Err(ParseError::Unsupported(_))
        ));
    }
}
