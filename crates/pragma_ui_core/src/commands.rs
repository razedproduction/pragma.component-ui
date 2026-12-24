//! Command buffers: how other threads change a UI (DECISIONS.md #11, #38).
//!
//! A [`UiCommands`] buffer is plain `Send` data. It names the nodes it creates by [`LocalId`]s
//! (their position among the buffer's spawns) and existing nodes by id or [`KeyPath`]. Ids are
//! never reserved at record time: they are allocated when the owner applies the buffer, in
//! buffer order, so they do not depend on which thread recorded first. Applying a buffer is
//! **atomic**: every command applies, or none does.

use core::any::Any;
use core::fmt;

use crate::UiError;
use crate::id::NodeId;
use crate::id::SignalId;
use crate::key::{KeyPath, NodeKey};
use crate::tree::{NodeDesc, NodeTree};

/// A node created by a command buffer, named by its position among the buffer's spawns.
///
/// ```
/// use pragma_ui_core::commands::UiCommands;
/// use pragma_ui_core::tree::NodeDesc;
///
/// let mut cmds = UiCommands::new();
/// let a = cmds.spawn_root(NodeDesc::element());
/// let b = cmds.spawn(a, NodeDesc::element());
/// assert_eq!((a.get(), b.get()), (0, 1));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(u32);

impl LocalId {
    /// The position among the buffer's spawns.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// How a command names a node: by id, by a local id of the same buffer, or by key path
/// (resolved when the command applies).
///
/// ```
/// use pragma_ui_core::commands::NodeRef;
/// use pragma_ui_core::key::KeyPath;
///
/// let r = NodeRef::from(KeyPath::parse("hud/health")?);
/// assert!(matches!(r, NodeRef::Path(_)));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NodeRef {
    /// An existing node.
    Id(NodeId),
    /// A node spawned earlier in the same buffer.
    Local(LocalId),
    /// The node at a key path when the command applies.
    Path(KeyPath),
}

impl From<NodeId> for NodeRef {
    fn from(id: NodeId) -> Self {
        Self::Id(id)
    }
}

impl From<LocalId> for NodeRef {
    fn from(id: LocalId) -> Self {
        Self::Local(id)
    }
}

impl From<KeyPath> for NodeRef {
    fn from(path: KeyPath) -> Self {
        Self::Path(path)
    }
}

/// A message for the behaviors of a node: any `Send` value, delivered as an event after the
/// buffer applies.
pub type Message = Box<dyn Any + Send>;

/// One recorded command.
#[non_exhaustive]
pub enum Command {
    /// Spawn a node under `parent`, or a new root for `None`.
    Spawn {
        /// The parent.
        parent: Option<NodeRef>,
        /// The node.
        desc: NodeDesc,
    },
    /// Despawn a node and its subtree.
    Despawn {
        /// The node.
        node: NodeRef,
    },
    /// Set or clear a key.
    SetKey {
        /// The node.
        node: NodeRef,
        /// The new key.
        key: Option<NodeKey>,
    },
    /// Move a node under `parent` (`None`: among the roots) before `before` (`None`: last).
    Move {
        /// The node.
        node: NodeRef,
        /// The new parent.
        parent: Option<NodeRef>,
        /// The sibling to move before.
        before: Option<NodeRef>,
    },
    /// Send a message to the behaviors of a node.
    Send {
        /// The node.
        node: NodeRef,
        /// The message.
        message: Message,
    },
    /// Write one typed reactive signal in command order.
    SetSignal {
        /// The signal to update on the owner's next reactive flush.
        signal: SignalId,
        /// The typed boxed value.
        value: Message,
    },
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { parent, desc } => f
                .debug_struct("Spawn")
                .field("parent", parent)
                .field("desc", desc)
                .finish(),
            Self::Despawn { node } => f.debug_struct("Despawn").field("node", node).finish(),
            Self::SetKey { node, key } => f
                .debug_struct("SetKey")
                .field("node", node)
                .field("key", key)
                .finish(),
            Self::Move {
                node,
                parent,
                before,
            } => f
                .debug_struct("Move")
                .field("node", node)
                .field("parent", parent)
                .field("before", before)
                .finish(),
            Self::Send { node, .. } => f
                .debug_struct("Send")
                .field("node", node)
                .finish_non_exhaustive(),
            Self::SetSignal { signal, .. } => f
                .debug_struct("SetSignal")
                .field("signal", signal)
                .finish_non_exhaustive(),
        }
    }
}

