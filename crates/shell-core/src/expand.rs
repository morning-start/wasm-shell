//! Word expansion: quotes, `$VAR`, `${VAR}`, `${#VAR}` and `$?`.
//!
//! No field splitting: an expanded value stays one argv element even when it
//! contains spaces. This is a documented divergence from bash.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Default)]
pub struct Vars {
    map: BTreeMap<String, String>,
    nounset: bool,
}

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_pairs<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let mut vars = Self::default();
        for (name, value) in pairs {
            vars.map.insert(name.into(), value.into());
        }
        vars
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.map.get(name).map(String::as_str)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.map.insert(name.into(), value.into());
    }

    pub fn remove(&mut self, name: &str) -> Option<String> {
        self.map.remove(name)
    }

    pub fn set_nounset(&mut self, nounset: bool) {
        self.nounset = nounset;
    }

    pub fn nounset(&self) -> bool {
        self.nounset
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandError(pub String);

impl fmt::Display for ExpandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ExpandError {}

/// True when the raw word contains an unquoted/unescaped glob character.
pub fn has_unquoted_glob(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            '*' | '?' | '[' => return true,
            _ => i += 1,
        }
    }
    false
}

/// True when the raw word contains a quote (so this subset skips field
/// splitting for the whole word).
pub fn word_has_quote(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '\'' | '"' => return true,
            _ => i += 1,
        }
    }
    false
}

/// True when a single expanded field still contains glob metacharacters.
pub fn field_has_glob(field: &str) -> bool {
    field.chars().any(|c| c == '*' || c == '?' || c == '[')
}

/// Expand one raw word into argv/for-list fields.
///
/// Subset rule: if the raw word contains any quote, it is kept as one field;
/// otherwise the expanded text is split on ASCII whitespace. This covers the
/// common "`$VAR` unquoted vs quoted" cases but does not implement full
/// per-segment IFS splitting.
pub fn expand_fields(
    raw: &str,
    vars: &Vars,
    last_status: u32,
    subst: &mut dyn FnMut(&str) -> Result<String, ExpandError>,
) -> Result<Vec<String>, ExpandError> {
    if word_has_quote(raw) {
        return Ok(vec![expand_word_with(raw, vars, last_status, subst)?]);
    }
    let expanded = expand_word_with(raw, vars, last_status, subst)?;
    Ok(expanded
        .split_ascii_whitespace()
        .map(str::to_string)
        .collect())
}

fn lookup<'a>(vars: &'a Vars, name: &str) -> Result<&'a str, ExpandError> {
    match vars.get(name) {
        Some(value) => Ok(value),
        None if vars.nounset() => Err(ExpandError(format!("{name}: unbound variable"))),
        None => Ok(""),
    }
}

fn positional_count(vars: &Vars) -> usize {
    (1..=9)
        .filter(|index| vars.get(&index.to_string()).is_some())
        .count()
}

fn positional_join(vars: &Vars) -> String {
    let mut values = Vec::new();
    for index in 1..=9 {
        if let Some(value) = vars.get(&index.to_string()) {
            values.push(value.to_string());
        }
    }
    values.join(" ")
}

/// Expand one raw word. Command substitution is rejected because no
/// executor is available.
pub fn expand_word(raw: &str, vars: &Vars, last_status: u32) -> Result<String, ExpandError> {
    let mut unavailable = |_command: &str| {
        Err(ExpandError(
            "command substitution is not available here".into(),
        ))
    };
    expand_word_with(raw, vars, last_status, &mut unavailable)
}

/// Expand one raw word, resolving `$(...)` through `subst`.
pub fn expand_word_with(
    raw: &str,
    vars: &Vars,
    last_status: u32,
    subst: &mut dyn FnMut(&str) -> Result<String, ExpandError>,
) -> Result<String, ExpandError> {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::new();
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            '`' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != '`' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(ExpandError("unterminated backtick substitution".into()));
                }
                let inner: String = chars[start..i].iter().collect();
                let value = subst(&inner)?;
                out.push_str(&value);
                i += 1;
            }
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    out.push(chars[i]);
                    i += 1;
                }
                if i >= chars.len() {
                    return Err(ExpandError("unterminated single quote".into()));
                }
                i += 1;
            }
            '"' => {
                i += 1;
                loop {
                    if i >= chars.len() {
                        return Err(ExpandError("unterminated double quote".into()));
                    }
                    match chars[i] {
                        '"' => {
                            i += 1;
                            break;
                        }
                        '\\' => {
                            i += 1;
                            if i >= chars.len() {
                                return Err(ExpandError("trailing backslash".into()));
                            }
                            match chars[i] {
                                '"' | '\\' | '$' | '`' => {
                                    out.push(chars[i]);
                                    i += 1;
                                }
                                '\n' => i += 1,
                                other => {
                                    out.push('\\');
                                    out.push(other);
                                    i += 1;
                                }
                            }
                        }
                        '$' => {
                            i += 1;
                            i = expand_dollar(&chars, i, vars, last_status, subst, &mut out)?;
                        }
                        other => {
                            out.push(other);
                            i += 1;
                        }
                    }
                }
            }
            '\\' => {
                i += 1;
                if i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                } else {
                    out.push('\\');
                }
            }
            '$' => {
                i += 1;
                i = expand_dollar(&chars, i, vars, last_status, subst, &mut out)?;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }

    Ok(out)
}

