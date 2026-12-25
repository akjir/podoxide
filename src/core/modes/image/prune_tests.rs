// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for `pods image prune` deduplication, interactive confirmation, and preview rendering in [`super`].

use std::collections::BTreeSet;
use std::io::{self, Cursor};

use crate::core::context::Context;
use crate::error::{PodError, SystemError};
use crate::io::system::env::{ConfirmationInput, MAX_CONFIRMATION_BYTES};
use crate::io::system::test_support::BrokenPipeWriter;
use super::{MAX_PREVIEW_RECORDS, execute_with, handle, scan_prunable_images};

fn run_preview_with_no_in_use(context: &Context, images_output: &str) -> (String, String) {
    run_prune_with_no_in_use(context, ConfirmationInput::NonTty, Some(images_output), b"").unwrap()
}

fn run_prune_with_no_in_use(
    context: &Context,
    input_mode: ConfirmationInput,
    images_output: Option<&str>,
    raw_input: &[u8],
) -> Result<(String, String), (PodError, String, String)> {
    let mut no_in_use = || Ok(BTreeSet::new());
    let mut query_images = |_: bool| images_output.map(String::from);
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    match execute_with(
        context,
        input_mode,
        &mut no_in_use,
        &mut query_images,
        &mut Cursor::new(raw_input.to_vec()),
        &mut stdout,
        &mut stderr,
    ) {
        Ok(_) => Ok((
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )),
        Err(error) => Err((
            error,
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )),
    }
}

#[test]
fn execute_with_confirm_prompt_writes_stderr_and_aborts_on_decline_or_eof() {
    let mut sim_context = Context::new();
    sim_context.config.simulate = true;
    sim_context.flags.set_force(false);

    let (stdout_text, stderr_text) =
        run_prune_with_no_in_use(&sim_context, ConfirmationInput::NonTty, None, b"").unwrap();
    assert_eq!(stdout_text, "Prune images:\npodman image prune -f\n");
    assert!(stderr_text.is_empty());

    let mut flag_sim_context = Context::new();
    flag_sim_context.config.simulate = false;
    flag_sim_context.flags.set_simulate(true);
    flag_sim_context.flags.set_all(true);
    flag_sim_context.flags.set_force(true);
    let (all_stdout, all_stderr) =
        run_prune_with_no_in_use(&flag_sim_context, ConfirmationInput::NonTty, None, b"").unwrap();
    assert_eq!(all_stdout, "Prune images:\npodman image prune -f -a\n");
    assert!(all_stderr.is_empty());
    assert!(handle(&sim_context, &mut Vec::new(), &mut Vec::new()).is_ok());

    let mut interactive_context = Context::new();
    interactive_context.config.simulate = false;
    interactive_context.flags.set_simulate(false);

    for force in [false, true] {
        interactive_context.flags.set_force(force);
        let (empty_out, empty_err) = run_prune_with_no_in_use(
            &interactive_context,
            ConfirmationInput::NonTty,
            Some(""),
            b"",
        )
        .unwrap();
        assert_eq!(empty_out, "No images found to prune.\n");
        assert!(empty_err.is_empty());
    }
    interactive_context.flags.set_force(false);

    let single_image_line =
        "abcd1234efgh\x1flong1\x1f<none>\x1f<none>\x1f500 B\x1f1 hour ago\x1e\n";
    let three_images_lines = "\
abcd1234efgh\x1flong1\x1fmy-repo\x1f1.0\x1f10.5 MB\x1f2 weeks ago\x1e\n\
ijkl5678mnop\x1flong2\x1f<none>\x1f<none>\x1f500 kB\x1f3 weeks ago\x1e\n\
qrst9012uvwx\x1flong3\x1funtagged-repo\x1f<none>\x1f1.5 MB\x1f5 weeks ago\x1e\n";

    for (is_all, input_mode, images_output, expected_prompt, raw_input, expects_newline) in [
        (
            false,
            ConfirmationInput::Tty,
            single_image_line,
            "Are you sure you want to prune 1 dangling image (500 B)? Type 'yes' to proceed: ",
            &b"no\n"[..],
            false,
        ),
        (
            false,
            ConfirmationInput::NonTty,
            three_images_lines,
            "Are you sure you want to prune 3 dangling images (12.5 MB)? Type 'yes' to proceed: ",
            &b"no\n"[..],
            true,
        ),
        (
            true,
            ConfirmationInput::Tty,
            single_image_line,
            "Are you sure you want to prune 1 unused image (500 B)? Type 'yes' to proceed: ",
            &b""[..],
            true,
        ),
        (
            true,
            ConfirmationInput::Tty,
            three_images_lines,
            "Are you sure you want to prune 3 unused images (12.5 MB)? Type 'yes' to proceed: ",
            &vec![b'y'; MAX_CONFIRMATION_BYTES + 1][..],
            true,
        ),
    ] {
        interactive_context.flags.set_all(is_all);
        let (error, out, err) = run_prune_with_no_in_use(
            &interactive_context,
            input_mode,
            Some(images_output),
            raw_input,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            PodError::System(SystemError::AbortedExecution)
        ));
        assert!(out.is_empty());
        let expected_stderr = if expects_newline {
            format!("{expected_prompt}\n")
        } else {
            String::from(expected_prompt)
        };
        assert_eq!(err, expected_stderr);
    }

    let (utf8_error, _, utf8_err_text) = run_prune_with_no_in_use(
        &interactive_context,
        ConfirmationInput::Tty,
        Some(single_image_line),
        &[0xFF, b'\n'],
    )
    .unwrap_err();
    assert!(matches!(utf8_error, PodError::Io(_)));
    assert!(utf8_err_text.ends_with('\n'));

    let mut no_in_use = || Ok(BTreeSet::new());
    let mut single_images = |_: bool| Some(String::from(single_image_line));
    let mut broken_err = BrokenPipeWriter;
    let mut yes_cursor = Cursor::new(b"yes\n".to_vec());
    let prompt_err = execute_with(
        &interactive_context,
        ConfirmationInput::Tty,
        &mut no_in_use,
        &mut single_images,
        &mut yes_cursor,
        &mut Vec::new(),
        &mut broken_err,
    )
    .unwrap_err();
    assert!(matches!(prompt_err, PodError::Io(_)));
}

