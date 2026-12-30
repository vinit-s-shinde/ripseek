//! Deterministic diagnostics shared by CLI and MCP requests.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Serialize)]
pub(crate) struct Recovery {
    pub category: &'static str,
    pub parameter: String,
    pub suggestions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_call: Option<Value>,
}

impl Recovery {
    pub(crate) fn new(
        category: &'static str,
        parameter: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self {
            category,
            parameter: parameter.into(),
            suggestions: vec![suggestion.into()],
            next_call: None,
        }
    }

    pub(crate) fn none(category: &'static str, parameter: impl Into<String>) -> Self {
        Self {
            category,
            parameter: parameter.into(),
            suggestions: Vec::new(),
            next_call: None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Failure {
    pub message: String,
    pub recovery: Option<Box<Recovery>>,
    pub structured: Option<Value>,
}

impl Failure {
    pub(crate) fn with(message: impl Into<String>, recovery: Recovery) -> Self {
        Self {
            message: message.into(),
            recovery: Some(Box::new(recovery)),
            structured: None,
        }
    }

    pub(crate) fn invalid(
        parameter: &'static str,
        message: &'static str,
        suggestion: &'static str,
    ) -> Self {
        Self::with(
            message,
            Recovery::new("invalid_argument", parameter, suggestion),
        )
    }

    pub(crate) fn with_hint(self) -> String {
        let mut message = self.message;
        if let Some(hint) = self
            .recovery
            .as_ref()
            .and_then(|recovery| recovery.suggestions.first())
        {
            message.push_str("\nHint: ");
            message.push_str(hint);
        }
        message
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            recovery: None,
            structured: None,
        }
    }
}

/// Return a correction only when exactly one schema name is one edit away.
pub(crate) fn unique_correction<'a>(
    input: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    if input.len() < 3 || !input.is_ascii() {
        return None;
    }
    let mut matches = names
        .into_iter()
        .filter(|name| name.is_ascii() && one_edit_away(input.as_bytes(), name.as_bytes()));
    let first = matches.next()?;
    matches.all(|name| name == first).then_some(first)
}

fn one_edit_away(left: &[u8], right: &[u8]) -> bool {
    let Some(different) = left.iter().zip(right).position(|(a, b)| a != b) else {
        return left.len().abs_diff(right.len()) == 1;
    };
    let left = &left[different..];
    let right = &right[different..];
    match left.len().cmp(&right.len()) {
        std::cmp::Ordering::Less => left == &right[1..],
        std::cmp::Ordering::Greater => &left[1..] == right,
        std::cmp::Ordering::Equal => {
            left[1..] == right[1..]
                || (left.len() >= 2
                    && left[0] == right[1]
                    && left[1] == right[0]
                    && left[2..] == right[2..])
        }
    }
}

pub(crate) fn cli_path_hint(message: String, parameter: &str, expected: &str) -> String {
    if message.starts_with("path does not exist: ")
        || message.starts_with("path is not a directory: ")
    {
        format!("{message}\nHint: Supply an existing {expected} for {parameter}.")
    } else {
        message
    }
}
