//! Viewport nodes: a renderer's texture inside the UI, with the input over it forwarded to its
//! owner (DECISIONS.md #64).

use core::panic::Location;

use pragma_ui_runtime::Im;
use pragma_ui_runtime::core::geometry::{Rect, Vec2};
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::texture::ExternalTexture;
use pragma_ui_runtime::core::tree::NodeKind;
use pragma_ui_runtime::style::StateFlags;

use crate::behaviors::{ViewportEvent, ViewportInput};
use crate::styles;

/// What a viewport reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ViewportResponse {
    /// The node.
    pub node: NodeId,
    /// Where the texture is drawn, in logical pixels (from the previous layout): render the
    /// texture at this size times the scale factor for one texel per physical pixel.
    pub rect: Rect,
    /// The size of the content box in physical pixels (from the previous layout): resize the
    /// texture to it for one texel per pixel, and give the same size to the call, so that the
    /// events' positions are those pixels.
    pub physical_size: (u32, u32),
    /// The pointer is over it.
    pub hovered: bool,
    /// It has the keyboard focus.
    pub focused: bool,
    /// It holds the pointer (a button is down).
    pub captured: bool,
    /// The pointer in texture pixels, while over it or captured.
    pub pointer: Option<Vec2>,
    /// The input since the last call, in order, positions in texture pixels.
    pub events: Vec<ViewportEvent>,
}

pub(crate) fn viewport(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    texture: ExternalTexture,
    size: (u32, u32),
) -> ViewportResponse {
    let s = styles(im);
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.viewport);
    im.focusable(node);
    let _ = im.ui_mut().set_external_texture(node, Some(texture));
    im.attach_once(node, ViewportInput::default);
    let (events, pointer, captured, focused) = match im.behavior_mut::<ViewportInput>(node) {
        Some(b) => {
            b.texture_size = size;
            (
                core::mem::take(&mut b.events),
                b.pointer,
                b.buttons != 0,
                b.focused,
            )
        }
        None => (Vec::new(), None, false, false),
    };
    let ui = im.ui();
    let rect = ui.rect(node).unwrap_or(Rect::ZERO);
    let scale = ui.scale_factor();
    // The content box: inside the border.
    let border = s.viewport.base.layout.border;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let physical_size = (
        ((rect.width() - border.left - border.right).max(0.0) * scale).round() as u32,
        ((rect.height() - border.top - border.bottom).max(0.0) * scale).round() as u32,
    );
    ViewportResponse {
        node,
        rect,
        physical_size,
        hovered: ui.state(node).contains(StateFlags::HOVERED),
        focused,
        captured,
        pointer,
        events,
    }
}