#[test]
fn execute_with_deduplicates_multitag_images_and_aligns_long_names() {
    let multi_tag_output = "\
abcd1234efgh\x1fsha256:shared\x1fmy-repo\x1f1.0\x1f100 MB\x1f2 weeks ago\x1e\n\
abcd1234efgh\x1fsha256:shared\x1fmy-repo\x1flatest\x1f100 MB\x1f2 weeks ago\x1e\n\
abcd1234efgh\x1fsha256:shared\x1fmy-repo\x1flatest\x1f100 MB\x1f2 weeks ago\x1e\n\
abcd1234efgh\x1fsha256:shared\x1fmy-repo\x1fstable\x1f100 MB\x1f2 weeks ago\x1e\n";

    let mut no_in_use = || Ok(BTreeSet::new());
    let mut empty_id_images = |_: bool| Some(String::from("\x1f\x1f\x1f\x1f\x1f\x1e\n"));
    let empty_id_scan =
        scan_prunable_images(true, true, &mut no_in_use, &mut empty_id_images).unwrap();
    assert_eq!(
        empty_id_scan.image_count, 0,
        "records with empty id and long_id must be ignored"
    );
    assert!(empty_id_scan.preview_entries.is_empty());
    assert_eq!(empty_id_scan.total_bytes, 0);

    let mut multi_tag_images = |_: bool| Some(String::from(multi_tag_output));
    let scan = scan_prunable_images(true, true, &mut no_in_use, &mut multi_tag_images).unwrap();
    assert_eq!(scan.image_count, 1, "shared long_id must count as 1 image");
    assert_eq!(
        scan.total_bytes, 100_000_000,
        "shared long_id must sum once"
    );
    assert!(!scan.truncated);
    assert_eq!(scan.preview_entries.len(), 1);
    assert_eq!(
        scan.preview_entries[0].display_name,
        "my-repo:1.0, my-repo:latest, my-repo:stable"
    );

    let mut context = Context::new();
    context.config.simulate = false;
    context.flags.set_all(true);
    context.flags.set_preview(true);

    let (multi_preview_text, multi_preview_err) =
        run_preview_with_no_in_use(&context, multi_tag_output);
    assert!(
        multi_preview_text.contains("my-repo:1.0, my-repo:latest, my-repo:stable"),
        "expected all 3 tags in preview output:\n{multi_preview_text}"
    );
    assert!(multi_preview_text.contains("100.0 MB"));
    assert!(multi_preview_err.is_empty());

    let long_names_output = "\
id1\x1flong1\x1fshort\x1f1.0\x1f10.5 MB\x1f2 weeks ago\x1e\n\
id2\x1flong2\x1fregistry.example.com/organization/project/very-long-service-image\x1fv1.2.3\x1f250 MB\x1f3 days ago\x1e\n";
    let (preview_text, preview_err) = run_preview_with_no_in_use(&context, long_names_output);
    assert!(preview_err.is_empty());
    let bullet_lines: Vec<&str> = preview_text
        .lines()
        .filter(|line| line.starts_with("  - "))
        .collect();
    assert_eq!(bullet_lines.len(), 2);
    let created_col_0 = bullet_lines[0].find('(').unwrap();
    let created_col_1 = bullet_lines[1].find('(').unwrap();
    assert_eq!(
        created_col_0, created_col_1,
        "(created) columns must align for names > 45 chars:\n{preview_text}"
    );
    let size_col_0 = bullet_lines[0].find("10.5 MB").unwrap();
    let size_col_1 = bullet_lines[1].find("250 MB").unwrap();
    assert_eq!(
        size_col_0, size_col_1,
        "size columns must align for names > 45 chars:\n{preview_text}"
    );
    let total_line = preview_text
        .lines()
        .find(|line| line.starts_with("Total space reclaimable:"))
        .unwrap();
    assert_eq!(
        total_line.find("260.5 MB").unwrap(),
        size_col_0,
        "total reclaimable column must align with entry sizes:\n{preview_text}"
    );
}

