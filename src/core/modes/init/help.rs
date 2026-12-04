// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods init help`.

use std::io::{self, Write};

use crate::core::constants::{APP_NAME, APP_VERSION};
use crate::core::context::Context;
use crate::core::log;
use crate::error::PodError;
use crate::utilities::format;

/// Formats and outputs the CLI help text for `pods init`.
///
/// # Workflow
///
/// 1. Do not read `pods.conf` or any `.pod` recipe files.
/// 2. Output the mode version header, description, `pods init` usage synopsis, actions
///    (`create`, `help`), and options (`--debug`, `--simulate`) via [`log::write_print`].
///
/// # Errors
///
/// Returns `Ok(())` after writing the help output.
pub fn handle(_context: &Context) -> Result<(), PodError> {
    write_help(&mut io::stdout().lock());
    Ok(())
}

/// Writes the `pods init` help text to `writer`.
pub(crate) fn write_help<W: Write>(writer: &mut W) {
    log::write_print(
        writer,
        &format::format_version_header(APP_NAME, APP_VERSION, Some("Init Mode")),
    );
    log::write_print(writer, "");
    log::write_print(
        writer,
        "Initialize the current workspace with default configuration and recipe templates.",
    );
    log::write_print(writer, "Usage: pods init [OPTIONS] [ACTION]");
    log::write_print(writer, "");
    write_actions_section(writer);
    log::write_print(writer, "");
    write_options_section(writer);
}

/// Writes the `ACTIONS:` section for `pods init` to `writer`.
fn write_actions_section<W: Write>(writer: &mut W) {
    log::write_print(writer, "ACTIONS:");
    log::write_print(
        writer,
        "  create             initialize default configuration and recipe (default)",
    );
    log::write_print(writer, "  help               display this help and exit");
}

/// Writes the `OPTIONS:` section for `pods init` to `writer`.
fn write_options_section<W: Write>(writer: &mut W) {
    log::write_print(writer, "OPTIONS:");
    log::write_print(writer, "  --debug            enable debug output");
    log::write_print(
        writer,
        "  --simulate         preview template creation without writing files",
    );
}

#[cfg(test)]
mod tests {
    use crate::core::constants::{APP_NAME, APP_VERSION};
    use crate::core::context::Context;
    use crate::utilities::format;
    use super::{handle, write_help};

    #[test]
    fn write_help_and_handle_output_init_usage() {
        let mut buffer = Vec::new();
        write_help(&mut buffer);
        let output = String::from_utf8(buffer).unwrap();

        assert!(output.contains(&format!(
            "{}\n",
            format::format_version_header(APP_NAME, APP_VERSION, Some("Init Mode"))
        )));
        assert!(output.contains(
            "Initialize the current workspace with default configuration and recipe templates.\n"
        ));
        assert!(!output.contains("Alias:"));
        assert!(output.contains("Usage: pods init [OPTIONS] [ACTION]\n"));
        assert!(output.contains("ACTIONS:\n"));
        assert!(output.contains(
            "  create             initialize default configuration and recipe (default)\n"
        ));
        assert!(output.contains("  help               display this help and exit\n"));
        assert!(output.find("ACTIONS:").unwrap() < output.find("OPTIONS:").unwrap());
        assert!(output.contains("OPTIONS:\n"));
        assert!(!output.contains("--config"));
        assert!(output.contains("  --debug            enable debug output\n"));
        assert!(
            output
                .contains("  --simulate         preview template creation without writing files\n")
        );

        let context = Context::new();
        assert!(handle(&context).is_ok());
    }
}
