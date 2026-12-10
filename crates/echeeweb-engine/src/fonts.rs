//! Pure-Rust system font discovery for `parley` / `fontique` without linking
//! `libfontconfig` (`ADR-0004`).

use std::path::{Path, PathBuf};

use fontique::{Collection, CollectionOptions, GenericFamily};
use parley::FontContext;

/// Priority font directories scanned on Linux/HATOS, macOS, and Windows.
fn candidate_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // Preferred families first on Linux workstations (such as Fedora/kudzu)
    // so common sans/serif/mono faces are always loaded quickly.
    for dir in [
        "/usr/share/fonts/adwaita-sans-fonts",
        "/usr/share/fonts/adwaita-mono-fonts",
        "/usr/share/fonts/dejavu-sans-fonts",
        "/usr/share/fonts/dejavu-serif-fonts",
        "/usr/share/fonts/dejavu-sans-mono-fonts",
        "/usr/share/fonts/google-noto",
        "/usr/share/fonts/google-noto-vf",
        "/usr/share/fonts/abattis-cantarell-vf-fonts",
        "/usr/share/fonts/liberation-sans-fonts",
        "/usr/share/fonts/liberation-serif-fonts",
        "/usr/share/fonts/liberation-mono-fonts",
        "/usr/share/fonts/google-carlito-fonts",
        "/usr/share/fonts/google-crosextra-caladea-fonts",
        "/usr/share/fonts/adobe-source-code-pro-fonts",
        "/usr/share/fonts",
        "/usr/local/share/fonts",
        "/System/Library/Fonts",
        "/Library/Fonts",
        "C:\\Windows\\Fonts",
    ] {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/share/fonts");
        if local.is_dir() {
            dirs.push(local);
        }
    }
    dirs
}

fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if out.len() >= limit {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_ascii_lowercase();
            if matches!(ext.as_str(), "ttf" | "otf" | "ttc") && !out.contains(&path) {
                out.push(path);
            }
        }
    }
    for sub in subdirs {
        collect_font_files(&sub, out, limit);
    }
}

/// Build a shared [`FontContext`] populated purely in Rust from system font
/// files (no `libfontconfig`, no FreeType, no HarfBuzz C libraries).
#[must_use]
pub fn build_font_context() -> FontContext {
    let mut collection = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: false,
    });

    let mut paths = Vec::new();
    // Cap at 160 font files to keep startup sub-second while covering all
    // standard sans, serif, mono, and symbol faces on desktop Linux.
    for dir in candidate_font_dirs() {
        collect_font_files(&dir, &mut paths, 160);
    }
    collection.load_fonts_from_paths(&paths);

    let set_generic = |col: &mut Collection, generic: GenericFamily, candidates: &[&str]| {
        let mut ids = Vec::new();
        for name in candidates {
            if let Some(id) = col.family_id(name) {
                ids.push(id);
            }
        }
        if !ids.is_empty() {
            col.set_generic_families(generic, ids.into_iter());
        }
    };

    set_generic(
        &mut collection,
        GenericFamily::SansSerif,
        &[
            "Adwaita Sans",
            "DejaVu Sans",
            "Noto Sans",
            "Cantarell",
            "Carlito",
            "Liberation Sans",
            "Droid Sans",
            "Arial",
            "Helvetica",
        ],
    );
    set_generic(
        &mut collection,
        GenericFamily::SystemUi,
        &[
            "Adwaita Sans",
            "Cantarell",
            "DejaVu Sans",
            "Noto Sans",
            "Liberation Sans",
        ],
    );
    set_generic(
        &mut collection,
        GenericFamily::Serif,
        &[
            "Caladea",
            "Noto Serif",
            "DejaVu Serif",
            "Liberation Serif",
            "FreeSerif",
            "Times New Roman",
            "Georgia",
        ],
    );
    set_generic(
        &mut collection,
        GenericFamily::Monospace,
        &[
            "Adwaita Mono",
            "Source Code Pro",
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "FreeMono",
            "Courier New",
        ],
    );

    FontContext {
        collection,
        source_cache: fontique::SourceCache::default(),
    }
}
