use super::*;

const EXTRA_CREDENTIAL_PATHS: [&str; 5] = [
    ".npmrc",
    ".cargo/credentials.toml",
    ".pypirc",
    ".gemini",
    ".config/gcloud",
];

#[test]
fn policy_denies_package_and_cloud_credential_paths() {
    let dir = std::env::temp_dir().join(format!("ns-policy-creds-{}", std::process::id()));
    let home = dir.join("core-home");
    let cache = dir.join("cache");
    let user_home = dir.join("user-home");

    for read in [None, Some(vec![user_home.clone()])] {
        let mut p = Profile::new(home.clone(), cache.clone(), user_home.clone());
        p.read = read;
        let sbpl = policy(&p, 4242).expect("policy generation should succeed");
        let last_allow_read = sbpl.rfind("(allow file-read*").unwrap_or(0);
        for rel in EXTRA_CREDENTIAL_PATHS {
            let full = user_home.join(rel);
            let expected = format!(
                "(deny file-read* file-read-metadata (require-all (subpath \"{}\")",
                full.display()
            );
            let deny_pos = sbpl
                .find(&expected)
                .unwrap_or_else(|| panic!("missing deny rule for {rel} in policy:\n{sbpl}"));
            if p.read.is_none() {
                assert!(
                    deny_pos > last_allow_read,
                    "deny rule for {rel} must appear after (allow file-read*)"
                );
            } else {
                // Scoped runs allow file-read* for user-declared read paths before the denies,
                // then only ancestor package.json literals after the denies.
                let declared_allow = sbpl
                    .find(&format!("(subpath \"{}\")", user_home.display()))
                    .expect("declared user_home read allow");
                assert!(
                    deny_pos > declared_allow,
                    "deny rule for {rel} must appear after declared read allow"
                );
            }
        }
    }
}
