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
                let value = lookup(vars, name)?;
                out.push_str(&value.chars().count().to_string());
                return Ok(i);
            }

            if content.is_empty() {
                return Err(ExpandError("empty parameter name".into()));
            }
            if content
                .chars()
                .any(|c| !(c == '_' || c.is_ascii_alphanumeric()))
            {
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
    fn rejects_parameter_operators() {
        assert!(expand_word("${HOME:-x}", &vars(), 0).is_err());
    }
}
