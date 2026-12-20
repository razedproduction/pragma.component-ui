//! Reactive state: signals, memos and effects owned by UI nodes.

use core::any::{Any, TypeId};
use core::fmt;
use core::marker::PhantomData;

use crate::core::UiError;
use crate::core::id::{EffectId, IdAllocator, MemoId, NodeId, SignalId, UiId};

/// A dependency of a memo or effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReactiveDependency {
    /// A signal dependency.
    Signal(SignalId),
    /// A memo dependency.
    Memo(MemoId),
}

/// A stopped reactive flush.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReactiveFlushError {
    /// Feedback or effects exceeded the configured settle limit.
    SettleLimit {
        /// One signal that remained pending.
        signal: SignalId,
        /// The configured pass limit.
        limit: usize,
    },
    /// A reactive effect failed.
    Effect(UiError),
}

type MemoCompute = dyn Fn(&ReactiveRuntime) -> Option<Box<dyn Any + Send>> + Send;
type EffectRun = dyn Fn(&mut ReactiveRuntime) -> Result<(), UiError> + Send;

/// A copyable, generational handle to a typed signal.
#[derive(Debug)]
pub struct Signal<T: Send + 'static> {
    id: SignalId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: Send + 'static> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + 'static> Copy for Signal<T> {}

impl<T: Send + 'static> Signal<T> {
    pub(crate) const fn from_id(id: SignalId) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// The signal's packed generational id.
    #[must_use]
    pub const fn id(self) -> SignalId {
        self.id
    }

    /// Reads the current value from the UI.
    #[must_use]
    pub fn get(self, ui: &crate::Ui) -> Option<T>
    where
        T: Clone,
    {
        ui.reactive.signal_value(self.id)
    }

    /// Queues one value for the next batched reactive flush.
    ///
    /// # Errors
    ///
    /// Returns [`UiError::StaleId`] or a type mismatch through the runtime.
    pub fn set(self, ui: &mut crate::Ui, value: T) -> Result<(), UiError> {
        ui.reactive.set_signal(self.id, value)
    }
}

/// A copyable, generational handle to a typed memo.
#[derive(Debug)]
pub struct Memo<T: Send + 'static> {
    id: MemoId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: Send + 'static> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + 'static> Copy for Memo<T> {}

impl<T: Send + 'static> Memo<T> {
    pub(crate) const fn from_id(id: MemoId) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// The memo's packed generational id.
    #[must_use]
    pub const fn id(self) -> MemoId {
        self.id
    }

    /// Reads the memo's current value from the UI.
    #[must_use]
    pub fn get(self, ui: &crate::Ui) -> Option<T>
    where
        T: Clone,
    {
        ui.reactive.memo_value(self.id)
    }
}

/// A copyable, generational handle to a reactive effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Effect {
    id: EffectId,
}

impl Effect {
    pub(crate) const fn from_id(id: EffectId) -> Self {
        Self { id }
    }

    /// The effect's packed generational id.
    #[must_use]
    pub const fn id(self) -> EffectId {
        self.id
    }
}

struct SignalSlot {
    owner: Option<NodeId>,
    value: Box<dyn Any + Send>,
    type_id: TypeId,
    dirty: bool,
}

struct MemoSlot {
    id: MemoId,
    owner: Option<NodeId>,
    deps: Vec<ReactiveDependency>,
    value: Option<Box<dyn Any + Send>>,
    type_id: TypeId,
    compute: Box<MemoCompute>,
    dirty: bool,
}

struct EffectSlot {
    owner: Option<NodeId>,
    deps: Vec<ReactiveDependency>,
    run: Box<EffectRun>,
    dirty: bool,
    quarantined: bool,
}

/// The UI-owned arena of reactive state.
#[derive(Default)]
pub struct ReactiveRuntime {
    signals: Vec<Option<SignalSlot>>,
    signal_ids: IdAllocator<SignalId>,
    memos: Vec<Option<MemoSlot>>,
    memo_ids: IdAllocator<MemoId>,
    effects: Vec<Option<EffectSlot>>,
    effect_ids: IdAllocator<EffectId>,
    pending: Vec<(SignalId, Box<dyn Any + Send>)>,
    changed: Vec<NodeId>,
    last_written: Option<SignalId>,
}

