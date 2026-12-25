// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Host filesystem operations and bounded file reading and writing.

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::fs::{self, DirEntry, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::error::PodError;
use crate::io::psl::MAX_FILE_BYTES;
use crate::utilities::path;
use super::path_resolve;

/// Maximum number of entries collected from a single directory listing.
pub const MAX_DIRECTORY_ENTRIES: usize = 4096;
const INITIAL_DIRECTORY_CAPACITY: usize = 16;
#[cfg(any(
    target_arch = "mips",
    target_arch = "mips32r6",
    target_arch = "mips64",
    target_arch = "mips64r6"
))]
const LINUX_O_NOCTTY: i32 = 0o4000;
#[cfg(any(target_arch = "sparc", target_arch = "sparc64"))]
const LINUX_O_NOCTTY: i32 = 0x8000;
#[cfg(not(any(
    target_arch = "mips",
    target_arch = "mips32r6",
    target_arch = "mips64",
    target_arch = "mips64r6",
    target_arch = "sparc",
    target_arch = "sparc64"
)))]
const LINUX_O_NOCTTY: i32 = 0o400;
#[cfg(any(
    target_arch = "aarch64",
    target_arch = "arm",
    target_arch = "m68k",
    target_arch = "powerpc",
    target_arch = "powerpc64"
))]
const LINUX_O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(any(
    target_arch = "aarch64",
    target_arch = "arm",
    target_arch = "m68k",
    target_arch = "powerpc",
    target_arch = "powerpc64"
)))]
const LINUX_O_NOFOLLOW: i32 = 0o400_000;
#[cfg(any(
    target_arch = "mips",
    target_arch = "mips32r6",
    target_arch = "mips64",
    target_arch = "mips64r6"
))]
const LINUX_O_NONBLOCK: i32 = 0o200;
#[cfg(any(target_arch = "sparc", target_arch = "sparc64"))]
const LINUX_O_NONBLOCK: i32 = 0x4000;
#[cfg(not(any(
    target_arch = "mips",
    target_arch = "mips32r6",
    target_arch = "mips64",
    target_arch = "mips64r6",
    target_arch = "sparc",
    target_arch = "sparc64"
)))]
const LINUX_O_NONBLOCK: i32 = 0o4000;

/// Directory entry summary returned for bounded offline path completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirEntryItem {
    pub is_dir: bool,
    pub name: String,
}

/// Filesystem entry classification returned by a single `symlink_metadata` check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetEntryKind {
    /// Entry is an existing directory (not a symlink).
    Directory,
    /// Entry does not exist and its parent directory exists.
    Missing,
    /// Entry is an existing regular file (not a symlink).
    RegularFile,
    /// Entry is a symlink, FIFO, socket, or device node.
    SymlinkOrSpecial,
}

/// Wraps an [`io::Error`] with its filesystem path while preserving the [`Error::source`] chain.
#[derive(Debug)]
struct PathIoError {
    path: PathBuf,
    source: io::Error,
}

impl Display for PathIoError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "'{}': {}", self.path.display(), self.source)
    }
}

impl Error for PathIoError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

/// Classifies `target_path` via a single `symlink_metadata` check without following symlinks.
///
/// # Errors
///
/// Returns [`PodError::Io`] if `target_path` is not a regular file target name, its parent
/// directory is missing when absent, or querying metadata fails.
pub fn classify_target_entry(target_path: &Path) -> Result<TargetEntryKind, PodError> {
    if !path::has_regular_target_name(target_path) {
        return Err(invalid_target_error(target_path));
    }
    let metadata = match fs::symlink_metadata(target_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            ensure_parent_directory(target_path)?;
            return Ok(TargetEntryKind::Missing);
        }
        Err(error) => return Err(io_path_error(target_path, error)),
    };
    if metadata.file_type().is_symlink() {
        return Ok(TargetEntryKind::SymlinkOrSpecial);
    }
    if metadata.is_dir() {
        return Ok(TargetEntryKind::Directory);
    }
    if metadata.is_file() {
        return Ok(TargetEntryKind::RegularFile);
    }
    Ok(TargetEntryKind::SymlinkOrSpecial)
}