/// A buffer of commands, recorded on any thread and applied by the owner of the UI.
///
/// ```
/// use pragma_ui_core::commands::UiCommands;
/// use pragma_ui_core::key::KeyPath;
/// use pragma_ui_core::limits::UiLimits;
/// use pragma_ui_core::tree::{NodeDesc, NodeTree};
///
/// // A loader thread builds a screen...
/// let (cmds, menu) = std::thread::spawn(|| {
///     let mut cmds = UiCommands::new();
///     let menu = cmds.spawn_root(NodeDesc::element().with_key("menu"));
///     cmds.spawn(menu, NodeDesc::element().with_key("play"));
///     cmds.send(menu, "opened");
///     (cmds, menu)
/// })
/// .join()
/// .unwrap();
///
/// // ...and the owner applies it: ids are allocated now, in buffer order.
/// let mut tree = NodeTree::new(UiLimits::default());
/// let mut receipt = cmds.apply(&mut tree)?;
/// let menu = receipt.get(menu).unwrap();
/// assert_eq!(tree.find("menu/play"), tree.first_child(menu));
/// let (to, message) = receipt.take_messages().next().unwrap();
/// assert_eq!((to, message.downcast_ref::<&str>()), (menu, Some(&"opened")));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Debug, Default)]
pub struct UiCommands {
    commands: Vec<Command>,
    spawns: u32,
}

impl UiCommands {
    /// An empty buffer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            commands: Vec::new(),
            spawns: 0,
        }
    }

    /// The number of commands.
    #[must_use]
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Whether the buffer has no commands.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// The recorded commands, in order.
    pub fn iter(&self) -> impl Iterator<Item = &Command> + '_ {
        self.commands.iter()
    }

    /// Removes every command, keeping the memory for reuse.
    pub fn clear(&mut self) {
        self.commands.clear();
        self.spawns = 0;
    }

    fn next_local(&mut self) -> LocalId {
        let id = LocalId(self.spawns);
        self.spawns = self.spawns.saturating_add(1);
        id
    }

    /// Records a spawn of a child of `parent`, appended after its children.
    pub fn spawn(&mut self, parent: impl Into<NodeRef>, desc: NodeDesc) -> LocalId {
        let id = self.next_local();
        self.commands.push(Command::Spawn {
            parent: Some(parent.into()),
            desc,
        });
        id
    }

    /// Records a spawn of a new root, on top of the existing roots.
    pub fn spawn_root(&mut self, desc: NodeDesc) -> LocalId {
        let id = self.next_local();
        self.commands.push(Command::Spawn { parent: None, desc });
        id
    }

    /// Records a despawn of a node and its subtree.
    pub fn despawn(&mut self, node: impl Into<NodeRef>) {
        self.commands.push(Command::Despawn { node: node.into() });
    }

    /// Records a key change.
    pub fn set_key(&mut self, node: impl Into<NodeRef>, key: Option<NodeKey>) {
        self.commands.push(Command::SetKey {
            node: node.into(),
            key,
        });
    }

    /// Records a move of `node` under `parent` (`None`: among the roots), before `before`
    /// (`None`: last).
    pub fn move_node(
        &mut self,
        node: impl Into<NodeRef>,
        parent: Option<NodeRef>,
        before: Option<NodeRef>,
    ) {
        self.commands.push(Command::Move {
            node: node.into(),
            parent,
            before,
        });
    }

    /// Records a message to the behaviors of `node`.
    pub fn send(&mut self, node: impl Into<NodeRef>, message: impl Any + Send) {
        self.commands.push(Command::Send {
            node: node.into(),
            message: Box::new(message),
        });
    }

    /// Records a typed write to a reactive signal.
    pub fn set_signal(&mut self, signal: SignalId, value: impl Any + Send) {
        self.commands.push(Command::SetSignal {
            signal,
            value: Box::new(value),
        });
    }

    /// Applies the buffer to a tree, atomically: inside a tree transaction that is committed if
    /// every command succeeds and rolled back otherwise. Messages are not delivered here; they
    /// come back in the receipt, for the owner to deliver after the commit.
    ///
    /// # Errors
    ///
    /// [`UiError::CommandFailed`] with the index of the first failing command and its error;
    /// the tree is then unchanged. [`UiError::InvalidOperation`] if a transaction is already
    /// open.
    pub fn apply(self, tree: &mut NodeTree) -> Result<ApplyReceipt, UiError> {
        let mut receipt = ApplyReceipt::default();
        receipt
            .ids
            .try_reserve(usize::try_from(self.spawns).unwrap_or(usize::MAX))
            .map_err(|_| UiError::OutOfMemory {
                what: "an apply receipt",
            })?;
        tree.begin()?;
        for (index, command) in self.commands.into_iter().enumerate() {
            if let Err(error) = apply_one(tree, command, &mut receipt) {
                tree.rollback();
                return Err(UiError::CommandFailed {
                    index,
                    error: Box::new(error),
                });
            }
        }
        tree.commit();
        Ok(receipt)
    }
}

