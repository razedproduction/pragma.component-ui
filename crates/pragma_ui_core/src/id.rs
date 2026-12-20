//! The UI's own generational ids and their allocator (DECISIONS.md #37).
//!
//! An id is `{ index: u32, generation: u32 }`: the index names a slot in the owner's SoA tables,
//! the generation tells a live id from a stale one that pointed to the same slot earlier. Ids are
//! `Copy`, `Send` and plain data: they round-trip through [`UiId::to_bits`] for recordings, the
//! inspector and accessibility trees, and an allocator can list its live ids in index order.

use core::fmt;
use core::marker::PhantomData;

use crate::UiError;

mod sealed {
    pub trait Sealed {}
}

/// The common interface of the UI's id types. Sealed: every id type is defined in this crate.
///
/// ```
/// use pragma_ui_core::id::{NodeId, UiId};
///
/// let id = NodeId::from_parts(7, 3);
/// assert_eq!((id.index(), id.generation()), (7, 3));
/// assert_eq!(NodeId::from_bits(id.to_bits()), id);
/// assert_eq!(id.to_string(), "NodeId(7v3)");
/// ```
pub trait UiId:
    sealed::Sealed + Copy + Eq + Ord + core::hash::Hash + fmt::Debug + fmt::Display + Send + Sync
{
    /// The id type's name, for messages.
    const KIND: &'static str;

    /// An id from its slot index and generation.
    fn from_parts(index: u32, generation: u32) -> Self;

    /// The slot index.
    fn index(self) -> u32;

    /// The slot generation.
    fn generation(self) -> u32;

    /// The id packed into 64 bits: the generation in the high half, the index in the low half.
    #[must_use]
    fn to_bits(self) -> u64 {
        (u64::from(self.generation()) << 32) | u64::from(self.index())
    }

    /// The id from [`to_bits`](Self::to_bits). Any value is accepted; whether the id is live is
    /// decided by its owner on use.
    #[must_use]
    fn from_bits(bits: u64) -> Self {
        let index = u32::try_from(bits & u64::from(u32::MAX)).unwrap_or(u32::MAX);
        let generation = u32::try_from(bits >> 32).unwrap_or(u32::MAX);
        Self::from_parts(index, generation)
    }
}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name {
            index: u32,
            generation: u32,
        }

        impl sealed::Sealed for $name {}

        impl UiId for $name {
            const KIND: &'static str = stringify!($name);

            fn from_parts(index: u32, generation: u32) -> Self {
                Self { index, generation }
            }

            fn index(self) -> u32 {
                self.index
            }

            fn generation(self) -> u32 {
                self.generation
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({}v{})", stringify!($name), self.index, self.generation)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(self, f)
            }
        }
    };
}

define_id!(
    /// A node of the UI tree.
    ///
    /// A stale `NodeId` (of a despawned node) never names another node: lookups return `None`
    /// and operations return [`UiError::StaleId`].
    ///
    /// ```
    /// use pragma_ui_core::id::{IdAllocator, NodeId};
    ///
    /// let mut ids = IdAllocator::<NodeId>::new();
    /// let a = ids.allocate()?;
    /// ids.free(a)?;
    /// let b = ids.allocate()?; // the slot is reused with a new generation
    /// assert_ne!(a, b);
    /// assert!(!ids.is_live(a) && ids.is_live(b));
    /// # Ok::<(), pragma_ui_core::UiError>(())
    /// ```
    NodeId
);

define_id!(
    /// A font face added to a UI (`Ui::add_font`, `docs/architecture.md` §9).
    ///
    /// ```
    /// use pragma_ui_core::id::{FontId, UiId};
    ///
    /// let id = FontId::from_parts(0, 1);
    /// assert_eq!(FontId::from_bits(id.to_bits()), id);
    /// ```
    FontId
);

define_id!(
    /// A decoded RGBA image added to a UI (`Ui::add_image`, `docs/architecture.md` §10).
    ///
    /// ```
    /// use pragma_ui_core::id::{ImageId, UiId};
    ///
    /// let id = ImageId::from_parts(2, 1);
    /// assert_eq!(id.index(), 2);
    /// ```
    ImageId
);

define_id!(
    /// A reactive signal in a UI's signal arena.
    SignalId
);

define_id!(
    /// A memoized reactive value in a UI's signal arena.
    MemoId
);

define_id!(
    /// A reactive effect in a UI's signal arena.
    EffectId
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    generation: u32,
    live: bool,
}

/// A generational id allocator modeled on `pragma_core`'s `HandlePool` (DECISIONS.md #37),
/// without values: the owner keeps its data in SoA tables indexed by [`UiId::index`].
///
/// - Growth goes through `try_reserve`: out of memory is [`UiError::OutOfMemory`].
/// - Room in the free list is reserved together with each slot, so [`free`](Self::free) never
///   allocates.
/// - A slot whose generation is exhausted is retired, so a generation never repeats.
/// - Freed slots are reused last-in first-out, so the sequence of ids is a pure function of the
///   sequence of calls (DECISIONS.md #31).
///
/// ```
/// use pragma_ui_core::id::{IdAllocator, NodeId, UiId};
///
/// let mut ids = IdAllocator::<NodeId>::new();
/// let a = ids.allocate()?;
/// let b = ids.allocate()?;
/// let c = ids.allocate()?;
/// ids.free(b)?;
/// assert_eq!(ids.iter().collect::<Vec<_>>(), [a, c]); // live ids in index order
/// assert_eq!(ids.len(), 2);
/// assert!(ids.free(b).unwrap_err().is_stale_id());
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
pub struct IdAllocator<I: UiId> {
    slots: Vec<Slot>,
    free: Vec<u32>,
    len: usize,
    _marker: PhantomData<fn() -> I>,
}

