// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Unit tests for update summaries, batch pull caching, and [`super::IndentedWriter`].

use std::io::{self, Write};

use crate::io::exec::podman::{PullOutcome, PullResult};
use crate::io::log::MAX_LOG_MESSAGE_BYTES;
use crate::io::system::test_support::BrokenPipeWriter;
use super::summary::{MAX_SUMMARY_ENTRIES, format_pod_detail_entry, format_pod_label};
use super::{
    ContainerPullRecord, IndentedWriter, MAX_PULL_CACHE_ENTRIES, POD_INDENT, PodUpdateResult,
    PullCache, SummaryKind, SummaryScope, UpdateAction, UpdateSummary, format_pull_prefix,
};

struct FailAfterBytesWriter {
    next_budget: usize,
    remaining: usize,
    written: Vec<u8>,
}

impl Write for FailAfterBytesWriter {
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            self.remaining = std::mem::take(&mut self.next_budget);
            return Err(io::Error::new(io::ErrorKind::WriteZero, "budget exhausted"));
        }
        let chunk = buffer.len().min(self.remaining);
        self.written.extend_from_slice(&buffer[..chunk]);
        self.remaining -= chunk;
        Ok(chunk)
    }
}

fn pod_result(
    pod_id: &str,
    pod_name: &str,
    action: UpdateAction,
    containers: Vec<ContainerPullRecord>,
) -> PodUpdateResult {
    PodUpdateResult {
        action,
        containers,
        pod_id: String::from(pod_id),
        pod_name: String::from(pod_name),
    }
}

fn pull_record(container_name: &str, image: &str, outcome: PullOutcome) -> ContainerPullRecord {
    ContainerPullRecord {
        container_name: String::from(container_name),
        image: String::from(image),
        outcome,
    }
}