/// Evaluates whether a directory exists at `target_path`.
#[must_use]
pub fn directory_exists(target_path: &Path) -> bool {
    if target_path.as_os_str().is_empty() {
        return false;
    }
    fs::metadata(target_path).is_ok_and(|metadata| metadata.is_dir())
}

/// Resolves the normalized absolute path for `target_path` without requiring the target to exist on disk.
#[must_use]
pub fn get_absolute_path(target_path: &Path) -> PathBuf {
    path_resolve::get_absolute_path(target_path)
}

/// Lists subdirectories and regular files ending with `extension` inside `directory_path`, bounded by [`MAX_DIRECTORY_ENTRIES`].
///
/// Silently returns an empty list when `directory_path` cannot be opened or read.
#[must_use]
pub fn list_completion_entries(directory_path: &Path, extension: &str) -> Vec<DirEntryItem> {
    let Ok(read_dir) = fs::read_dir(directory_path) else {
        return Vec::new();
    };
    let mut items = Vec::with_capacity(INITIAL_DIRECTORY_CAPACITY.min(MAX_DIRECTORY_ENTRIES));
    for entry_result in read_dir.take(MAX_DIRECTORY_ENTRIES) {
        if let Some(item) = collect_completion_entry(entry_result, extension) {
            items.push(item);
        }
    }
    items
}

/// Lists regular file names (including symlinks resolving to regular files) in `target_path`, optionally filtered by `extension` (such as `Some(".pod")`),
/// sorted alphabetically.
///
/// # Errors
///
/// Returns [`PodError`] if `target_path` cannot be read or if the number of scanned or matching entries
/// exceeds [`MAX_DIRECTORY_ENTRIES`].
pub fn list_directory(
    target_path: &Path,
    extension: Option<&str>,
) -> Result<Vec<String>, PodError> {
    let read_dir = fs::read_dir(target_path).map_err(|error| io_path_error(target_path, error))?;
    let mut entries = Vec::with_capacity(INITIAL_DIRECTORY_CAPACITY.min(MAX_DIRECTORY_ENTRIES));
    for (scanned_count, entry_result) in read_dir.enumerate() {
        if scanned_count >= MAX_DIRECTORY_ENTRIES {
            return Err(directory_limit_error(target_path));
        }
        collect_matching_entry(target_path, entry_result, extension, &mut entries)?;
    }
    entries.sort_unstable();
    Ok(entries)
}

/// Reads the entire UTF-8 text content of `target_path`, verifying regular-file metadata before and
/// after opening with `O_NONBLOCK | O_NOCTTY`, and enforcing [`MAX_FILE_BYTES`] before and during allocation.
///
/// # Errors
///
/// Returns [`PodError::Io`] if opening, verifying, or reading `target_path` fails, including
/// [`io::ErrorKind::FileTooLarge`] when the file size exceeds [`MAX_FILE_BYTES`].
pub fn read_file(target_path: &Path) -> Result<String, PodError> {
    let pre_metadata =
        fs::metadata(target_path).map_err(|error| io_path_error(target_path, error))?;
    ensure_regular_file(target_path, &pre_metadata)?;
    if pre_metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(file_size_limit_error(target_path));
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(LINUX_O_NONBLOCK | LINUX_O_NOCTTY)
        .open(target_path)
        .map_err(|error| io_path_error(target_path, error))?;
    let metadata = file
        .metadata()
        .map_err(|error| io_path_error(target_path, error))?;
    ensure_regular_file(target_path, &metadata)?;
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(file_size_limit_error(target_path));
    }
    let initial_capacity = usize::try_from(metadata.len()).unwrap_or(MAX_FILE_BYTES);
    read_bounded_utf8(target_path, file, initial_capacity)
}

