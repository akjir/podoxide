// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Shared unit-test fixtures (`TestTempDir`, `BrokenPipeWriter`, and hermetic sample workspaces).

use std::env;
use std::fs;
use std::io::{self, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

const SAMPLE_RECIPE_PSL: &str = "\
pod example-stack {
    name \"Example Web Stack\"
    description \"Sample pod recipe for unit tests.\"
    registry docker.io

    command migrate {
        description \"Run database migrations.\"
        container *app
        execute \"bin/migrate\"
    }
}

container *db {
    image example/example-db:latest
    restart on-failure
}

container *app {
    image example/example-app:latest
    restart on-failure
}
";
static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Writer stub returning [`io::ErrorKind::BrokenPipe`] on both `write` and `flush`.
pub(crate) struct BrokenPipeWriter;

impl Write for BrokenPipeWriter {
    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
    }

    fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
    }
}

/// RAII temporary directory guard that removes its directory tree when dropped in tests.
pub(crate) struct TestTempDir {
    path: PathBuf,
}

impl TestTempDir {
    /// Creates a unique temporary directory under [`env::temp_dir`] prefixed with `label`.
    #[must_use]
    pub(crate) fn new(label: &str) -> Self {
        let sequence = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("podoxide_{label}_{}_{sequence}", process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test temp directory");
        Self { path }
    }
}

impl AsRef<Path> for TestTempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Deref for TestTempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.path
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Creates a hermetic temporary workspace containing a simulated `pods.conf` and `recipe.pod`, returning `(temp_dir, config_path)`.
#[must_use]
pub(crate) fn write_sample_workspace(label: &str) -> (TestTempDir, PathBuf) {
    let temp_dir = TestTempDir::new(label);
    let escaped_dir = escape_psl_double_quoted(&temp_dir.to_string_lossy());
    let config_content = format!(
        "general {{\n    editor vim\n    simulate true\n}}\n\npods {{\n    path /pods\n}}\n\nrecipes {{\n    path \"{escaped_dir}\"\n\n    groups {{\n        all recipe\n    }}\n}}\n"
    );
    let config_path = temp_dir.join("pods.conf");
    fs::write(&config_path, config_content).expect("write sample pods.conf");
    fs::write(temp_dir.join("recipe.pod"), SAMPLE_RECIPE_PSL).expect("write sample recipe.pod");
    (temp_dir, config_path)
}

/// Escapes `\` and `"` inside a double-quoted PSL string literal.
#[must_use]
fn escape_psl_double_quoted(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '"') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}
