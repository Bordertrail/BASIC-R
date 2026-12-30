//! Clipboard pixels belong to the panels displaying them. Feeding Arc<Image>
//! to img() would also put every decode in GPUI's process-wide asset cache.
use super::*;
use std::collections::HashMap;

pub(crate) struct Decoded {
    source: Image,
    pixels: Arc<RenderImage>,
}

pub(crate) struct Thumbnail(Decoded);
#[derive(Default)]
struct Live(HashMap<u64, WeakEntity<Thumbnail>>);
impl Global for Live {}

impl Decoded {
    // Called by the clipboard worker or background executor, never in paint.
    pub(crate) fn decode(bytes: &[u8], renderer: SvgRenderer) -> Option<Self> {
        let source = Image::from_bytes(ImageFormat::Png, history::thumbnail(bytes)?);
        let pixels = source.to_image_data(renderer).ok()?;
        Some(Self { source, pixels })
    }

    pub(crate) fn attach(self, cx: &mut App) -> Entity<Thumbnail> {
        let key = self.source.id();
        if let Some(entity) = cx
            .default_global::<Live>()
            .0
            .get(&key)
            .and_then(WeakEntity::upgrade)
            && entity.read(cx).0.source.bytes() == self.source.bytes()
        {
            return entity;
        }
        let entity = cx.new(|cx| {
            cx.on_release(move |t: &mut Thumbnail, cx| {
                if let Some(live) = cx.try_global::<Live>()
                    && live
                        .0
                        .get(&key)
                        .is_some_and(|weak| weak.upgrade().is_none())
                {
                    cx.global_mut::<Live>().0.remove(&key);
                }
                // GPUI delays recycling a tile until both frame lists let it go.
                cx.drop_image(t.0.pixels.clone(), None);
            })
            .detach();
            Thumbnail(self)
        });
        cx.global_mut::<Live>().0.insert(key, entity.downgrade());
        entity
    }
}
impl Thumbnail {
    pub(crate) fn pixels(&self) -> Arc<RenderImage> {
        self.0.pixels.clone()
    }
}
