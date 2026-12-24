//! The `pragma_renderer` bridge of the pragma UI (`docs/architecture.md` §17, DECISIONS.md #12,
//! #63): a [`UiOutput`](pragma_ui_core::output::UiOutput) — the frame's
//! [`UiMesh`](pragma_ui_core::mesh::UiMesh) and its texture pages — to the renderer's UI path
//! (renderer slice R2, renderer DECISIONS #35, #55, #56).
//!
//! It chooses no provider: an application enables the feature `native` of `pragma_renderer` for
//! native Vulkan and hands the renderer an adapter (DECISIONS.md #71).
//!
//! **Status: editor slice U4b.** [`UiBridge`] is the whole mapping, recorded as commands:
//!
//! | UI output | Renderer command |
//! |---|---|
//! | `TextureRef::None` | `UiTexture::White` |
//! | atlas page `i` (`R8`) | a `Coverage` page, created on first use, re-created when its size changes, freed when the atlas shrinks |
//! | image (`Rgba8`, premultiplied) | an `Rgba8Srgb` page, freed when the image is removed |
//! | `TextureRef::External` (viewport nodes) | the renderer texture given to [`UiBridge::set_external`]: `UiTexture::Asset` (a render target's view) or a page |
//! | a page's dirty rectangle | `update_ui_texture` of exactly that rectangle |
//! | the mesh's batches | one [`UiFrame`](pragma_renderer::d2::UiFrame) of one layer: vertices and indices copied once, one renderer batch per UI batch, the clip as its scissor |
//! | an unchanged mesh | nothing: the renderer keeps the layer until it is set again |
//!
//! The bridge is generic over [`UiCommands`](pragma_renderer::d2::UiCommands), which the
//! renderer implements for its `SceneCommands`; tests record the commands instead of rendering.
//! It holds no frame logic and needs no GPU.
//!
//! ```
//! use pragma_renderer::core::{IdSpace, RenderTarget, SceneCommands};
//! use pragma_ui_core::mesh::UiMesh;
//! use pragma_ui_core::output::{Consumed, UiOutput};
//! use pragma_ui_core::report::UiReport;
//! use pragma_ui_renderer::UiBridge;
//!
//! let ids = IdSpace::new();
//! let window = RenderTarget::Surface(ids.reserve());
//! let mut bridge = UiBridge::new(window).with_layer(0);
//!
//! // Each frame: the UI's output, laid out for a 1280×720 framebuffer.
//! let (mesh, report) = (UiMesh::new(), UiReport::new());
//! let output = UiOutput::new(&mesh, Consumed::NONE, &[], &report);
//! let mut commands = SceneCommands::new(&ids);
//! let sent = bridge.update(&mut commands, &output, (1280, 720))?;
//! assert!(sent.frame_sent); // the first frame always goes out (an empty one clears the layer)
//! let again = bridge.update(&mut commands, &output, (1280, 720))?;
//! assert!(!again.frame_sent); // the same mesh is not sent twice
//! # Ok::<(), pragma_ui_renderer::BridgeError>(())
//! ```

#![forbid(unsafe_code)]

mod bridge;
mod error;

pub use bridge::{BridgeReport, UiBridge};
pub use error::BridgeError;

pub use pragma_renderer;
pub use pragma_ui_core;
