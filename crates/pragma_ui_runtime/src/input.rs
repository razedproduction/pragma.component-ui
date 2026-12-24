//! Stage 2: input dispatch, hit testing, gestures and focus (`docs/architecture.md` §11, §12,
//! DECISIONS.md #14, #24, #25, #44, #61).

// Pointer positions are `Vec2` arithmetic; counters are bounded and wrap-free.
#![allow(clippy::arithmetic_side_effects)]

use crate::Ui;
use crate::behavior::{
    ClickInput, DragInput, DragPhase, FocusInput, Phase, PointerAction, PointerInput, UiEvent,
    WheelInput,
};
use crate::core::geometry::Vec2;
use crate::core::id::NodeId;
use crate::core::input::{
    InputEvent, Key, KeyEvent, Modifiers, NavAction, NavEvent, PointerButton, PointerEvent,
    PointerId, PointerPhase, UserId, WheelDelta, WheelEvent,
};
use crate::core::output::{CursorIcon, OutputRequest};
use crate::core::props::Overflow;
use crate::core::tree::DirtyFlags;
use crate::nodes::NodeFlags;
use crate::stages::IndexUsize;
use crate::style::StateFlags;

/// A press in progress.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Press {
    pub(crate) node: NodeId,
    pub(crate) button: PointerButton,
    pub(crate) start: Vec2,
    pub(crate) last: Vec2,
    pub(crate) dragging: bool,
}

/// The input state of one user (DECISIONS.md #44).
#[derive(Debug, Clone, Default)]
pub(crate) struct UserState {
    pub(crate) hover: Option<NodeId>,
    pub(crate) pointer: Vec2,
    pub(crate) press: Option<Press>,
    pub(crate) capture: Option<NodeId>,
    pub(crate) focus: Option<NodeId>,
    pub(crate) focus_visible: bool,
    pub(crate) last_click: Option<(NodeId, f64, Vec2, u32)>,
}

impl Ui {
    pub(crate) fn user_mut(&mut self, user: UserId) -> Option<&mut UserState> {
        let i = usize::from(user.get());
        if self.users.len() <= i {
            self.users.try_reserve(i + 1 - self.users.len()).ok()?;
            self.users.resize_with(i + 1, UserState::default);
        }
        self.users.get_mut(i)
    }

    pub(crate) fn user(&self, user: UserId) -> Option<&UserState> {
        self.users.get(usize::from(user.get()))
    }

    /// The deepest node under `p` that takes input, in the frame on screen.
    #[must_use]
    pub fn hit_test(&self, p: Vec2) -> Option<NodeId> {
        self.hit_list.iter().rev().copied().find(|&n| {
            self.tree.contains(n)
                && self.nodes.visible(n)
                && self.nodes.get(n).is_some_and(|d| {
                    d.geom.rect.contains(p)
                        && d.geom.clip_logical.contains(p)
                        && !d.state.contains(StateFlags::DISABLED)
                })
        })
    }

    pub(crate) fn set_state_flags(&mut self, node: NodeId, flags: StateFlags, on: bool) {
        let Some(d) = self.nodes.ensure(node) else {
            return;
        };
        let new = d.state.with(flags, on);
        if new != d.state {
            d.state = new;
            let _ = self.tree.mark_dirty(node, DirtyFlags::STYLE);
            if self.style_sheet.is_some() {
                self.style_sheet_dirty = true;
            }
            // The caret is drawn only while focused.
            if flags.contains(StateFlags::FOCUSED) && d.selection.is_some() {
                let _ = self.tree.mark_dirty(node, DirtyFlags::PAINT);
            }
        }
    }

    /// Delivers an input event along the path from the root to `target`: capture, target,
    /// bubble. Returns whether a handler stopped it.
    pub(crate) fn dispatch_path(
        &mut self,
        target: NodeId,
        event: &UiEvent<'_>,
        user: UserId,
    ) -> bool {
        let mut path = core::mem::take(&mut self.path);
        path.clear();
        let mut n = Some(target);
        while let Some(x) = n {
            path.push(x);
            n = self.tree.parent(x);
        }
        let mut stopped = false;
        // Capture: from the root down to the target's parent.
        for i in (1..path.len()).rev() {
            let Some(&node) = path.get(i) else { break };
            if self.run_all(node, event, Phase::Capture, user) {
                stopped = true;
                break;
            }
        }
        if !stopped {
            stopped = self.run_all(target, event, Phase::Target, user);
        }
        if !stopped {
            for i in 1..path.len() {
                let Some(&node) = path.get(i) else { break };
                if self.run_all(node, event, Phase::Bubble, user) {
                    stopped = true;
                    break;
                }
            }
        }
        path.clear();
        self.path = path;
        stopped
    }

