use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;

/// Built-in canonical artist names and common aliases (Chinese / English / stage names).
/// Used for artist-query detection, `A - B` title disambiguation, and alias unification.
pub const ARTIST_ALIASES: &[(&str, &[&str])] = &[
    ("周杰伦", &["jay chou", "jay", "周董", "周杰倫"]),
    ("陈奕迅", &["eason chan", "eason", "陳奕迅"]),
    ("邓紫棋", &["g.e.m.", "gem", "g.e.m", "鄧紫棋"]),
    ("林俊杰", &["jj lin", "jj", "林俊傑"]),
    ("五月天", &["mayday"]),
    ("王力宏", &["leehom wang", "leehom"]),
    ("陶喆", &["david tao"]),
    ("方大同", &["khalil fong"]),
    ("孙燕姿", &["stefanie sun", "孫燕姿"]),
    ("蔡依林", &["jolin tsai", "jolin"]),
    ("张学友", &["jacky cheung", "張學友"]),
    ("张国荣", &["leslie cheung", "張國榮", "哥哥"]),
    ("王菲", &["faye wong"]),
    ("周深", &["charlie zhou", "卡布叻"]),
    ("薛之谦", &["joker xue", "薛之謙"]),
    ("李荣浩", &["ronghao li", "李榮浩"]),
    ("毛不易", &["mao buyi"]),
    ("许嵩", &["vae", "許嵩"]),
    ("汪苏泷", &["silence wang", "汪蘇瀧"]),
    ("华晨宇", &["hua chenyu", "華晨宇"]),
    ("张杰", &["jason zhang", "張杰"]),
    ("林宥嘉", &["yoga lin"]),
    ("田馥甄", &["hebe tien", "hebe"]),
    ("张惠妹", &["amei", "a-mei", "張惠妹"]),
    ("梁静茹", &["fish leong", "梁靜茹"]),
    ("刘德华", &["andy lau", "劉德華"]),
    ("郭富城", &["aaron kwok"]),
    ("黎明", &["leon lai"]),
    ("谭咏麟", &["alan tam", "譚詠麟"]),
    ("陈百强", &["danny chan", "陳百強"]),
    ("黄家驹", &["wong ka kui", "黃家駒"]),
    ("Beyond", &["beyond乐队"]),
    ("伍佰", &["wu bai", "伍佰&china blue"]),
    ("李宗盛", &["jonathan lee"]),
    ("罗大佑", &["lo ta-yu", "羅大佑"]),
    ("朴树", &["pu shu", "樸樹"]),
    ("赵雷", &["zhao lei", "趙雷"]),
    ("陈粒", &["chen li", "陳粒"]),
    ("告五人", &["accusefive"]),
    ("草东没有派对", &["no party for cao dong", "草東沒有派對"]),
    ("万能青年旅店", &["omnipotent youth society", "萬能青年旅店"]),
    ("苏打绿", &["sodagreen", "魚丁糸", "蘇打綠"]),
    ("卢广仲", &["crowd lu", "盧廣仲"]),
    ("蔡健雅", &["tanya chua"]),
    ("莫文蔚", &["karen mok"]),
    ("容祖儿", &["joey yung", "容祖兒"]),
    ("杨千嬅", &["miriam yeung", "楊千嬅"]),
    ("古巨基", &["leo ku"]),
    ("谢霆锋", &["nicholas tse", "謝霆鋒"]),
    ("李克勤", &["hacken lee"]),
    ("张敬轩", &["hins cheung", "張敬軒"]),
    ("卫兰", &["janice vidal", "衛蘭"]),
    ("林忆莲", &["sandy lam", "林憶蓮"]),
    ("郑秀文", &["sammi cheng", "鄭秀文"]),
    ("王心凌", &["cyndi wang"]),
    ("张韶涵", &["angela chang", "張韶涵"]),
    ("杨丞琳", &["rainie yang", "楊丞琳"]),
    ("梁博", &["liang bo"]),
    ("单依纯", &["shan yichun", "單依純"]),
    ("黄绮珊", &["huang qishan", "黃綺珊"]),
    ("袁娅维", &["tia ray", "袁婭維"]),
    ("郁可唯", &["yisa yu"]),
    ("张碧晨", &["diamond zhang", "張碧晨"]),
    ("任贤齐", &["richie jen", "任賢齊"]),
    ("张信哲", &["jeff chang", "張信哲"]),
    ("周华健", &["emil chau", "wakin chau", "周華健"]),
    ("光良", &["michael wong"]),
    ("品冠", &["victor wong"]),
    ("张宇", &["phil chang", "張宇"]),
    ("陈小春", &["jordan chan", "陳小春"]),
    ("郑伊健", &["ekin cheng", "鄭伊健"]),
    ("许巍", &["xu wei", "許巍"]),
    ("汪峰", &["wang feng"]),
    ("老狼", &["lao lang"]),
    ("痛仰乐队", &["miserable faith", "痛仰"]),
    ("新裤子", &["new pants", "新褲子"]),
    ("逃跑计划", &["escape plan", "逃跑計劃"]),
    ("旅行团", &["the life journey", "旅行團"]),
    ("落日飞车", &["sunset rollercoaster", "落日飛車"]),
    ("郭顶", &["guo ding", "郭頂"]),
    ("窦唯", &["dou wei", "竇唯"]),
    ("崔健", &["cui jian"]),
    ("凤凰传奇", &["phoenix legend", "鳳凰傳奇"]),
    ("A-Lin", &["黄丽玲", "黃麗玲", "alin"]),
    ("S.H.E", &["she"]),
    ("F.I.R.", &["飞儿乐团", "飛兒樂團"]),
    ("胡彦斌", &["tiger hu", "胡彥斌"]),
    ("萧敬腾", &["jam hsiao", "蕭敬騰"]),
    ("潘玮柏", &["will pan", "潘瑋柏"]),
    ("吴青峰", &["wu qing-feng", "吳青峰"]),
    ("徐佳莹", &["lala hsu", "徐佳瑩"]),
    ("魏如萱", &["waa wei"]),
    ("陈绮贞", &["cheer chen", "陳綺貞"]),
    ("张悬", &["deserts chang", "安溥", "張懸"]),
    ("刘若英", &["rene liu", "劉若英"]),
    ("那英", &["na ying"]),
    ("韩红", &["han hong", "韓紅"]),
    ("刀郎", &["dao lang"]),
    ("郑智化", &["zheng zhihua", "鄭智化"]),
    ("YOASOBI", &["夜游", "ayase"]),
    ("米津玄师", &["kenshi yonezu", "hachi", "米津玄師"]),
    ("藤井风", &["fujii kaze", "藤井風"]),
    ("Aimer", &[]),
    ("RADWIMPS", &[]),
    ("宇多田光", &["utada hikaru", "hikaru utada"]),
    ("ヨルシカ", &["yorushika", "夜鹿"]),
    ("King Gnu", &[]),
    ("Official髭男dism", &["official hige dandism", "胡子男", "髭男"]),
    ("Ado", &[]),
    ("あいみょん", &["aimyon", "爱缪", "愛繆"]),
    ("LiSA", &["织部里沙"]),
    ("Vaundy", &[]),
    ("Mrs. GREEN APPLE", &["青苹果"]),
    ("久石让", &["joe hisaishi", "久石讓"]),
    ("坂本龙一", &["ryuichi sakamoto", "坂本龍一"]),
    ("中岛美雪", &["miyuki nakajima", "中島美雪"]),
    ("中岛美嘉", &["mika nakashima", "中島美嘉"]),
    ("Taylor Swift", &["泰勒斯威夫特", "泰勒·斯威夫特", "霉霉"]),
    ("Adele", &["阿黛尔", "阿黛爾"]),
    ("Coldplay", &["酷玩乐队", "酷玩"]),
    ("Bruno Mars", &["火星哥"]),
    ("Ed Sheeran", &["黄老板", "黃老闆"]),
    ("The Weeknd", &["盆栽哥"]),
    ("Billie Eilish", &["碧梨"]),
    ("Linkin Park", &["林肯公园", "林肯公園"]),
    ("Maroon 5", &["魔力红", "魔力紅"]),
    ("Charlie Puth", &["断眉", "斷眉"]),
    ("Justin Bieber", &["贾斯汀比伯", "比伯"]),
    ("Alan Walker", &["艾伦沃克"]),
    ("Imagine Dragons", &["梦龙", "夢龍"]),
    ("OneRepublic", &["共和时代"]),
    ("Lana Del Rey", &["打雷姐"]),
    ("Michael Jackson", &["迈克尔杰克逊", "邁克爾傑克遜", "mj"]),
    ("Queen", &["皇后乐队", "皇后樂隊"]),
    ("The Beatles", &["披头士", "披頭士", "甲壳虫"]),
    ("IU", &["李知恩"]),
    ("BLACKPINK", &[]),
    ("BTS", &["防弹少年团", "防彈少年團"]),
    ("NewJeans", &[]),
    ("G-Dragon", &["权志龙", "權志龍", "gd"]),
    ("BIGBANG", &[]),
    ("EXO", &[]),
    ("TWICE", &[]),
    ("aespa", &[]),
];