/// Removes `target_path` on rollback, ignoring cleanup errors when the path is already absent.
pub fn remove_file_if_exists(target_path: &Path) {
    let _ = fs::remove_file(target_path);
}

/// Atomically creates a new file at `target_path` (`O_CREAT | O_EXCL | O_NOFOLLOW`) and writes `content`.
///
/// # Errors
///
/// Returns [`PodError::Io`] with [`io::ErrorKind::AlreadyExists`] if `target_path` already exists
/// (including as a symlink or directory), [`io::ErrorKind::InvalidInput`] if `target_path` is not a
/// regular target name, or another [`PodError::Io`] if creating or writing the file fails.
pub fn write_file_exclusive(target_path: &Path, content: &str) -> Result<(), PodError> {
    if !path::has_regular_target_name(target_path) {
        return Err(invalid_target_error(target_path));
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(LINUX_O_NOFOLLOW)
        .open(target_path)
        .map_err(|error| io_path_error(target_path, error))?;
    write_all_or_remove(file, target_path, target_path, content)
}

/// Writes `content` to `target_path`, creating or truncating the target regular file with `O_NOFOLLOW`.
///
/// # Errors
///
/// Returns [`PodError::Io`] if `target_path` is a symlink or non-regular file, or if writing fails.
#[cfg(test)]
pub(crate) fn write_file(target_path: &Path, content: &str) -> Result<(), PodError> {
    match classify_target_entry(target_path)? {
        TargetEntryKind::Missing | TargetEntryKind::RegularFile => {}
        TargetEntryKind::Directory | TargetEntryKind::SymlinkOrSpecial => {
            return Err(invalid_target_error(target_path));
        }
    }
    write_file_nofollow(target_path, content)
}

/// Classifies a single directory entry as a directory or regular file matching `extension` for path completion.
fn collect_completion_entry(
    entry_result: io::Result<DirEntry>,
    extension: &str,
) -> Option<DirEntryItem> {
    let entry = entry_result.ok()?;
    let name = entry.file_name().into_string().ok()?;
    let file_type = entry.file_type().ok()?;
    let (is_dir, is_file) = if file_type.is_symlink() {
        let metadata = fs::metadata(entry.path()).ok()?;
        (metadata.is_dir(), metadata.is_file())
    } else {
        (file_type.is_dir(), file_type.is_file())
    };
    if is_dir {
        return Some(DirEntryItem { is_dir: true, name });
    }
    if is_file && path::matches_extension(&name, Some(extension)) {
        return Some(DirEntryItem {
            is_dir: false,
            name,
        });
    }
    None
}

/// Appends a regular-file (or regular-file symlink) directory entry name to `entries` if it is valid UTF-8, matches `extension`, and stays within [`MAX_DIRECTORY_ENTRIES`].
fn collect_matching_entry(
    directory_path: &Path,
    entry_result: io::Result<DirEntry>,
    extension: Option<&str>,
    entries: &mut Vec<String>,
) -> Result<(), PodError> {
    if entries.len() >= MAX_DIRECTORY_ENTRIES {
        return Err(directory_limit_error(directory_path));
    }
    let entry = entry_result.map_err(|error| io_path_error(directory_path, error))?;
    let Ok(name) = entry.file_name().into_string() else {
        return Ok(());
    };
    if !path::matches_extension(&name, extension) {
        return Ok(());
    }
    let file_type = entry
        .file_type()
        .map_err(|error| io_path_error(&entry.path(), error))?;
    let is_regular_file = file_type.is_file()
        || (file_type.is_symlink()
            && fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_file()));
    if !is_regular_file {
        return Ok(());
    }
    entries.push(name);
    Ok(())
}