    /// Runs every behavior of a node for an input event. Returns whether one stopped it.
    pub(crate) fn run_all(
        &mut self,
        node: NodeId,
        event: &UiEvent<'_>,
        phase: Phase,
        user: UserId,
    ) -> bool {
        let n = self
            .behaviors
            .get(node.index_usize())
            .filter(|l| l.node == Some(node))
            .map_or(0, |l| l.entries.len());
        for index in 0..u32::try_from(n).unwrap_or(u32::MAX) {
            let counters = self.report.counters_mut();
            counters.input_dispatched = counters.input_dispatched.saturating_add(1);
            if self.run_with(node, index, event, phase, user) {
                return true;
            }
        }
        false
    }

    /// Stage 2: the frame's input events, in order.
    pub(crate) fn dispatch_input(&mut self, events: &[InputEvent]) {
        for event in events {
            match event {
                InputEvent::Pointer(e) => self.pointer_event(e),
                InputEvent::Wheel(e) => self.wheel_event(e),
                InputEvent::Key(e) => self.key_event(e),
                InputEvent::Text { user, text } => {
                    if let Some(f) = self.user(*user).and_then(|u| u.focus)
                        && self.tree.contains(f)
                    {
                        self.dispatch_path(f, &UiEvent::Text(text), *user);
                    }
                }
                InputEvent::Navigate(e) => self.nav_event(e),
                InputEvent::WindowFocus(false) => {
                    for i in 0..self.users.len() {
                        let user = UserId::new(u8::try_from(i).unwrap_or(u8::MAX));
                        self.set_hover(user, None, Vec2::ZERO, Modifiers::NONE);
                        self.cancel_press(user);
                    }
                }
                _ => {}
            }
        }
        // The cursor of what the primary user hovers.
        let cursor = self
            .user(UserId::PRIMARY)
            .and_then(|u| u.press.map(|p| p.node).or(u.hover))
            .and_then(|n| self.nodes.get(n))
            .map_or(CursorIcon::Default, |d| d.visual.cursor);
        if cursor != self.cursor {
            self.cursor = cursor;
            if self.requests.try_reserve(1).is_ok() {
                self.requests.push(OutputRequest::Cursor(cursor));
            }
        }
        let pointer = self
            .users
            .iter()
            .any(|u| u.hover.is_some() || u.press.is_some());
        let keyboard = self.users.iter().any(|u| {
            u.focus
                .and_then(|f| self.nodes.get(f))
                .is_some_and(|d| d.flags.contains(NodeFlags::TEXT_INPUT))
        });
        self.consumed = self.consumed.with_pointer(pointer).with_keyboard(keyboard);
    }

    fn set_hover(&mut self, user: UserId, node: Option<NodeId>, p: Vec2, modifiers: Modifiers) {
        let Some(old) = self
            .user_mut(user)
            .map(|u| core::mem::replace(&mut u.hover, node))
        else {
            return;
        };
        if old == node {
            return;
        }
        if let Some(o) = old
            && self.tree.contains(o)
        {
            if !self.users.iter().any(|u| u.hover == Some(o)) {
                self.set_state_flags(o, StateFlags::HOVERED, false);
            }
            let e = UiEvent::Pointer(PointerInput {
                action: PointerAction::Leave,
                position: p,
                target: o,
                user,
                pointer: PointerId::MOUSE,
                modifiers,
            });
            self.run_all(o, &e, Phase::Target, user);
        }
        if let Some(n) = node {
            self.set_state_flags(n, StateFlags::HOVERED, true);
            let e = UiEvent::Pointer(PointerInput {
                action: PointerAction::Enter,
                position: p,
                target: n,
                user,
                pointer: PointerId::MOUSE,
                modifiers,
            });
            self.run_all(n, &e, Phase::Target, user);
        }
    }

    fn cancel_press(&mut self, user: UserId) {
        let Some(press) = self.user_mut(user).and_then(|u| {
            u.capture = None;
            u.press.take()
        }) else {
            return;
        };
        if self.tree.contains(press.node) {
            self.set_state_flags(press.node, StateFlags::ACTIVE, false);
        }
    }