fn expand_dollar(
    chars: &[char],
    mut i: usize,
    vars: &Vars,
    last_status: u32,
    subst: &mut dyn FnMut(&str) -> Result<String, ExpandError>,
    out: &mut String,
) -> Result<usize, ExpandError> {
    if i >= chars.len() {
        out.push('$');
        return Ok(i);
    }

    match chars[i] {
        '#' => {
            out.push_str(&positional_count(vars).to_string());
            Ok(i + 1)
        }
        '@' | '*' => {
            out.push_str(&positional_join(vars));
            Ok(i + 1)
        }
        '(' if chars.get(i + 1) == Some(&'(') => {
            let start = i + 2;
            let mut j = start;
            let mut depth = 1usize;
            while j < chars.len() {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => {
                        if depth == 1 {
                            if chars.get(j + 1) == Some(&')') {
                                let expr: String = chars[start..j].iter().collect();
                                out.push_str(&eval_arithmetic(&expr, vars)?.to_string());
                                return Ok(j + 2);
                            }
                        } else {
                            depth -= 1;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            Err(ExpandError("unterminated $((...))".into()))
        }
        '(' => {
            let start = i + 1;
            let mut j = start;
            let mut depth = 1usize;
            let mut quote: Option<char> = None;
            while j < chars.len() && depth > 0 {
                let c = chars[j];
                match quote {
                    Some(q) => {
                        if c == q {
                            quote = None;
                        } else if c == '\\' && q == '"' {
                            j += 1;
                        }
                    }
                    None => match c {
                        '\'' | '"' => quote = Some(c),
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    },
                }
                j += 1;
            }
            if depth != 0 {
                return Err(ExpandError("unterminated $(...)".into()));
            }
            let inner: String = chars[start..j - 1].iter().collect();
            let value = subst(&inner)?;
            out.push_str(&value);
            Ok(j)
        }
        '?' => {
            out.push_str(&last_status.to_string());
            Ok(i + 1)
        }
        '{' => {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != '}' {
                i += 1;
            }
            if i >= chars.len() {
                return Err(ExpandError("unterminated ${...}".into()));
            }
            let content: String = chars[start..i].iter().collect();
            i += 1;

            if let Some(name) = content.strip_prefix('#') {
                if let Some(base) = name
                    .strip_suffix("[@]")
                    .or_else(|| name.strip_suffix("[*]"))
                {
                    let value = lookup(vars, &format!("{base}[#]"))?;
                    out.push_str(value);
                } else {
                    let value = lookup(vars, name)?;
                    out.push_str(&value.chars().count().to_string());
                }
                return Ok(i);
            }

            if let Some(marker) = content.find("]:") {
                let name = &content[..=marker];
                let range = &content[marker + 2..];
                if name.ends_with("[@]") || name.ends_with("[*]") {
                    let joined = lookup(vars, name)?;
                    let items: Vec<&str> = joined.split_whitespace().collect();
                    let (offset, length) = match range.split_once(':') {
                        Some((offset, length)) => (
                            offset.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid array offset: {offset}"))
                            })?,
                            Some(length.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid array length: {length}"))
                            })?),
                        ),
                        None => (
                            range.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid array offset: {range}"))
                            })?,
                            None,
                        ),
                    };
                    let end = length
                        .map(|length| offset.saturating_add(length))
                        .unwrap_or(items.len());
                    let slice = items
                        .get(offset.min(items.len())..end.min(items.len()))
                        .unwrap_or(&[]);
                    out.push_str(&slice.join(" "));
                    return Ok(i);
                }
            }

            for (operator, all) in [("//", true), ("/", false)] {
                if let Some(index) = content.find(operator) {
                    let name = &content[..index];
                    let rest = &content[index + operator.len()..];
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                    {
                        if let Some((pattern, replacement)) = rest.split_once('/') {
                            if !pattern.is_empty() {
                                let value = lookup(vars, name)?;
                                let replaced = replace_pattern(value, pattern, replacement, all);
                                out.push_str(&replaced);
                                return Ok(i);
                            }
                        }
                    }
                }
            }

            for (operator, prefix, longest) in [
                ("##", true, true),
                ("#", true, false),
                ("%%", false, true),
                ("%", false, false),
            ] {
                if let Some(index) = content.find(operator) {
                    let name = &content[..index];
                    let pattern = &content[index + operator.len()..];
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                    {
                        let value = lookup(vars, name)?;
                        let boundaries = value
                            .char_indices()
                            .map(|(index, _)| index)
                            .chain(std::iter::once(value.len()));
                        let mut cuts: Vec<usize> = boundaries
                            .filter(|&index| {
                                if prefix {
                                    glob_match(pattern, &value[..index])
                                } else {
                                    glob_match(pattern, &value[index..])
                                }
                            })
                            .collect();
                        cuts.sort_unstable();
                        let cut = if longest {
                            if prefix {
                                cuts.last()
                            } else {
                                cuts.first()
                            }
                        } else if prefix {
                            cuts.first()
                        } else {
                            cuts.last()
                        };
                        if let Some(cut) = cut {
                            let trimmed = if prefix {
                                &value[*cut..]
                            } else {
                                &value[..*cut]
                            };
                            out.push_str(trimmed);
                            return Ok(i);
                        }
                    }
                }
            }

            for (operator, colon) in [
                (":-", true),
                (":+", true),
                (":?", true),
                ("-", false),
                ("+", false),
                ("?", false),
            ] {
                if let Some(index) = content.find(operator) {
                    let name = &content[..index];
                    let word = &content[index + operator.len()..];
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                    {
                        let value = vars.get(name);
                        let present = value.is_some();
                        let non_empty = value.map(|value| !value.is_empty()).unwrap_or(false);
                        let use_value = if colon { non_empty } else { present };
                        match operator {
                            ":-" | "-" => {
                                out.push_str(if use_value { value.unwrap_or("") } else { word });
                            }
                            ":+" | "+" => {
                                out.push_str(if use_value { word } else { "" });
                            }
                            ":?" | "?" => {
                                if !use_value {
                                    return Err(ExpandError(if word.is_empty() {
                                        format!("{name}: parameter is unset or null")
                                    } else {
                                        word.to_string()
                                    }));
                                }
                                out.push_str(value.unwrap_or(""));
                            }
                            _ => {}
                        }
                        return Ok(i);
                    }
                }
            }

            for (suffix, upper, all) in [
                ("^^", true, true),
                (",,", false, true),
                ("^", true, false),
                (",", false, false),
            ] {
                if let Some(name) = content.strip_suffix(suffix) {
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                    {
                        let value = lookup(vars, name)?;
                        let converted = if all {
                            if upper {
                                value.to_uppercase()
                            } else {
                                value.to_lowercase()
                            }
                        } else {
                            let mut chars = value.chars();
                            match chars.next() {
                                Some(first) => {
                                    let first = if upper {
                                        first.to_uppercase().collect::<String>()
                                    } else {
                                        first.to_lowercase().collect::<String>()
                                    };
                                    format!("{first}{}", chars.as_str())
                                }
                                None => String::new(),
                            }
                        };
                        out.push_str(&converted);
                        return Ok(i);
                    }
                }
            }

            if let Some((base, index)) = content.split_once('[') {
                if let Some(index) = index.strip_suffix(']') {
                    if let Some(back) = index.strip_prefix('-') {
                        if let Ok(back) = back.parse::<usize>() {
                            let count = lookup(vars, &format!("{base}[#]"))?
                                .parse::<usize>()
                                .unwrap_or(0);
                            let position = count.saturating_sub(back);
                            out.push_str(lookup(vars, &format!("{base}[{position}]"))?);
                            return Ok(i);
                        }
                    }
                }
            }

            if let Some((name, range)) = content.split_once(':') {
                let valid_name = !name.is_empty()
                    && name
                        .chars()
                        .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                    && name
                        .chars()
                        .next()
                        .map(|ch| ch == '_' || ch.is_ascii_alphabetic())
                        .unwrap_or(false);
                if valid_name {
                    let value = lookup(vars, name)?;
                    let (offset, length) = match range.split_once(':') {
                        Some((offset, length)) => (
                            offset.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid substring offset: {offset}"))
                            })?,
                            Some(length.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid substring length: {length}"))
                            })?),
                        ),
                        None => (
                            range.parse::<usize>().map_err(|_| {
                                ExpandError(format!("invalid substring offset: {range}"))
                            })?,
                            None,
                        ),
                    };
                    let chars: Vec<char> = value.chars().collect();
                    let end = length
                        .map(|length| offset.saturating_add(length))
                        .unwrap_or(chars.len());
                    let slice = chars
                        .get(offset.min(chars.len())..end.min(chars.len()))
                        .unwrap_or(&[]);
                    out.push_str(&slice.iter().collect::<String>());
                    return Ok(i);
                }
            }

            if content.is_empty() {
                return Err(ExpandError("empty parameter name".into()));
            }
            if content.chars().any(|c| {
                !(c == '_' || c.is_ascii_alphanumeric() || matches!(c, '[' | ']' | '@' | '*'))
            }) {
                return Err(ExpandError(format!(
                    "unsupported parameter expansion: ${content}"
                )));
            }
            out.push_str(lookup(vars, &content)?);
            Ok(i)
        }
        c if c == '_' || c.is_ascii_alphabetic() => {
            let start = i;
            while i < chars.len() && (chars[i] == '_' || chars[i].is_ascii_alphanumeric()) {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            out.push_str(lookup(vars, &name)?);
            Ok(i)
        }
        c if c.is_ascii_digit() => {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            out.push_str(lookup(vars, &name)?);
            Ok(i)
        }
        _ => {
            out.push('$');
            Ok(i)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        Vars::from_pairs([("HOME", "/home/u"), ("A", "value")])
    }

    #[test]
    fn strips_quotes() {
        assert_eq!(
            expand_word("\"hello world\"", &vars(), 0).unwrap(),
            "hello world"
        );
        assert_eq!(expand_word("'a b'", &vars(), 0).unwrap(), "a b");
    }

    #[test]
    fn single_quotes_do_not_expand() {
        assert_eq!(expand_word("'$HOME'", &vars(), 0).unwrap(), "$HOME");
    }

    #[test]
    fn expands_variables() {
        assert_eq!(expand_word("$HOME/x", &vars(), 0).unwrap(), "/home/u/x");
        assert_eq!(
            expand_word("\"${HOME}/x\"", &vars(), 0).unwrap(),
            "/home/u/x"
        );
        assert_eq!(expand_word("a$A\"b\"", &vars(), 0).unwrap(), "avalueb");
    }

    #[test]
    fn unset_variables_are_empty() {
        assert_eq!(expand_word("x$NOPE y", &vars(), 0).unwrap(), "x y");
    }

    #[test]
    fn expands_last_status_and_length() {
        assert_eq!(expand_word("$?", &vars(), 2).unwrap(), "2");
        assert_eq!(expand_word("${#HOME}", &vars(), 0).unwrap(), "7");
    }

    #[test]
    fn backslash_escapes_dollar() {
        assert_eq!(expand_word("\\$HOME", &vars(), 0).unwrap(), "$HOME");
    }

    #[test]
    fn expands_parameter_operators() {
        assert_eq!(expand_word("${NOPE:-x}", &vars(), 0).unwrap(), "x");
        assert_eq!(expand_word("${HOME:-x}", &vars(), 0).unwrap(), "/home/u");
        assert_eq!(expand_word("${HOME:+x}", &vars(), 0).unwrap(), "x");
        assert!(expand_word("${NOPE:?missing}", &vars(), 0).is_err());
    }
}
fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    fn go(pattern: &[char], text: &[char]) -> bool {
        match pattern.first() {
            None => text.is_empty(),
            Some('*') => go(&pattern[1..], text) || (!text.is_empty() && go(pattern, &text[1..])),
            Some('?') => !text.is_empty() && go(&pattern[1..], &text[1..]),
            Some('[') => {
                let Some(close) = pattern[1..].iter().position(|ch| *ch == ']') else {
                    return text.first() == Some(&'[') && go(&pattern[1..], &text[1..]);
                };
                let class = &pattern[1..=close];
                let rest = &pattern[close + 2..];
                let Some(ch) = text.first().copied() else {
                    return false;
                };
                if !class_match(class, ch) {
                    return false;
                }
                go(rest, &text[1..])
            }
            Some(ch) => text.first() == Some(ch) && go(&pattern[1..], &text[1..]),
        }
    }
    go(&pattern, &text)
}

