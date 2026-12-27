//! The outline of a glyph at a size in pixels, with the points where Chrome has them: they are scaled in fixed point and rounded to 1/64 px, as in
//! FreeType. The axes of a variable font move them with the same arithmetic.

use harfrust::font::glyph::outline::{DrawMemory, DrawOptions};
pub use harfrust::font::glyph::outline::PathSink;
pub use harfrust::Font;

/// A font file that is built into the program. `None`: not a font.
pub fn built_in(bytes: &'static [u8]) -> Option<Font> {
    Font::new(harfrust::font::Blob::from(std::sync::Arc::new(bytes) as std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>), 0)
}

/// Send the curves of the glyph `id` to `sink`, with y up. False: the font has no outline for it, or a broken one.
pub fn draw(font: &Font, id: u16, size: f32, sink: &mut dyn PathSink) -> bool {
    let glyph = font.outline_glyphs().get(harfrust::GlyphId::new(id as u32));
    glyph.is_some_and(|g| g.draw(&DrawOptions::new().with_ppem(Some(size)), DrawMemory::Scratch, sink).is_ok())
}