    fn pointer_event(&mut self, e: &PointerEvent) {
        let user = e.user;
        let p = e.position;
        let hit = self.hit_test(p);
        let (capture, press) = match self.user_mut(user) {
            Some(u) => {
                u.pointer = p;
                (u.capture.filter(|_| true), u.press)
            }
            None => return,
        };
        let capture = capture.filter(|&c| self.tree.contains(c));
        let press = press.filter(|pr| self.tree.contains(pr.node));
        if !matches!(e.phase, PointerPhase::Left | PointerPhase::Cancelled) {
            // While pressed, hover stays on the pressed node only when over it.
            let hover = match press {
                Some(pr) => hit.filter(|&h| h == pr.node),
                None => hit,
            };
            self.set_hover(user, hover, p, e.modifiers);
        }
        let target = capture.or(press.map(|pr| pr.node)).or(hit);
        let pointer_event = |action, target| {
            UiEvent::Pointer(PointerInput {
                action,
                position: p,
                target,
                user,
                pointer: e.pointer,
                modifiers: e.modifiers,
            })
        };
        match e.phase {
            PointerPhase::Moved => {
                if let Some(t) = target {
                    self.dispatch_path(t, &pointer_event(PointerAction::Move, t), user);
                }
                if let Some(mut pr) = press {
                    let threshold = self.settings.drag_threshold;
                    let phase = if pr.dragging {
                        Some(DragPhase::Move)
                    } else if (p - pr.start).length() >= threshold {
                        pr.dragging = true;
                        Some(DragPhase::Start)
                    } else {
                        None
                    };
                    if let Some(phase) = phase {
                        let delta = if phase == DragPhase::Start {
                            p - pr.start
                        } else {
                            p - pr.last
                        };
                        pr.last = p;
                        if let Some(u) = self.user_mut(user) {
                            u.press = Some(pr);
                        }
                        let ev = UiEvent::Drag(DragInput {
                            phase,
                            start: pr.start,
                            position: p,
                            delta,
                            button: pr.button,
                            user,
                            modifiers: e.modifiers,
                        });
                        self.dispatch_path(pr.node, &ev, user);
                    }
                }
            }
            PointerPhase::Pressed(button) => {
                let Some(t) = target else {
                    // A press on nothing clears focus.
                    self.set_focus(user, None, false);
                    return;
                };
                if let Some(u) = self.user_mut(user) {
                    u.press = Some(Press {
                        node: t,
                        button,
                        start: p,
                        last: p,
                        dragging: false,
                    });
                }
                self.set_state_flags(t, StateFlags::ACTIVE, true);
                // Focus the nearest focusable ancestor, or clear focus.
                let mut f = Some(t);
                while let Some(n) = f {
                    if self.nodes.get(n).is_some_and(|d| {
                        d.flags.contains(NodeFlags::FOCUSABLE)
                            && !d.state.contains(StateFlags::DISABLED)
                    }) {
                        break;
                    }
                    f = self.tree.parent(n);
                }
                self.set_focus(user, f, false);
                self.dispatch_path(t, &pointer_event(PointerAction::Down(button), t), user);
            }
            PointerPhase::Released(button) => {
                if let Some(t) = target {
                    self.dispatch_path(t, &pointer_event(PointerAction::Up(button), t), user);
                }
                let Some(pr) = press else { return };
                if let Some(u) = self.user_mut(user) {
                    u.press = None;
                    u.capture = None;
                }
                self.set_state_flags(pr.node, StateFlags::ACTIVE, false);
                if pr.dragging {
                    let ev = UiEvent::Drag(DragInput {
                        phase: DragPhase::End,
                        start: pr.start,
                        position: p,
                        delta: p - pr.last,
                        button: pr.button,
                        user,
                        modifiers: e.modifiers,
                    });
                    self.dispatch_path(pr.node, &ev, user);
                } else if hit.is_some_and(|h| self.tree.is_ancestor_or_self(pr.node, h)) {
                    let time = self.time;
                    let window = self.settings.double_click_time;
                    let threshold = self.settings.drag_threshold;
                    let count = match self.user(user).and_then(|u| u.last_click) {
                        Some((n, t, at, c))
                            if n == pr.node
                                && time - t <= window
                                && (at - p).length() <= threshold * 2.0 =>
                        {
                            c.saturating_add(1)
                        }
                        _ => 1,
                    };
                    if let Some(u) = self.user_mut(user) {
                        u.last_click = Some((pr.node, time, p, count));
                    }
                    let ev = UiEvent::Click(ClickInput {
                        count,
                        button,
                        position: p,
                        user,
                        modifiers: e.modifiers,
                    });
                    self.dispatch_path(pr.node, &ev, user);
                }
            }
            PointerPhase::Left => {
                self.set_hover(user, None, p, e.modifiers);
            }
            PointerPhase::Cancelled => {
                if let Some(t) = target {
                    self.dispatch_path(t, &pointer_event(PointerAction::Cancel, t), user);
                }
                self.cancel_press(user);
                self.set_hover(user, None, p, e.modifiers);
            }
            _ => {}
        }
    }