fn replace_pattern(value: &str, pattern: &str, replacement: &str, all: bool) -> String {
    if !pattern.contains(['*', '?', '[']) {
        return if all {
            value.replace(pattern, replacement)
        } else {
            value.replacen(pattern, replacement, 1)
        };
    }
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let mut matched = None;
        for end in (index + 1..=chars.len()).rev() {
            let slice: String = chars[index..end].iter().collect();
            if glob_match(pattern, &slice) {
                matched = Some(end);
                break;
            }
        }
        match matched {
            Some(end) => {
                out.push_str(replacement);
                index = end;
                if !all {
                    out.extend(chars[index..].iter());
                    break;
                }
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

fn class_match(class: &[char], ch: char) -> bool {
    let (negated, class) = match class.first() {
        Some('!') | Some('^') => (true, &class[1..]),
        _ => (false, class),
    };
    let mut matched = false;
    let mut index = 0;
    while index < class.len() {
        if index + 2 < class.len() && class[index + 1] == '-' {
            if class[index] <= ch && ch <= class[index + 2] {
                matched = true;
            }
            index += 3;
        } else {
            if class[index] == ch {
                matched = true;
            }
            index += 1;
        }
    }
    matched != negated
}

fn eval_arithmetic(expr: &str, vars: &Vars) -> Result<i64, ExpandError> {
    let chars: Vec<char> = expr.chars().collect();
    let mut parser = ArithParser {
        chars: &chars,
        pos: 0,
        vars,
        skip: false,
    };
    let value = parser.expression()?;
    parser.skip_space();
    if parser.pos != parser.chars.len() {
        return Err(ExpandError(format!(
            "arithmetic: unexpected '{}'",
            parser.chars[parser.pos]
        )));
    }
    Ok(value)
}

struct ArithParser<'a> {
    chars: &'a [char],
    pos: usize,
    vars: &'a Vars,
    /// Parse without raising evaluation errors (short-circuited RHS).
    skip: bool,
}

impl ArithParser<'_> {
    fn skip_space(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip_space();
        self.chars.get(self.pos).copied()
    }

    fn expression(&mut self) -> Result<i64, ExpandError> {
        self.logical_or()
    }

    fn logical_or(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.logical_and()?;
        while self.peek() == Some('|') && self.chars.get(self.pos + 1) == Some(&'|') {
            self.pos += 2;
            if value != 0 && !self.skip {
                let previous = self.skip;
                self.skip = true;
                let _ = self.logical_and();
                self.skip = previous;
                value = 1;
            } else {
                let right = self.logical_and()?;
                value = i64::from(value != 0 || right != 0);
            }
        }
        Ok(value)
    }

    fn logical_and(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.equality()?;
        while self.peek() == Some('&') && self.chars.get(self.pos + 1) == Some(&'&') {
            self.pos += 2;
            if value == 0 && !self.skip {
                let previous = self.skip;
                self.skip = true;
                let _ = self.equality();
                self.skip = previous;
                value = 0;
            } else {
                let right = self.equality()?;
                value = i64::from(value != 0 && right != 0);
            }
        }
        Ok(value)
    }

    fn equality(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.relational()?;
        loop {
            if self.peek() == Some('=') && self.chars.get(self.pos + 1) == Some(&'=') {
                self.pos += 2;
                value = i64::from(value == self.relational()?);
            } else if self.peek() == Some('!') && self.chars.get(self.pos + 1) == Some(&'=') {
                self.pos += 2;
                value = i64::from(value != self.relational()?);
            } else {
                return Ok(value);
            }
        }
    }

    fn relational(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.bit_or()?;
        loop {
            if self.peek() == Some('<') && self.chars.get(self.pos + 1) == Some(&'=') {
                self.pos += 2;
                value = i64::from(value <= self.bit_or()?);
            } else if self.peek() == Some('>') && self.chars.get(self.pos + 1) == Some(&'=') {
                self.pos += 2;
                value = i64::from(value >= self.bit_or()?);
            } else if self.peek() == Some('<') && self.chars.get(self.pos + 1) != Some(&'<') {
                self.pos += 1;
                value = i64::from(value < self.bit_or()?);
            } else if self.peek() == Some('>') && self.chars.get(self.pos + 1) != Some(&'>') {
                self.pos += 1;
                value = i64::from(value > self.bit_or()?);
            } else {
                return Ok(value);
            }
        }
    }

    fn bit_or(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.bit_xor()?;
        while self.peek() == Some('|') && self.chars.get(self.pos + 1) != Some(&'|') {
            self.pos += 1;
            value |= self.bit_xor()?;
        }
        Ok(value)
    }

    fn bit_xor(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.bit_and()?;
        while self.peek() == Some('^') {
            self.pos += 1;
            value ^= self.bit_and()?;
        }
        Ok(value)
    }

    fn bit_and(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.shift()?;
        while self.peek() == Some('&') && self.chars.get(self.pos + 1) != Some(&'&') {
            self.pos += 1;
            value &= self.shift()?;
        }
        Ok(value)
    }

    fn shift(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.additive()?;
        loop {
            if self.peek() == Some('<') && self.chars.get(self.pos + 1) == Some(&'<') {
                self.pos += 2;
                value = value.wrapping_shl(self.additive()? as u32);
            } else if self.peek() == Some('>') && self.chars.get(self.pos + 1) == Some(&'>') {
                self.pos += 2;
                value = value.wrapping_shr(self.additive()? as u32);
            } else {
                return Ok(value);
            }
        }
    }

    fn additive(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.term()?;
        loop {
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    value += self.term()?;
                }
                Some('-') => {
                    self.pos += 1;
                    value -= self.term()?;
                }
                _ => return Ok(value),
            }
        }
    }

    fn term(&mut self) -> Result<i64, ExpandError> {
        let mut value = self.power()?;
        loop {
            match self.peek() {
                Some('*') if self.chars.get(self.pos + 1) != Some(&'*') => {
                    self.pos += 1;
                    value *= self.power()?;
                }
                Some('/') => {
                    self.pos += 1;
                    let divisor = self.power()?;
                    if divisor == 0 {
                        if self.skip {
                            value = 0;
                        } else {
                            return Err(ExpandError("arithmetic: division by zero".into()));
                        }
                    } else {
                        value /= divisor;
                    }
                }
                Some('%') => {
                    self.pos += 1;
                    let divisor = self.power()?;
                    if divisor == 0 {
                        if self.skip {
                            value = 0;
                        } else {
                            return Err(ExpandError("arithmetic: division by zero".into()));
                        }
                    } else {
                        value %= divisor;
                    }
                }
                _ => return Ok(value),
            }
        }
    }

    fn power(&mut self) -> Result<i64, ExpandError> {
        let value = self.factor()?;
        if self.peek() == Some('*') && self.chars.get(self.pos + 1) == Some(&'*') {
            self.pos += 2;
            let exponent = self.power()?;
            if exponent < 0 {
                if self.skip {
                    return Ok(0);
                }
                return Err(ExpandError("arithmetic: negative exponent".into()));
            }
            return Ok(value.wrapping_pow(exponent as u32));
        }
        Ok(value)
    }

    fn factor(&mut self) -> Result<i64, ExpandError> {
        match self.peek() {
            Some('+') => {
                self.pos += 1;
                self.factor()
            }
            Some('-') => {
                self.pos += 1;
                Ok(-self.factor()?)
            }
            Some('!') if self.chars.get(self.pos + 1) != Some(&'=') => {
                self.pos += 1;
                Ok(i64::from(self.factor()? == 0))
            }
            Some('(') => {
                self.pos += 1;
                let value = self.expression()?;
                if self.peek() != Some(')') {
                    return Err(ExpandError("arithmetic: missing ')'".into()));
                }
                self.pos += 1;
                Ok(value)
            }
            Some(ch) if ch.is_ascii_digit() => {
                let start = self.pos;
                while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                let text: String = self.chars[start..self.pos].iter().collect();
                text.parse()
                    .map_err(|_| ExpandError("arithmetic: invalid number".into()))
            }
            Some(ch) if ch == '$' || ch == '_' || ch.is_ascii_alphabetic() => {
                if ch == '$' {
                    self.pos += 1;
                }
                let start = self.pos;
                while self.pos < self.chars.len()
                    && (self.chars[self.pos] == '_' || self.chars[self.pos].is_ascii_alphanumeric())
                {
                    self.pos += 1;
                }
                let name: String = self.chars[start..self.pos].iter().collect();
                if name.is_empty() {
                    return Err(ExpandError("arithmetic: empty variable".into()));
                }
                let value = self.vars.get(&name).unwrap_or("0");
                value
                    .parse()
                    .map_err(|_| ExpandError(format!("arithmetic: {name} is not a number")))
            }
            _ => Err(ExpandError("arithmetic: expected value".into())),
        }
    }
}