impl fmt::Debug for ReactiveRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReactiveRuntime")
            .field("signals", &self.signals.len())
            .field("memos", &self.memos.len())
            .field("effects", &self.effects.len())
            .field("pending", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl ReactiveRuntime {
    /// Whether signal writes or memo/effect work are pending.
    pub fn is_dirty(&self) -> bool {
        !self.pending.is_empty()
            || self
                .memos
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|s| s.dirty))
            || self
                .effects
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|s| s.dirty))
    }

    pub(crate) fn signal_owner(&self, id: SignalId) -> Option<NodeId> {
        self.signals
            .get(id.index() as usize)
            .and_then(Option::as_ref)
            .filter(|_| self.signal_ids.is_live(id))
            .and_then(|slot| slot.owner)
    }

    pub(crate) fn signal<T: Clone + Send + 'static>(
        &mut self,
        owner: Option<NodeId>,
        value: T,
    ) -> Result<Signal<T>, UiError> {
        let id = self
            .signal_ids
            .allocate()
            .map_err(|_| UiError::out_of_memory("a reactive signal"))?;
        let slot = node_slot(&mut self.signals, id.index())?;
        *slot = Some(SignalSlot {
            owner,
            value: Box::new(value),
            type_id: TypeId::of::<T>(),
            dirty: false,
        });
        Ok(Signal::from_id(id))
    }

    pub(crate) fn memo<T: Clone + Send + 'static>(
        &mut self,
        owner: Option<NodeId>,
        deps: &[ReactiveDependency],
        compute: impl Fn(&ReactiveRuntime) -> Option<T> + Send + 'static,
    ) -> Result<Memo<T>, UiError> {
        let id = self
            .memo_ids
            .allocate()
            .map_err(|_| UiError::out_of_memory("a reactive memo"))?;
        let mut deps_owned = Vec::new();
        deps_owned
            .try_reserve(deps.len())
            .map_err(|_| UiError::out_of_memory("reactive memo dependencies"))?;
        deps_owned.extend_from_slice(deps);
        let compute: Box<MemoCompute> = Box::new(move |runtime| {
            compute(runtime).map(|value| Box::new(value) as Box<dyn Any + Send>)
        });
        let slot = node_slot(&mut self.memos, id.index())?;
        *slot = Some(MemoSlot {
            id,
            owner,
            deps: deps_owned,
            value: None,
            type_id: TypeId::of::<T>(),
            compute,
            dirty: true,
        });
        Ok(Memo::from_id(id))
    }

    pub(crate) fn effect(
        &mut self,
        owner: Option<NodeId>,
        deps: &[ReactiveDependency],
        run: impl Fn(&mut ReactiveRuntime) -> Result<(), UiError> + Send + 'static,
    ) -> Result<Effect, UiError> {
        let id = self
            .effect_ids
            .allocate()
            .map_err(|_| UiError::out_of_memory("a reactive effect"))?;
        let mut deps_owned = Vec::new();
        deps_owned
            .try_reserve(deps.len())
            .map_err(|_| UiError::out_of_memory("reactive effect dependencies"))?;
        deps_owned.extend_from_slice(deps);
        let slot = node_slot(&mut self.effects, id.index())?;
        *slot = Some(EffectSlot {
            owner,
            deps: deps_owned,
            run: Box::new(run),
            dirty: true,
            quarantined: false,
        });
        Ok(Effect::from_id(id))
    }

    /// Reads a typed signal value from its generational id.
    pub fn signal_value<T: Clone + Send + 'static>(&self, id: SignalId) -> Option<T> {
        let slot = self.signals.get(id.index() as usize)?.as_ref()?;
        if !self.signal_ids.is_live(id) || slot.type_id != TypeId::of::<T>() {
            return None;
        }
        slot.value.downcast_ref::<T>().cloned()
    }

    /// Reads a typed memo value from its generational id.
    pub fn memo_value<T: Clone + Send + 'static>(&self, id: MemoId) -> Option<T> {
        let slot = self.memos.get(id.index() as usize)?.as_ref()?;
        if !self.memo_ids.is_live(id) || slot.type_id != TypeId::of::<T>() {
            return None;
        }
        slot.value.as_ref()?.downcast_ref::<T>().cloned()
    }

    /// Queues a typed signal value for the next batched flush.
    pub fn set_signal<T: Send + 'static>(&mut self, id: SignalId, value: T) -> Result<(), UiError> {
        let slot = self
            .signals
            .get(id.index() as usize)
            .and_then(Option::as_ref);
        let Some(slot) = slot else {
            return Err(UiError::stale(id));
        };
        if !self.signal_ids.is_live(id) || slot.type_id != TypeId::of::<T>() {
            return Err(UiError::stale(id));
        }
        self.pending
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("batched reactive writes"))?;
        self.pending.push((id, Box::new(value)));
        self.last_written = Some(id);
        Ok(())
    }

    pub(crate) fn validate_signal_value(
        &self,
        id: SignalId,
        type_id: TypeId,
    ) -> Result<(), UiError> {
        let slot = self
            .signals
            .get(id.index() as usize)
            .and_then(Option::as_ref);
        let Some(slot) = slot else {
            return Err(UiError::stale(id));
        };
        if !self.signal_ids.is_live(id) || slot.type_id != type_id {
            return Err(UiError::stale(id));
        }
        Ok(())
    }

    pub(crate) fn set_signal_box(
        &mut self,
        id: SignalId,
        value: Box<dyn Any + Send>,
    ) -> Result<(), UiError> {
        let type_id = value.as_ref().type_id();
        self.validate_signal_value(id, type_id)?;
        self.pending
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("batched reactive writes"))?;
        self.pending.push((id, value));
        self.last_written = Some(id);
        Ok(())
    }

    pub(crate) fn reserve_signal_writes(&mut self, count: usize) -> Result<(), UiError> {
        self.pending
            .try_reserve(count)
            .map_err(|_| UiError::out_of_memory("batched reactive writes"))
    }

    pub(crate) fn flush(&mut self, settle_limit: usize) -> Result<usize, ReactiveFlushError> {
        let mut settles = 0usize;
        while settles < settle_limit {
            if self.pending.is_empty()
                && !self
                    .memos
                    .iter()
                    .any(|slot| slot.as_ref().is_some_and(|s| s.dirty))
                && !self
                    .effects
                    .iter()
                    .any(|slot| slot.as_ref().is_some_and(|s| s.dirty))
            {
                break;
            }
            let pending = core::mem::take(&mut self.pending);
            for (id, value) in pending {
                let Some(slot) = self
                    .signals
                    .get_mut(id.index() as usize)
                    .and_then(Option::as_mut)
                else {
                    continue;
                };
                slot.value = value;
                slot.dirty = true;
                if let Some(owner) = slot.owner {
                    self.changed.try_reserve(1).ok();
                    if !self.changed.contains(&owner) {
                        self.changed.push(owner);
                    }
                }
                self.mark_dependents(ReactiveDependency::Signal(id));
            }

            for _depth in 0..self.memos.len() {
                let mut recomputed = false;
                for index in 0..self.memos.len() {
                    let ready =
                        self.memos
                            .get(index)
                            .and_then(Option::as_ref)
                            .is_some_and(|slot| {
                                slot.dirty
                                    && slot.deps.iter().all(|dep| match dep {
                                        ReactiveDependency::Memo(id) => self
                                            .memos
                                            .get(id.index() as usize)
                                            .and_then(Option::as_ref)
                                            .is_none_or(|dependency| !dependency.dirty),
                                        ReactiveDependency::Signal(_) => true,
                                    })
                            });
                    if !ready {
                        continue;
                    }
                    let Some(mut slot) = self.memos.get_mut(index).and_then(Option::take) else {
                        continue;
                    };
                    let owner = slot.owner;
                    let value = (slot.compute)(self);
                    let memo_id = slot.id;
                    if let Some(value) = value {
                        slot.value = Some(value);
                    }
                    slot.dirty = false;
                    self.mark_dependents(ReactiveDependency::Memo(memo_id));
                    if let Some(owner) = owner {
                        self.changed.try_reserve(1).ok();
                        if !self.changed.contains(&owner) {
                            self.changed.push(owner);
                        }
                    }
                    if let Some(target) = self.memos.get_mut(index) {
                        *target = Some(slot);
                    }
                    recomputed = true;
                }
                if !recomputed {
                    break;
                }
            }

            for index in 0..self.effects.len() {
                let dirty = self
                    .effects
                    .get(index)
                    .and_then(Option::as_ref)
                    .is_some_and(|slot| slot.dirty && !slot.quarantined);
                if dirty {
                    let Some(mut slot) = self.effects.get_mut(index).and_then(Option::take) else {
                        continue;
                    };
                    slot.dirty = false;
                    let result = (slot.run)(self);
                    if let Err(error) = result {
                        slot.quarantined = true;
                        if let Some(target) = self.effects.get_mut(index) {
                            *target = Some(slot);
                        }
                        return Err(ReactiveFlushError::Effect(error));
                    }
                    if let Some(target) = self.effects.get_mut(index) {
                        *target = Some(slot);
                    }
                }
            }
            settles = settles.saturating_add(1);
        }
        if (!self.pending.is_empty()
            || self
                .memos
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|s| s.dirty))
            || self
                .effects
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|s| s.dirty)))
            && let Some(signal) = self
                .pending
                .first()
                .map(|(id, _)| *id)
                .or(self.last_written)
        {
            return Err(ReactiveFlushError::SettleLimit {
                signal,
                limit: settle_limit,
            });
        }
        self.last_written = None;
        Ok(settles)
    }

    fn mark_dependents(&mut self, dependency: ReactiveDependency) {
        for slot in self.memos.iter_mut().filter_map(Option::as_mut) {
            if slot.deps.contains(&dependency) {
                slot.dirty = true;
            }
        }
        for slot in self.effects.iter_mut().filter_map(Option::as_mut) {
            if slot.deps.contains(&dependency) {
                slot.dirty = true;
            }
        }
    }

    pub(crate) fn take_changed(&mut self) -> Vec<NodeId> {
        core::mem::take(&mut self.changed)
    }

    pub(crate) fn dispose_owner(&mut self, owner: NodeId) {
        let ids: Vec<SignalId> = self
            .signal_ids
            .iter()
            .filter(|id| {
                self.signals
                    .get(id.index() as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|slot| slot.owner == Some(owner))
            })
            .collect();
        for id in ids {
            if let Some(slot) = self.signals.get_mut(id.index() as usize) {
                *slot = None;
            }
            let _ = self.signal_ids.free(id);
        }
        let ids: Vec<MemoId> = self
            .memo_ids
            .iter()
            .filter(|id| {
                self.memos
                    .get(id.index() as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|slot| slot.owner == Some(owner))
            })
            .collect();
        for id in ids {
            if let Some(slot) = self.memos.get_mut(id.index() as usize) {
                *slot = None;
            }
            let _ = self.memo_ids.free(id);
        }
        let ids: Vec<EffectId> = self
            .effect_ids
            .iter()
            .filter(|id| {
                self.effects
                    .get(id.index() as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|slot| slot.owner == Some(owner))
            })
            .collect();
        for id in ids {
            if let Some(slot) = self.effects.get_mut(id.index() as usize) {
                *slot = None;
            }
            let _ = self.effect_ids.free(id);
        }
    }
}

fn node_slot<T>(slots: &mut Vec<Option<T>>, index: u32) -> Result<&mut Option<T>, UiError> {
    let slot = usize::try_from(index).unwrap_or(usize::MAX);
    if slots.len() <= slot {
        let grow = slot.saturating_add(1).saturating_sub(slots.len());
        slots
            .try_reserve(grow)
            .map_err(|_| UiError::out_of_memory("a reactive arena"))?;
        slots.resize_with(slot.saturating_add(1), || None);
    }
    slots
        .get_mut(slot)
        .ok_or_else(|| UiError::out_of_memory("a reactive arena"))
}
