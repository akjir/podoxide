// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Stefan Stark

//! Bounded collection pre-allocation helpers.

/// Maximum initial capacity pre-allocated for dynamically sized collections.
pub const MAX_COLLECTION_PREALLOC: usize = 1024;

/// Returns `requested` clamped to `maximum` for bounded collection pre-allocation.
#[inline]
#[must_use]
pub const fn bounded_capacity(requested: usize, maximum: usize) -> usize {
    if requested < maximum {
        requested
    } else {
        maximum
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_COLLECTION_PREALLOC, bounded_capacity};

    #[test]
    fn bounded_capacity_clamps_to_maximum() {
        assert_eq!(bounded_capacity(0, MAX_COLLECTION_PREALLOC), 0);
        assert_eq!(bounded_capacity(16, MAX_COLLECTION_PREALLOC), 16);
        assert_eq!(
            bounded_capacity(MAX_COLLECTION_PREALLOC, MAX_COLLECTION_PREALLOC),
            MAX_COLLECTION_PREALLOC
        );
        assert_eq!(
            bounded_capacity(MAX_COLLECTION_PREALLOC + 500, MAX_COLLECTION_PREALLOC),
            MAX_COLLECTION_PREALLOC
        );
    }
}
