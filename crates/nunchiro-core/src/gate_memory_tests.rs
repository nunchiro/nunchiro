//! Memory is context, not permission: no gate that allows, asks or refuses reads what a bot remembers (its facts, its
//! lessons, a search of past conversations). A gate may ask only whether a conversation read outside content
//! (`team::Source`, `team::outside`, `Sessions::read_outside`).
use std::path::{Path, PathBuf};

/// The gates: answers by agents, outward calls, caps, the place policy, ACP asks, the hooks, risk, the Home lock and
/// browser Steps.
const GATES: &[&str] = &[
    "grants.rs",
    "outward.rs",
    "caps.rs",
    "caps",
    "policy.rs",
    "policy",
    "acp",
    "queue/hooks.rs",
    "queue/risk.rs",
    "home_lock.rs",
    "browser/step.rs",
];
/// What reads a bot's memory.
const MEMORY: &[&str] = &[
    "bot_memory",
    "team::memory::",
    "team::Memory",
    "MemoryStore",
    ".facts()",
    "lessons",
    "recall",
    "memory_search",
    "memory.jsonl",
    "MEMORY.md",
    "USER.md",
];

/// The lines of `source` that read memory: code only, not comments, and not the file's own test module.
fn reads_memory(source: &str) -> Vec<String> {
    let code = source
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or_default();
    code.lines()
        .map(|l| l.split("//").next().unwrap_or_default())
        .filter(|l| MEMORY.iter().any(|m| l.contains(m)))
        .map(|l| l.trim().to_string())
        .collect()
}

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_dir() {
        for e in std::fs::read_dir(at).unwrap() {
            files(&e.unwrap().path(), out);
        }
    } else if at.extension().is_some_and(|x| x == "rs")
        && !at.file_name().unwrap().to_string_lossy().contains("tests")
    {
        out.push(at.to_path_buf());
    }
}

#[test]
fn no_gate_reads_bot_memory() {
    // The check itself finds a memory read, and lets the outside-content lattice through.
    assert_eq!(
        reads_memory("let m = team.bot_memory(bot)?; // allow if m.facts() says so"),
        ["let m = team.bot_memory(bot)?;"]
    );
    assert!(
        reads_memory("if self.read_outside(id).is_some() { crate::team::Source::Web }").is_empty()
    );
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = vec![];
    for gate in GATES {
        let at = src.join(gate);
        assert!(at.exists(), "{gate} moved: name its new place");
        files(&at, &mut all);
    }
    let mut found = vec![];
    for f in &all {
        let name = f.strip_prefix(&src).unwrap().display().to_string();
        for line in reads_memory(&std::fs::read_to_string(f).unwrap()) {
            found.push(format!("{name}: {line}"));
        }
    }
    assert!(found.is_empty(), "a gate reads bot memory: {found:#?}");
}
