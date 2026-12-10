// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Voice Lock: offline stylometry profile of David's own writing, plus a
//! scorer that measures how close any text (or a proposed rewrite) sits to
//! that profile. Framed as style hygiene: it keeps rewrites sounding like
//! the author, and flags AI-flavored stock phrasing.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Features {
    /// Mean sentence length in words.
    pub avg_sentence_len: f64,
    /// Population stddev of sentence lengths (burstiness proxy).
    pub sentence_len_stddev: f64,
    pub commas_per_sentence: f64,
    pub semicolons_per_sentence: f64,
    pub dashes_per_sentence: f64,
    /// Share of words that are common function words.
    pub function_word_ratio: f64,
    /// Type-token ratio over the whole text.
    pub type_token_ratio: f64,
    pub avg_word_len: f64,
}

pub const FUNCTION_WORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "of", "to", "in", "on", "for", "with", "at", "by",
    "from", "as", "is", "are", "was", "were", "be", "been", "being", "it", "its", "this",
    "that", "these", "those", "i", "my", "we", "our", "you", "your", "he", "she", "they",
    "them", "his", "her", "their", "not", "no", "so", "if", "then", "than", "there", "here",
];

/// Phrases that read as AI-default filler. Detection powers the stock-hit
/// penalty; framing is style hygiene, not detection evasion.
pub const STOCK_PHRASES: &[&str] = &[
    "it is important to note",
    "it's important to note",
    "it is worth noting",
    "delve into",
    "delves into",
    "in today's fast-paced world",
    "in the realm of",
    "navigating the complexities",
    "a testament to",
    "underscores the importance",
    "plays a crucial role",
    "plays a vital role",
    "in conclusion",
    "furthermore,",
    "moreover,",
    "additionally,",
    "it should be noted",
    "let's dive in",
    "unlock the",
    "elevate your",
    "game-changer",
    "in the ever-evolving landscape",
];