fn trad_to_simp_char(c: char) -> char {
    match c {
        '倫' => '伦',
        '陳' => '陈',
        '鄧' => '邓',
        '傑' => '杰',
        '張' => '张',
        '學' => '学',
        '國' => '国',
        '榮' => '荣',
        '孫' => '孙',
        '謙' => '谦',
        '華' => '华',
        '劉' => '刘',
        '德' => '德',
        '譚' => '谭',
        '詠' => '咏',
        '強' => '强',
        '黃' => '黄',
        '駒' => '驹',
        '羅' => '罗',
        '樸' => '朴',
        '樹' => '树',
        '趙' => '赵',
        '東' => '东',
        '沒' => '没',
        '派' => '派',
        '對' => '对',
        '萬' => '万',
        '旅' => '旅',
        '蘇' => '苏',
        '綠' => '绿',
        '盧' => '卢',
        '廣' => '广',
        '兒' => '儿',
        '楊' => '杨',
        '謝' => '谢',
        '鋒' => '锋',
        '軒' => '轩',
        '衛' => '卫',
        '蘭' => '兰',
        '憶' => '忆',
        '蓮' => '莲',
        '鄭' => '郑',
        '靜' => '静',
        '單' => '单',
        '純' => '纯',
        '綺' => '绮',
        '婭' => '娅',
        '維' => '维',
        '賢' => '贤',
        '齊' => '齐',
        '許' => '许',
        '褲' => '裤',
        '計' => '计',
        '劃' => '划',
        '團' => '团',
        '飛' => '飞',
        '車' => '车',
        '頂' => '顶',
        '竇' => '窦',
        '鳳' => '凤',
        '凰' => '凰',
        '傳' => '传',
        '麗' => '丽',
        '彥' => '彦',
        '蕭' => '萧',
        '騰' => '腾',
        '瑋' => '玮',
        '吳' => '吴',
        '瑩' => '莹',
        '貞' => '贞',
        '懸' => '悬',
        '韓' => '韩',
        '紅' => '红',
        '師' => '师',
        '風' => '风',
        '讓' => '让',
        '龍' => '龙',
        '島' => '岛',
        '愛' => '爱',
        '爾' => '尔',
        '樂' => '乐',
        '隊' => '队',
        '老' => '老',
        '闆' => '板',
        '公' => '公',
        '園' => '园',
        '斷' => '断',
        '賈' => '贾',
        '夢' => '梦',
        '邁' => '迈',
        '頭' => '头',
        '彈' => '弹',
        '權' => '权',
        '曲' => '曲',
        '輯' => '辑',
        '現' => '现',
        '場' => '场',
        '無' => '无',
        '損' => '损',
        '詞' => '词',
        '預' => '预',
        '粵' => '粤',
        '語' => '语',
        '鋼' => '钢',
        '結' => '结',
        '繹' => '绎',
        '雲' => '云',
        '聲' => '声',
        '聽' => '听',
        '說' => '说',
        '開' => '开',
        '關' => '关',
        '時' => '时',
        '間' => '间',
        '來' => '来',
        '後' => '后',
        '裏' => '里',
        '這' => '这',
        '個' => '个',
        '們' => '们',
        '為' => '为',
        '與' => '与',
        '過' => '过',
        '還' => '还',
        '點' => '点',
        '從' => '从',
        '發' => '发',
        '當' => '当',
        '會' => '会',
        '經' => '经',
        '動' => '动',
        '實' => '实',
        '離' => '离',
        '願' => '愿',
        '錯' => '错',
        '難' => '难',
        '別' => '别',
        '舊' => '旧',
        '歲' => '岁',
        '淚' => '泪',
        '獨' => '独',
        '歸' => '归',
        '遠' => '远',
        '歡' => '欢',
        '戀' => '恋',
        '傷' => '伤',
        '記' => '记',
        '誰' => '谁',
        '問' => '问',
        '藍' => '蓝',
        '陽' => '阳',
        '陰' => '阴',
        '塵' => '尘',
        '煙' => '烟',
        '邊' => '边',
        '雙' => '双',
        '億' => '亿',
        '長' => '长',
        '書' => '书',
        '畫' => '画',
        '詩' => '诗',
        '韻' => '韵',
        '調' => '调',
        '節' => '节',
        '響' => '响',
        '鐘' => '钟',
        '鈴' => '铃',
        '鐵' => '铁',
        '銀' => '银',
        '銅' => '铜',
        '電' => '电',
        '馬' => '马',
        '鳥' => '鸟',
        '魚' => '鱼',
        '亞' => '亚',
        '臺' => '台',
        '灣' => '湾',
        '樓' => '楼',
        '橋' => '桥',
        '燈' => '灯',
        '熱' => '热',
        '溫' => '温',
        '涼' => '凉',
        '淺' => '浅',
        '滿' => '满',
        '虛' => '虚',
        '瘋' => '疯',
        '嘆' => '叹',
        '鹹' => '咸',
        '醜' => '丑',
        '壞' => '坏',
        '親' => '亲',
        '侶' => '侣',
        '圓' => '圆',
        '續' => '续',
        '終' => '终',
        '總' => '总',
        '恆' => '恒',
        '剎' => '刹',
        '須' => '须',
        '歷' => '历',
        '紀' => '纪',
        '錄' => '录',
        '號' => '号',
        '碼' => '码',
        '網' => '网',
        '線' => '线',
        '絡' => '络',
        '頻' => '频',
        '視' => '视',
        '鏡' => '镜',
        '臉' => '脸',
        '髮' => '发',
        '膚' => '肤',
        '體' => '体',
        '脈' => '脉',
        '靈' => '灵',
        '聖' => '圣',
        '俠' => '侠',
        '劍' => '剑',
        '槍' => '枪',
        '戰' => '战',
        '爭' => '争',
        '勝' => '胜',
        '敗' => '败',
        '輝' => '辉',
        '燦' => '灿',
        '爛' => '烂',
        '綻' => '绽',
        '飄' => '飘',
        '搖' => '摇',
        '擺' => '摆',
        '蕩' => '荡',
        '湧' => '涌',
        '濤' => '涛',
        '嶼' => '屿',
        '濱' => '滨',
        '峽' => '峡',
        '嶺' => '岭',
        '嶽' => '岳',
        '巒' => '峦',
        '葉' => '叶',
        '櫻' => '樱',
        '楓' => '枫',
        '薔' => '蔷',
        '梔' => '栀',
        '棗' => '枣',
        '檸' => '柠',
        '請' => '请',
        '訪' => '访',
        '談' => '谈',
        '幕' => '幕',
        '數' => '数',
        '滾' => '滚',
        '藝' => '艺',
        '戲' => '戏',
        '劇' => '剧',
        '影' => '影',
        '專' => '专',
        '選' => '选',
        '燒' => '烧',
        '盤' => '盘',
        '講' => '讲',
        '評' => '评',
        other => other,
    }
}

