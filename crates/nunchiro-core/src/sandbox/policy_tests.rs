use super::*;

const EXTRA_CREDENTIAL_PATHS: [&str; 6] = [
    ".npmrc",
    ".cargo/credentials.toml",
    ".cargo/credentials",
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
            let needle = format!("(subpath \"{}\")", full.display());
            let (deny_pos, _) = sbpl
                .match_indices("(deny file-read* file-read-metadata (require-all ")
                .find(|(idx, _)| {
                    let line = sbpl[*idx..].lines().next().unwrap_or("");
                    line.contains(&needle)
                })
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

#[test]
fn subpath_resolves_canonical_ancestor_for_missing_and_dangling_leaves() {
    let root = std::env::temp_dir().join(format!("ns-subpath-anc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let real_home = root.join("real-home");
    fs::create_dir_all(&real_home).expect("create real home");
    let canon_home = real_home.canonicalize().expect("canonicalize real home");
    let link_home = root.join("link-home");
    std::os::unix::fs::symlink(&canon_home, &link_home).expect("symlink home");

    // 1. Missing nested path under a symlinked HOME resolves through its nearest existing ancestor.
    let missing = link_home.join(".cargo/credentials");
    let missing_expr = subpath(&missing).expect("subpath for missing leaf");
    assert_eq!(
        missing_expr,
        format!(
            "(require-any (subpath \"{}\") (subpath \"{}\"))",
            missing.display(),
            canon_home.join(".cargo/credentials").display()
        )
    );

    // 2. Dangling symlink leaf under a symlinked HOME also resolves through its existing ancestor.
    let dangling = link_home.join(".npmrc");
    std::os::unix::fs::symlink(root.join("no-such-target"), &dangling)
        .expect("create dangling symlink");
    let dangling_expr = subpath(&dangling).expect("subpath for dangling leaf");
    assert_eq!(
        dangling_expr,
        format!(
            "(require-any (subpath \"{}\") (subpath \"{}\"))",
            dangling.display(),
            canon_home.join(".npmrc").display()
        )
    );

    // 3. Policy generated with symlinked HOME denies both configured and canonical paths for missing/dangling leaves.
    let p = Profile::new(root.join("core-home"), root.join("cache"), link_home);
    let sbpl = policy(&p, 4242).expect("policy with symlinked home");
    assert!(
        sbpl.contains(&format!(
            "(subpath \"{}\")",
            canon_home.join(".cargo/credentials").display()
        )),
        "policy missing canonical deny for missing .cargo/credentials:\n{sbpl}"
    );
    assert!(
        sbpl.contains(&format!(
            "(subpath \"{}\")",
            canon_home.join(".npmrc").display()
        )),
        "policy missing canonical deny for dangling .npmrc:\n{sbpl}"
    );

    let _ = fs::remove_dir_all(&root);
}
