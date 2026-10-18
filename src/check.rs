// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! The `check` command: extract a document's body text, run the engine, and
//! print suggestions grouped by span.

use crate::engine::Engine;

/// Run the engine over a document and print (or emit as JSON) the report.
pub fn run(path: &str, json: bool) -> anyhow::Result<()> {
    let handler = crate::scrub::handler_for(path)?;
    let extracted = handler.extract_text(path)?;

    let started = std::time::Instant::now();
    let config = crate::dict::DictConfig::load(&crate::dict::DictConfig::config_path())?;
    let mut engine = Engine::with_config(&config);
    engine.add_pack_rules(crate::pack::load_enabled()?);
    let suggestions = engine.check(&extracted.text);
    let elapsed = started.elapsed();

    if json {
        let doc = serde_json::json!({
            "file": path,
            "elapsed_ms": elapsed.as_millis() as u64,
            "suggestions": suggestions,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
        return Ok(());
    }

    println!(
        "{path}: {} suggestion(s) in {}ms",
        suggestions.len(),
        elapsed.as_millis()
    );
    if suggestions.is_empty() {
        return Ok(());
    }
    // Group consecutive suggestions that share a span.
    let mut i = 0;
    while i < suggestions.len() {
        let start = i;
        let (cs, ce) = (suggestions[i].char_start, suggestions[i].char_end);
        while i < suggestions.len()
            && suggestions[i].char_start == cs
            && suggestions[i].char_end == ce
        {
            i += 1;
        }
        let group = &suggestions[start..i];
        println!("  [{}..{}] {}", cs, ce, group[0].text);
        for s in group {
            println!("    [{}] {}: {}", s.level, s.rule_id, s.message);
            for fix in &s.fixes {
                match fix {
                    crate::engine::FixAction::Replace(text) => {
                        println!("      -> replace with {}", text);
                    }
                    crate::engine::FixAction::Remove => {
                        println!("      -> remove");
                    }
                    crate::engine::FixAction::Edit(text) => {
                        println!("      -> edit: insert {} after", text);
                    }
                    crate::engine::FixAction::Suggest => {
                        println!("      -> review manually");
                    }
                }
            }
        }
    }
    Ok(())
}
