use std::collections::HashSet;

use lemusic_domain::{BiliSearchCandidate, QueryKind, TitleConfidence, VersionTag};

use crate::{
    classify_query, parse_bili_title, parse_input_intent, score_bili_candidate,
    score_source_match_for_work, NoiseFlag, ParsedInputIntent, RerankContext, TitleParseContext,
};

#[test]
fn intent_router_handles_all_supported_formats() {
    // Canonical BV preserving Base58 case of suffix (BV + 10 chars = 12 total)
    assert_eq!(
        parse_input_intent("bv1aB2cD3eF4"),
        ParsedInputIntent::BiliVideo {
            bvid: "BV1aB2cD3eF4".into(),
            highlight_part: None
        }
    );
    assert_eq!(
        parse_input_intent("https://www.bilibili.com/video/BV1xx411c7mD?p=3&vd_source=abc"),
        ParsedInputIntent::BiliVideo {
            bvid: "BV1xx411c7mD".into(),
            highlight_part: Some(3)
        }
    );
    // AV id
    assert_eq!(
        parse_input_intent("av170001?p=2"),
        ParsedInputIntent::BiliAid {
            aid: 170001,
            highlight_part: Some(2)
        }
    );
    // Mobile share copy with embedded b23.tv link
    assert_eq!(
        parse_input_intent("【周杰伦《晴天》官方MV】 https://b23.tv/AbCdEf123 快来看看"),
        ParsedInputIntent::BiliShortLink {
            url: "https://b23.tv/AbCdEf123".into()
        }
    );
    // Fav folder: both fid= and standalone ml
    assert_eq!(
        parse_input_intent("ml123456789"),
        ParsedInputIntent::BiliFav {
            media_id: 123456789
        }
    );
    assert_eq!(
        parse_input_intent("https://space.bilibili.com/12345/favlist?fid=987654321&ftype=create"),
        ParsedInputIntent::BiliFav {
            media_id: 987654321
        }
    );
    // Space URL
    assert_eq!(
        parse_input_intent("https://space.bilibili.com/1745584728"),
        ParsedInputIntent::BiliSpace { mid: 1745584728 }
    );
    // External playlists -> hint, never fetched as video search
    assert_eq!(
        parse_input_intent("https://music.163.com/#/playlist?id=123456"),
        ParsedInputIntent::ExternalPlaylistHint {
            platform: "网易云音乐".into(),
            raw_url: "https://music.163.com/#/playlist?id=123456".into()
        }
    );
    assert_eq!(
        parse_input_intent("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"),
        ParsedInputIntent::ExternalPlaylistHint {
            platform: "Spotify".into(),
            raw_url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into()
        }
    );
    // Local shortcut
    assert_eq!(
        parse_input_intent("local:晴天"),
        ParsedInputIntent::LocalOnly {
            query: "晴天".into()
        }
    );
}

#[test]
fn query_classifier_distinguishes_artist_song_and_ugc() {
    let empty = HashSet::new();

    // Pure artist queries (including English alias & Traditional Chinese)
    let q1 = classify_query("周杰伦", &empty);
    assert_eq!(q1.kind, QueryKind::ArtistQuery);
    assert_eq!(q1.target_artist.as_deref(), Some("周杰伦"));

    let q2 = classify_query("Jay Chou", &empty);
    assert_eq!(q2.kind, QueryKind::ArtistQuery);
    assert_eq!(q2.target_artist.as_deref(), Some("周杰伦"));

    let q3 = classify_query("陳奕迅", &empty);
    assert_eq!(q3.kind, QueryKind::ArtistQuery);
    assert_eq!(q3.target_artist.as_deref(), Some("陈奕迅"));

    // Concatenated artist+song without spaces!
    let q4 = classify_query("周杰伦晴天", &empty);
    assert_eq!(q4.kind, QueryKind::ArtistAndSong);
    assert_eq!(q4.target_artist.as_deref(), Some("周杰伦"));
    assert_eq!(q4.target_song.as_deref(), Some("晴天"));

    // Reversed song + artist
    let q5 = classify_query("富士山下 陈奕迅", &empty);
    assert_eq!(q5.kind, QueryKind::ArtistAndSong);
    assert_eq!(q5.target_artist.as_deref(), Some("陈奕迅"));
    assert_eq!(q5.target_song.as_deref(), Some("富士山下"));

    // Explicit UGC/tutorial/cover queries set exemptions
    let q6 = classify_query("晴天 吉他教学", &empty);
    assert_eq!(q6.kind, QueryKind::UgcExplicit);
    assert!(q6.exempt_noise);
    assert!(q6.exempt_instrumental);

    let q7 = classify_query("AI周杰伦 翻唱", &empty);
    assert_eq!(q7.kind, QueryKind::UgcExplicit);
    assert!(q7.exempt_ai);
    assert!(q7.exempt_cover);
}

