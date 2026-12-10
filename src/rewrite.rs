//! Rewrite layer: LLM-assisted rewriting behind an OpenAI-compatible
//! endpoint (Ollama on the Mac today, the homelab vLLM node later), with
//! best-of-N candidate selection gated by Voice Lock. Prompting follows the
//! QUILL spec rule: positive instructions only - say what to do, never what
//! to avoid.

use crate::voice_lock::{self, Profile, VoiceScore};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewriteConfig {
    /// Base URL, e.g. "http://localhost:11434" for Ollama.
    pub endpoint: String,
    pub model: String,
    /// Candidates generated per request; highest Voice Lock score wins.
    pub candidates: u32,
    /// Minimum Voice Lock score to accept a candidate; below this QUILL
    /// keeps the original text.
    pub voice_threshold: u8,
    pub temperature: f64,
}

impl Default for RewriteConfig {
    fn default() -> Self {
        RewriteConfig {
            endpoint: "http://localhost:11434".into(),
            model: "llama3.1:8b".into(),
            candidates: 3,
            voice_threshold: 70,
            temperature: 0.7,
        }
    }
}

/// The system prompt. Positive instructions only, per the spec rule.
pub const SYSTEM_PROMPT: &str = "\
You rewrite text so it reads as if the author wrote it themselves.

Follow the author's style profile faithfully: match their typical sentence \
length and rhythm, their punctuation habits, and their natural word choice. \
Write concrete, direct sentences. Vary sentence lengths the way natural \
speech does. Prefer plain verbs and specific nouns.";

pub fn user_prompt(text: &str) -> String {
    format!(
        "Rewrite the following text in the author's voice. Keep the meaning, \
tone, and any factual content exactly as they are. Return only the \
rewritten text.\n\n---\n\n{}",
        text
    )
}

/// Transport so tests can mock the LLM; production uses OllamaClient.
pub trait ChatClient {
    fn complete(&self, cfg: &RewriteConfig, system: &str, user: &str) -> Result<String, String>;
}

pub struct OllamaClient;

impl ChatClient for OllamaClient {
    fn complete(&self, cfg: &RewriteConfig, system: &str, user: &str) -> Result<String, String> {
        let url = format!("{}/v1/chat/completions", cfg.endpoint.trim_end_matches('/'));
        let body = serde_json::json!({
            "model": cfg.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ],
            "temperature": cfg.temperature,
        });
        let resp: serde_json::Value = ureq::post(&url)
            .timeout(std::time::Duration::from_secs(120))
            .send_json(body)
            .map_err(|e| format!("rewrite request failed: {e}"))?
            .into_json()
            .map_err(|e| format!("rewrite response not JSON: {e}"))?;
        resp.get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .map(String::from)
            .ok_or_else(|| format!("unexpected rewrite response shape: {resp}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewriteOutcome {
    /// The accepted text: best candidate above threshold, else the original.
    pub text: String,
    /// True when no candidate cleared the bar and the original was kept.
    pub kept_original: bool,
    /// Voice Lock score of the accepted text (original scores too).
    pub voice_score: u8,
    /// Every candidate with its score, in generation order.
    pub candidate_scores: Vec<VoiceScore>,
}

/// Generate `cfg.candidates` rewrites, score each against the profile, and
/// accept the best one that clears the threshold.
pub fn rewrite(
    text: &str,
    profile: &Profile,
    cfg: &RewriteConfig,
    client: &dyn ChatClient,
) -> Result<RewriteOutcome, String> {
    let original_score = voice_lock::score(text, profile).score;
    let mut best: Option<(String, VoiceScore)> = None;
    let mut candidate_scores = Vec::new();
    for _ in 0..cfg.candidates {
        let raw = client.complete(cfg, SYSTEM_PROMPT, &user_prompt(text))?;
        let candidate = raw.trim().to_string();
        if candidate.is_empty() {
            continue;
        }
        let s = voice_lock::score(&candidate, profile);
        candidate_scores.push(s.clone());
        let better = match &best {
            Some((_, bs)) => s.score > bs.score,
            None => true,
        };
        if better {
            best = Some((candidate, s));
        }
    }
    match best {
        Some((candidate, s)) if s.score >= cfg.voice_threshold && s.score >= original_score => {
            Ok(RewriteOutcome {
                text: candidate,
                kept_original: false,
                voice_score: s.score,
                candidate_scores,
            })
        }
        _ => Ok(RewriteOutcome {
            text: text.to_string(),
            kept_original: true,
            voice_score: original_score,
            candidate_scores,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const HUMAN_A: &str = "I got up at five because the farm doesn't wait. Fed the birds, checked the fence line, and found the gate latch bent again. Dad says we've bent that same latch four summers running. Fine. I bent it back and made coffee.";
    const HUMAN_B: &str = "Scouting taught me to plan for rain even when the forecast is clear. We ran the meeting anyway, three scouts short, and it worked. You improvise, you keep the kids moving, you write down what broke. That's the whole job, honestly.";

    struct MockClient {
        replies: RefCell<Vec<String>>,
    }

    impl ChatClient for MockClient {
        fn complete(&self, _cfg: &RewriteConfig, _s: &str, _u: &str) -> Result<String, String> {
            let mut q = self.replies.borrow_mut();
            if q.is_empty() {
                return Err("mock exhausted".into());
            }
            Ok(q.remove(0))
        }
    }

    #[test]
    fn picks_best_candidate() {
        let profile = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let stiff = "It is important to note that the project was completed on time. Furthermore, all stakeholders were satisfied.";
        let loose = "We finished the project on time and everyone was happy about it. That doesn't happen every week, honestly.";
        let client = MockClient {
            replies: RefCell::new(vec![stiff.into(), loose.into(), stiff.into()]),
        };
        let cfg = RewriteConfig::default();
        let out = rewrite(stiff, &profile, &cfg, &client).unwrap();
        assert_eq!(out.candidate_scores.len(), 3);
        assert!(!out.kept_original);
        assert_eq!(out.text, loose);
    }

    #[test]
    fn falls_back_to_original_when_all_candidates_stocky() {
        let profile = Profile::build("david", &[HUMAN_A, HUMAN_B]);
        let original = "We fixed the gate latch again and made coffee.";
        let stocky = "It is important to note that the gate latch was repaired. Furthermore, this undertaking plays a crucial role in farm operations.";
        let client = MockClient {
            replies: RefCell::new(vec![stocky.into(); 3]),
        };
        let cfg = RewriteConfig {
            voice_threshold: 70,
            ..Default::default()
        };
        let out = rewrite(original, &profile, &cfg, &client).unwrap();
        assert!(out.kept_original);
        assert_eq!(out.text, original);
    }

    #[test]
    fn config_serializes() {
        let cfg = RewriteConfig::default();
        let j = serde_json::to_string(&cfg).unwrap();
        let back: RewriteConfig = serde_json::from_str(&j).unwrap();
        assert_eq!(back.model, cfg.model);
        assert_eq!(back.candidates, 3);
    }
}