    fn wheel_event(&mut self, e: &WheelEvent) {
        let Some(target) = self.hit_test(e.position) else {
            return;
        };
        let delta = match e.delta {
            WheelDelta::Lines(d) => d * self.settings.wheel_line,
            WheelDelta::Pixels(d) => d,
            _ => Vec2::ZERO,
        };
        // Shift turns a vertical wheel into a horizontal scroll.
        let delta = if e.modifiers.contains(Modifiers::SHIFT) && delta.x == 0.0 {
            Vec2::new(delta.y, 0.0)
        } else {
            delta
        };
        let ev = UiEvent::Wheel(WheelInput {
            delta,
            position: e.position,
            user: e.user,
            modifiers: e.modifiers,
        });
        if self.dispatch_path(target, &ev, e.user) {
            return;
        }
        // The default action: the nearest container that can scroll on the axis scrolls.
        let mut n = Some(target);
        while let Some(node) = n {
            if self.scroll_by(node, delta) {
                return;
            }
            n = self.tree.parent(node);
        }
    }

    /// Scrolls a scroll container by `delta` within its extent; returns whether it moved.
    pub(crate) fn scroll_by(&mut self, node: NodeId, delta: Vec2) -> bool {
        let Some(d) = self.nodes.get_mut(node) else {
            return false;
        };
        let style = d.layout();
        let view = d.geom.padding.size();
        let content = d.geom.content_size;
        let max = [
            f64::from((content.width - view.width).max(0.0)),
            f64::from((content.height - view.height).max(0.0)),
        ];
        let mut moved = false;
        let axes = [
            (style.overflow_x == Overflow::Scroll, delta.x, 0),
            (style.overflow_y == Overflow::Scroll, delta.y, 1),
        ];
        for (on, dv, axis) in axes {
            if !on || dv == 0.0 {
                continue;
            }
            let (Some(s), Some(&m)) = (d.scroll.get_mut(axis), max.get(axis)) else {
                continue;
            };
            let new = (*s + f64::from(dv)).clamp(0.0, m);
            if (new - *s).abs() > 1e-9 {
                *s = new;
                moved = true;
            }
        }
        if moved {
            self.geometry_dirty = true;
            let _ = self.tree.mark_dirty(node, DirtyFlags::PAINT);
        }
        moved
    }

    /// Sets a scroll offset (clamped at layout).
    pub(crate) fn apply_scroll_offset(&mut self, node: NodeId, offset: [f64; 2]) {
        let Some(d) = self.nodes.ensure(node) else {
            return;
        };
        let max = [
            f64::from((d.geom.content_size.width - d.geom.padding.size().width).max(0.0)),
            f64::from((d.geom.content_size.height - d.geom.padding.size().height).max(0.0)),
        ];
        let offset = [
            if offset[0].is_finite() {
                offset[0].clamp(0.0, max[0])
            } else {
                0.0
            },
            if offset[1].is_finite() {
                offset[1].clamp(0.0, max[1])
            } else {
                0.0
            },
        ];
        if d.scroll != offset {
            d.scroll = offset;
            self.geometry_dirty = true;
            let _ = self.tree.mark_dirty(node, DirtyFlags::PAINT);
        }
    }