#[test]
fn execute_with_preview_handles_all_flag_empty_results_bounds_and_errors() {
    let mut context = Context::new();
    context.flags.set_preview(true);
    context.flags.set_all(true);

    let mut captured_is_all = false;
    let mut no_in_use = || Ok(BTreeSet::new());
    let mut empty_images = |is_all: bool| -> Option<String> {
        captured_is_all = is_all;
        Some(String::new())
    };
    let mut reader = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut no_in_use,
        &mut empty_images,
        &mut reader,
        &mut stdout,
        &mut stderr,
    )
    .unwrap();
    assert!(captured_is_all);
    assert_eq!(
        String::from_utf8(stdout).unwrap(),
        "No images found to prune.\n"
    );

    let mut in_use_long1 = || Ok(BTreeSet::from([String::from("long1")]));
    let mut one_image = |_: bool| {
        Some(String::from(
            "abcd1234efgh\x1flong1\x1fmy-repo\x1f1.0\x1f10.5 MB\x1f2 weeks ago\x1e\n",
        ))
    };
    let mut in_use_stdout = Vec::new();
    execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut in_use_long1,
        &mut one_image,
        &mut reader,
        &mut in_use_stdout,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(in_use_stdout).unwrap(),
        "No images found to prune.\n"
    );

    let mut fail_in_use = || -> Result<BTreeSet<String>, PodError> {
        Err(PodError::from(io::Error::other(
            "failed to query in-use Podman images",
        )))
    };
    let in_use_err = execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut fail_in_use,
        &mut one_image,
        &mut reader,
        &mut Vec::new(),
        &mut stderr,
    )
    .unwrap_err();
    assert!(
        in_use_err
            .to_string()
            .contains("failed to query in-use Podman images")
    );

    let mut fallback_images = |_: bool| {
        Some(String::from(
            "abcd1234efgh\x1flong1\x1fmy-repo\x1f1.0\x1f500 B\x1f1 hour ago\x1e\n",
        ))
    };
    let mut fallback_stdout = Vec::new();
    execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut no_in_use,
        &mut fallback_images,
        &mut reader,
        &mut fallback_stdout,
        &mut stderr,
    )
    .unwrap();
    assert!(
        String::from_utf8(fallback_stdout)
            .unwrap()
            .contains("500 B\n")
    );

    let mut fail_images = |_: bool| -> Option<String> { None };
    let error = execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut no_in_use,
        &mut fail_images,
        &mut reader,
        &mut Vec::new(),
        &mut stderr,
    )
    .unwrap_err();
    assert!(error.to_string().contains("failed to query Podman images"));

    let mut exact_images_str = String::new();
    for index in 0..MAX_PREVIEW_RECORDS {
        exact_images_str.push_str(&format!(
            "id_{index}\x1funused_{index}\x1frepo\x1ftag\x1f1 B\x1fnow\x1e\n"
        ));
    }
    let mut exact_images = |_: bool| Some(exact_images_str.clone());
    let exact_scan = scan_prunable_images(true, false, &mut no_in_use, &mut exact_images).unwrap();
    assert_eq!(exact_scan.image_count, MAX_PREVIEW_RECORDS);
    assert!(!exact_scan.truncated);

    let mut oversized_images = exact_images_str;
    for index in MAX_PREVIEW_RECORDS..(MAX_PREVIEW_RECORDS + 10) {
        oversized_images.push_str(&format!(
            "id_{index}\x1funused_{index}\x1frepo\x1ftag\x1f1 B\x1fnow\x1e\n"
        ));
    }

    let (bound_output, bound_warning) = run_preview_with_no_in_use(&context, &oversized_images);
    let mut bound_images = |_: bool| Some(oversized_images.clone());
    assert_eq!(bound_output.lines().count(), MAX_PREVIEW_RECORDS + 3);
    assert!(bound_output.contains(">= "));
    assert!(
        bound_warning.contains(
            "WARNING: Output truncated to 1024 images; total reclaimable space is a lower bound."
        ),
        "expected truncation warning on stderr, got {bound_warning:?}"
    );
    let scan = scan_prunable_images(true, false, &mut no_in_use, &mut bound_images).unwrap();
    assert_eq!(scan.image_count, MAX_PREVIEW_RECORDS);
    assert!(scan.preview_entries.is_empty());
    assert_eq!(scan.total_bytes, MAX_PREVIEW_RECORDS as u64);
    assert!(scan.truncated);

    let mut truncated_confirm_ctx = Context::new();
    truncated_confirm_ctx.config.simulate = false;
    truncated_confirm_ctx.flags.set_all(true);
    let mut decline_cursor = Cursor::new(b"no\n".to_vec());
    let mut confirm_stderr = Vec::new();
    let confirm_res = execute_with(
        &truncated_confirm_ctx,
        ConfirmationInput::NonTty,
        &mut no_in_use,
        &mut bound_images,
        &mut decline_cursor,
        &mut Vec::new(),
        &mut confirm_stderr,
    );
    assert!(matches!(
        confirm_res,
        Err(PodError::System(SystemError::AbortedExecution))
    ));
    let confirm_prompt = String::from_utf8(confirm_stderr).unwrap();
    assert!(
        confirm_prompt.contains("at least 1024") && confirm_prompt.contains(">="),
        "expected truncated confirmation prompt with 'at least 1024' and '>=', got {confirm_prompt:?}"
    );
}

