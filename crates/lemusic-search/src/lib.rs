pub mod intent;
pub mod normalize;
pub mod rerank;
pub mod title_parser;

#[cfg(test)]
mod tests;

pub use intent::{
    classify_query, extract_bvid_canonical, extract_b23_url, parse_input_intent, ParsedInputIntent,
    QueryAnalysis,
};
pub use normalize::{
    artist_aliases, canonical_work_key, is_known_builtin_artist, normalize_key, primary_artist,
    resolve_canonical_artist, strip_html_entities, to_halfwidth_and_simp, tokenize,
};
pub use rerank::{
    dedup_and_fold_results, is_music_tid, matches_version_filter, score_bili_candidate,
    score_source_match_for_work, RerankContext,
};
pub use title_parser::{parse_bili_title, NoiseFlag, ParsedTitle, TitleParseContext};