#[test]
fn format_helpers_pull_cache_and_indented_writer_handle_edge_cases() {
    assert_eq!(
        format_pull_prefix("webapp-db", "docker.io/postgres:16", POD_INDENT, false),
        "  Trying to pull docker.io/postgres:16 (webapp-db)... "
    );
    assert_eq!(
        format_pull_prefix("webapp-db", "docker.io/postgres:16", "", true),
        "Trying to pull docker.io/postgres:16 (webapp-db): "
    );
    assert_eq!(PullOutcome::Failed.spinner_suffix(), "Failed.");
    assert_eq!(PullOutcome::Simulated.spinner_suffix(), "Simulated.");
    assert_eq!(PullOutcome::UpToDate.spinner_suffix(), "Up to date.");
    assert_eq!(PullOutcome::Updated.spinner_suffix(), "Updated.");

    assert_eq!(
        format_pod_label("example-stack", "Example Web Stack"),
        "example-stack (Example Web Stack)"
    );
    assert_eq!(format_pod_label("cache", ""), "cache");
    assert_eq!(format_pod_label("cache", "cache"), "cache");

    assert_eq!(
        format_pod_detail_entry("cache (Redis Cache)", &[], PullOutcome::Updated),
        "cache (Redis Cache)"
    );
    let multi_detail = format_pod_detail_entry(
        "stack (Web Stack)",
        &[
            pull_record("stack-db", "docker.io/db:1", PullOutcome::Updated),
            pull_record("stack-app", "docker.io/app:2", PullOutcome::Updated),
        ],
        PullOutcome::Updated,
    );
    assert_eq!(
        multi_detail,
        "stack (Web Stack): stack-db (docker.io/db:1), stack-app (docker.io/app:2)"
    );

    let wide_utf8 = "ä".repeat(MAX_LOG_MESSAGE_BYTES);
    let clamped_detail = format_pod_detail_entry(
        &wide_utf8,
        &[pull_record("container", &wide_utf8, PullOutcome::Updated)],
        PullOutcome::Updated,
    );
    assert!(clamped_detail.len() <= MAX_LOG_MESSAGE_BYTES);
    assert!(clamped_detail.ends_with('ä'));

    // Odd-offset multi-byte UTF-8 pod label must stop before appending ':' or container fields.
    let mut odd_label = String::from("x");
    odd_label.push_str(&wide_utf8);
    let odd_clamped = format_pod_detail_entry(
        &odd_label,
        &[pull_record(
            "container",
            "alpine:latest",
            PullOutcome::Updated,
        )],
        PullOutcome::Updated,
    );
    assert_eq!(odd_clamped.len(), MAX_LOG_MESSAGE_BYTES - 1);
    assert!(
        odd_clamped.ends_with('ä'),
        "odd-offset clamped pod_label must not append trailing punctuation: {odd_clamped:?}"
    );

    // 4-byte UTF-8 container name that does not fit must not emit ': ' or ' ('.
    let near_limit_label = "a".repeat(MAX_LOG_MESSAGE_BYTES - 4);
    let omitted_name = format_pod_detail_entry(
        &near_limit_label,
        &[pull_record("🔥", "alpine:latest", PullOutcome::Updated)],
        PullOutcome::Updated,
    );
    assert_eq!(omitted_name, near_limit_label);

    // Multi-byte UTF-8 image truncated mid-field must not append a misleading closing ')'.
    let image_limit_label = "a".repeat(MAX_LOG_MESSAGE_BYTES - 9);
    let truncated_image = format_pod_detail_entry(
        &image_limit_label,
        &[
            pull_record("db", "ää", PullOutcome::Updated),
            pull_record("app", "alpine:latest", PullOutcome::Updated),
        ],
        PullOutcome::Updated,
    );
    assert_eq!(truncated_image.len(), MAX_LOG_MESSAGE_BYTES - 1);
    assert!(
        truncated_image.ends_with(": db (ä"),
        "truncated multi-byte image must not close ')' or start next entry: {:?}",
        &truncated_image[truncated_image.len() - 16..]
    );

    let mut wide_summary = UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Pod);
    wide_summary.record_pod(&pod_result(
        "wide",
        &wide_utf8,
        UpdateAction::Reloaded,
        vec![pull_record(
            "wide-container",
            &wide_utf8,
            PullOutcome::Updated,
        )],
    ));
    let mut wide_output = Vec::new();
    wide_summary.write_to(&mut wide_output);
    let wide_text = String::from_utf8(wide_output).unwrap();
    for line in wide_text.lines() {
        assert!(
            line.len() <= MAX_LOG_MESSAGE_BYTES,
            "summary output line exceeded MAX_LOG_MESSAGE_BYTES: len={}",
            line.len()
        );
    }

    let mut cache = PullCache::new();
    cache.record_pull(
        "docker.io/postgres:16",
        &PullResult::new(PullOutcome::Simulated, Some(String::from("sha256:sim"))),
    );
    assert_eq!(cache.get_outcome("docker.io/postgres:16"), None);
    cache.record_pull(
        "docker.io/postgres:16",
        &PullResult::from_outcome(PullOutcome::Updated),
    );
    assert_eq!(
        cache.get_outcome("docker.io/postgres:16"),
        Some(PullOutcome::Updated)
    );
    let mut query_calls = 0_usize;
    let mut query = |_: &str| {
        query_calls += 1;
        Some(String::from("sha256:abc"))
    };
    assert_eq!(
        cache
            .image_id("docker.io/postgres:16", &mut query)
            .as_deref(),
        Some("sha256:abc")
    );
    assert_eq!(
        cache
            .image_id("docker.io/postgres:16", &mut query)
            .as_deref(),
        Some("sha256:abc")
    );
    assert_eq!(query_calls, 1);

    cache.record_pull(
        "docker.io/redis:7",
        &PullResult::new(PullOutcome::UpToDate, Some(String::from("sha256:seeded"))),
    );
    assert_eq!(
        cache
            .image_id("docker.io/redis:7", &mut |_| panic!(
                "seeded image ID must avoid redundant inspect query"
            ))
            .as_deref(),
        Some("sha256:seeded")
    );

    let mut buffer = Vec::new();
    {
        let mut writer = IndentedWriter::new(&mut buffer, POD_INDENT);
        assert_eq!(writer.write(&[]).unwrap(), 0);
        writer.write_all(b"first line\n\nsecond ").unwrap();
        writer.write_all(b"part\nthird\n").unwrap();
        writer.flush().unwrap();
    }
    assert_eq!(
        String::from_utf8(buffer).unwrap(),
        "  first line\n\n  second part\n  third\n"
    );

    let mut cr_buffer = Vec::new();
    {
        let mut writer = IndentedWriter::new(&mut cr_buffer, POD_INDENT);
        writer.write_all(b"step 1\rstep 2\r\n\r\nstep 3\r").unwrap();
        writer.write_all(b"step 4\n").unwrap();
        writer.flush().unwrap();
    }
    assert_eq!(
        String::from_utf8(cr_buffer).unwrap(),
        "  step 1\r  step 2\r\n\r\n  step 3\r  step 4\n"
    );

    // Negative image_id caching (None) must avoid redundant inspect queries.
    let mut miss_calls = 0_usize;
    let mut missing_query = |_: &str| -> Option<String> {
        miss_calls += 1;
        None
    };
    assert_eq!(
        cache.image_id("docker.io/missing:1", &mut missing_query),
        None
    );
    assert_eq!(
        cache.image_id("docker.io/missing:1", &mut missing_query),
        None
    );
    assert_eq!(miss_calls, 1);

    // PullCache enforces MAX_PULL_CACHE_ENTRIES cap on record_pull and image_id without panicking.
    let mut bounded_cache = PullCache::new();
    for index in 0..MAX_PULL_CACHE_ENTRIES {
        bounded_cache.record_pull(
            &format!("docker.io/img:{index}"),
            &PullResult::from_outcome(PullOutcome::UpToDate),
        );
    }
    bounded_cache.record_pull(
        "docker.io/img:overflow",
        &PullResult::from_outcome(PullOutcome::Updated),
    );
    assert_eq!(
        bounded_cache.get_outcome("docker.io/img:0"),
        Some(PullOutcome::UpToDate)
    );
    assert_eq!(bounded_cache.get_outcome("docker.io/img:overflow"), None);

    let mut overflow_queries = 0_usize;
    let mut overflow_query = |_: &str| {
        overflow_queries += 1;
        Some(String::from("sha256:overflow"))
    };
    assert_eq!(
        bounded_cache
            .image_id("docker.io/img:overflow", &mut overflow_query)
            .as_deref(),
        Some("sha256:overflow")
    );
    assert_eq!(
        bounded_cache
            .image_id("docker.io/img:overflow", &mut overflow_query)
            .as_deref(),
        Some("sha256:overflow")
    );
    assert_eq!(
        overflow_queries, 2,
        "uncached overflow entry past MAX_PULL_CACHE_ENTRIES must re-query rather than grow map"
    );

    // Recording PullOutcome::Updated without a post-pull ID must invalidate any stale cached ID.
    let mut stale_queries = 0_usize;
    let mut stale_query = |_: &str| {
        stale_queries += 1;
        Some(format!("sha256:rev-{stale_queries}"))
    };
    assert_eq!(
        cache
            .image_id("docker.io/app:1", &mut stale_query)
            .as_deref(),
        Some("sha256:rev-1")
    );
    cache.record_pull(
        "docker.io/app:1",
        &PullResult::from_outcome(PullOutcome::Updated),
    );
    assert_eq!(
        cache
            .image_id("docker.io/app:1", &mut stale_query)
            .as_deref(),
        Some("sha256:rev-2")
    );
    assert_eq!(stale_queries, 2);

    // IndentedWriter honors the std::io::Write partial-write contract and preserves indent progress.
    let mut broken_sink = BrokenPipeWriter;
    let mut broken = IndentedWriter::new(&mut broken_sink, POD_INDENT);
    assert_eq!(
        broken.write(b"line\n").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );

    let mut partial_sink = FailAfterBytesWriter {
        next_budget: 0,
        remaining: 4,
        written: Vec::new(),
    };
    let mut partial = IndentedWriter::new(&mut partial_sink, POD_INDENT);
    assert_eq!(partial.write(b"hello\nworld\n").unwrap(), 2);
    assert_eq!(
        partial.write(b"llo\nworld\n").unwrap_err().kind(),
        io::ErrorKind::WriteZero
    );
    assert_eq!(partial_sink.written, b"  he");

    let mut multi_sink = FailAfterBytesWriter {
        next_budget: 32,
        remaining: 8,
        written: Vec::new(),
    };
    let payload = b"a\nhello\n";
    {
        let mut multi = IndentedWriter::new(&mut multi_sink, POD_INDENT);
        let first_written = multi.write(payload).unwrap();
        assert_eq!(first_written, 4);
        assert_eq!(
            multi.write(&payload[first_written..]).unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        multi.write_all(&payload[first_written..]).unwrap();
    }
    assert_eq!(multi_sink.written, b"  a\n  hello\n");

    let mut mid_indent_sink = FailAfterBytesWriter {
        next_budget: 16,
        remaining: 1,
        written: Vec::new(),
    };
    {
        let mut mid_indent = IndentedWriter::new(&mut mid_indent_sink, POD_INDENT);
        assert_eq!(
            mid_indent.write(b"hi\n").unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        mid_indent.write_all(b"hi\n").unwrap();
    }
    assert_eq!(mid_indent_sink.written, b"  hi\n");
}

#[test]
fn update_summary_renders_pod_and_container_outcomes_and_reports_failures() {
    let empty_summary = UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Pod);
    assert!(!empty_summary.has_failures());
    let mut empty_output = Vec::new();
    empty_summary.write_to(&mut empty_output);
    assert!(empty_output.is_empty());

    let db_same = pull_record(
        "example-stack-db",
        "docker.io/example/db-server:latest",
        PullOutcome::UpToDate,
    );
    let app_updated = pull_record(
        "example-stack-app",
        "docker.io/example/example-app:latest",
        PullOutcome::Updated,
    );
    let redis_same = pull_record(
        "cache-redis",
        "docker.io/library/redis:7-alpine",
        PullOutcome::UpToDate,
    );
    let nginx_failed = pull_record(
        "proxy-nginx",
        "docker.io/library/nginx:stable-alpine",
        PullOutcome::Failed,
    );

    let mut pod_summary = UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Pod);
    pod_summary.record_pod(&pod_result(
        "example-stack",
        "Example Web Stack",
        UpdateAction::Reloaded,
        vec![db_same.clone(), app_updated.clone()],
    ));
    pod_summary.record_pod(&pod_result(
        "cache",
        "Redis Cache",
        UpdateAction::UpToDate,
        vec![redis_same.clone()],
    ));
    assert!(!pod_summary.has_failures());
    pod_summary.record_pod(&pod_result(
        "proxy",
        "Reverse Proxy",
        UpdateAction::Failed,
        vec![nginx_failed.clone()],
    ));
    assert!(pod_summary.has_failures());
    let mut pod_output = Vec::new();
    pod_summary.write_to(&mut pod_output);
    assert_eq!(
        String::from_utf8(pod_output).unwrap(),
        concat!(
            "\n",
            "Update Summary:\n",
            "  Reloaded (1):\n",
            "    - example-stack (Example Web Stack): example-stack-app (docker.io/example/example-app:latest)\n",
            "\n",
            "  Failed (1):\n",
            "    - proxy (Reverse Proxy): proxy-nginx (docker.io/library/nginx:stable-alpine)\n",
            "\n",
            "  Up to date (1):\n",
            "    - cache (Redis Cache)\n",
            "\n",
            "Checked 3 pods (4 containers): 1 reloaded, 1 up to date, 1 failed.\n",
        )
    );

    let mut container_summary =
        UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Container);
    container_summary.record_container(UpdateAction::Reloaded, &app_updated);
    container_summary.record_container(UpdateAction::UpToDate, &db_same);
    assert!(!container_summary.has_failures());
    container_summary.record_container(UpdateAction::Failed, &nginx_failed);
    assert!(container_summary.has_failures());
    let mut container_output = Vec::new();
    container_summary.write_to(&mut container_output);
    let container_text = String::from_utf8(container_output).unwrap();
    assert!(container_text.contains(
        "  Reloaded (1):\n    - example-stack-app (docker.io/example/example-app:latest)\n"
    ));
    assert!(
        container_text
            .contains("  Failed (1):\n    - proxy-nginx (docker.io/library/nginx:stable-alpine)\n")
    );
    assert!(container_text.contains("  Up to date (1):\n    - example-stack-db\n"));
    assert!(container_text.contains("Checked 3 containers: 1 reloaded, 1 up to date, 1 failed.\n"));

    let mut image_pod_summary = UpdateSummary::new(SummaryKind::ImagePull, SummaryScope::Pod);
    image_pod_summary.record_pod(&pod_result(
        "example-stack",
        "Example Web Stack",
        UpdateAction::Failed,
        vec![
            pull_record(
                "example-stack-db",
                "docker.io/example/db-server:latest",
                PullOutcome::Updated,
            ),
            pull_record(
                "example-stack-app",
                "docker.io/example/example-app:latest",
                PullOutcome::Failed,
            ),
        ],
    ));
    assert!(image_pod_summary.has_failures());
    image_pod_summary.record_pod(&pod_result(
        "cache",
        "Redis Cache",
        UpdateAction::UpToDate,
        vec![redis_same],
    ));
    let mut image_pod_output = Vec::new();
    image_pod_summary.write_to(&mut image_pod_output);
    let image_pod_text = String::from_utf8(image_pod_output).unwrap();
    assert!(
        image_pod_text
            .contains("  Updated (1):\n    - example-stack (Example Web Stack): example-stack-db")
    );
    assert!(
        image_pod_text
            .contains("  Failed (1):\n    - example-stack (Example Web Stack): example-stack-app")
    );
    assert!(image_pod_text.contains("  Up to date (1):\n    - cache (Redis Cache)\n"));
    assert!(
        image_pod_text.contains("Checked 2 pods (3 images): 1 updated, 1 up to date, 1 failed.\n")
    );

    let mut image_container_summary =
        UpdateSummary::new(SummaryKind::ImagePull, SummaryScope::Container);
    image_container_summary.record_container(UpdateAction::UpToDate, &app_updated);
    assert!(!image_container_summary.has_failures());
    let mut image_container_output = Vec::new();
    image_container_summary.write_to(&mut image_container_output);
    let image_container_text = String::from_utf8(image_container_output).unwrap();
    assert!(image_container_text.contains("  Updated (1):\n"));
    assert!(image_container_text.contains("Checked 1 image: 1 updated, 0 up to date, 0 failed.\n"));
}

