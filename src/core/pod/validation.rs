// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Pure pod identifier, publish specification, and pod option validation.

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::error::{RecipeError, RecipeErrorKind};
use crate::utilities::option::{self, OptionTarget};
use crate::utilities::string;
use super::Pod;

/// Evaluates whether `value` is a valid host bind specification (`<port[-port]>` or `<ip>:[<port[-port]>]`).
#[must_use]
pub(crate) fn is_valid_host_bind_spec(value: &str) -> bool {
    if !string::is_valid_token(value) {
        return false;
    }
    if let Some((ip_part, port_part)) = value.rsplit_once(':') {
        return is_valid_host_ip(ip_part)
            && (port_part.is_empty() || is_valid_port_or_range(port_part));
    }
    is_valid_port_or_range(value)
}

/// Evaluates whether `value` is a numeric port (`1..=65535`) or ascending port range (`<start>-<end>` with `start <= end`).
#[must_use]
pub(crate) fn is_valid_port_or_range(value: &str) -> bool {
    if let Some((start, end)) = value.split_once('-') {
        return matches!(
            (string::parse_valid_port(start), string::parse_valid_port(end)),
            (Some(start_port), Some(end_port)) if start_port <= end_port
        );
    }
    string::parse_valid_port(value).is_some()
}

/// Evaluates whether `endpoint` is a valid publish endpoint without a `/<proto>` suffix.
#[must_use]
pub(crate) fn is_valid_publish_endpoint(endpoint: &str) -> bool {
    if !string::is_valid_token(endpoint) || endpoint.contains('/') {
        return false;
    }
    if let Some((host_part, container_port)) = endpoint.rsplit_once(':') {
        return is_valid_host_bind_spec(host_part) && is_valid_port_or_range(container_port);
    }
    is_valid_port_or_range(endpoint)
}

/// Normalizes a case-insensitive publish protocol (`TCP` or `UDP`) to uppercase.
#[must_use]
pub(crate) fn normalize_protocol(value: &str) -> Option<&'static str> {
    if value.eq_ignore_ascii_case("TCP") {
        return Some("TCP");
    }
    if value.eq_ignore_ascii_case("UDP") {
        return Some("UDP");
    }
    None
}

/// Validates a full `--publish` specification and normalizes any `/<proto>` suffix to uppercase.
#[must_use]
pub(crate) fn normalize_publish_spec(spec: &str) -> Option<String> {
    if !string::is_valid_token(spec) {
        return None;
    }
    if let Some((endpoint, raw_protocol)) = spec.split_once('/') {
        let protocol = normalize_protocol(raw_protocol)?;
        if !is_valid_publish_endpoint(endpoint) {
            return None;
        }
        return Some(format!("{endpoint}/{protocol}"));
    }
    is_valid_publish_endpoint(spec).then(|| spec.to_owned())
}

/// Validates that `pod.id` is a well-formed non-empty Podman pod name.
pub(crate) fn validate_pod_id(pod: &Pod) -> Result<(), RecipeError> {
    if !string::is_valid_pod_or_container_name(&pod.id) {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidPodId,
            pod.line,
            &pod.id,
        ));
    }
    Ok(())
}

/// Validates that `options` forms a structurally valid pod option sequence without Podoxide-managed flag overrides.
pub(crate) fn validate_pod_options(options: &[String], line: usize) -> Result<(), RecipeError> {
    if let Some(invalid_index) = option::find_invalid_option_index(options, OptionTarget::Pod)
        && let Some(option) = options.get(invalid_index)
    {
        return Err(RecipeError::at_line_or_none(
            RecipeErrorKind::InvalidOption,
            line,
            option,
        ));
    }
    Ok(())
}

/// Validates that every `publish` entry is a well-formed Podman `--publish` specification.
pub(crate) fn validate_pod_publish(publish: &[String], line: usize) -> Result<(), RecipeError> {
    for entry in publish {
        if !is_valid_publish_spec(entry) {
            return Err(RecipeError::at_line_or_none(
                RecipeErrorKind::InvalidPublish,
                line,
                entry,
            ));
        }
    }
    Ok(())
}

/// Evaluates whether `value` is a valid IPv4 literal or bracketed IPv6 literal (`[addr]`).
#[must_use]
fn is_valid_host_ip(value: &str) -> bool {
    if let Some(ipv6) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return ipv6.parse::<Ipv6Addr>().is_ok();
    }
    value.parse::<Ipv4Addr>().is_ok()
}

/// Evaluates whether `spec` is a complete Podman `--publish` specification string.
#[must_use]
fn is_valid_publish_spec(spec: &str) -> bool {
    if !string::is_valid_token(spec) {
        return false;
    }
    if let Some((endpoint, protocol)) = spec.split_once('/') {
        return normalize_protocol(protocol).is_some() && is_valid_publish_endpoint(endpoint);
    }
    is_valid_publish_endpoint(spec)
}
