//! Typed values a UI keeps for its owner and widgets (a theme, a widget library's settings).

use core::any::{Any, TypeId};
use std::collections::HashMap;

use crate::core::hash::StableBuildHasher;

/// A map from types to one value of each.
#[derive(Debug, Default)]
pub(crate) struct Resources {
    map: HashMap<TypeId, Box<dyn Any + Send>, StableBuildHasher>,
}

impl Resources {
    pub(crate) fn insert<T: Any + Send>(&mut self, value: T) -> Option<T> {
        self.map
            .insert(TypeId::of::<T>(), Box::new(value))
            .and_then(|old| old.downcast::<T>().ok())
            .map(|b| *b)
    }

    pub(crate) fn get<T: Any + Send>(&self) -> Option<&T> {
        self.map.get(&TypeId::of::<T>())?.downcast_ref()
    }

    pub(crate) fn get_mut<T: Any + Send>(&mut self) -> Option<&mut T> {
        self.map.get_mut(&TypeId::of::<T>())?.downcast_mut()
    }

    pub(crate) fn remove<T: Any + Send>(&mut self) -> Option<T> {
        self.map
            .remove(&TypeId::of::<T>())
            .and_then(|old| old.downcast::<T>().ok())
            .map(|b| *b)
    }
}