#[test]
fn title_parser_v2_fixes_all_seven_catastrophe_cases_and_more() {
    let ctx = TitleParseContext::default();

    // Case 1: Bracket containing noise word + real song & artist (must NOT nuke bracket!)
    let p1 = parse_bili_title("【周杰伦 晴天 无损】纯享版", "怀旧音乐铺", &ctx);
    assert_eq!(p1.title, "晴天");
    assert_eq!(p1.artist, "周杰伦");
    assert!(p1.artist_reliable);

    // Case 2: Reversed `Song - Artist` (must NOT swap into Artist="晴天"!)
    let p2 = parse_bili_title("晴天 - 周杰伦 (高音质无损)", "音乐分享君", &ctx);
    assert_eq!(p2.title, "晴天");
    assert_eq!(p2.artist, "周杰伦");
    assert!(p2.artist_reliable);

    // Case 3: Official label template `Artist Bilingual【Title Bilingual】Official MV`
    let p3 = parse_bili_title(
        "周杰伦 Jay Chou【晴天 Sunny Day】Official MV",
        "杰威尔音乐",
        &ctx,
    );
    assert_eq!(p3.title, "晴天");
    assert_eq!(p3.artist, "周杰伦");
    assert!(p3.artist_reliable);
    assert!(p3.version_tags.contains(&VersionTag::OfficialMv));

    let p3b = parse_bili_title(
        "五月天 Mayday【倔强 Stubborn】Official Music Video",
        "相信音乐",
        &ctx,
    );
    assert_eq!(p3b.title, "倔强");
    assert_eq!(p3b.artist, "五月天");
    assert!(p3b.version_tags.contains(&VersionTag::OfficialMv));

    // Case 4: Dual guillemets (song vs album)
    let p4 = parse_bili_title("周杰伦《稻香》2008年专辑《魔杰座》官方MV", "经典华语台", &ctx);
    assert_eq!(p4.title, "稻香");
    assert_eq!(p4.artist, "周杰伦");
    assert_eq!(p4.album_hint.as_deref(), Some("魔杰座"));

    // Case 5: Movie theme song dual guillemets
    let p5 = parse_bili_title(
        "电影《不能说的秘密》同名主题曲《不能说的秘密》周杰伦",
        "影视金曲",
        &ctx,
    );
    assert_eq!(p5.title, "不能说的秘密");
    assert_eq!(p5.artist, "周杰伦");

    // Case 6: No-space hyphen + trailing noise without guillemets
    let p6 = parse_bili_title("周杰伦-晴天 4K60帧 Hi-Res无损完整版", "发烧音频", &ctx);
    assert_eq!(p6.title, "晴天");
    assert_eq!(p6.artist, "周杰伦");

    // Case 7: Japanese guillemets + Official Music Video
    let p7 = parse_bili_title("YOASOBI「アイドル」Official Music Video", "Ayase / YOASOBI", &ctx);
    assert_eq!(p7.title, "アイドル");
    assert_eq!(p7.artist, "YOASOBI");
    assert!(p7.version_tags.contains(&VersionTag::OfficialMv));

    // Case 8: Protected hyphenated artist `A-Lin`
    let p8 = parse_bili_title(
        "A-Lin - 给我一个理由忘记 (Official Music Video)",
        "索尼音乐中国",
        &ctx,
    );
    assert_eq!(p8.title, "给我一个理由忘记");
    assert_eq!(p8.artist, "A-Lin");

    // Case 9: Leading marketing lyric quote before guillemet
    let p9 = parse_bili_title(
        "“故事的小黄花 从出生那年就飘着”《晴天》周杰伦 一听就回到青春！",
        "音乐小铺",
        &ctx,
    );
    assert_eq!(p9.title, "晴天");
    assert_eq!(p9.artist, "周杰伦");

    // Case 10: AI Cover detection
    let p10 = parse_bili_title("【AI周杰伦】十年 RVC模型翻唱", "AI翻唱实验室", &ctx);
    assert!(p10.version_tags.contains(&VersionTag::AiCover));
    assert!(p10.noise_flags.contains(&NoiseFlag::AiCover));

    // Case 11: Unstructured clickbait title + aggregator uploader -> honest RawFallback, NEVER label as artist
    let p11 = parse_bili_title("深夜emo必备！听完这首直接破防！", "emo音乐台", &ctx);
    assert_eq!(p11.artist, "");
    assert!(!p11.artist_reliable);
    assert_eq!(p11.confidence, TitleConfidence::RawFallback);

    // Case 12: Record label uploader without extractable artist -> artist_reliable = false
    let p12 = parse_bili_title("《神秘新曲》官方MV", "索尼音乐中国", &ctx);
    assert_eq!(p12.title, "神秘新曲");
    assert_eq!(p12.artist, "");
    assert!(!p12.artist_reliable);

    // Case 13: Preserves Live & Cover version tags instead of erasing them
    let p13 = parse_bili_title("【4K Hi-Res】陈奕迅《富士山下》红馆演唱会Live现场版", "Eason收藏", &ctx);
    assert_eq!(p13.title, "富士山下");
    assert_eq!(p13.artist, "陈奕迅");
    assert!(p13.version_tags.contains(&VersionTag::Live));

    // Case 14: HTML entity & highlight tag cleanup
    let p14 = parse_bili_title(
        "<em class=\"keyword\">林俊杰</em> - <em class=\"keyword\">江南</em> (HD &amp; 无损)",
        "音乐馆",
        &ctx,
    );
    assert_eq!(p14.title, "江南");
    assert_eq!(p14.artist, "林俊杰");

    // Case 15: Query-context disambiguation for an unknown indie artist `Song - IndieArtist`
    let q_ctx = TitleParseContext {
        target_artist: Some("夏日入侵企画"),
        target_song: None,
        known_artists: None,
    };
    let p15 = parse_bili_title("想去海边 - 夏日入侵企画", "独立音乐分享", &q_ctx);
    assert_eq!(p15.title, "想去海边");
    assert_eq!(p15.artist, "夏日入侵企画");
    assert_eq!(p15.confidence, TitleConfidence::ParsedHigh);
}

