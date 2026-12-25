// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Handler for `pods version`.

use std::io::Write;

use crate::core::constants::{APP_NAME, APP_VERSION};
use crate::error::PodError;
use crate::io::log;
use crate::utilities::format;

/// Formats and outputs the application version string for `pods version` to `stdout`.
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
pub fn handle<W: Write>(stdout: &mut W) -> Result<(), PodError> {
    log::write_print(
        stdout,
        &format::format_version_header(APP_NAME, APP_VERSION, None),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::core::constants::{APP_NAME, APP_VERSION};
    use crate::utilities::format;
    use super::handle;

    #[test]
    fn handle_outputs_application_version() {
        let mut buffer = Vec::new();
        handle(&mut buffer).unwrap();
        let output = String::from_utf8(buffer).unwrap();

        assert_eq!(
            output,
            format!(
                "{}\n",
                format::format_version_header(APP_NAME, APP_VERSION, None)
            )
        );
    }
}