/// Convert full-width ASCII to half-width and map common Traditional CJK characters to Simplified.
pub fn to_halfwidth_and_simp(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        let mapped = match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => {
                // Keep fullwidth Chinese brackets/parens untouched for title parsing clarity?
                // Caller needing raw bracket structure uses parse_bili_title directly;
                // here normalize ASCII alnum/symbols while keeping （） intact if needed.
                let code = c as u32 - 0xFEE0;
                char::from_u32(code).unwrap_or(c)
            }
            other => trad_to_simp_char(other),
        };
        out.push(mapped);
    }
    out
}

/// Strip HTML tags (like `<em class="keyword">`) and decode common HTML entities.
pub fn strip_html_entities(raw: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    tag_re
        .replace_all(raw, "")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

/// Canonical comparison key: halfwidth + simp + lowercase + alphanumeric/CJK/Kana/Hangul only.
pub fn normalize_key(s: &str) -> String {
    to_halfwidth_and_simp(s)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Extract primary artist (strips collaboration suffixes & trailing bilingual parentheticals).
pub fn primary_artist(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_lowercase();
    for sep in [
        " feat.",
        " feat ",
        " ft.",
        " ft ",
        " featuring ",
        " × ",
        " x ",
        " & ",
        " / ",
        "/",
        "、",
        ",",
        "，",
        ";",
    ] {
        if let Some(pos) = lower.find(sep) {
            if trimmed.is_char_boundary(pos) {
                let head = trimmed[..pos].trim();
                if !head.is_empty() {
                    return head.to_string();
                }
            }
        }
    }
    // Strip bilingual suffix like "周杰伦 Jay Chou" -> resolve canonical if recognized
    if let Some(canon) = resolve_canonical_artist(trimmed) {
        return canon.to_string();
    }
    // Check if prefix before first ASCII space is a canonical CJK artist followed by English alias
    if let Some((head, tail)) = trimmed.split_once(' ') {
        let h = head.trim();
        let t = tail.trim();
        if !h.is_empty()
            && !t.is_empty()
            && h.chars().any(is_cjk)
            && t.chars().all(|c| c.is_ascii() || c == '·' || c == '.')
        {
            if let Some(canon) = resolve_canonical_artist(h) {
                return canon.to_string();
            }
            return h.to_string();
        }
    }
    trimmed.to_string()
}

pub fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{3400}'..='\u{4dbf}').contains(&c)
        || ('\u{3040}'..='\u{30ff}').contains(&c)
        || ('\u{ac00}'..='\u{d7af}').contains(&c)
}

fn alias_index() -> &'static HashMap<String, &'static str> {
    static INDEX: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut map = HashMap::new();
        for &(canon, aliases) in ARTIST_ALIASES {
            map.insert(normalize_key(canon), canon);
            for &a in aliases {
                let k = normalize_key(a);
                if !k.is_empty() {
                    map.insert(k, canon);
                }
            }
        }
        map
    })
}

