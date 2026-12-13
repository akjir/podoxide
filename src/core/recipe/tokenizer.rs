// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Quote-aware command-line tokenizer for `command.execute` directives in `.pod` recipes.

use std::mem;

use crate::error::{RecipeError, RecipeErrorKind};
use crate::io::psl::MAX_ARGS_PER_STMT;
use crate::utilities::string;

/// Initial capacity pre-allocated for parsed `execute` argv tokens.
const INITIAL_EXEC_TOKENS_CAPACITY: usize = 8;

/// Quote state while scanning a command `execute` string into argv tokens.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum QuoteState {
    Double,
    DoubleEscape,
    #[default]
    None,
    Single,
    UnquotedEscape,
}

/// Token accumulation mode shared between full argv tokenization and syntax-only validation.
enum TokenCollector {
    All {
        current: String,
        tokens: Vec<String>,
    },
    ProgramOnly {
        count: usize,
        program: String,
    },
}

impl TokenCollector {
    /// Finalizes the active token if `MAX_ARGS_PER_STMT` has not been reached.
    fn finish_token(&mut self) -> bool {
        match self {
            Self::All { current, tokens } => {
                if tokens.len() >= MAX_ARGS_PER_STMT {
                    return false;
                }
                tokens.push(mem::take(current));
                true
            }
            Self::ProgramOnly { count, .. } => {
                if *count >= MAX_ARGS_PER_STMT {
                    return false;
                }
                *count += 1;
                true
            }
        }
    }

    /// Appends `character` to the active token when collecting all tokens or capturing the program token.
    fn push_char(&mut self, character: char) {
        match self {
            Self::All { current, .. } => current.push(character),
            Self::ProgramOnly { count: 0, program } => program.push(character),
            Self::ProgramOnly { .. } => {}
        }
    }
}

/// Splits `input` into shell-style argv tokens, preserving single-quoted and double-quoted arguments.
#[must_use]
pub(crate) fn split_execute_tokens(input: &str) -> Option<Vec<String>> {
    let mut collector = TokenCollector::All {
        current: String::new(),
        tokens: Vec::with_capacity(INITIAL_EXEC_TOKENS_CAPACITY),
    };
    if !scan_execute(input, &mut collector) {
        return None;
    }
    match collector {
        TokenCollector::All { tokens, .. } => Some(tokens),
        TokenCollector::ProgramOnly { .. } => None,
    }
}

/// Validates a `command.execute` string without allocating a `Vec<String>` or argument buffers for tokens after the program name.
pub(crate) fn validate_execute_syntax(
    execute: &str,
    fallback_token: &str,
    line: usize,
) -> Result<(), RecipeError> {
    validate_execute_prefix(execute, fallback_token, line)?;
    let mut collector = TokenCollector::ProgramOnly {
        count: 0,
        program: String::new(),
    };
    if !scan_execute(execute, &mut collector) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    }
    let TokenCollector::ProgramOnly { count, program } = collector else {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    };
    if count == 0 {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    }
    validate_program_token(&program, fallback_token, line)
}

/// Validates and tokenizes a `command.execute` string, rejecting unclosed quotes, flag prefixes, or invalid program tokens.
pub(crate) fn validate_execute_tokens(
    execute: &str,
    fallback_token: &str,
    line: usize,
) -> Result<Vec<String>, RecipeError> {
    validate_execute_prefix(execute, fallback_token, line)?;
    let Some(tokens) = split_execute_tokens(execute) else {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    };
    let Some(program) = tokens.first() else {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    };
    validate_program_token(program, fallback_token, line)?;
    Ok(tokens)
}

/// Scans `input` through the shell-style quote state machine into `collector`.
fn scan_execute(input: &str, collector: &mut TokenCollector) -> bool {
    let mut in_token = false;
    let mut state = QuoteState::None;
    for character in input.chars() {
        if !step_execute_char(character, &mut state, &mut in_token, collector) {
            return false;
        }
    }
    if state != QuoteState::None {
        return false;
    }
    !in_token || collector.finish_token()
}

