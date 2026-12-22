use std::collections::{BTreeMap, HashMap};
pub type Tags = BTreeMap<String, f32>;

// Only explicit evidence. Do not infer language from a video title's script.
const TERMS: &str = include_str!("tags.txt");

/// Return all canonical tag names from the built-in recommender taxonomy.
pub fn canonical_tag_names() -> Vec<String> {
    TERMS
        .lines()
        .filter_map(|line| {
            let label = line.split('|').next()?.trim();
            (!label.is_empty()).then(|| label.to_string())
        })
        .collect()
}
pub fn extract(text: &str, confidence: f32, tags: &mut Tags) {
    let text = text.to_lowercase();
    for line in TERMS.lines() {
        let mut aliases = line.split('|');
        let Some(label) = aliases.next() else {
            continue;
        };
        if std::iter::once(label).chain(aliases).any(|term| {
            if term.is_empty() {
                return false;
            }
            if !term.is_ascii() {
                return text.contains(term);
            }
            text.match_indices(term).any(|(i, _)| {
                !text[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
                    && !text[i + term.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
            })
        }) {
            let entry = tags.entry(label.to_owned()).or_default();
            *entry = entry.max(confidence);
        }
    }
}
pub fn from_track(t: &lemusic_domain::Track) -> Tags {
    let mut tags = Tags::new();
    extract(&t.origin_title, 0.85, &mut tags);
    if let Some(a) = &t.album {
        extract(a, 0.55, &mut tags);
    }
    if let Some(s) = &t.lyric_content {
        extract(&s.chars().take(1500).collect::<String>(), 0.25, &mut tags);
    }
    tags
}

/// Smooth catalog-level IDF weights normalized into [0.35, 1.0] so ubiquitous tags
/// ("流行", "国语") do not drown out specific genre/mood matches.
pub fn idf_weights<'a>(docs: impl IntoIterator<Item = &'a Tags>) -> HashMap<String, f32> {
    let mut df: HashMap<String, usize> = HashMap::new();
    let mut n = 0usize;
    for doc in docs {
        n += 1;
        for (tag, &weight) in doc {
            if weight > 0.0 {
                *df.entry(tag.clone()).or_default() += 1;
            }
        }
    }
    if n == 0 {
        return HashMap::new();
    }
    let nf = n as f32;
    let max_idf = (1.0 + (nf + 1.0) / 2.0).ln().max(1e-6);
    df.into_iter()
        .map(|(tag, count)| {
            let idf = (1.0 + (nf + 1.0) / (count as f32 + 1.0)).ln() / max_idf;
            (tag, idf.clamp(0.35, 1.0))
        })
        .collect()
}

pub fn weighted_affinity(tags: &Tags, profile: &Tags, idf: &HashMap<String, f32>) -> f32 {
    let w = |k: &str| idf.get(k).copied().unwrap_or(1.0);
    let dot: f32 = tags
        .iter()
        .map(|(k, v)| {
            let iw = w(k);
            (iw * v) * (iw * profile.get(k).copied().unwrap_or_default())
        })
        .sum();
    let norm = |p: &Tags| {
        p.iter()
            .map(|(k, v)| {
                let x = w(k) * v;
                x * x
            })
            .sum::<f32>()
            .sqrt()
    };
    dot / (norm(tags) * norm(profile)).max(1.0)
}

pub fn dominant_tag<'a>(
    tags: &'a Tags,
    profile: &Tags,
    idf: &HashMap<String, f32>,
) -> Option<(&'a str, f32)> {
    tags.iter()
        .filter_map(|(tag, v)| {
            let pw = profile.get(tag).copied().unwrap_or_default();
            if *v > 0.0 && pw > 0.0 {
                let iw = idf.get(tag).copied().unwrap_or(1.0);
                Some((tag.as_str(), iw * iw * *v * pw))
            } else {
                None
            }
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}
