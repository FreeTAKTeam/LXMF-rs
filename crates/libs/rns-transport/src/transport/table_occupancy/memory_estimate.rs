//! Byte estimates for transport tables (issue #709).
//!
//! These are estimates, not allocator measurements: they count the slots a
//! container has allocated times the element size, plus hashbrown control
//! bytes or B-tree node overhead. Heap memory owned *by* the elements (a
//! packet's payload `Vec`, for example) is added only where noted.

/// Control-byte group padding hashbrown appends to every non-empty table
/// (`Group::WIDTH` on SSE2 targets; 8 on the portable fallback).
const HASHBROWN_GROUP_WIDTH: usize = 16;

/// Estimated bytes allocated by a `HashMap`/`HashSet` whose `capacity()`
/// reports `capacity` and whose entries are `T` (a `(K, V)` tuple for maps).
pub(crate) fn hash_table_bytes<T>(capacity: usize) -> usize {
    if capacity == 0 {
        return 0;
    }
    // Inverse of hashbrown's bucket_mask_to_capacity: tables below 8 buckets
    // report `buckets - 1`, larger ones `buckets * 7 / 8`.
    let buckets = if capacity < 8 {
        (capacity + 1).next_power_of_two()
    } else {
        (capacity.saturating_mul(8) / 7).next_power_of_two()
    };
    buckets.saturating_mul(std::mem::size_of::<T>() + 1).saturating_add(HASHBROWN_GROUP_WIDTH)
}

/// Estimated bytes for `len` `(K, V)` entries in a `BTreeMap`: leaf nodes hold
/// up to 11 entries and are on average about two thirds full after random
/// inserts, so charge each entry 3/2 of its key and value size.
pub(crate) fn btree_bytes<K, V>(len: usize) -> usize {
    len.saturating_mul(std::mem::size_of::<K>() + std::mem::size_of::<V>()).saturating_mul(3) / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_table_estimate_matches_hashbrown_bucket_counts() {
        let mut set = std::collections::HashSet::<[u8; 32]>::new();
        assert_eq!(hash_table_bytes::<[u8; 32]>(set.capacity()), 0);
        set.insert([0; 32]);
        // 4 buckets of 33 bytes plus the group padding.
        assert_eq!(hash_table_bytes::<[u8; 32]>(set.capacity()), 4 * 33 + 16);
        set.reserve(500_001);
        assert_eq!(hash_table_bytes::<[u8; 32]>(set.capacity()), (1 << 20) * 33 + 16);
        assert_eq!(hash_table_bytes::<[u8; 32]>(7), 8 * 33 + 16);
        assert_eq!(hash_table_bytes::<[u8; 32]>(14), 16 * 33 + 16);
    }
}
