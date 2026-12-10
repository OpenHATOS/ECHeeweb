//! Embedded fonts for page rendering.

use std::sync::Arc;

use fontique::{Blob, Collection, CollectionOptions, GenericFamily, Script};
use parley::FontContext;

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/DejaVuSans-Bold.ttf"),
    include_bytes!("../assets/DejaVuSans.ttf"),
    include_bytes!("../assets/LiberationMono-Bold.ttf"),
    include_bytes!("../assets/LiberationMono-BoldItalic.ttf"),
    include_bytes!("../assets/LiberationMono-Italic.ttf"),
    include_bytes!("../assets/LiberationMono-Regular.ttf"),
    include_bytes!("../assets/LiberationSans-Bold.ttf"),
    include_bytes!("../assets/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../assets/LiberationSans-Italic.ttf"),
    include_bytes!("../assets/LiberationSans-Regular.ttf"),
    include_bytes!("../assets/LiberationSerif-Bold.ttf"),
    include_bytes!("../assets/LiberationSerif-BoldItalic.ttf"),
    include_bytes!("../assets/LiberationSerif-Italic.ttf"),
    include_bytes!("../assets/LiberationSerif-Regular.ttf"),
];

pub fn build_font_context() -> FontContext {
    let mut collection = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: false,
    });
    for font in FONTS {
        collection.register_fonts(Blob::new(Arc::new(*font)), None);
    }

    for (generic, family) in [
        (GenericFamily::SansSerif, "Liberation Sans"),
        (GenericFamily::SystemUi, "Liberation Sans"),
        (GenericFamily::Serif, "Liberation Serif"),
        (GenericFamily::Monospace, "Liberation Mono"),
    ] {
        if let Some(id) = collection.family_id(family) {
            collection.set_generic_families(generic, std::iter::once(id));
        }
    }

    if let Some(id) = collection.family_id("DejaVu Sans") {
        for script in [*b"Latn", *b"Grek", *b"Cyrl", *b"Arab", *b"Hebr"] {
            collection.append_fallbacks(Script::from_bytes(script), std::iter::once(id));
        }
    }
    FontContext {
        collection,
        source_cache: fontique::SourceCache::default(),
    }
}