fn resolve(tree: &NodeTree, r: &NodeRef, receipt: &ApplyReceipt) -> Result<NodeId, UiError> {
    match r {
        NodeRef::Id(id) => Ok(*id),
        NodeRef::Local(local) => receipt
            .get(*local)
            .ok_or(UiError::UnknownLocalId { local: local.get() }),
        NodeRef::Path(path) => tree
            .find_path(path)
            .ok_or_else(|| UiError::PathNotFound { path: path.clone() }),
    }
}

fn resolve_opt(
    tree: &NodeTree,
    r: Option<&NodeRef>,
    receipt: &ApplyReceipt,
) -> Result<Option<NodeId>, UiError> {
    r.map(|r| resolve(tree, r, receipt)).transpose()
}

fn apply_one(
    tree: &mut NodeTree,
    command: Command,
    receipt: &mut ApplyReceipt,
) -> Result<(), UiError> {
    match command {
        Command::Spawn { parent, desc } => {
            let parent = resolve_opt(tree, parent.as_ref(), receipt)?;
            let id = tree.spawn(parent, desc)?;
            // Room for every spawn was reserved up front.
            receipt.ids.push(id);
        }
        Command::Despawn { node } => {
            let node = resolve(tree, &node, receipt)?;
            tree.despawn(node)?;
        }
        Command::SetKey { node, key } => {
            let node = resolve(tree, &node, receipt)?;
            tree.set_key(node, key)?;
        }
        Command::Move {
            node,
            parent,
            before,
        } => {
            let node = resolve(tree, &node, receipt)?;
            let parent = resolve_opt(tree, parent.as_ref(), receipt)?;
            let before = resolve_opt(tree, before.as_ref(), receipt)?;
            tree.move_node(node, parent, before)?;
        }
        Command::Send { node, message } => {
            let node = resolve(tree, &node, receipt)?;
            if !tree.contains(node) {
                return Err(UiError::stale(node));
            }
            receipt
                .messages
                .try_reserve(1)
                .map_err(|_| UiError::OutOfMemory {
                    what: "an apply receipt",
                })?;
            receipt.messages.push((node, message));
        }
        Command::SetSignal { signal, value } => {
            receipt
                .signal_writes
                .try_reserve(1)
                .map_err(|_| UiError::OutOfMemory {
                    what: "an apply receipt",
                })?;
            receipt.signal_writes.push((signal, value));
        }
    }
    Ok(())
}

