// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for quote-aware source line scanning and token span resolution in [`super`].

use crate::error::{ConfigError, ConfigErrorKind, RecipeError, RecipeErrorKind};
use super::unescaped_double_quote_matches;

#[test]
fn token_span_resolution_handles_empty_escaped_and_colliding_tokens() {
    let empty_double = ConfigError::with_token(ConfigErrorKind::InvalidPath, 1, "")
        .with_diagnostic("    path \"\" # empty\n", "./pods.conf");
    assert_eq!(empty_double.diagnostic.as_ref().unwrap().col_number, 10);
    assert_eq!(
        empty_double.diagnostic.as_ref().unwrap().annotation_carets,
        "         ^^"
    );

    let empty_single = ConfigError::with_token(ConfigErrorKind::InvalidPath, 1, "")
        .with_diagnostic("    path '' # empty\n", "./pods.conf");
    assert_eq!(empty_single.diagnostic.as_ref().unwrap().col_number, 10);
    assert_eq!(
        empty_single.diagnostic.as_ref().unwrap().annotation_carets,
        "         ^^"
    );

    let escaped_token =
        RecipeError::with_token(RecipeErrorKind::InvalidDescription, 1, "bad\ndesc")
            .with_diagnostic("    description \"bad\\ndesc\" # comment\n", "./recipe.pod");
    let escaped_diag = escaped_token.diagnostic.as_ref().unwrap();
    assert_eq!(escaped_diag.col_number, 17);
    assert_eq!(
        escaped_diag.annotation_carets,
        "                ^^^^^^^^^^^"
    );

    let collision = RecipeError::with_token(RecipeErrorKind::DuplicateBlock, 1, "command")
        .with_diagnostic("    command command {\n", "./recipe.pod");
    assert_eq!(collision.diagnostic.as_ref().unwrap().col_number, 13);

    let duplicate_group = ConfigError::with_token(ConfigErrorKind::DuplicateDirective, 1, "alpha")
        .with_diagnostic("        alpha beta alpha\n", "./pods.conf");
    assert_eq!(duplicate_group.diagnostic.as_ref().unwrap().col_number, 9);

    let invalid_boolean = ConfigError::with_token(ConfigErrorKind::InvalidBoolean, 1, "simulate")
        .with_diagnostic("    simulate simulate\n", "./pods.conf");
    assert_eq!(invalid_boolean.diagnostic.as_ref().unwrap().col_number, 14);

    let multi_eq_double = ConfigError::with_token(ConfigErrorKind::InvalidGroupTarget, 1, "a=b=c")
        .with_diagnostic("        all valid_recipe a=b=\"c\"\n", "./pods.conf");
    let multi_eq_double_diag = multi_eq_double.diagnostic.as_ref().unwrap();
    assert_eq!(
        multi_eq_double_diag.col_number, 26,
        "multi-'=' double-quoted token must highlight the offending argument, got {multi_eq_double_diag:?}"
    );
    assert_eq!(
        multi_eq_double_diag.annotation_carets,
        "                         ^^^^^^^"
    );

    let multi_eq_single = ConfigError::with_token(ConfigErrorKind::InvalidGroupTarget, 1, "a=b=c")
        .with_diagnostic("        all valid_recipe a=b='c'\n", "./pods.conf");
    let multi_eq_single_diag = multi_eq_single.diagnostic.as_ref().unwrap();
    assert_eq!(multi_eq_single_diag.col_number, 26);
    assert_eq!(
        multi_eq_single_diag.annotation_carets,
        "                         ^^^^^^^"
    );

    let multi_eq_escaped =
        RecipeError::with_token(RecipeErrorKind::InvalidOption, 1, "--env=FOO=bad\nval")
            .with_diagnostic("    option --ok --env=FOO=\"bad\\nval\"\n", "./recipe.pod");
    let multi_eq_escaped_diag = multi_eq_escaped.diagnostic.as_ref().unwrap();
    assert_eq!(multi_eq_escaped_diag.col_number, 17);
    assert_eq!(
        multi_eq_escaped_diag.annotation_carets,
        "                ^^^^^^^^^^^^^^^^^^^^"
    );

    let leading_eq_quote = ConfigError::with_token(ConfigErrorKind::InvalidGroupTarget, 1, "=c")
        .with_diagnostic("        all =\"c\"\n", "./pods.conf");
    assert_eq!(
        leading_eq_quote.diagnostic.as_ref().unwrap().col_number,
        9,
        "leading '=' before quote is not a valid assigned-quote token"
    );

    assert!(!unescaped_double_quote_matches("plain", "plain"));
    assert!(unescaped_double_quote_matches(
        "a\\nb\\rc\\td\\\"e\\\\f",
        "a b c d\"e\\f"
    ));
    assert!(unescaped_double_quote_matches("trailing\\", "trailing\\"));
    assert!(!unescaped_double_quote_matches("a\\nb", "a "));
    assert!(!unescaped_double_quote_matches("a\\nb", "a b extra"));
    assert!(!unescaped_double_quote_matches("a\\nb", "a x"));
}