#[test]
fn reranker_demotes_ai_covers_mashups_and_label_teasers_when_searching_artist() {
    let empty = HashSet::new();
    let q = classify_query("周杰伦", &empty);
    let verified: HashSet<u64> = [1745584728u64].into_iter().collect();
    let lib = HashSet::new();
    let disliked = HashSet::new();
    let rctx = RerankContext {
        query: &q,
        verified_mids: &verified,
        library_bvids: &lib,
        disliked_ids: &disliked,
    };
    let pctx = TitleParseContext {
        target_artist: q.target_artist.as_deref(),
        target_song: q.target_song.as_deref(),
        known_artists: None,
    };

    let make = |bvid: &str, title: &str, up: &str, mid: u64, dur_s: u64, plays: u64, tid: u32| {
        let c = BiliSearchCandidate {
            bvid: bvid.into(),
            cid: None,
            title: title.into(),
            uploader: up.into(),
            uploader_mid: mid,
            cover_url: String::new(),
            duration_ms: dur_s * 1000,
            play_count: plays,
            tid,
            match_score: 0.0,
            score_reason: String::new(),
        };
        let p = parse_bili_title(&c.title, &c.uploader, &pctx);
        let (sc, _) = score_bili_candidate(&c, &p, &rctx);
        sc
    };

    let official_song = make(
        "BV1official01",
        "周杰伦 Jay Chou【晴天 Sunny Day】Official MV",
        "杰威尔音乐",
        1745584728,
        270,
        500_000,
        193,
    );
    let label_teaser = make(
        "BV1teaser0001",
        "周杰伦 新专辑抢先听 20秒预告花絮",
        "杰威尔音乐",
        1745584728,
        22,
        2_000_000,
        130,
    );
    let ai_cover = make(
        "BV1aicover001",
        "【AI周杰伦】翻唱《孤勇者》RVC模型",
        "AI音乐工坊",
        99999,
        255,
        8_000_000,
        31,
    );
    let mashup = make(
        "BV1mashup0001",
        "周杰伦最火50首经典金曲合集 2小时无损循环播放",
        "怀旧金曲馆",
        88888,
        7200,
        10_000_000,
        130,
    );
    let tutorial = make(
        "BV1tutor00001",
        "周杰伦晴天吉他教学 零基础扒谱教程",
        "吉他老师",
        77777,
        620,
        900_000,
        59,
    );

    assert!(official_song > 80.0, "official_song={official_song}");
    assert!(official_song > label_teaser + 40.0, "teaser={label_teaser}");
    assert!(official_song > ai_cover + 40.0, "ai_cover={ai_cover}");
    assert!(official_song > mashup + 40.0, "mashup={mashup}");
    assert!(official_song > tutorial + 40.0, "tutorial={tutorial}");
}

