use regex::Regex;

/// Clean noisy Bilibili video titles into canonical (title, artist)
pub fn clean_bili_title(origin_title: &str, uploader: &str) -> (String, String) {
    let mut s = origin_title.trim().to_string();

    // Remove hashtag suffixes like "#翻唱 #周杰伦"
    let hash_re = Regex::new(r"#[^\s#]+").unwrap();
    s = hash_re.replace_all(&s, " ").to_string();

    // Remove noisy bracket tags containing quality/format/marketing words
    let bracket_re = Regex::new(r"[【\[（\(]([^】\]）\)]+)[】\]）\)]").unwrap();
    let noise_words = [
        "4k", "8k", "60帧", "hi-res", "hires", "无损", "纯享", "高音质", "杜比", "全景声",
        "官方", "mv", "pv", "完整版", "现场", "live", "翻唱", "cover", "自制", "字幕",
        "双语", "歌词", "动态歌词", "弹唱", "演奏", "原声", "单曲循环", "戴耳机", "建议",
        "高能", "绝美", "听哭", "循环", "收藏", "合集", "音频", "hd", "hq", "flac", "1080p",
    ];

    s = bracket_re
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let inner = caps[1].to_lowercase();
            if noise_words.iter().any(|w| inner.contains(w)) || inner.len() <= 2 {
                " ".to_string()
            } else {
                format!(" {} ", &caps[1])
            }
        })
        .to_string();

    // Extract title inside Chinese guillemets 《...》 if present
    let book_re = Regex::new(r"《([^》]+)》").unwrap();
    let extracted_book = book_re.captures(&s).map(|c| c[1].trim().to_string());

    // Normalize whitespace
    let ws_re = Regex::new(r"\s+").unwrap();
    s = ws_re.replace_all(&s, " ").trim().to_string();
    s = s.trim_matches(['-', '—', '–', '|', '/', '·', ':', '：']).trim().to_string();

    if let Some(book_title) = extracted_book {
        // Strip trailing/standalone Bilibili noise words outside 《...》 before extracting artist
        let suffix_re = Regex::new(
            r"(?i)(?:官方\s*mv|official\s*mv|mv|pv|纯享版|纯享|完整版|无损音质|无损|高音质|动态歌词|歌词版|现场版|live版|翻唱版|翻唱|hi-?res|4k|8k|60帧|flac)"
        )
        .unwrap();
        let remainder = book_re.replace_all(&s, " ").to_string();
        let remainder = suffix_re.replace_all(&remainder, " ").to_string();
        let rem_clean = ws_re
            .replace_all(&remainder, " ")
            .trim()
            .trim_matches(['-', '—', '–', '|', '/', '·', ' '])
            .to_string();
        let artist = if !rem_clean.is_empty() && rem_clean.chars().count() <= 18 {
            rem_clean
        } else {
            uploader.trim().to_string()
        };
        return (book_title, if artist.is_empty() { "未知歌手".into() } else { artist });
    }

    // Try splitting "Artist - Title" or "Title - Artist"
    for sep in [" - ", " — ", " – ", " | ", " / "] {
        if let Some((left, right)) = s.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            if !l.is_empty() && !r.is_empty() {
                // If left matches uploader closely, left is artist; otherwise heuristically pick shorter as artist
                if !uploader.is_empty() && (l.eq_ignore_ascii_case(uploader) || uploader.contains(l)) {
                    return (r.to_string(), l.to_string());
                }
                if !uploader.is_empty() && (r.eq_ignore_ascii_case(uploader) || uploader.contains(r)) {
                    return (l.to_string(), r.to_string());
                }
                return (l.to_string(), r.to_string());
            }
        }
    }

    let final_title = if s.is_empty() {
        origin_title.trim().to_string()
    } else {
        s
    };
    let final_artist = if uploader.trim().is_empty() {
        "未知歌手".to_string()
    } else {
        uploader.trim().to_string()
    };
    (final_title, final_artist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_noisy_bili_title() {
        let (title, artist) = clean_bili_title("【4K Hi-Res无损】周杰伦《晴天》官方MV纯享版 #怀旧金曲", "周杰伦音乐台");
        assert_eq!(title, "晴天");
        assert_eq!(artist, "周杰伦");
    }

    #[test]
    fn test_clean_dash_title() {
        let (title, artist) = clean_bili_title("【翻唱】YOASOBI - 夜に駆ける (高音质完整版)", "某翻唱UP");
        assert_eq!(title, "YOASOBI");
        assert_eq!(artist, "夜に駆ける");
    }
}