#[test]
fn execute_with_preview_queries_podman_and_excludes_in_use_images() {
    let mut context = Context::new();
    context.flags.set_preview(true);
    context.flags.set_all(false);

    let mut in_use = || Ok(BTreeSet::from([String::from("long2")]));
    let mut query_images = |is_all: bool| -> Option<String> {
        assert!(!is_all);
        Some(String::from(
            "abcd1234efgh\x1flong1\x1fmy-repo\x1f1.0\x1f10.5 MB\x1f2 weeks ago\x1e\n\
             ijkl5678mnop\x1flong2\x1f<none>\x1f<none>\x1f500 kB\x1f3 weeks ago\x1e\n\
             qrst9012uvwx\x1flong3\x1f<none>\x1f<none>\x1f500 kB\x1f4 weeks ago\x1e\n\
             yzab3456cdef\x1flong4\x1funtagged-repo\x1f<none>\x1f1.5 MB\x1f5 weeks ago\x1fextra\x1e\n\
             malformed\x1fline\x1e\n\n",
        ))
    };

    let mut reader = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    execute_with(
        &context,
        ConfirmationInput::NonTty,
        &mut in_use,
        &mut query_images,
        &mut reader,
        &mut stdout,
        &mut stderr,
    )
    .unwrap();

    let output = String::from_utf8(stdout).unwrap();
    assert!(output.contains("Images to be pruned:\n"));
    assert!(output.contains("  - my-repo:1.0"));
    assert!(output.contains("(2 weeks ago)            10.5 MB\n"));
    assert!(output.contains("  - qrst9012uvwx"));
    assert!(output.contains("(4 weeks ago)            500 kB\n"));
    assert!(output.contains("  - untagged-repo"));
    assert!(output.contains("(5 weeks ago)            1.5 MB\n"));
    assert!(!output.contains("ijkl5678mnop"));
    assert!(
        output.contains(
            "---------------------------------------------------------------------------"
        )
    );
    assert!(output.contains("Total space reclaimable:"));
    assert!(output.contains("12.5 MB\n"));
    assert!(stderr.is_empty());
}

#[test]
fn scan_prunable_images_handles_short_id_in_use_empty_fields_and_size_overflow() {
    let mut in_use = || Ok(BTreeSet::from([String::from("short_used")]));
    let mut images = |_: bool| {
        Some(String::from(
            " short_used \x1f\x1fmy-repo\x1flatest\x1f10 MB\x1f1h ago\x1e\n\
             \x1fsha256:only_long\x1f\x1f\x1f10000 PB\x1f2h ago\x1e\n\
             id2\x1flong2\x1frepo_no_tag\x1f\x1f10000 PB\x1f3h ago\x1e\n",
        ))
    };

    let scan = scan_prunable_images(true, true, &mut in_use, &mut images).unwrap();
    assert_eq!(scan.image_count, 2);
    assert!(scan.size_overflow);
    assert!(!scan.truncated);
    assert_eq!(scan.total_bytes, u64::MAX);
    assert_eq!(scan.preview_entries[0].display_name, "sha256:only_long");
    assert_eq!(scan.preview_entries[1].display_name, "repo_no_tag");
}