fn sentences(text: &str) -> Vec<&str> {
    text.split(['.', '!', '?'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

pub fn analyze(text: &str) -> Features {
    let sents = sentences(text);
    let lens: Vec<f64> = sents.iter().map(|s| words(s).len() as f64).collect();
    let n = lens.len().max(1) as f64;
    let avg = lens.iter().sum::<f64>() / n;
    let var = lens.iter().map(|l| (l - avg).powi(2)).sum::<f64>() / n;

    let ws = words(text);
    let total_words = ws.len().max(1) as f64;
    let fn_ratio = ws.iter().filter(|w| FUNCTION_WORDS.contains(&w.as_str())).count() as f64
        / total_words;
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for w in &ws {
        *counts.entry(w.as_str()).or_default() += 1;
    }
    let ttr = counts.len() as f64 / total_words;

    let commas = text.matches(',').count() as f64;
    let semis = text.matches(';').count() as f64;
    let dashes = text.matches(" - ").count() as f64 + text.matches("--").count() as f64;
    let avg_word_len = ws.iter().map(|w| w.len()).sum::<usize>() as f64 / total_words;

    Features {
        avg_sentence_len: avg,
        sentence_len_stddev: var.sqrt(),
        commas_per_sentence: commas / n,
        semicolons_per_sentence: semis / n,
        dashes_per_sentence: dashes / n,
        function_word_ratio: fn_ratio,
        type_token_ratio: ttr,
        avg_word_len,
    }
}

pub fn stock_hits(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    STOCK_PHRASES
        .iter()
        .copied()
        .filter(|p| lower.contains(p))
        .collect()
}

/// A profile is the mean feature vector over one or more genuine samples.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    pub mean: Features,
    /// Per-feature tolerances used for scoring (natural spread of the author).
    pub spread: Features,
}

impl Profile {
    pub fn build(name: &str, samples: &[&str]) -> Profile {
        let feats: Vec<Features> = samples.iter().map(|s| analyze(s)).collect();
        let n = feats.len().max(1) as f64;
        let mean_of = |f: &dyn Fn(&Features) -> f64| feats.iter().map(f).sum::<f64>() / n;
        let mean = Features {
            avg_sentence_len: mean_of(&|x| x.avg_sentence_len),
            sentence_len_stddev: mean_of(&|x| x.sentence_len_stddev),
            commas_per_sentence: mean_of(&|x| x.commas_per_sentence),
            semicolons_per_sentence: mean_of(&|x| x.semicolons_per_sentence),
            dashes_per_sentence: mean_of(&|x| x.dashes_per_sentence),
            function_word_ratio: mean_of(&|x| x.function_word_ratio),
            type_token_ratio: mean_of(&|x| x.type_token_ratio),
            avg_word_len: mean_of(&|x| x.avg_word_len),
        };
        // Spread: mean absolute deviation per feature, floored so a single
        // sample or unusually uniform text can't zero out a dimension.
        let mad_of = |f: &dyn Fn(&Features) -> f64| {
            feats.iter().map(|x| (f(x) - f(&mean)).abs()).sum::<f64>() / n
        };
        let spread = Features {
            avg_sentence_len: mad_of(&|x| x.avg_sentence_len).max(2.0),
            sentence_len_stddev: mad_of(&|x| x.sentence_len_stddev).max(1.0),
            commas_per_sentence: mad_of(&|x| x.commas_per_sentence).max(0.15),
            semicolons_per_sentence: mad_of(&|x| x.semicolons_per_sentence).max(0.05),
            dashes_per_sentence: mad_of(&|x| x.dashes_per_sentence).max(0.05),
            function_word_ratio: mad_of(&|x| x.function_word_ratio).max(0.02),
            type_token_ratio: mad_of(&|x| x.type_token_ratio).max(0.03),
            avg_word_len: mad_of(&|x| x.avg_word_len).max(0.15),
        };
        Profile { name: name.to_string(), mean, spread }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceScore {
    /// 0-100; 100 = sits squarely inside the profile.
    pub score: u8,
    pub stock_hits: Vec<String>,
    /// Worst-offending features, sorted by normalized distance.
    pub outliers: Vec<(String, f64)>,
}

#[allow(clippy::type_complexity)]
const WEIGHTS: [(&str, fn(&Features) -> f64, f64); 8] = [
    ("sentence_length", |f| f.avg_sentence_len, 2.0),
    ("burstiness", |f| f.sentence_len_stddev, 1.5),
    ("commas", |f| f.commas_per_sentence, 1.0),
    ("semicolons", |f| f.semicolons_per_sentence, 0.5),
    ("dashes", |f| f.dashes_per_sentence, 0.5),
    ("function_words", |f| f.function_word_ratio, 2.0),
    ("lexical_variety", |f| f.type_token_ratio, 1.5),
    ("word_length", |f| f.avg_word_len, 1.0),
];

/// Score text against a profile. Each feature contributes a penalty of its
/// normalized distance beyond tolerance, scaled by weight; stock phrases
/// subtract a flat penalty each.
pub fn score(text: &str, profile: &Profile) -> VoiceScore {
    let f = analyze(text);
    let mut penalty = 0.0;
    let mut outliers: Vec<(String, f64)> = Vec::new();
    for (name, get, w) in WEIGHTS {
        let d = get(&f) - get(&profile.mean);
        let tol = get(&profile.spread);
        let excess = ((d.abs() - tol).max(0.0) / tol).min(3.0);
        if excess > 0.0 {
            outliers.push((name.to_string(), excess));
        }
        penalty += w * excess;
    }
    let hits: Vec<String> = stock_hits(text).into_iter().map(String::from).collect();
    penalty += 4.0 * hits.len() as f64;
    outliers.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let s = (100.0 - penalty).round().clamp(0.0, 100.0) as u8;
    VoiceScore { score: s, stock_hits: hits, outliers }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUMAN_A: &str = "I got up at five because the farm doesn't wait. Fed the birds, checked the fence line, and found the gate latch bent again. Dad says we've bent that same latch four summers running. Fine. I bent it back and made coffee.";
    const HUMAN_B: &str = "Scouting taught me to plan for rain even when the forecast is clear. We ran the meeting anyway, three scouts short, and it worked. You improvise, you keep the kids moving, you write down what broke. That's the whole job, honestly.";

    const AI_TEXT: &str = "In today's fast-paced world, effective communication plays a crucial role. It is important to note that leveraging these strategies can elevate your writing. Furthermore, navigating the complexities of modern prose underscores the importance of clarity. Moreover, a testament to this approach is its versatility. Additionally, it is worth noting that one must delve into the details.";

    #[test]
    fn profile_builds_and_serializes() {
        let p = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let j = serde_json::to_string(&p).unwrap();
        let back: Profile = serde_json::from_str(&j).unwrap();
        assert!((back.mean.avg_sentence_len - p.mean.avg_sentence_len).abs() < 1e-9 && (back.spread.type_token_ratio - p.spread.type_token_ratio).abs() < 1e-9);
        assert!(p.mean.avg_sentence_len > 2.0);
    }

    #[test]
    fn own_writing_scores_high() {
        let p = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let s = score(HUMAN_B, &p);
        assert!(s.score >= 70, "own text scored low: {:?}", s);
        assert!(s.stock_hits.is_empty());
    }

    #[test]
    fn ai_stock_text_scores_low_and_reports_hits() {
        let p = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let s = score(AI_TEXT, &p);
        assert!(s.score < 60, "AI-ish text scored high: {:?}", s);
        assert!(s.stock_hits.len() >= 4, "expected stock hits: {:?}", s.stock_hits);
        assert!(!s.outliers.is_empty());
    }

    #[test]
    fn rewrite_comparison_orders_correctly() {
        // A rewrite tightened toward the author's voice should score at least
        // as high as the stocky original.
        let p = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let stiff = "It is important to note that the project was completed on time. Furthermore, all stakeholders were satisfied.";
        let loose = "We finished the project on time and everyone was happy about it. That doesn't happen every week, honestly.";
        assert!(score(loose, &p).score >= score(stiff, &p).score);
    }
}
