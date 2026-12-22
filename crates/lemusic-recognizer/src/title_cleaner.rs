use lemusic_search::{parse_bili_title, TitleParseContext};

/// Clean noisy Bilibili video titles into canonical `(title, artist)`.
/// Powered by `lemusic-search`'s `TitleParser v2` (OnceLock regexes, word-level bracket
/// denoising, official label templates, dual-guillemet disambiguation & 4-layer A-B resolution).
pub fn clean_bili_title(origin_title: &str, uploader: &str) -> (String, String) {
    let parsed = parse_bili_title(origin_title, uploader, &TitleParseContext::default());
    let artist = if !parsed.artist.is_empty() {
        parsed.artist
    } else if !uploader.trim().is_empty() {
        uploader.trim().to_string()
    } else {
        "未知歌手".to_string()
    };
    (parsed.title, artist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_noisy_bili_title() {
        let (title, artist) =
            clean_bili_title("【4K Hi-Res无损】周杰伦《晴天》官方MV纯享版 #怀旧金曲", "周杰伦音乐台");
        assert_eq!(title, "晴天");
        assert_eq!(artist, "周杰伦");
    }

    #[test]
    fn test_clean_dash_title() {
        let (title, artist) =
            clean_bili_title("【翻唱】YOASOBI - 夜に駆ける (高音质完整版)", "某翻唱UP");
        assert_eq!(artist, "YOASOBI");
        assert_eq!(title, "夜に駆ける");
    }
}