    fn key_event(&mut self, e: &KeyEvent) {
        let user = e.user;
        let focus = self
            .user(user)
            .and_then(|u| u.focus)
            .filter(|&f| self.tree.contains(f));
        let stopped = match focus {
            Some(f) => self.dispatch_path(f, &UiEvent::Key(e), user),
            None => false,
        };
        if !stopped && e.pressed && e.key == Key::Tab {
            self.focus_step(user, !e.modifiers.contains(Modifiers::SHIFT));
        }
        if !stopped && e.pressed && e.key == Key::Escape && focus.is_some() {
            self.set_focus(user, None, false);
        }
    }

    fn nav_event(&mut self, e: &NavEvent) {
        let user = e.user;
        let focus = self
            .user(user)
            .and_then(|u| u.focus)
            .filter(|&f| self.tree.contains(f));
        let stopped = match focus {
            Some(f) => {
                self.consumed = self.consumed.with_navigation(true);
                self.dispatch_path(f, &UiEvent::Navigate(e), user)
            }
            None => false,
        };
        if stopped || !e.pressed {
            return;
        }
        // Sequential navigation; spatial navigation joins in roadmap M4.
        match e.action {
            NavAction::NextTab | NavAction::Down | NavAction::Right => {
                self.consumed = self.consumed.with_navigation(true);
                self.focus_step(user, true);
            }
            NavAction::PrevTab | NavAction::Up | NavAction::Left => {
                self.consumed = self.consumed.with_navigation(true);
                self.focus_step(user, false);
            }
            NavAction::Cancel if focus.is_some() => self.set_focus(user, None, false),
            _ => {}
        }
    }

    /// Moves a user's focus to the next (or previous) focusable visible node in tree order,
    /// wrapping (sequential navigation, `:focus-visible`).
    pub(crate) fn focus_step(&mut self, user: UserId, forward: bool) {
        let current = self.user(user).and_then(|u| u.focus);
        let mut order = core::mem::take(&mut self.path);
        order.clear();
        for root in self.tree.roots() {
            for n in self.tree.subtree(root) {
                if self.nodes.visible(n)
                    && self.nodes.get(n).is_some_and(|d| {
                        d.flags.contains(NodeFlags::FOCUSABLE)
                            && !d.state.contains(StateFlags::DISABLED)
                    })
                {
                    order.push(n);
                }
            }
        }
        let next = if order.is_empty() {
            None
        } else {
            let len = order.len();
            let pos = current.and_then(|c| order.iter().position(|&n| n == c));
            let i = match (pos, forward) {
                (Some(i), true) => (i + 1) % len,
                (Some(i), false) => (i + len - 1) % len,
                (None, true) => 0,
                (None, false) => len - 1,
            };
            order.get(i).copied()
        };
        order.clear();
        self.path = order;
        if next.is_some() {
            self.set_focus(user, next, true);
        }
    }

    /// Moves a user's focus. Focus events are queued and delivered after the current input
    /// event; the `:focus` state changes at once.
    pub(crate) fn set_focus(&mut self, user: UserId, node: Option<NodeId>, visible: bool) {
        let node = node.filter(|&n| self.tree.contains(n));
        let Some(u) = self.user_mut(user) else { return };
        let old = u.focus;
        let old_visible = u.focus_visible;
        u.focus = node;
        u.focus_visible = visible && node.is_some();
        if old == node {
            if let Some(n) = node
                && old_visible != visible
            {
                self.set_state_flags(n, StateFlags::FOCUS_VISIBLE, visible);
            }
            return;
        }
        if let Some(o) = old
            && self.tree.contains(o)
        {
            self.set_state_flags(o, StateFlags::FOCUSED | StateFlags::FOCUS_VISIBLE, false);
            self.queue_focus(
                o,
                FocusInput {
                    gained: false,
                    visible: false,
                    user,
                },
            );
        }
        if let Some(n) = node {
            self.set_state_flags(n, StateFlags::FOCUSED, true);
            self.set_state_flags(n, StateFlags::FOCUS_VISIBLE, visible);
            self.queue_focus(
                n,
                FocusInput {
                    gained: true,
                    visible,
                    user,
                },
            );
        }
    }

    /// The node a user's focus is on.
    #[must_use]
    pub fn focused(&self, user: UserId) -> Option<NodeId> {
        self.user(user)
            .and_then(|u| u.focus)
            .filter(|&f| self.tree.contains(f))
    }

    /// Moves the primary user's focus (`visible`: as if by keyboard, showing a focus ring).
    pub fn focus(&mut self, node: Option<NodeId>, visible: bool) {
        self.set_focus(UserId::PRIMARY, node, visible);
    }
}
