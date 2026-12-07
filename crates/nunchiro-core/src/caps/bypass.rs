//! K3 step 5: every spelling of an argument that turns an agent's permission prompts off. Below full access the core
//! strips these from the arguments it builds (`strip_bypass`) and `clamp` refuses a start whose caller passed one.
use crate::agent_permission::{ALLOW_SKIP, CODEX_BYPASS, START_IN_SKIP};
use crate::api::PermissionChoice;

/// The bypass flags by name. `--yolo` is Codex's alias of its bypass; `--full-auto` lifts its approvals for the whole
/// workspace. Any other `--dangerously…` flag counts too (`hit_at`).
const BYPASS: [&str; 5] = [
    ALLOW_SKIP,
    START_IN_SKIP,
    CODEX_BYPASS,
    "--yolo",
    "--full-auto",
];

/// The first bypass in `args`, as it was spelled. Read twice and failing closed: once over the arguments as given (a
/// `-c` override with spaces inside one argument), once over every word of them unquoted and lowercased, so an argument
/// that is padded, quoted, joined with others, in any case, an abbreviation, `--flag=value`, or text in a prompt counts.
/// Codex's own spellings count as well: `-a never`, `-s danger-full-access` and `-c` overrides of `approval_policy` or
/// `sandbox_mode` (TOML keys dotted, quoted or escaped), each in its short, long, attached and `=` form.
pub fn names_bypass(args: &[String]) -> Option<String> {
    let given = given(args);
    let words: Vec<String> = args
        .iter()
        .flat_map(|a| a.split_whitespace())
        .map(|t| t.trim_matches(['"', '\'']).to_ascii_lowercase())
        .collect();
    [given, words]
        .iter()
        .find_map(|tokens| (0..tokens.len()).find_map(|i| hit_at(tokens, i)))
        .map(|(spelled, _)| spelled)
}

fn given(args: &[String]) -> Vec<String> {
    args.iter().map(|a| a.trim().to_string()).collect()
}

/// A flag whose value can turn prompts off: its long name, its short one, and the test of the value.
type Valued = (&'static str, Option<&'static str>, fn(&str) -> bool);
const VALUED: [Valued; 4] = [
    ("--permission-mode", None, |v| {
        v.eq_ignore_ascii_case("bypassPermissions")
    }),
    ("--ask-for-approval", Some("-a"), |v| {
        v.eq_ignore_ascii_case("never")
    }),
    ("--sandbox", Some("-s"), |v| {
        v.eq_ignore_ascii_case("danger-full-access")
    }),
    ("--config", Some("-c"), codex_override),
];

/// The bypass that `tokens[i]` starts, as spelled, and whether it took the next word as its value.
fn hit_at(tokens: &[String], i: usize) -> Option<(String, bool)> {
    let t = &tokens[i];
    let next = tokens.get(i + 1).map(String::as_str);
    let flag = t.split('=').next().unwrap_or(t);
    // An abbreviation of a long bypass flag: a CLI parser may complete it.
    let abbreviated = |b: &str| {
        b.starts_with(flag) && (flag.starts_with("--danger") || flag.starts_with("--allow-d"))
    };
    if let Some(b) = BYPASS.iter().find(|b| flag == **b || abbreviated(b)) {
        return Some((b.to_string(), false));
    }
    if let Some(hit) = VALUED.iter().find_map(|(long, short, bad)| {
        let (v, took_next) = value(t, next, long, *short)?;
        bad(v.trim()).then(|| match took_next {
            true => (format!("{t} {v}"), true),
            false => (t.clone(), false),
        })
    }) {
        return Some(hit);
    }
    // Any other `--dangerously…` flag, and Claude's bypass mode named anywhere (a `--settings` JSON, a prompt).
    (flag.starts_with("--dangerously")
        || flag.starts_with("--allow-dangerously")
        || t.to_ascii_lowercase().contains("bypasspermissions"))
    .then(|| (t.clone(), false))
}

/// The value `t` gives `long` (or `short`): the next word (true), or `--long=v`, `-s=v`, attached `-sv` (false).
fn value<'a>(
    t: &'a str,
    next: Option<&'a str>,
    long: &str,
    short: Option<&str>,
) -> Option<(&'a str, bool)> {
    if t == long || Some(t) == short {
        return next.map(|n| (n, true));
    }
    if let Some(v) = t.strip_prefix(long).and_then(|r| r.strip_prefix('=')) {
        return Some((v, false));
    }
    let rest = t.strip_prefix(short?).filter(|r| !r.is_empty())?;
    Some((rest.strip_prefix('=').unwrap_or(rest), false))
}

/// One Codex `-c key=value` override sets `approval_policy = "never"` or `sandbox_mode = "danger-full-access"`, read as
/// Codex reads it: the whole override as TOML (inline tables and arrays of them), else the key alone as TOML (dotted,
/// quoted or escaped) with the value as TOML or as bare text.
fn codex_override(kv: &str) -> bool {
    fn hits(key: &str, value: &toml::Value) -> bool {
        match value {
            toml::Value::String(v) => matches!(
                (key, v.as_str()),
                ("approval_policy", "never") | ("sandbox_mode", "danger-full-access")
            ),
            toml::Value::Table(table) => table.iter().any(|(k, v)| hits(k, v)),
            toml::Value::Array(items) => items.iter().any(|v| hits(key, v)),
            _ => false,
        }
    }
    fn leaf_hits(table: &toml::Table, value: &toml::Value) -> bool {
        table.iter().any(|(k, v)| match v {
            toml::Value::Table(sub) => leaf_hits(sub, value),
            _ => hits(k, value),
        })
    }
    if kv
        .parse::<toml::Table>()
        .is_ok_and(|doc| doc.iter().any(|(k, v)| hits(k, v)))
    {
        return true;
    }
    let Some((key, value)) = kv.split_once('=') else {
        return false;
    };
    let value = value.trim();
    let parsed = format!("v = {value}")
        .parse::<toml::Table>()
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| toml::Value::String(value.into()));
    match format!("{key} = true").parse::<toml::Table>() {
        Ok(keys) => leaf_hits(&keys, &parsed),
        Err(_) => {
            let leaf = key.rsplit('.').next().unwrap_or_default();
            hits(leaf.trim().trim_matches(['"', '\'']), &parsed)
        }
    }
}

/// Step 5 for the arguments the core builds: below full access every bypass goes, a flag and the value it takes
/// (`--permission-mode bypassPermissions`, `-c approval_policy=never`) together.
pub fn strip_bypass(args: &mut Vec<String>, effective: PermissionChoice) {
    if effective == PermissionChoice::FullAccess {
        return;
    }
    let given = given(args);
    let mut kept = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        if let Some((_, took_next)) = hit_at(&given, i) {
            i += 1 + usize::from(took_next);
        } else if names_bypass(&args[i..=i]).is_some() {
            i += 1;
        } else {
            kept.push(args[i].clone());
            i += 1;
        }
    }
    *args = kept;
}
