//! A recorder of UI path commands that keeps the pages a renderer would have.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    dead_code,
    missing_docs
)]

use std::collections::HashMap;

use pragma_renderer::core::{IdSpace, ImageData, RenderTarget};
use pragma_renderer::d2::{UiCommands, UiFrame, UiTexture, UiTextureDesc, UiTextureId};
use pragma_ui_core::mesh::TextureRef;
use pragma_ui_core::texture::TexturePage;
use pragma_ui_renderer::UiBridge;

/// A recorded command.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Create(UiTextureId, UiTextureDesc),
    Recreate(UiTextureId, UiTextureDesc),
    Update {
        id: UiTextureId,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
    Free(UiTextureId),
    Set(Box<UiFrame>),
    ClearLayer(i32),
    Clear,
}

/// Records commands and keeps the pages a renderer would have.
pub struct Recorder {
    pub ids: IdSpace,
    pub log: Vec<Cmd>,
    pub pages: HashMap<UiTextureId, (UiTextureDesc, Vec<u8>)>,
    pub errors: Vec<String>,
}

impl Recorder {
    pub fn new() -> Self {
        Self {
            ids: IdSpace::new(),
            log: Vec::new(),
            pages: HashMap::new(),
            errors: Vec::new(),
        }
    }

    pub fn take(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.log)
    }

    fn write(&mut self, id: UiTextureId, x: u32, y: u32, image: &ImageData) {
        let Some((desc, texels)) = self.pages.get_mut(&id) else {
            self.errors.push(format!("write to unknown page {id:?}"));
            return;
        };
        let bpp = desc.format.texel_size() as usize;
        let (w, h) = image.extent();
        if image.format() != desc.format.image_format() || x + w > desc.width || y + h > desc.height
        {
            self.errors
                .push(format!("bad write {x},{y} {w}x{h} into {desc:?}"));
            return;
        }
        for row in 0..h as usize {
            let src = &image.bytes()[row * w as usize * bpp..(row + 1) * w as usize * bpp];
            let at = ((y as usize + row) * desc.width as usize + x as usize) * bpp;
            texels[at..at + src.len()].copy_from_slice(src);
        }
    }

    fn create(&mut self, id: UiTextureId, desc: UiTextureDesc, initial: Option<ImageData>) {
        let size = (desc.width * desc.height * desc.format.texel_size()) as usize;
        self.pages.insert(id, (desc, vec![0; size]));
        if let Some(image) = initial {
            self.write(id, 0, 0, &image);
        }
    }

    /// The renderer page of a UI page, which must hold exactly its pixels.
    pub fn expect_page(&self, bridge: &UiBridge, texture: TextureRef, page: &TexturePage) {
        let Some(UiTexture::Page(id)) = bridge.texture(texture) else {
            panic!("no renderer page for {texture:?}");
        };
        let (desc, texels) = &self.pages[&id];
        assert_eq!((desc.width, desc.height), (page.width(), page.height()));
        assert_eq!(texels.as_slice(), page.data(), "the pixels of {texture:?}");
    }
}

impl UiCommands for Recorder {
    fn create_ui_texture(
        &mut self,
        desc: UiTextureDesc,
        initial: Option<ImageData>,
    ) -> UiTextureId {
        let id = self.ids.reserve();
        self.log.push(Cmd::Create(id, desc));
        self.create(id, desc, initial);
        id
    }

    fn recreate_ui_texture(
        &mut self,
        texture: UiTextureId,
        desc: UiTextureDesc,
        initial: Option<ImageData>,
    ) {
        self.log.push(Cmd::Recreate(texture, desc));
        self.create(texture, desc, initial);
    }

    fn update_ui_texture(&mut self, texture: UiTextureId, x: u32, y: u32, image: ImageData) {
        let (w, h) = image.extent();
        self.log.push(Cmd::Update {
            id: texture,
            x,
            y,
            w,
            h,
        });
        self.write(texture, x, y, &image);
    }

    fn free_ui_texture(&mut self, texture: UiTextureId) {
        self.log.push(Cmd::Free(texture));
        if self.pages.remove(&texture).is_none() {
            self.errors
                .push(format!("free of unknown page {texture:?}"));
        }
    }

    fn set_ui(&mut self, frame: UiFrame) {
        self.log.push(Cmd::Set(Box::new(frame)));
    }

    fn clear_ui_layer(&mut self, _target: RenderTarget, layer: i32) {
        self.log.push(Cmd::ClearLayer(layer));
    }

    fn clear_ui(&mut self, _target: RenderTarget) {
        self.log.push(Cmd::Clear);
    }
}

pub fn target(r: &Recorder) -> RenderTarget {
    RenderTarget::Surface(r.ids.reserve())
}