#[test]
fn reranker_respects_explicit_tutorial_or_ai_query_exemptions() {
    let empty = HashSet::new();
    let empty_mids: HashSet<u64> = HashSet::new();
    let q = classify_query("晴天 吉他教学", &empty);
    let rctx = RerankContext {
        query: &q,
        verified_mids: &empty_mids,
        library_bvids: &empty,
        disliked_ids: &empty,
    };
    let pctx = TitleParseContext::default();
    let tut = BiliSearchCandidate {
        bvid: "BV1tut1111111".into(),
        cid: None,
        title: "周杰伦晴天吉他教学 零基础扒谱教程".into(),
        uploader: "吉他老师".into(),
        uploader_mid: 123,
        cover_url: String::new(),
        duration_ms: 420_000,
        play_count: 100_000,
        tid: 59,
        match_score: 0.0,
        score_reason: String::new(),
    };
    let parsed = parse_bili_title(&tut.title, &tut.uploader, &pctx);
    let (sc, _) = score_bili_candidate(&tut, &parsed, &rctx);
    assert!(sc >= 50.0, "explicit tutorial query must NOT be penalized: {sc}");
}

#[test]
fn work_source_matcher_uses_reference_duration_to_pick_studio_original() {
    let verified: HashSet<u64> = [1745584728u64].into_iter().collect();
    let pctx = TitleParseContext {
        target_artist: Some("周杰伦"),
        target_song: Some("晴天"),
        known_artists: None,
    };

    let original = BiliSearchCandidate {
        bvid: "BV1orig000001".into(),
        cid: None,
        title: "周杰伦 Jay Chou【晴天 Sunny Day】Official MV".into(),
        uploader: "杰威尔音乐".into(),
        uploader_mid: 1745584728,
        cover_url: String::new(),
        duration_ms: 270_000,
        play_count: 100_000,
        tid: 193,
        match_score: 0.0,
        score_reason: String::new(),
    };
    let ai_fake = BiliSearchCandidate {
        bvid: "BV1fake000002".into(),
        cid: None,
        title: "【AI周杰伦】晴天 RVC重制版".into(),
        uploader: "AI搬运".into(),
        uploader_mid: 555,
        cover_url: String::new(),
        duration_ms: 269_000,
        play_count: 5_000_000,
        tid: 31,
        match_score: 0.0,
        score_reason: String::new(),
    };
    let teaser = BiliSearchCandidate {
        bvid: "BV1clip000003".into(),
        cid: None,
        title: "周杰伦《晴天》MV精彩片段".into(),
        uploader: "杰威尔音乐".into(),
        uploader_mid: 1745584728,
        cover_url: String::new(),
        duration_ms: 28_000,
        play_count: 2_000_000,
        tid: 193,
        match_score: 0.0,
        score_reason: String::new(),
    };

    let s_orig = score_source_match_for_work(
        &original,
        &parse_bili_title(&original.title, &original.uploader, &pctx),
        "晴天",
        "周杰伦",
        Some(269_000),
        false,
        &verified,
    );
    let s_ai = score_source_match_for_work(
        &ai_fake,
        &parse_bili_title(&ai_fake.title, &ai_fake.uploader, &pctx),
        "晴天",
        "周杰伦",
        Some(269_000),
        false,
        &verified,
    );
    let s_clip = score_source_match_for_work(
        &teaser,
        &parse_bili_title(&teaser.title, &teaser.uploader, &pctx),
        "晴天",
        "周杰伦",
        Some(269_000),
        false,
        &verified,
    );

    assert!(s_orig >= 85.0, "s_orig={s_orig}");
    assert!(s_orig > s_ai + 35.0, "s_ai={s_ai}");
    assert!(s_orig > s_clip + 50.0, "s_clip={s_clip}");
}