/// Creates a [`PodError::Io`] indicating that [`MAX_DIRECTORY_ENTRIES`] was exceeded for `target_path`.
fn directory_limit_error(target_path: &Path) -> PodError {
    io_path_error(
        target_path,
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("directory entry limit exceeded (maximum {MAX_DIRECTORY_ENTRIES} entries)"),
        ),
    )
}

/// Verifies that the parent directory of `target_path` exists on disk.
fn ensure_parent_directory(target_path: &Path) -> Result<(), PodError> {
    let parent = path::parent_or_cur_dir(target_path);
    if !directory_exists(parent) {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::NotFound,
            format!("parent directory '{}' does not exist", parent.display()),
        )));
    }
    Ok(())
}

/// Verifies that `metadata` describes a regular file, rejecting directories, FIFOs, and device nodes.
fn ensure_regular_file(target_path: &Path, metadata: &Metadata) -> Result<(), PodError> {
    if !metadata.is_file() {
        return Err(PodError::from(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("'{}' is not a regular file", target_path.display()),
        )));
    }
    Ok(())
}

/// Creates a [`PodError::Io`] with [`io::ErrorKind::FileTooLarge`] annotated with `target_path`.
fn file_size_limit_error(target_path: &Path) -> PodError {
    io_path_error(
        target_path,
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("file size exceeds maximum limit of {MAX_FILE_BYTES} bytes"),
        ),
    )
}

/// Creates a [`PodError::Io`] indicating that `target_path` is not a valid regular-file write target.
fn invalid_target_error(target_path: &Path) -> PodError {
    PodError::from(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "target path '{}' must be a regular file and not a symlink",
            target_path.display()
        ),
    ))
}

/// Annotates an [`io::Error`] with `target_path` while preserving both [`io::ErrorKind`] and [`Error::source`].
fn io_path_error(target_path: &Path, error: io::Error) -> PodError {
    let kind = error.kind();
    PodError::from(io::Error::new(
        kind,
        PathIoError {
            path: target_path.to_path_buf(),
            source: error,
        },
    ))
}

/// Reads at most [`MAX_FILE_BYTES`] bytes from `reader` and decodes the buffer as UTF-8, annotating I/O and UTF-8 errors with `target_path`.
fn read_bounded_utf8<R: Read>(
    target_path: &Path,
    reader: R,
    initial_capacity: usize,
) -> Result<String, PodError> {
    let mut bytes = Vec::with_capacity(initial_capacity.min(MAX_FILE_BYTES));
    let mut bounded = reader.take((MAX_FILE_BYTES + 1) as u64);
    bounded
        .read_to_end(&mut bytes)
        .map_err(|error| io_path_error(target_path, error))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(file_size_limit_error(target_path));
    }
    String::from_utf8(bytes).map_err(|error| {
        io_path_error(
            target_path,
            io::Error::new(io::ErrorKind::InvalidData, error),
        )
    })
}

/// Writes `content` to `writer` and removes `cleanup_path` if writing fails so partial files are not left behind.
fn write_all_or_remove<W: Write>(
    mut writer: W,
    cleanup_path: &Path,
    target_path: &Path,
    content: &str,
) -> Result<(), PodError> {
    if let Err(error) = writer.write_all(content.as_bytes()) {
        drop(writer);
        let _ = fs::remove_file(cleanup_path);
        return Err(io_path_error(target_path, error));
    }
    Ok(())
}

/// Opens `target_path` for writing with `O_NOFOLLOW`, truncating or creating it, and writes `content`.
#[cfg(test)]
fn write_file_nofollow(target_path: &Path, content: &str) -> Result<(), PodError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(LINUX_O_NOFOLLOW)
        .open(target_path)
        .map_err(|error| io_path_error(target_path, error))?;
    file.write_all(content.as_bytes())
        .map_err(|error| io_path_error(target_path, error))?;
    Ok(())
}

#[cfg(test)]
#[path = "fs_tests.rs"]
mod tests;