#[test]
fn update_summary_renders_simulated_footers_and_enforces_bucket_bounds() {
    let simulated_record = pull_record(
        "example-stack-db",
        "docker.io/example/db-server:latest",
        PullOutcome::Simulated,
    );
    let simulated_pod = pod_result(
        "example-stack",
        "Example Web Stack",
        UpdateAction::Simulated,
        vec![simulated_record.clone()],
    );

    for (kind, scope, expected_footer) in [
        (
            SummaryKind::LifecycleUpdate,
            SummaryScope::Pod,
            "Simulated 1 pod (1 container).\n",
        ),
        (
            SummaryKind::ImagePull,
            SummaryScope::Pod,
            "Simulated 1 pod (1 image).\n",
        ),
        (
            SummaryKind::LifecycleUpdate,
            SummaryScope::Container,
            "Simulated 1 container.\n",
        ),
        (
            SummaryKind::ImagePull,
            SummaryScope::Container,
            "Simulated 1 image.\n",
        ),
    ] {
        let mut summary = UpdateSummary::new(kind, scope);
        match scope {
            SummaryScope::Pod => summary.record_pod(&simulated_pod),
            SummaryScope::Container => {
                summary.record_container(UpdateAction::Simulated, &simulated_record);
            }
        }
        assert!(!summary.has_failures());
        let mut output = Vec::new();
        summary.write_to(&mut output);
        let text = String::from_utf8(output).unwrap();
        assert!(
            text.contains("  Simulated (1):\n"),
            "missing Simulated bucket for ({kind:?}, {scope:?}): {text}"
        );
        assert!(
            text.ends_with(expected_footer),
            "unexpected footer for ({kind:?}, {scope:?}): {text}"
        );
    }

    let mut bounded = UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Container);
    for index in 0..(MAX_SUMMARY_ENTRIES + 10) {
        bounded.record_container(
            UpdateAction::UpToDate,
            &pull_record(
                &format!("container-{index}"),
                "docker.io/alpine:latest",
                PullOutcome::UpToDate,
            ),
        );
    }
    let mut bounded_output = Vec::new();
    bounded.write_to(&mut bounded_output);
    let bounded_text = String::from_utf8(bounded_output).unwrap();
    assert!(bounded_text.contains(&format!("  Up to date ({}):\n", MAX_SUMMARY_ENTRIES + 10)));
    assert!(bounded_text.contains(&format!(
        "Checked {} containers: 0 reloaded, {} up to date, 0 failed.\n",
        MAX_SUMMARY_ENTRIES + 10,
        MAX_SUMMARY_ENTRIES + 10,
    )));
    assert_eq!(
        bounded_text
            .lines()
            .filter(|line| line.starts_with("    - container-"))
            .count(),
        MAX_SUMMARY_ENTRIES
    );

    // Reload failure after successful pulls must include 'reload failed' in the Failed bucket.
    let mut reload_failure_summary =
        UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Pod);
    reload_failure_summary.record_pod(&pod_result(
        "webapp",
        "Web App",
        UpdateAction::Failed,
        vec![
            pull_record("webapp-db", "docker.io/postgres:16", PullOutcome::UpToDate),
            pull_record("webapp-app", "docker.io/app:latest", PullOutcome::Updated),
        ],
    ));
    assert!(reload_failure_summary.has_failures());
    let mut reload_failure_output = Vec::new();
    reload_failure_summary.write_to(&mut reload_failure_output);
    let reload_failure_text = String::from_utf8(reload_failure_output).unwrap();
    assert!(
        reload_failure_text.contains("  Failed (1):\n    - webapp (Web App): reload failed\n"),
        "expected reload failure detail in Failed bucket:\n{reload_failure_text}"
    );

    let mut container_reload_failure =
        UpdateSummary::new(SummaryKind::LifecycleUpdate, SummaryScope::Container);
    container_reload_failure.record_container(
        UpdateAction::Failed,
        &pull_record("webapp-app", "docker.io/app:latest", PullOutcome::Updated),
    );
    assert!(container_reload_failure.has_failures());
    let mut container_failure_output = Vec::new();
    container_reload_failure.write_to(&mut container_failure_output);
    let container_failure_text = String::from_utf8(container_failure_output).unwrap();
    assert!(
        container_failure_text.contains("  Failed (1):\n    - webapp-app: reload failed\n"),
        "expected container reload failure detail in Failed bucket:\n{container_failure_text}"
    );
}