/// Resolve any canonical artist name or known alias (including bilingual forms like "周杰伦 Jay Chou")
/// to its canonical display name.
pub fn resolve_canonical_artist(raw: &str) -> Option<&'static str> {
    let idx = alias_index();
    let full_key = normalize_key(raw);
    if let Some(&canon) = idx.get(&full_key) {
        return Some(canon);
    }
    // Try stripping parenthetical like "邓紫棋 (G.E.M.)" or bilingual "周杰伦 Jay Chou"
    for part in raw.split(['(', '（', ')', '）', '/', '、', ',']) {
        let k = normalize_key(part);
        if k.len() >= 2 {
            if let Some(&canon) = idx.get(&k) {
                return Some(canon);
            }
        }
    }
    // Check CJK prefix + ASCII suffix bilingual combo (e.g. "周杰伦 Jay Chou")
    let trimmed = raw.trim();
    if let Some((head, tail)) = trimmed.split_once(' ') {
        let hk = normalize_key(head);
        let tk = normalize_key(tail);
        if let Some(&c1) = idx.get(&hk) {
            if tk.is_empty() || idx.get(&tk) == Some(&c1) {
                return Some(c1);
            }
        }
        if let Some(&c2) = idx.get(&tk) {
            if hk.is_empty() || idx.get(&hk) == Some(&c2) {
                return Some(c2);
            }
        }
    }
    None
}

