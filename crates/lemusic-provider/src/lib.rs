pub mod bili;
mod catalog;
pub mod catalog_meta;
pub use catalog::LabelUpload;
pub use catalog_meta::{search_public_catalog, CatalogSearchResult, CatalogSongMeta};
pub mod lyrics;
pub mod wbi;

pub use bili::{
    extract_bvid, extract_fav_media_id, is_bili_music_tid, normalize_url, parse_duration_str_ms,
    strip_html_tags, BiliPagedSearch, BiliProvider,
};
pub use lyrics::{fetch_public_lyrics, lookup_acoustid};
pub use wbi::WbiKeys;
