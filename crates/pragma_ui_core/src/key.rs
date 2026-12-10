//! Node keys and key paths (DECISIONS.md #37).
//!
//! Ids change when a screen is rebuilt; keys do not. A node may carry a [`NodeKey`] — an integer
//! or a static name — unique among its siblings, and is then addressable by a [`KeyPath`] such as
//! `main_menu/buttons/play`: from commands, tests, the inspector and warnings.
//!
//! In the text form, a segment is a name, or `#` followed by decimal digits for an integer key:
//! `inventory/slots/#12`. Names are non-empty and contain neither `/` nor a leading `#`.

use core::fmt;

use crate::UiError;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Repr {
    Int(u64),
    Name(&'static str),
}

/// The key of a node among its siblings: an integer or a static name.
///
/// ```
/// use pragma_ui_core::key::NodeKey;
///
/// let play = NodeKey::name("play");
/// let slot = NodeKey::int(12);
/// assert_eq!(play.to_string(), "play");
/// assert_eq!(slot.to_string(), "#12");
/// assert!(play.matches("play") && slot.matches("#12") && !slot.matches("12"));
/// assert_eq!(NodeKey::from("play"), play);
/// assert!(NodeKey::name("a/b").validate().is_err());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey(Repr);

impl NodeKey {
    /// An integer key (rows of a list, slots of an inventory).
    #[must_use]
    pub const fn int(v: u64) -> Self {
        Self(Repr::Int(v))
    }

    /// A named key. It is checked when given to a node: see [`validate`](Self::validate).
    #[must_use]
    pub const fn name(name: &'static str) -> Self {
        Self(Repr::Name(name))
    }

    /// The integer, if this is an integer key.
    #[must_use]
    pub const fn as_int(self) -> Option<u64> {
        match self.0 {
            Repr::Int(v) => Some(v),
            Repr::Name(_) => None,
        }
    }

    /// The name, if this is a named key.
    #[must_use]
    pub const fn as_name(self) -> Option<&'static str> {
        match self.0 {
            Repr::Int(_) => None,
            Repr::Name(n) => Some(n),
        }
    }

    /// Checks that the key can appear in a key path.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidKey`] for an empty name, a name with `/` or a leading `#`.
    pub fn validate(self) -> Result<(), UiError> {
        match self.0 {
            Repr::Int(_) => Ok(()),
            Repr::Name(n) => validate_name(n),
        }
    }

    /// Whether the key is the text segment `segment` of a key path.
    #[must_use]
    pub fn matches(self, segment: &str) -> bool {
        match (self.0, segment.strip_prefix('#')) {
            (Repr::Int(v), Some(digits)) => parse_int(digits) == Some(v),
            (Repr::Name(n), None) => n == segment,
            _ => false,
        }
    }
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeKey({self})")
    }
}

impl fmt::Display for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Repr::Int(v) => write!(f, "#{v}"),
            Repr::Name(n) => f.write_str(n),
        }
    }
}

impl From<u64> for NodeKey {
    fn from(v: u64) -> Self {
        Self::int(v)
    }
}

impl From<&'static str> for NodeKey {
    fn from(name: &'static str) -> Self {
        Self::name(name)
    }
}

fn validate_name(n: &str) -> Result<(), UiError> {
    if n.is_empty() {
        Err(UiError::InvalidKey {
            reason: "a key name is empty",
        })
    } else if n.contains('/') {
        Err(UiError::InvalidKey {
            reason: "a key name contains `/`",
        })
    } else if n.starts_with('#') {
        Err(UiError::InvalidKey {
            reason: "a key name starts with `#`",
        })
    } else {
        Ok(())
    }
}

/// Decimal digits only (no sign, no spaces) into a `u64`.
fn parse_int(digits: &str) -> Option<u64> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The keys from a root to a node: `main_menu/buttons/play`.
///
/// ```
/// use pragma_ui_core::key::{KeyPath, NodeKey};
///
/// let path = KeyPath::parse("inventory/slots/#12")?;
/// assert_eq!(path.keys(), [NodeKey::name("inventory"), NodeKey::name("slots"), NodeKey::int(12)]);
/// assert_eq!(path.to_string(), "inventory/slots/#12");
/// assert!(KeyPath::parse("a//b").is_err());
/// let built = KeyPath::new().child("inventory").child("slots").child(12_u64);
/// assert_eq!(built, path);
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyPath {
    keys: Vec<NodeKey>,
}

impl KeyPath {
    /// The empty path.
    #[must_use]
    pub const fn new() -> Self {
        Self { keys: Vec::new() }
    }

    /// A path from its keys, root first.
    #[must_use]
    pub fn from_keys(keys: impl IntoIterator<Item = NodeKey>) -> Self {
        Self {
            keys: keys.into_iter().collect(),
        }
    }

    /// Parses the text form. The names borrow from `text`, which is why it is `'static`; to look
    /// a node up by a runtime string, pass the string to the tree's `find` directly.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidKey`] for an empty path or segment, or a `#` segment that is not a
    /// decimal `u64`.
    pub fn parse(text: &'static str) -> Result<Self, UiError> {
        if text.is_empty() {
            return Err(UiError::InvalidKey {
                reason: "an empty key path",
            });
        }
        let mut keys = Vec::new();
        for segment in text.split('/') {
            let key = match segment.strip_prefix('#') {
                Some(digits) => NodeKey::int(parse_int(digits).ok_or(UiError::InvalidKey {
                    reason: "a `#` segment is not a decimal u64",
                })?),
                None => {
                    validate_name(segment)?;
                    NodeKey::name(segment)
                }
            };
            keys.try_reserve(1)
                .map_err(|_| UiError::OutOfMemory { what: "KeyPath" })?;
            keys.push(key);
        }
        Ok(Self { keys })
    }

    /// The path extended by one key.
    #[must_use]
    pub fn child(mut self, key: impl Into<NodeKey>) -> Self {
        self.keys.push(key.into());
        self
    }

    /// Appends a key.
    pub fn push(&mut self, key: NodeKey) {
        self.keys.push(key);
    }

    /// The keys, root first.
    #[must_use]
    pub fn keys(&self) -> &[NodeKey] {
        &self.keys
    }

    /// The number of keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the path has no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

impl fmt::Debug for KeyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyPath({self})")
    }
}

impl fmt::Display for KeyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, key) in self.keys.iter().enumerate() {
            if i > 0 {
                f.write_str("/")?;
            }
            fmt::Display::fmt(key, f)?;
        }
        Ok(())
    }
}

impl FromIterator<NodeKey> for KeyPath {
    fn from_iter<T: IntoIterator<Item = NodeKey>>(iter: T) -> Self {
        Self::from_keys(iter)
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_malformed() {
        for bad in [
            "",
            "/",
            "a/",
            "/a",
            "a/#",
            "a/#x",
            "a/#-1",
            "#99999999999999999999999",
        ] {
            assert!(KeyPath::parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(KeyPath::parse("#0").unwrap().keys(), [NodeKey::int(0)]);
    }

    #[test]
    fn display_round_trips() {
        let p = KeyPath::parse("menu/#3/ok").unwrap();
        assert_eq!(p.to_string(), "menu/#3/ok");
        assert!(NodeKey::int(3).matches("#3"));
        assert!(!NodeKey::int(3).matches("#03x"));
        assert!(!NodeKey::name("ok").matches("#ok"));
    }
}
