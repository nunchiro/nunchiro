//! Native provider CLI helpers (`nunchiro provider key openrouter` for Claude Code's `apiKeyHelper`).
//!
//! Fetches the Keychain-held key directly from the local core over `core.sock` using the caller's
//! seat or owner token, and prints only the key to stdout without writing it to files or logs.
use nunchiro_core::{
    providers::{ProviderReply, ProviderReq},
    server,
};
use std::path::Path;

pub(crate) const USAGE: &str = "nunchiro provider key openrouter -- prints the OpenRouter key from core Keychain for apiKeyHelper";

pub(crate) fn run(home: &Path, args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{USAGE}");
        return Ok(());
    }
    match args {
        [verb, provider] if verb == "key" && provider == "openrouter" => {
            match server::call_provider(home, ProviderReq::ProviderOpenrouterKey)? {
                ProviderReply::OpenrouterKey { key } => {
                    println!("{key}");
                    Ok(())
                }
                _ => Err("core answered an unexpected provider reply".into()),
            }
        }
        _ => Err(format!("usage: {USAGE}")),
    }
}
