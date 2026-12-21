//! Layer 1.5: free structured live metadata from OpenRouter (`GET /api/v1/models`, zero API key).
//! Explicit on-demand fetch only: zero startup fetch, zero background polling, zero Authorization header.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const OPENROUTER_ORIGIN: &str = "https://openrouter.ai/";
pub const OPENROUTER_MODELS_PATH: &str = "api/v1/models";
pub const CACHE_FILE_NAME: &str = "model-intel-cache.json";
pub const CACHE_VERSION: u32 = 1;
pub const RESPONSE_CAP_BYTES: usize = 8 << 20;
pub const CACHE_CAP_BYTES: u64 = 8 << 20;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

static CACHE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelPricing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignArenaMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uicomponent: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codetovideo: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blender3d: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExternalBenchMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artificial_analysis: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_arena: Option<DesignArenaMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenRouterModel {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u32>,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub output_modalities: Vec<String>,
    #[serde(default)]
    pub pricing: ModelPricing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benchmarks: Option<ExternalBenchMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenRouterCache {
    pub version: u32,
    #[serde(default)]
    pub fetched_at_ms: u64,
    #[serde(default)]
    pub models: Vec<OpenRouterModel>,
}

impl Default for OpenRouterCache {
    fn default() -> Self {
        Self {
            version: CACHE_VERSION,
            fetched_at_ms: 0,
            models: Vec::new(),
        }
    }
}

pub fn cache_path(home: &Path) -> PathBuf {
    home.join(CACHE_FILE_NAME)
}

fn parse_non_neg_price(val: Option<&Value>) -> Option<f64> {
    let parsed = match val? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (parsed.is_finite() && parsed >= 0.0).then_some(parsed)
}

fn parse_string_list(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.len() <= 32 && !s.chars().any(char::is_control))
        .collect()
}

fn parse_benchmarks(obj: &serde_json::Map<String, Value>) -> Option<ExternalBenchMeta> {
    let nested = obj.get("benchmarks").and_then(Value::as_object);
    let aa_val = obj
        .get("artificial_analysis")
        .or_else(|| nested.and_then(|b| b.get("artificial_analysis")));
    let artificial_analysis = aa_val.and_then(Value::as_object).map(|map| {
        map.iter()
            .take(32)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>()
    });
    let da_val = obj
        .get("design_arena")
        .or_else(|| nested.and_then(|b| b.get("design_arena")));
    let design_arena = da_val.and_then(Value::as_object).and_then(|map| {
        let meta = DesignArenaMeta {
            uicomponent: map.get("uicomponent").cloned(),
            svg: map.get("svg").cloned(),
            codetovideo: map.get("codetovideo").cloned(),
            blender3d: map.get("blender3d").cloned(),
        };
        (meta.uicomponent.is_some()
            || meta.svg.is_some()
            || meta.codetovideo.is_some()
            || meta.blender3d.is_some())
        .then_some(meta)
    });
    (artificial_analysis.is_some() || design_arena.is_some()).then_some(ExternalBenchMeta {
        artificial_analysis,
        design_arena,
    })
}

fn parse_entry(entry: &Value) -> Option<OpenRouterModel> {
    let obj = entry.as_object()?;
    let id = obj.get("id")?.as_str()?.trim();
    if !super::valid_model_id(id) {
        return None;
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(|s| s.chars().take(128).collect::<String>())
        .unwrap_or_else(|| id.to_string());
    let context_length = obj
        .get("context_length")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    let arch = obj.get("architecture").and_then(Value::as_object);
    let input_modalities = parse_string_list(
        arch.and_then(|a| a.get("input_modalities"))
            .or_else(|| obj.get("input_modalities")),
    );
    let output_modalities = parse_string_list(
        arch.and_then(|a| a.get("output_modalities"))
            .or_else(|| obj.get("output_modalities")),
    );
    let pricing_obj = obj.get("pricing").and_then(Value::as_object);
    let pricing = ModelPricing {
        prompt: parse_non_neg_price(pricing_obj.and_then(|p| p.get("prompt"))),
        completion: parse_non_neg_price(pricing_obj.and_then(|p| p.get("completion"))),
    };
    let benchmarks = parse_benchmarks(obj);
    Some(OpenRouterModel {
        id: id.to_string(),
        name,
        context_length,
        input_modalities,
        output_modalities,
        pricing,
        benchmarks,
    })
}

/// Pure parser for OpenRouter `GET /api/v1/models` with bounded input and schema-drift resilience.
pub fn parse_models_response(bytes: &[u8]) -> Result<Vec<OpenRouterModel>, String> {
    if bytes.len() > RESPONSE_CAP_BYTES {
        return Err("openrouter_response_too_large".into());
    }
    let root: Value =
        serde_json::from_slice(bytes).map_err(|_| "openrouter_invalid_json".to_string())?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "openrouter_missing_data".to_string())?;
    Ok(data.iter().filter_map(parse_entry).collect())
}

/// Explicit on-demand HTTPS fetch of `https://openrouter.ai/api/v1/models` (zero API key, no redirects).
pub fn fetch_live_models() -> Result<Vec<OpenRouterModel>, String> {
    let client = crate::themes_online::Client::new(OPENROUTER_ORIGIN, FETCH_TIMEOUT)?;
    fetch_live_models_with_client(&client)
}

pub fn fetch_live_models_with_client(
    client: &crate::themes_online::Client,
) -> Result<Vec<OpenRouterModel>, String> {
    let bytes = client.get(OPENROUTER_MODELS_PATH, RESPONSE_CAP_BYTES)?;
    parse_models_response(&bytes)
}

/// Explicit on-demand refresh that fetches live metadata and saves the 0600 local cache.
pub fn refresh_cache(home: &Path, now_ms: u64) -> Result<OpenRouterCache, String> {
    let models = fetch_live_models()?;
    let cache = OpenRouterCache {
        version: CACHE_VERSION,
        fetched_at_ms: now_ms,
        models,
    };
    save_cache(home, &cache)?;
    Ok(cache)
}

fn load_unlocked(home: &Path) -> OpenRouterCache {
    let Ok(file) = crate::store::open_regular(&cache_path(home)) else {
        return OpenRouterCache::default();
    };
    let Ok(bytes) = crate::store::read_capped(file, CACHE_CAP_BYTES) else {
        return OpenRouterCache::default();
    };
    let Ok(parsed) = serde_json::from_slice::<OpenRouterCache>(&bytes) else {
        return OpenRouterCache::default();
    };
    if parsed.version != CACHE_VERSION {
        return OpenRouterCache::default();
    }
    parsed
}

/// Load `model-intel-cache.json` safely; missing, symlinked, corrupt, or oversized files return empty.
pub fn load_cache(home: &Path) -> OpenRouterCache {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked(home)
}

/// Atomically persist `model-intel-cache.json` with mode 0600 and bounded size cap.
pub fn save_cache(home: &Path, cache: &OpenRouterCache) -> Result<(), String> {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut clean = cache.clone();
    clean.version = CACHE_VERSION;
    let bytes = serde_json::to_vec(&clean).map_err(|e| e.to_string())?;
    crate::store::write_capped(&cache_path(home), &bytes, CACHE_CAP_BYTES)
}

#[cfg(test)]
#[path = "openrouter_tests.rs"]
mod tests;