/// Processes an escaped `character` inside a double-quoted segment.
fn step_double_escape(character: char, state: &mut QuoteState, collector: &mut TokenCollector) {
    if !matches!(character, '"' | '\\' | '$' | '`') {
        collector.push_char('\\');
    }
    collector.push_char(character);
    *state = QuoteState::Double;
}

/// Processes `character` while inside a double-quoted segment.
fn step_double_quoted(character: char, state: &mut QuoteState, collector: &mut TokenCollector) {
    match character {
        '"' => *state = QuoteState::None,
        '\\' => *state = QuoteState::DoubleEscape,
        _ => collector.push_char(character),
    }
}

/// Advances the quote-aware tokenizer by one `character`, returning `false` if token capacity is exceeded.
fn step_execute_char(
    character: char,
    state: &mut QuoteState,
    in_token: &mut bool,
    collector: &mut TokenCollector,
) -> bool {
    match *state {
        QuoteState::Double => step_double_quoted(character, state, collector),
        QuoteState::DoubleEscape => step_double_escape(character, state, collector),
        QuoteState::None => return step_unquoted(character, state, in_token, collector),
        QuoteState::Single => {
            if character == '\'' {
                *state = QuoteState::None;
            } else {
                collector.push_char(character);
            }
        }
        QuoteState::UnquotedEscape => {
            collector.push_char(character);
            *state = QuoteState::None;
        }
    }
    true
}

/// Processes `character` while outside of quotes, returning `false` if `MAX_ARGS_PER_STMT` is exceeded.
fn step_unquoted(
    character: char,
    state: &mut QuoteState,
    in_token: &mut bool,
    collector: &mut TokenCollector,
) -> bool {
    match character {
        '\'' => {
            *in_token = true;
            *state = QuoteState::Single;
        }
        '"' => {
            *in_token = true;
            *state = QuoteState::Double;
        }
        '\\' => {
            *in_token = true;
            *state = QuoteState::UnquotedEscape;
        }
        _ if character.is_whitespace() && *in_token => {
            if !collector.finish_token() {
                return false;
            }
            *in_token = false;
        }
        _ if character.is_whitespace() => {}
        _ => {
            *in_token = true;
            collector.push_char(character);
        }
    }
    true
}

/// Rejects invalid text or leading-dash flag prefixes on a `command.execute` string.
fn validate_execute_prefix(
    execute: &str,
    fallback_token: &str,
    line: usize,
) -> Result<(), RecipeError> {
    if !string::is_valid_text(execute) || execute.trim_start().starts_with('-') {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    }
    Ok(())
}

/// Verifies that the resolved executable `program` token is a valid non-flag token.
fn validate_program_token(
    program: &str,
    fallback_token: &str,
    line: usize,
) -> Result<(), RecipeError> {
    if !string::is_valid_token(program) {
        let token = if program.is_empty() {
            fallback_token
        } else {
            program
        };
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            token,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::io::psl::MAX_ARGS_PER_STMT;
    use super::{validate_execute_syntax, validate_execute_tokens};

    #[test]
    fn validate_execute_syntax_matches_validate_execute_tokens() {
        let over_limit = format!("sh {}", "arg ".repeat(MAX_ARGS_PER_STMT));
        let cases = [
            "sh -c 'echo hello world'",
            "db-cli -U dbuser -d app -f \"/path/with space/run.sql\"",
            "\"/bin/sh\" -c \"echo \\\"hi\\\"\"",
            "echo a\\ b",
            "",
            "   ",
            "--privileged sh",
            "'--privileged' sh",
            "sh -c 'unclosed",
            "sh -c \"unclosed\\",
            "'' arg",
            "'my script.sh' arg",
            over_limit.as_str(),
        ];
        for input in cases {
            assert_eq!(
                validate_execute_syntax(input, "cmd", 4).err(),
                validate_execute_tokens(input, "cmd", 4).err(),
                "syntax-only validation must match full tokenization for {input:?}"
            );
        }
    }
}
