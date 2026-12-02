//! Bash syntax front-end.
//!
//! Parsing is delegated to Rable (see docs/adr/0003-bash-parser-rable.md).
//! Words are kept raw (quotes and `$VAR` included); expansion happens at
//! execution time in [`crate::expand`], when variables and `$?` are known.

use std::fmt;

use rable::{ListOperator, Node, NodeKind, PipeSep};

/// One redirection attached to a simple command. `target` is raw; it is
/// expanded and resolved by the executor.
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
    /// Here-document; bool = expand `$VAR`/`$(...)` in the body.
    HereDoc(bool),
}

/// A command that can be dispatched to a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleCommand {
    /// Assignments preceding the command: `FOO=bar cmd`. Values are raw.
    pub assignments: Vec<(String, String)>,
    /// Raw argv; `argv[0]` is the program name.
    pub argv: Vec<String>,
    pub redirects: Vec<Redirect>,
}

/// A pipeline: one or more commands connected by `|`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    pub commands: Vec<SimpleCommand>,
}

/// How the next list item is gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListOp {
    Sequence,
    And,
    Or,
    Background,
}

/// A command: either a simple pipeline or a compound statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Simple(Pipeline),
    If {
        condition: Vec<ListItem>,
        then_body: Vec<ListItem>,
        else_body: Vec<ListItem>,
    },
    While {
        condition: Vec<ListItem>,
        body: Vec<ListItem>,
        until: bool,
    },
    For {
        var: String,
        words: Vec<String>,
        body: Vec<ListItem>,
    },
    Case {
        word: String,
        arms: Vec<CaseArm>,
    },
    Function {
        name: String,
        body: Vec<ListItem>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseArm {
    pub patterns: Vec<String>,
    pub body: Vec<ListItem>,
}

/// One command plus the operator that connects it to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub command: Command,
    pub op: ListOp,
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
/// Supports newline/`;`/`&&`/`||` lists; `&`, `|&` and compound commands
/// are rejected for now.
pub fn parse_line(line: &str) -> Result<Vec<ListItem>, ParseError> {
    let line = rewrite_arithmetic_commands(&rewrite_all_redirects(&rewrite_conditionals(
        &rewrite_pipe_and(line),
    )));
    let nodes = rable::parse(&line, false)
        .map_err(|err| ParseError::Syntax(format!("line {}: {}", err.line(), err.message())))?;

    let mut items = Vec::new();
    for node in &nodes {
        collect_items(node, &mut items)?;
    }
    Ok(items)
}

fn collect_items(node: &Node, out: &mut Vec<ListItem>) -> Result<(), ParseError> {
    match &node.kind {
        NodeKind::List { items } => {
            for item in items {
                collect_item(&item.command, item.operator, out)?;
            }
            Ok(())
        }
        _ => {
            out.push(ListItem {
                command: command_node(node)?,
                op: ListOp::Sequence,
            });
            Ok(())
        }
    }
}

fn collect_item(
    node: &Node,
    operator: Option<ListOperator>,
    out: &mut Vec<ListItem>,
) -> Result<(), ParseError> {
    if let NodeKind::List { items } = &node.kind {
        // Rable nests the tail of a long list; flatten it.
        for item in items {
            collect_item(&item.command, item.operator, out)?;
        }
        return Ok(());
    }

    let op = match operator {
        Some(ListOperator::And) => ListOp::And,
        Some(ListOperator::Or) => ListOp::Or,
        Some(ListOperator::Semi) | None => ListOp::Sequence,
        Some(ListOperator::Background) => ListOp::Background,
    };
    out.push(ListItem {
        command: command_node(node)?,
        op,
    });
    Ok(())
}

fn parse_body(node: &Node) -> Result<Vec<ListItem>, ParseError> {
    match &node.kind {
        NodeKind::BraceGroup { body, redirects } => {
            reject_compound_redirects(redirects)?;
            parse_body(body)
        }
        NodeKind::List { items } => {
            let mut out = Vec::new();
            for item in items {
                collect_item(&item.command, item.operator, &mut out)?;
            }
            Ok(out)
        }
        _ => Ok(vec![ListItem {
            command: command_node(node)?,
            op: ListOp::Sequence,
        }]),
    }
}

fn command_node(node: &Node) -> Result<Command, ParseError> {
    match &node.kind {
        NodeKind::Command { .. } | NodeKind::Pipeline { .. } => {
            Ok(Command::Simple(pipeline(node)?))
        }
        NodeKind::If {
            condition,
            then_body,
            else_body,
            redirects,
        } => {
            reject_compound_redirects(redirects)?;
            Ok(Command::If {
                condition: parse_body(condition)?,
                then_body: parse_body(then_body)?,
                else_body: match else_body {
                    Some(body) => parse_body(body)?,
                    None => Vec::new(),
                },
            })
        }
        NodeKind::While {
            condition,
            body,
            redirects,
        } => {
            reject_compound_redirects(redirects)?;
            Ok(Command::While {
                condition: parse_body(condition)?,
                body: parse_body(body)?,
                until: false,
            })
        }
        NodeKind::Until {
            condition,
            body,
            redirects,
        } => {
            reject_compound_redirects(redirects)?;
            Ok(Command::While {
                condition: parse_body(condition)?,
                body: parse_body(body)?,
                until: true,
            })
        }
        NodeKind::Function { name, body } => Ok(Command::Function {
            name: name.clone(),
            body: parse_body(body)?,
        }),
        NodeKind::Case {
            word,
            patterns,
            redirects,
        } => {
            reject_compound_redirects(redirects)?;
            let mut arms = Vec::with_capacity(patterns.len());
            for arm in patterns {
                if !arm.terminator.is_empty() && arm.terminator != ";;" {
                    return Err(ParseError::Unsupported(format!(
                        "case terminator '{}'",
                        arm.terminator
                    )));
                }
                let mut parsed = Vec::with_capacity(arm.patterns.len());
                for pattern in &arm.patterns {
                    parsed.push(word_raw(pattern)?);
                }
                arms.push(CaseArm {
                    patterns: parsed,
                    body: match &arm.body {
                        Some(body) => parse_body(body)?,
                        None => Vec::new(),
                    },
                });
            }
            Ok(Command::Case {
                word: word_raw(word)?,
                arms,
            })
        }
        NodeKind::For {
            var,
            words,
            body,
            redirects,
        } => {
            reject_compound_redirects(redirects)?;
            let mut parsed = Vec::new();
            if let Some(words) = words {
                for word in words {
                    parsed.push(word_raw(word)?);
                }
            }
            Ok(Command::For {
                var: var.clone(),
                words: parsed,
                body: parse_body(body)?,
            })
        }
        other => Err(ParseError::Unsupported(format!(
            "this construct ({})",
            node_kind_name(other)
        ))),
    }
}

fn reject_compound_redirects(redirects: &[Node]) -> Result<(), ParseError> {
    if redirects.is_empty() {
        Ok(())
    } else {
        Err(ParseError::Unsupported(
            "redirection on a compound command".into(),
        ))
    }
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
            let assignments = parse_assignments(assignments)?;
            if words.is_empty() && assignments.is_empty() {
                return Err(ParseError::Empty);
            }
            let mut argv = Vec::with_capacity(words.len());
            for word in words {
                argv.push(word_raw(word)?);
            }
            Ok(SimpleCommand {
                assignments,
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

fn parse_assignments(nodes: &[Node]) -> Result<Vec<(String, String)>, ParseError> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let NodeKind::Word { value, parts, .. } = &node.kind else {
            return Err(ParseError::Unsupported("non-word assignment".into()));
        };
        validate_parts(parts)?;
        let (name, value) = value
            .split_once('=')
            .ok_or_else(|| ParseError::Syntax("assignment without '='".into()))?;
        if !is_assignment_target(name) {
            return Err(ParseError::Syntax(format!("invalid variable name: {name}")));
        }
        out.push((name.to_string(), value.to_string()));
    }
    Ok(out)
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first == '_' || first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn is_assignment_target(name: &str) -> bool {
    if let Some(base) = name.strip_suffix('+') {
        return is_identifier(base);
    }
    if is_identifier(name) {
        return true;
    }
    let Some((base, index)) = name.split_once('[') else {
        return false;
    };
    let Some(index) = index.strip_suffix(']') else {
        return false;
    };
    is_identifier(base)
        && (index == "@"
            || index == "*"
            || (!index.is_empty() && index.chars().all(|ch| ch.is_ascii_digit())))
}

/// Keep a word's raw source text; expansion is deferred.
fn word_raw(word: &Node) -> Result<String, ParseError> {
    let NodeKind::Word { value, parts, .. } = &word.kind else {
        return Err(ParseError::Unsupported("non-word argument".into()));
    };
    validate_parts(parts)?;
    Ok(value.clone())
}

fn validate_parts(parts: &[Node]) -> Result<(), ParseError> {
    for part in parts {
        match part.kind {
            NodeKind::WordLiteral { .. }
            | NodeKind::ParamExpansion { .. }
            | NodeKind::ParamLength { .. }
            | NodeKind::CommandSubstitution { .. } => {}
            NodeKind::ArithmeticExpansion { .. } => {}
            NodeKind::ProcessSubstitution { .. } => {
                return Err(ParseError::Unsupported("process substitution".into()))
            }
            NodeKind::BraceExpansion { .. } => {
                return Err(ParseError::Unsupported("brace expansion".into()))
            }
            NodeKind::AnsiCQuote { .. } => {
                return Err(ParseError::Unsupported("$'...' quoting".into()))
            }
            _ => return Err(ParseError::Unsupported("this expansion".into())),
        }
    }
    Ok(())
}

fn parse_redirects(nodes: &[Node]) -> Result<Vec<Redirect>, ParseError> {
    let mut out = Vec::with_capacity(nodes.len());

    for node in nodes {
        if let NodeKind::HereDoc {
            delimiter,
            content,
            strip_tabs,
            quoted,
            fd,
            complete,
        } = &node.kind
        {
            if !complete {
                return Err(ParseError::Syntax("unterminated here-document".into()));
            }
            if *fd > 0 {
                return Err(ParseError::Unsupported(
                    "here-document on non-zero fd".into(),
                ));
            }
            let mut body = content.clone();
            // Rable leaves the terminator in `content` when the source does
            // not end with a newline.
            if let Some((before, last)) = body.rsplit_once('\n') {
                if last == delimiter {
                    body = format!("{before}\n");
                }
            }
            let body = if *strip_tabs {
                body.split_inclusive('\n')
                    .map(|line| line.trim_start_matches('\t'))
                    .collect()
            } else {
                body
            };
            out.push(Redirect {
                fd: 0,
                op: RedirectOp::HereDoc(!quoted),
                target: body,
            });
            continue;
        }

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
        NodeKind::Word { .. } => word_raw(node),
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

    fn pipeline(line: &str) -> Pipeline {
        match parse_line(line).expect("parses").remove(0).command {
            Command::Simple(pipeline) => pipeline,
            other => panic!("expected a simple command, got {other:?}"),
        }
    }

    fn argv(line: &str) -> Vec<String> {
        pipeline(line).commands.remove(0).argv
    }

    fn redirects(line: &str) -> Vec<Redirect> {
        pipeline(line).commands.remove(0).redirects
    }

    #[test]
    fn parses_simple_command() {
        assert_eq!(argv("cat a.txt"), vec!["cat", "a.txt"]);
    }

    #[test]
    fn keeps_quotes_raw_until_expansion() {
        assert_eq!(
            argv("echo \"hello world\""),
            vec!["echo", "\"hello world\""]
        );
        assert_eq!(argv("grep 'a b' f"), vec!["grep", "'a b'", "f"]);
    }

    #[test]
    fn keeps_parameter_expansion_raw() {
        assert_eq!(argv("echo $HOME"), vec!["echo", "$HOME"]);
    }

    #[test]
    fn parses_assignments() {
        let command = pipeline("FOO=bar echo x").commands.remove(0);
        assert_eq!(
            command.assignments,
            vec![("FOO".to_string(), "bar".to_string())]
        );
        assert_eq!(command.argv, vec!["echo", "x"]);

        let command = pipeline("FOO=bar").commands.remove(0);
        assert!(command.argv.is_empty());
        assert_eq!(command.assignments.len(), 1);
    }

    #[test]
    fn parses_pipeline() {
        let commands = pipeline("cat a | grep b | cat").commands;
        assert_eq!(commands.len(), 3);
        assert_eq!(commands[1].argv, vec!["grep", "b"]);
    }

    #[test]
    fn parses_redirections() {
        let redirect = redirects("echo hi > out.txt")[0].clone();
        assert_eq!(redirect.fd, 1);
        assert_eq!(redirect.op, RedirectOp::Write);
        assert_eq!(redirect.target, "out.txt");

        let redirect = redirects("grep x f 2>&1")[0].clone();
        assert_eq!(redirect.fd, 2);
        assert_eq!(redirect.op, RedirectOp::Dup);
        assert_eq!(redirect.target, "1");

        assert_eq!(redirects("cat < in.txt")[0].op, RedirectOp::Read);
        assert_eq!(redirects("cat a &> both.txt").len(), 2);
    }

    #[test]
    fn pipe_both_lowers_to_dup_pipeline() {
        let lowered = rewrite_pipe_and("cat a |& cat");
        assert_eq!(lowered, "cat a  2>&1 |  cat");
        let items = parse_line("cat a |& cat").expect("parse");
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn parses_lists() {
        let items = parse_line("echo a; echo b").expect("parses");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].op, ListOp::Sequence);

        let items = parse_line("echo a && echo b").expect("parses");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].op, ListOp::And);

        let items = parse_line("echo a || echo b").expect("parses");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].op, ListOp::Or);
    }

    #[test]
    fn accepts_background() {
        let items = parse_line("echo a & echo b").expect("parses");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].op, ListOp::Background);
    }

    #[test]
    fn accepts_command_substitution() {
        let items = parse_line("echo $(date)").expect("parses");
        match &items[0].command {
            Command::Simple(pipeline) => {
                assert_eq!(pipeline.commands[0].argv, vec!["echo", "$(date)"])
            }
            other => panic!("expected a simple command, got {other:?}"),
        }
    }

    #[test]
    fn accepts_newline_separated_commands() {
        let pipelines = parse_line("echo a\necho b").expect("parses");
        assert_eq!(pipelines.len(), 2);
        match &pipelines[1].command {
            Command::Simple(pipeline) => {
                assert_eq!(pipeline.commands[0].argv, vec!["echo", "b"])
            }
            other => panic!("expected a simple command, got {other:?}"),
        }
    }
}
/// Lower basic `[[ ... ]]` expressions to `test ...` before handing the line
/// to rable. This keeps the conditional AST out of the executor; compound
/// `&&`/`||` inside `[[ ]]` are not lowered yet.
fn rewrite_all_redirects(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            out.push(ch);
            if ch == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '&' && chars.get(i + 1) == Some(&'>') {
            let append = chars.get(i + 2) == Some(&'>');
            i += if append { 3 } else { 2 };
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push_str(if append { " >> " } else { " > " });
            let start = i;
            let mut target_quote: Option<char> = None;
            while i < chars.len() {
                let c = chars[i];
                if let Some(q) = target_quote {
                    if c == q {
                        target_quote = None;
                    }
                    i += 1;
                    continue;
                }
                if c == '\'' || c == '"' {
                    target_quote = Some(c);
                    i += 1;
                    continue;
                }
                if c.is_whitespace() || matches!(c, ';' | '|' | '&') {
                    break;
                }
                i += 1;
            }
            out.extend(chars[start..i].iter());
            out.push_str(" 2>&1");
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn rewrite_pipe_and(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            out.push(ch);
            if ch == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '|' && chars.get(i + 1) == Some(&'&') {
            out.push_str(" 2>&1 | ");
            i += 2;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn rewrite_arithmetic_commands(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            out.push(ch);
            if ch == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '$' && chars.get(i + 1) == Some(&'(') && chars.get(i + 2) == Some(&'(') {
            let start = i;
            i += 3;
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '(' {
                    depth += 1;
                } else if chars[i] == ')' {
                    depth -= 1;
                }
                i += 1;
            }
            i += 1;
            out.extend(chars[start..i.min(chars.len())].iter());
            continue;
        }
        if ch == '(' && chars.get(i + 1) == Some(&'(') {
            i += 2;
            let start = i;
            let mut depth = 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '(' {
                    depth += 1;
                } else if chars[i] == ')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            let inner: String = chars[start..i].iter().collect();
            i += 2;
            out.push_str("test $(( ");
            out.push_str(&inner);
            out.push_str(" )) -ne 0");
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn rewrite_conditionals(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            out.push(ch);
            if ch == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if ch == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '[' && chars.get(i + 1) == Some(&'[') {
            out.push_str("test ");
            i += 2;
            let mut inner = String::new();
            let mut inner_quote: Option<char> = None;
            while i < chars.len() {
                let c = chars[i];
                if let Some(q) = inner_quote {
                    inner.push(c);
                    if c == '\\' && q == '"' && i + 1 < chars.len() {
                        i += 1;
                        inner.push(chars[i]);
                    } else if c == q {
                        inner_quote = None;
                    }
                    i += 1;
                    continue;
                }
                if c == '\'' || c == '"' {
                    inner_quote = Some(c);
                    inner.push(c);
                    i += 1;
                    continue;
                }
                if c == ']' && chars.get(i + 1) == Some(&']') {
                    i += 2;
                    break;
                }
                inner.push(c);
                i += 1;
            }
            let trimmed = inner.trim();
            if let Some(name) = trimmed.strip_prefix("-v ") {
                out.push_str(&format!("-n \"${{{}+x}}\"", name.trim()));
            } else {
                out.push_str(&inner.replace("&&", "-a").replace("||", "-o"));
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}