impl<I: UiId> fmt::Debug for IdAllocator<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdAllocator")
            .field("kind", &I::KIND)
            .field("live", &self.len)
            .field("slots", &self.slots.len())
            .finish()
    }
}

impl<I: UiId> Default for IdAllocator<I> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: UiId> IdAllocator<I> {
    /// An empty allocator.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
            _marker: PhantomData,
        }
    }

    /// The number of live ids.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no id is live.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The number of slots ever created: one more than the highest index handed out.
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// A new live id.
    ///
    /// # Errors
    ///
    /// [`UiError::OutOfMemory`] if a new slot cannot be allocated, [`UiError::CapacityExhausted`]
    /// if all `u32` indices are in use.
    pub fn allocate(&mut self) -> Result<I, UiError> {
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                let slots = self.slots.len();
                let index = u32::try_from(slots).map_err(|_| UiError::CapacityExhausted {
                    what: I::KIND,
                    limit: u32::MAX,
                })?;
                let oom = |_| UiError::OutOfMemory { what: I::KIND };
                self.slots.try_reserve(1).map_err(oom)?;
                let free_room = slots.saturating_add(1).saturating_sub(self.free.len());
                self.free.try_reserve(free_room).map_err(oom)?;
                self.slots.push(Slot {
                    generation: 0,
                    live: false,
                });
                index
            }
        };
        let slot = self
            .slots
            .get_mut(usize::try_from(index).unwrap_or(usize::MAX))
            .ok_or(UiError::CapacityExhausted {
                what: I::KIND,
                limit: u32::MAX,
            })?;
        slot.live = true;
        self.len = self.len.saturating_add(1);
        Ok(I::from_parts(index, slot.generation))
    }

    /// Frees a live id; it and all its copies become stale. Never allocates.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] if the id is not live.
    pub fn free(&mut self, id: I) -> Result<(), UiError> {
        let slot = self
            .slots
            .get_mut(usize::try_from(id.index()).unwrap_or(usize::MAX))
            .filter(|s| s.live && s.generation == id.generation())
            .ok_or_else(|| UiError::stale(id))?;
        slot.live = false;
        match slot.generation.checked_add(1) {
            Some(next) => {
                slot.generation = next;
                // Room was reserved when the slot was created, so this push never allocates.
                self.free.push(id.index());
            }
            // Retired forever: the generation would repeat.
            None => slot.generation = u32::MAX,
        }
        self.len = self.len.saturating_sub(1);
        Ok(())
    }

    /// Whether the id is live.
    #[must_use]
    pub fn is_live(&self, id: I) -> bool {
        self.slots
            .get(usize::try_from(id.index()).unwrap_or(usize::MAX))
            .is_some_and(|s| s.live && s.generation == id.generation())
    }

    /// The live id at a slot index, if any.
    #[must_use]
    pub fn live_at(&self, index: u32) -> Option<I> {
        self.slots
            .get(usize::try_from(index).ok()?)
            .filter(|s| s.live)
            .map(|s| I::from_parts(index, s.generation))
    }

    /// The live ids in ascending index order.
    pub fn iter(&self) -> impl Iterator<Item = I> + '_ {
        self.slots
            .iter()
            .zip(0_u32..)
            .filter(|(s, _)| s.live)
            .map(|(s, index)| I::from_parts(index, s.generation))
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn exhausted_generation_retires_slot() {
        let mut ids = IdAllocator::<NodeId>::new();
        let a = ids.allocate().unwrap();
        // Force the slot to the last generation.
        if let Some(s) = ids.slots.get_mut(0) {
            s.generation = u32::MAX;
        }
        let a = NodeId::from_parts(a.index(), u32::MAX);
        ids.free(a).unwrap();
        let b = ids.allocate().unwrap();
        assert_ne!(b.index(), a.index(), "a retired slot is never reused");
        assert!(ids.live_at(0).is_none());
        assert_eq!(ids.live_at(1), Some(b));
    }

    proptest! {
        /// Against a naive oracle (a list of live ids): stale ids are never live, live ids
        /// stay live, iteration lists exactly the live ids in index order, ids never repeat.
        #[test]
        fn matches_naive_model(ops in proptest::collection::vec(any::<(bool, u8)>(), 0..300)) {
            let mut ids = IdAllocator::<NodeId>::new();
            let mut live: Vec<NodeId> = Vec::new();
            let mut ever: Vec<NodeId> = Vec::new();
            for (alloc, pick) in ops {
                if alloc || live.is_empty() {
                    let id = ids.allocate().unwrap();
                    prop_assert!(!ever.contains(&id));
                    ever.push(id);
                    live.push(id);
                } else {
                    let id = live.swap_remove(usize::from(pick) % live.len());
                    ids.free(id).unwrap();
                    prop_assert!(ids.free(id).is_err());
                }
                let mut sorted = live.clone();
                sorted.sort_by_key(|id| id.index());
                prop_assert_eq!(ids.iter().collect::<Vec<_>>(), sorted);
                prop_assert_eq!(ids.len(), live.len());
            }
            for id in &ever {
                prop_assert_eq!(ids.is_live(*id), live.contains(id));
                prop_assert_eq!(NodeId::from_bits(id.to_bits()), *id);
            }
        }
    }
}