/// What applying a buffer produced: the ids of its spawns, and its messages to deliver.
///
/// ```
/// use pragma_ui_core::commands::UiCommands;
/// use pragma_ui_core::limits::UiLimits;
/// use pragma_ui_core::tree::{NodeDesc, NodeTree};
///
/// let mut tree = NodeTree::new(UiLimits::default());
/// let mut cmds = UiCommands::new();
/// let root = cmds.spawn_root(NodeDesc::element());
/// let receipt = cmds.apply(&mut tree)?;
/// assert_eq!(receipt.ids().len(), 1);
/// assert!(tree.contains(receipt.get(root).unwrap()));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Default)]
pub struct ApplyReceipt {
    ids: Vec<NodeId>,
    messages: Vec<(NodeId, Message)>,
    signal_writes: Vec<(SignalId, Message)>,
}

impl fmt::Debug for ApplyReceipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApplyReceipt")
            .field("ids", &self.ids)
            .field("messages", &self.messages.len())
            .field("signal_writes", &self.signal_writes.len())
            .finish()
    }
}

impl ApplyReceipt {
    /// The id allocated for a local id of the applied buffer.
    #[must_use]
    pub fn get(&self, local: LocalId) -> Option<NodeId> {
        self.ids
            .get(usize::try_from(local.get()).unwrap_or(usize::MAX))
            .copied()
    }

    /// The ids of the buffer's spawns, in order.
    #[must_use]
    pub fn ids(&self) -> &[NodeId] {
        &self.ids
    }

    /// Takes the messages of the buffer, in order, with the nodes they are for.
    pub fn take_messages(&mut self) -> impl Iterator<Item = (NodeId, Message)> + '_ {
        self.messages.drain(..)
    }

    /// Takes typed reactive signal writes, in command order.
    pub fn take_signal_writes(&mut self) -> impl Iterator<Item = (SignalId, Message)> + '_ {
        self.signal_writes.drain(..)
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use crate::limits::UiLimits;

    fn dump(tree: &NodeTree) -> String {
        let mut out = String::new();
        for root in tree.roots() {
            for n in tree.subtree(root) {
                let depth = tree.depth(n).unwrap_or(0) as usize;
                out.push_str(&format!(
                    "{}{:?} {:?}\n",
                    "  ".repeat(depth),
                    tree.key(n),
                    tree.kind(n)
                ));
            }
        }
        out
    }

    #[test]
    fn failed_buffer_changes_nothing() {
        let mut tree = NodeTree::new(UiLimits::default());
        let mut setup = UiCommands::new();
        let menu = setup.spawn_root(NodeDesc::element().with_key("menu"));
        setup.spawn(menu, NodeDesc::element().with_key("play"));
        setup.apply(&mut tree).unwrap();
        let before = dump(&tree);

        let mut bad = UiCommands::new();
        let extra = bad.spawn(KeyPath::parse("menu").unwrap(), NodeDesc::element());
        bad.despawn(KeyPath::parse("menu/play").unwrap());
        bad.set_key(extra, Some(NodeKey::name("extra")));
        bad.spawn(
            KeyPath::parse("menu").unwrap(),
            NodeDesc::element().with_key("extra"),
        );
        let err = bad.apply(&mut tree).unwrap_err();
        assert!(
            matches!(err, UiError::CommandFailed { index: 3, .. }),
            "{err}"
        );
        assert_eq!(dump(&tree), before);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree.drain_removed().count(), 0);
    }

    #[test]
    fn unknown_local_id() {
        let mut tree = NodeTree::new(UiLimits::default());
        let mut other = UiCommands::new();
        other.spawn_root(NodeDesc::element());
        let foreign = other.spawn_root(NodeDesc::element());
        let mut cmds = UiCommands::new();
        cmds.despawn(foreign);
        let err = cmds.apply(&mut tree).unwrap_err();
        assert!(
            matches!(err, UiError::CommandFailed { index: 0, ref error } if matches!(**error, UiError::UnknownLocalId { local: 1 }))
        );
    }
}
