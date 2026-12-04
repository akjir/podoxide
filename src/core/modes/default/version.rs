// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods version`.

use std::io::{self, Write};

use crate::core::constants::{APP_NAME, APP_VERSION};
use crate::core::context::Context;
use crate::core::log;
use crate::error::PodError;
use crate::utilities::format;

/// Formats and outputs the application version string for `pods version`.
///
/// # Workflow
///
/// 1. Do not read `pods.conf` or any `.pod` recipe files.
/// 2. Output the version header (`Podoxide <version>+<count>.<hash>[.dev]`) via
///    [`log::write_print`].
///
/// # Errors
///
/// Returns `Ok(())` after writing the version output.
pub fn handle(_context: &Context) -> Result<(), PodError> {
    write_version(&mut io::stdout().lock());
    Ok(())
}

/// Writes the formatted application version string to `writer`.
fn write_version<W: Write>(writer: &mut W) {
    log::write_print(
        writer,
        &format::format_version_header(APP_NAME, APP_VERSION, None),
    );
}

#[cfg(test)]
mod tests {
    use crate::core::constants::{APP_NAME, APP_VERSION};
    use crate::core::context::Context;
    use crate::utilities::format;
    use super::{handle, write_version};

    #[test]
    fn write_version_and_handle_output_application_version() {
        let mut buffer = Vec::new();
        write_version(&mut buffer);
        let output = String::from_utf8(buffer).unwrap();

        assert_eq!(
            output,
            format!(
                "{}\n",
                format::format_version_header(APP_NAME, APP_VERSION, None)
            )
        );

        let context = Context::new();
        assert!(handle(&context).is_ok());
    }
}
