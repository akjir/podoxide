// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Quote-aware command-line tokenizer for `command.execute` directives in `.pod` recipes.

use std::mem;

use crate::error::{RecipeError, RecipeErrorKind};
use crate::io::psl::MAX_ARGS_PER_STMT;
use crate::utilities::string;

/// Initial capacity pre-allocated for parsed `execute` argv tokens.
const INITIAL_EXEC_TOKENS_CAPACITY: usize = 8;

/// Token collector capturing every parsed argv token up to [`MAX_ARGS_PER_STMT`].
struct AllTokensSink {
    current: String,
    tokens: Vec<String>,
}

/// Token collector capturing only the executable program token and total argument count.
struct ProgramOnlySink {
    count: usize,
    program: String,
}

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

/// Monomorphized token sink shared between full argv tokenization and syntax-only validation.
trait TokenSink {
    /// Finalizes the active token if [`MAX_ARGS_PER_STMT`] has not been reached.
    fn finish_token(&mut self) -> bool;

    /// Returns `true` once [`MAX_ARGS_PER_STMT`] tokens have already been finalized.
    fn is_full(&self) -> bool;

    /// Appends `character` to the active token when retained by this sink.
    fn push_char(&mut self, character: char);
}

impl TokenSink for AllTokensSink {
    fn finish_token(&mut self) -> bool {
        if self.is_full() {
            return false;
        }
        self.tokens.push(mem::take(&mut self.current));
        true
    }

    fn is_full(&self) -> bool {
        self.tokens.len() >= MAX_ARGS_PER_STMT
    }

    fn push_char(&mut self, character: char) {
        self.current.push(character);
    }
}

impl TokenSink for ProgramOnlySink {
    fn finish_token(&mut self) -> bool {
        if self.is_full() {
            return false;
        }
        self.count += 1;
        true
    }

    fn is_full(&self) -> bool {
        self.count >= MAX_ARGS_PER_STMT
    }

    fn push_char(&mut self, character: char) {
        if self.count == 0 {
            self.program.push(character);
        }
    }
}

/// Splits `input` into shell-style argv tokens, preserving single-quoted and double-quoted arguments.
#[must_use]
pub(crate) fn split_execute_tokens(input: &str) -> Option<Vec<String>> {
    let mut sink = AllTokensSink {
        current: String::new(),
        tokens: Vec::with_capacity(INITIAL_EXEC_TOKENS_CAPACITY),
    };
    scan_execute(input, &mut sink).then_some(sink.tokens)
}

/// Validates a `command.execute` string without allocating a `Vec<String>` or argument buffers for tokens after the program name.
pub(crate) fn validate_execute_syntax(
    execute: &str,
    fallback_token: &str,
    line: usize,
) -> Result<(), RecipeError> {
    validate_execute_prefix(execute, fallback_token, line)?;
    let mut sink = ProgramOnlySink {
        count: 0,
        program: String::new(),
    };
    if !scan_execute(execute, &mut sink) || sink.count == 0 {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidCommand,
            line,
            fallback_token,
        ));
    }
    validate_program_token(&sink.program, fallback_token, line)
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

/// Scans `input` through the shell-style quote state machine into `sink`.
fn scan_execute<S: TokenSink>(input: &str, sink: &mut S) -> bool {
    let mut in_token = false;
    let mut state = QuoteState::None;
    for character in input.chars() {
        if !step_execute_char(character, &mut state, &mut in_token, sink) {
            return false;
        }
    }
    if state != QuoteState::None {
        return false;
    }
    !in_token || sink.finish_token()
}

/// Processes an escaped `character` inside a double-quoted segment.
fn step_double_escape<S: TokenSink>(character: char, state: &mut QuoteState, sink: &mut S) {
    if !matches!(character, '"' | '\\' | '$' | '`') {
        sink.push_char('\\');
    }
    sink.push_char(character);
    *state = QuoteState::Double;
}

/// Processes `character` while inside a double-quoted segment.
fn step_double_quoted<S: TokenSink>(character: char, state: &mut QuoteState, sink: &mut S) {
    match character {
        '"' => *state = QuoteState::None,
        '\\' => *state = QuoteState::DoubleEscape,
        _ => sink.push_char(character),
    }
}

/// Advances the quote-aware tokenizer by one `character`, returning `false` if token capacity is exceeded.
fn step_execute_char<S: TokenSink>(
    character: char,
    state: &mut QuoteState,
    in_token: &mut bool,
    sink: &mut S,
) -> bool {
    match *state {
        QuoteState::Double => step_double_quoted(character, state, sink),
        QuoteState::DoubleEscape => step_double_escape(character, state, sink),
        QuoteState::None => return step_unquoted(character, state, in_token, sink),
        QuoteState::Single => {
            if character == '\'' {
                *state = QuoteState::None;
            } else {
                sink.push_char(character);
            }
        }
        QuoteState::UnquotedEscape => {
            sink.push_char(character);
            *state = QuoteState::None;
        }
    }
    true
}

/// Processes `character` while outside of quotes, returning `false` before allocating a token beyond [`MAX_ARGS_PER_STMT`].
fn step_unquoted<S: TokenSink>(
    character: char,
    state: &mut QuoteState,
    in_token: &mut bool,
    sink: &mut S,
) -> bool {
    if character.is_whitespace() {
        if *in_token {
            if !sink.finish_token() {
                return false;
            }
            *in_token = false;
        }
        return true;
    }
    if !*in_token && sink.is_full() {
        return false;
    }
    *in_token = true;
    match character {
        '\'' => *state = QuoteState::Single,
        '"' => *state = QuoteState::Double,
        '\\' => *state = QuoteState::UnquotedEscape,
        _ => sink.push_char(character),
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
        let at_limit = format!("sh {}   ", "arg ".repeat(MAX_ARGS_PER_STMT - 1));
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
            at_limit.as_str(),
            over_limit.as_str(),
        ];
        for input in cases {
            assert_eq!(
                validate_execute_syntax(input, "cmd", 4).err(),
                validate_execute_tokens(input, "cmd", 4).err(),
                "syntax-only validation must match full tokenization for {input:?}"
            );
        }
        assert!(validate_execute_tokens(&at_limit, "cmd", 4).is_ok());
        assert!(validate_execute_tokens(&over_limit, "cmd", 4).is_err());
    }
}