pub fn is_known_builtin_artist(raw: &str) -> bool {
    resolve_canonical_artist(raw).is_some()
}

/// Return known aliases for a canonical artist name.
pub fn artist_aliases(canonical: &str) -> Vec<String> {
    let key = normalize_key(canonical);
    for &(canon, aliases) in ARTIST_ALIASES {
        if normalize_key(canon) == key {
            return aliases.iter().map(|s| (*s).to_string()).collect();
        }
    }
    vec![]
}

/// Canonical work key for cross-source deduplication & `work_source_map` lookup.
pub fn canonical_work_key(artist: &str, title: &str) -> String {
    let p_artist = primary_artist(artist);
    let canon_artist = resolve_canonical_artist(&p_artist)
        .map(normalize_key)
        .unwrap_or_else(|| normalize_key(&p_artist));
    let canon_title = normalize_key(title);
    format!("{canon_artist}::{canon_title}")
}

/// Smart tokenizer splitting whitespace, punctuation, and ASCII/CJK script boundaries.
pub fn tokenize(input: &str) -> Vec<String> {
    let simp = to_halfwidth_and_simp(input).to_lowercase();
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut cur_is_cjk: Option<bool> = None;

    for c in simp.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
                cur_is_cjk = None;
            }
            continue;
        }
        let cjk = is_cjk(c);
        if let Some(prev_cjk) = cur_is_cjk {
            if prev_cjk != cjk && !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        }
        cur.push(c);
        cur_is_cjk = Some(cjk);
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Build a normalized lookup set from raw artist names plus all built-in canonical artists.
pub fn build_artist_lookup(extra_artists: &HashSet<String>) -> HashSet<String> {
    let mut set = HashSet::with_capacity(extra_artists.len() + ARTIST_ALIASES.len() * 2);
    for &(canon, aliases) in ARTIST_ALIASES {
        set.insert(normalize_key(canon));
        for &a in aliases {
            let k = normalize_key(a);
            if k.len() >= 2 {
                set.insert(k);
            }
        }
    }
    for a in extra_artists {
        let k = normalize_key(&primary_artist(a));
        if k.len() >= 2 {
            set.insert(k);
        }
    }
    set
}
