// (stub while the CPU side is converted)
pub fn has_image(_k: u64) -> bool { false }
pub fn has_glyph(_k: cosmic_text::CacheKey) -> bool { false }
pub fn read_back(_l: &super::list::List) -> Option<tiny_skia::Pixmap> { None }
pub fn bench_frame(_l: &super::list::List) {}
pub fn init_headless() -> Result<(), String> { Err("stub".into()) }
