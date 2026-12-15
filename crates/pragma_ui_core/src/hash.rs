//! A stable hash for replays and determinism checks (DECISIONS.md #31, #53).
//!
//! `std`'s hashers are randomly seeded or unspecified across versions; mesh hashes, tree hashes
//! and report hashes must instead be equal on every run, platform and worker count. This is
//! 64-bit FNV-1a over values written in little-endian, with floats hashed by their bits.

/// 64-bit FNV-1a with explicit little-endian writes.
///
/// ```
/// use pragma_ui_core::hash::StableHasher;
///
/// let mut h = StableHasher::new();
/// h.write_u32(7);
/// h.write_f32(1.5);
/// h.write_bytes(b"menu");
/// let a = h.finish();
///
/// let mut h = StableHasher::new();
/// h.write_u32(7);
/// h.write_f32(1.5);
/// h.write_bytes(b"menu");
/// assert_eq!(a, h.finish());
/// assert_eq!(StableHasher::new().finish(), 0xcbf2_9ce4_8422_2325); // the FNV offset basis
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StableHasher(u64);

impl Default for StableHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl StableHasher {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    /// A hasher in its initial state.
    #[must_use]
    pub const fn new() -> Self {
        Self(Self::OFFSET)
    }

    /// Hashes bytes.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(Self::PRIME);
        }
    }

    /// Hashes a byte.
    pub fn write_u8(&mut self, v: u8) {
        self.write_bytes(&[v]);
    }

    /// Hashes a `u32` (little-endian).
    pub fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    /// Hashes a `u64` (little-endian).
    pub fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    /// Hashes an `f32` by its bits (so `-0.0` and `0.0` differ, and every NaN is its own).
    pub fn write_f32(&mut self, v: f32) {
        self.write_u32(v.to_bits());
    }

    /// Hashes an `f64` by its bits.
    pub fn write_f64(&mut self, v: f64) {
        self.write_u64(v.to_bits());
    }

    /// Hashes a string, prefixed by its length so that `("ab", "c")` and `("a", "bc")` differ.
    pub fn write_str(&mut self, s: &str) {
        self.write_u64(u64::try_from(s.len()).unwrap_or(u64::MAX));
        self.write_bytes(s.as_bytes());
    }

    /// The hash.
    #[must_use]
    pub const fn finish(&self) -> u64 {
        self.0
    }
}

impl core::hash::Hasher for StableHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.write_bytes(bytes);
    }
}

/// A `BuildHasher` of [`StableHasher`]s, for hash maps whose behavior must not depend on a
/// random seed (DECISIONS.md #31).
///
/// ```
/// use std::collections::HashMap;
/// use pragma_ui_core::hash::StableBuildHasher;
///
/// let mut m: HashMap<u32, &str, StableBuildHasher> = HashMap::default();
/// m.insert(1, "one");
/// assert_eq!(m.get(&1), Some(&"one"));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StableBuildHasher;

impl core::hash::BuildHasher for StableBuildHasher {
    type Hasher = StableHasher;

    fn build_hasher(&self) -> StableHasher {
        StableHasher::new()
    }
}

/// The stable hash of one value through its `Hash` implementation.
///
/// ```
/// use pragma_ui_core::hash::stable_hash;
///
/// assert_eq!(stable_hash(&"abc"), stable_hash(&"abc"));
/// ```
#[must_use]
pub fn stable_hash<T: core::hash::Hash + ?Sized>(value: &T) -> u64 {
    let mut h = StableHasher::new();
    value.hash(&mut h);
    h.0
}
