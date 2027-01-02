//! SBPL policy validation and rendering for Daily Lock macOS Seatbelt confinement.
use super::{
    DAILY_AGENT_STATE_DIR, DailyLock, PROFILES_DIR, PROTECTED_HOME_FILES, SECRET_HOME_FILES,
    USER_SECRET_DIRS, USER_SECRET_FILES, antigravity_seats_dir, codex_seats_dir,
};
use crate::api::AgentKind;
use crate::sandbox::readonly::sbpl_literal;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

/// Validates that a sandbox path is absolute, contains no `..` traversal components,
/// and is safe as an SBPL literal.
pub(super) fn validate_path(path: &Path, label: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("daily sandbox {label} must be an absolute path"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "daily sandbox {label} must not contain '..' traversal"
        ));
    }
    let _ = sbpl_literal(path)?;
    Ok(())
}

/// Refuses a symlink at `path` itself, and if `path` lies inside `home`, refuses any intermediate
/// symlink component between `home` and `path`.
pub(super) fn reject_symlink_path(
    path: &Path,
    home: Option<&Path>,
    label: &str,
) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!(
            "daily sandbox {label} {} must not be a symlink",
            path.display()
        ));
    }
    if let Some(base) = home
        && let Ok(rel) = path.strip_prefix(base)
    {
        let mut cur = base.to_path_buf();
        for comp in rel.components() {
            cur.push(comp);
            if fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!(
                    "daily sandbox {label} {} must not be a symlink",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn canonical_nearest_ancestor(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut missing: Vec<OsString> = Vec::new();
    let mut cur = path;
    while let (Some(parent), Some(name)) = (cur.parent(), cur.file_name()) {
        missing.push(name.to_os_string());
        if let Ok(mut resolved) = fs::canonicalize(parent) {
            for part in missing.into_iter().rev() {
                resolved.push(part);
            }
            return resolved;
        }
        cur = parent;
    }
    path.to_path_buf()
}

/// Resolves symlinks for `path`'s parent only (never following a leaf symlink), so macOS firmlinks
/// like `/var` -> `/private/var` match while a leaf symlink can never widen a Seatbelt rule.
fn path_variants_parent_only(path: &Path) -> BTreeSet<PathBuf> {
    let mut set = BTreeSet::new();
    set.insert(path.to_path_buf());
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        set.insert(canonical_nearest_ancestor(parent).join(name));
    }
    set
}

fn contains_any(candidate: &Path, targets: &BTreeSet<PathBuf>) -> bool {
    targets.iter().any(|t| t.starts_with(candidate))
}

fn inside_any(candidate: &Path, roots: &BTreeSet<PathBuf>) -> bool {
    roots.iter().any(|r| candidate.starts_with(r))
}

fn is_root_dir(path: &Path) -> bool {
    path.parent().is_none()
}

fn user_home_variants(spec: &DailyLock) -> BTreeSet<PathBuf> {
    spec.user_home
        .as_deref()
        .filter(|h| h.is_absolute())
        .map(path_variants_parent_only)
        .unwrap_or_default()
}

fn validated_account_dir(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>, String> {
    let Some(dir) = spec.account_dir.as_deref() else {
        return Ok(BTreeSet::new());
    };
    validate_path(dir, "account dir")?;
    reject_symlink_path(dir, Some(&spec.nunchiro_home), "account dir")?;
    let bases: BTreeSet<PathBuf> = homes
        .iter()
        .flat_map(|h| [h.join("accounts"), h.join("providers")])
        .collect();
    let mut variants = path_variants_parent_only(dir);
    if let Ok(canon) = fs::canonicalize(dir) {
        variants.insert(canon);
    }
    let valid = variants
        .iter()
        .all(|v| bases.iter().any(|base| v != base && v.starts_with(base)));
    if !valid {
        return Err(format!(
            "daily sandbox account dir {} must be under nunchiro accounts or providers",
            dir.display()
        ));
    }
    Ok(variants)
}

fn collect_daily_allows(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    workspaces: &BTreeSet<PathBuf>,
) -> Result<(BTreeSet<PathBuf>, BTreeSet<PathBuf>), String> {
    let user_homes = user_home_variants(spec);
    let allowed_home_cfg: BTreeSet<PathBuf> = homes
        .iter()
        .flat_map(|h| path_variants_parent_only(&h.join(DAILY_AGENT_STATE_DIR)))
        .collect();
    let mut allow_subpaths: BTreeSet<PathBuf> = if spec.read_only {
        BTreeSet::new()
    } else {
        workspaces.clone()
    };
    let mut allow_literals: BTreeSet<PathBuf> = BTreeSet::new();

    for folder in &spec.granted_folders {
        validate_path(folder, "granted folder")?;
        reject_symlink_path(folder, Some(&spec.nunchiro_home), "granted folder")?;
        for variant in path_variants_parent_only(folder) {
            if is_root_dir(&variant)
                || contains_any(&variant, homes)
                || (inside_any(&variant, homes) && !inside_any(&variant, workspaces))
            {
                return Err(format!(
                    "daily sandbox granted folder {} cannot target nunchiro home or root",
                    folder.display()
                ));
            }
            if !spec.read_only {
                allow_subpaths.insert(variant);
            }
        }
    }

    for dir in &spec.agent_config_dirs {
        validate_path(dir, "agent config dir")?;
        reject_symlink_path(dir, Some(&spec.nunchiro_home), "agent config dir")?;
        for variant in path_variants_parent_only(dir) {
            if is_root_dir(&variant)
                || contains_any(&variant, homes)
                || contains_any(&variant, &user_homes)
                || (inside_any(&variant, homes) && !inside_any(&variant, &allowed_home_cfg))
            {
                return Err(format!(
                    "daily sandbox agent config dir {} cannot equal or contain nunchiro home",
                    dir.display()
                ));
            }
            allow_subpaths.insert(variant);
        }
    }

    collect_scoped_allows(
        spec,
        homes,
        workspaces,
        &mut allow_subpaths,
        &mut allow_literals,
    )?;
    Ok((allow_subpaths, allow_literals))
}

fn collect_scoped_allows(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    workspaces: &BTreeSet<PathBuf>,
    allow_subpaths: &mut BTreeSet<PathBuf>,
    allow_literals: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    for (list, label) in [
        (&spec.home_writable_dirs, "home writable dir"),
        (&spec.temp_dirs, "temp dir"),
    ] {
        for dir in list {
            validate_path(dir, label)?;
            reject_symlink_path(dir, Some(&spec.nunchiro_home), label)?;
            for variant in path_variants_parent_only(dir) {
                if is_root_dir(&variant) || contains_any(&variant, homes) {
                    return Err(format!(
                        "daily sandbox {label} {} cannot equal or contain nunchiro home",
                        dir.display()
                    ));
                }
                if !(spec.read_only && label == "temp dir" && inside_any(&variant, workspaces)) {
                    allow_subpaths.insert(variant);
                }
            }
        }
    }
    for (list, label) in [
        (&spec.agent_config_files, "agent config file"),
        (&spec.home_writable_files, "home writable file"),
    ] {
        for file in list {
            validate_path(file, label)?;
            reject_symlink_path(file, Some(&spec.nunchiro_home), label)?;
            for variant in path_variants_parent_only(file) {
                if is_root_dir(&variant) || contains_any(&variant, homes) {
                    return Err(format!(
                        "daily sandbox {label} {} cannot equal or contain nunchiro home",
                        file.display()
                    ));
                }
                allow_literals.insert(variant);
            }
        }
    }
    Ok(())
}

fn render_secret_read_denies(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    user_homes: &BTreeSet<PathBuf>,
    acct_variants: &BTreeSet<PathBuf>,
) -> Result<String, String> {
    let mut denies = vec![r#"(regex #"/core\.token$")"#.to_string()];
    for home in homes {
        for file in SECRET_HOME_FILES {
            denies.push(format!("(literal {})", sbpl_literal(&home.join(file))?));
        }
        // The answers also under the name a damaged file is kept by. The task database keeps the same answers whole, in
        // its log and its copies too.
        for start in [
            "approvals",
            "task-answers.json",
            crate::rights_files::DATABASE[0],
        ] {
            denies.push(format!("(prefix {})", sbpl_literal(&home.join(start))?));
        }
        denies.push(format!(
            "(subpath {})",
            sbpl_literal(&home.join("accounts"))?
        ));
        denies.push(format!(
            "(subpath {})",
            sbpl_literal(&home.join("providers"))?
        ));
    }
    for u in user_homes {
        for dir in USER_SECRET_DIRS {
            denies.push(format!("(subpath {})", sbpl_literal(&u.join(dir))?));
        }
        for file in USER_SECRET_FILES {
            denies.push(format!("(literal {})", sbpl_literal(&u.join(file))?));
        }
        if spec.agent_kind != AgentKind::Claude {
            denies.push(format!("(subpath {})", sbpl_literal(&u.join(".claude"))?));
            denies.push(format!(
                "(literal {})",
                sbpl_literal(&u.join(".claude.json"))?
            ));
        }
        if spec.agent_kind != AgentKind::Codex {
            denies.push(format!("(subpath {})", sbpl_literal(&u.join(".codex"))?));
        }
        let default_nunchiro = u.join(".nunchiro");
        if !homes.contains(&default_nunchiro) {
            denies.push(format!("(subpath {})", sbpl_literal(&default_nunchiro)?));
        }
    }
    // A second name or a clone would carry the file to a path no rule covers, so both are named, whatever a macOS version
    // counts as a read.
    let mut out = format!(
        "(deny file-read* file-link file-clone {})\n",
        denies.join(" ")
    );
    if !acct_variants.is_empty() {
        // Permit stat() only (never directory listing) on literal ancestors under accounts/providers
        // so path resolution and `mkdir -p` inside the seat's own account folder work without
        // exposing sibling accounts.
        let mut meta_ancestors = BTreeSet::new();
        for acct in acct_variants {
            for ancestor in acct.ancestors().skip(1) {
                if homes.iter().any(|h| {
                    ancestor.starts_with(h.join("accounts"))
                        || ancestor.starts_with(h.join("providers"))
                }) {
                    meta_ancestors.insert(ancestor.to_path_buf());
                }
            }
        }
        if !meta_ancestors.is_empty() {
            let lits: Vec<String> = meta_ancestors
                .iter()
                .map(|p| sbpl_literal(p).map(|q| format!("(literal {q})")))
                .collect::<Result<Vec<_>, _>>()?;
            out.push_str(&format!("(allow file-read-metadata {})\n", lits.join(" ")));
        }
        let allows: Vec<String> = acct_variants
            .iter()
            .map(|p| sbpl_literal(p).map(|q| format!("(subpath {q})")))
            .collect::<Result<Vec<_>, _>>()?;
        out.push_str(&format!("(allow file-read* {})\n", allows.join(" ")));
    }
    Ok(out)
}

fn render_tail_denies(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    user_homes: &BTreeSet<PathBuf>,
    allow_subpaths: &BTreeSet<PathBuf>,
) -> Result<String, String> {
    let mut out = String::new();
    for root in allow_subpaths {
        let q = sbpl_literal(root)?;
        out.push_str(&format!(
            "(deny file-write-unlink (literal {q}))\n(deny file-write-create (literal {q}))\n"
        ));
    }
    for sock in path_variants_parent_only(&spec.core_sock) {
        let q = sbpl_literal(&sock)?;
        out.push_str(&format!(
            "(deny file-write-unlink (literal {q}))\n(deny file-write-create (literal {q}))\n(deny network-bind (local unix-socket (path-literal {q})))\n"
        ));
    }
    let mut explicit_denies = Vec::new();
    for home in homes {
        explicit_denies.push(format!("(literal {})", sbpl_literal(home)?));
        for sub in [
            PROFILES_DIR,
            "team",
            "providers",
            "accounts",
            "folders",
            "library",
        ] {
            explicit_denies.push(format!("(subpath {})", sbpl_literal(&home.join(sub))?));
        }
        for file in PROTECTED_HOME_FILES {
            explicit_denies.push(format!("(literal {})", sbpl_literal(&home.join(file))?));
        }
        for start in crate::rights_files::DATABASE {
            explicit_denies.push(format!("(prefix {})", sbpl_literal(&home.join(start))?));
        }
    }
    for u in user_homes {
        for sub in [".codex", ".claude", ".gemini", ".config"] {
            explicit_denies.push(format!("(subpath {})", sbpl_literal(&u.join(sub))?));
        }
        explicit_denies.push(format!(
            "(literal {})",
            sbpl_literal(&u.join(".claude.json"))?
        ));
    }
    let mut shared_reads = Vec::new();
    for shared in shared_codex_homes(spec, homes, user_homes)? {
        explicit_denies.push(format!("(subpath {})", sbpl_literal(&shared)?));
        shared_reads.push(format!("(subpath {})", sbpl_literal(&shared)?));
    }
    if !explicit_denies.is_empty() {
        out.push_str(&format!(
            "(deny file-write* file-link file-clone {})\n",
            explicit_denies.join(" ")
        ));
    }
    // A Codex seat on its own Codex home reads no shared one either (`~/.codex`, the core's `CODEX_HOME`, the account
    // folder): its sign-in is the seat's copy. After the account folder's read allow, so it wins.
    if spec.agent_kind == AgentKind::Codex && spec.codex_home.is_some() && !shared_reads.is_empty()
    {
        out.push_str(&format!("(deny file-read* {})\n", shared_reads.join(" ")));
    }
    Ok(out)
}

/// The Codex homes a seat shares with the owner's unconfined Codex: `~/.codex`, the core's `CODEX_HOME` and the
/// seat's account folder, each also as its resolved path. Seatbelt matches the real path, so a symlinked `~/.codex`
/// or a custom `CODEX_HOME` inside a granted folder would otherwise stay writable.
fn shared_codex_homes(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    user_homes: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>, String> {
    let named = user_homes
        .iter()
        .map(|u| u.join(".codex"))
        .chain(spec.shared_codex_home.clone())
        .chain(spec.account_dir.clone());
    let mut out = BTreeSet::new();
    for path in named.filter(|p| p.is_absolute()) {
        let real = fs::canonicalize(&path).ok();
        for variant in path_variants_parent_only(&path).into_iter().chain(real) {
            if is_root_dir(&variant) || contains_any(&variant, homes) {
                return Err(format!(
                    "daily sandbox {} {} cannot equal or contain nunchiro home",
                    "shared codex home",
                    path.display()
                ));
            }
            out.insert(variant);
        }
    }
    Ok(out)
}

/// Every Daily Lock profile closes the per-seat Codex homes (each holds a copy of a sign-in) and gives a Codex seat its
/// own back. Rendered last, so no earlier allow (the runtime state folder, a granted folder) reopens a sibling's.
fn render_codex_seat_rules(spec: &DailyLock, homes: &BTreeSet<PathBuf>) -> Result<String, String> {
    let seats: BTreeSet<PathBuf> = homes
        .iter()
        .flat_map(|h| path_variants_parent_only(&codex_seats_dir(h)))
        .collect();
    let rule = |kind: &str, set: &BTreeSet<PathBuf>| -> Result<String, String> {
        let parts = set
            .iter()
            .map(|p| sbpl_literal(p).map(|q| format!("({kind} {q})")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(parts.join(" "))
    };
    // A hard link or clone of a sibling's sign-in into a seat's own folder would be read there by path.
    let mut out = format!(
        "(deny file-read* file-write* file-link file-clone {})
",
        rule("subpath", &seats)?
    );
    // Nothing on the way to a seat home moves or is replaced: a moved folder takes the homes in it out of every
    // rule that names its path.
    out.push_str(&format!(
        "(deny file-write-unlink file-write-create {})
",
        rule("literal", &fixed_folders(spec, homes))?
    ));
    let Some(own) = spec.codex_home.as_deref() else {
        return Ok(out);
    };
    validate_path(own, "codex seat home")?;
    reject_symlink_path(own, Some(&spec.nunchiro_home), "codex seat home")?;
    let own_variants = path_variants_parent_only(own);
    let in_seats = |v: &PathBuf| v.parent().is_some_and(|p| seats.contains(p));
    if spec.agent_kind != AgentKind::Codex || !own_variants.iter().all(in_seats) {
        return Err(format!(
            "daily sandbox codex seat home {} must be a folder under codex-seats",
            own.display()
        ));
    }
    let own_rule = rule("subpath", &own_variants)?;
    let own_lit = rule("literal", &own_variants)?;
    out.push_str(&format!(
        "(allow file-read-metadata {})
(allow file-read* file-write* {own_rule})
(deny file-write-unlink {own_lit})
(deny file-write-create {own_lit})
",
        rule("literal", &seats)?
    ));
    Ok(out)
}

/// Every Daily Lock profile closes the per-seat Antigravity profiles (each holds a copy of a sign-in) and gives a
/// confined Antigravity seat only its own `profile-*` folder back. Rendered last, so no earlier allow reopens it.
fn render_antigravity_seat_rules(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
) -> Result<String, String> {
    let seats: BTreeSet<PathBuf> = homes
        .iter()
        .flat_map(|h| path_variants_parent_only(&antigravity_seats_dir(h)))
        .collect();
    let rule = |kind: &str, set: &BTreeSet<PathBuf>| -> Result<String, String> {
        let parts = set
            .iter()
            .map(|p| sbpl_literal(p).map(|q| format!("({kind} {q})")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(parts.join(" "))
    };
    let mut out = format!(
        "(deny file-read* file-write* file-link file-clone {})\n",
        rule("subpath", &seats)?
    );
    let Some(own) = spec.antigravity_seat_dir.as_deref() else {
        return Ok(out);
    };
    validate_path(own, "antigravity seat profile")?;
    reject_symlink_path(
        &antigravity_seats_dir(&spec.nunchiro_home),
        Some(&spec.nunchiro_home),
        "antigravity seats",
    )?;
    reject_symlink_path(own, Some(&spec.nunchiro_home), "antigravity seat profile")?;
    let own_variants = path_variants_parent_only(own);
    let in_seats = |v: &PathBuf| {
        v.parent().is_some_and(|p| seats.contains(p))
            && v.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("profile-"))
    };
    if spec.agent_kind != AgentKind::Acp || !own_variants.iter().all(in_seats) {
        return Err(format!(
            "daily sandbox antigravity seat profile {} must be a profile-* folder under antigravity-seats",
            own.display()
        ));
    }
    let own_rule = rule("subpath", &own_variants)?;
    let own_lit = rule("literal", &own_variants)?;
    out.push_str(&format!(
        "(allow file-read-metadata {})\n(allow file-read* file-write* {own_rule})\n(deny file-write-unlink {own_lit})\n(deny file-write-create {own_lit})\n",
        rule("literal", &seats)?
    ));
    Ok(out)
}

/// `codex-seats`, `antigravity-seats`, `daily-agent-state` and each runtime's folder in it (a seat writes inside the
/// last), as every spelling of each path and its resolved one.
fn fixed_folders(spec: &DailyLock, homes: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let named = homes
        .iter()
        .flat_map(|h| {
            [
                codex_seats_dir(h),
                antigravity_seats_dir(h),
                h.join(DAILY_AGENT_STATE_DIR),
            ]
        })
        .chain(spec.agent_config_dirs.iter().cloned());
    let mut out = BTreeSet::new();
    for path in named {
        out.extend(fs::canonicalize(&path).ok());
        out.extend(path_variants_parent_only(&path));
    }
    out
}

fn render_daily_sbpl(
    spec: &DailyLock,
    homes: &BTreeSet<PathBuf>,
    workspaces: &BTreeSet<PathBuf>,
    acct_variants: &BTreeSet<PathBuf>,
    allow_subpaths: &BTreeSet<PathBuf>,
    allow_literals: &BTreeSet<PathBuf>,
) -> Result<String, String> {
    let mut sbpl = String::from(
        "(version 1)\n(allow default)\n(deny lsopen)\n(deny appleevent-send)\n(deny file-write*)\n",
    );
    sbpl.push_str(crate::sandbox::readonly::TERMINAL_DEVICES);
    let user_homes = user_home_variants(spec);
    sbpl.push_str(&render_secret_read_denies(
        spec,
        homes,
        &user_homes,
        acct_variants,
    )?);

    let subpaths: Vec<String> = allow_subpaths
        .iter()
        .map(|p| sbpl_literal(p).map(|q| format!("(subpath {q})")))
        .collect::<Result<Vec<_>, _>>()?;
    if !subpaths.is_empty() {
        sbpl.push_str(&format!("(allow file-write* {})\n", subpaths.join(" ")));
    }
    if !allow_literals.is_empty() {
        let lits: Vec<String> = allow_literals
            .iter()
            .map(|p| sbpl_literal(p).map(|q| format!("(literal {q})")))
            .collect::<Result<Vec<_>, _>>()?;
        sbpl.push_str(&format!("(allow file-write* {})\n", lits.join(" ")));
    }
    for sock in path_variants_parent_only(&spec.core_sock) {
        let q = sbpl_literal(&sock)?;
        sbpl.push_str(&format!(
            "(allow network-outbound (local unix-socket (path-literal {q})))\n"
        ));
    }
    let ancestors: BTreeSet<&Path> = homes
        .iter()
        .chain(workspaces)
        .flat_map(|p| p.ancestors().skip(1))
        .filter(|a| a.parent().is_some())
        .collect();
    for ancestor in ancestors {
        sbpl.push_str(&format!(
            "(deny file-write-unlink (literal {}))\n",
            sbpl_literal(ancestor)?
        ));
    }
    sbpl.push_str(&render_tail_denies(
        spec,
        homes,
        &user_homes,
        allow_subpaths,
    )?);
    sbpl.push_str(&render_codex_seat_rules(spec, homes)?);
    sbpl.push_str(&render_antigravity_seat_rules(spec, homes)?);
    Ok(sbpl)
}

/// Generates a deny-by-default-writes macOS Seatbelt (SBPL) profile for a Daily/Home seat.
pub fn daily_lock_policy(spec: &DailyLock) -> Result<String, String> {
    validate_path(&spec.nunchiro_home, "nunchiro home")?;
    reject_symlink_path(&spec.nunchiro_home, None, "nunchiro home")?;
    validate_path(&spec.workspace, "daily workspace")?;
    reject_symlink_path(
        &spec.workspace,
        Some(&spec.nunchiro_home),
        "daily workspace",
    )?;
    validate_path(&spec.core_sock, "core socket")?;
    reject_symlink_path(&spec.core_sock, Some(&spec.nunchiro_home), "core socket")?;

    let homes = path_variants_parent_only(&spec.nunchiro_home);
    let workspaces = path_variants_parent_only(&spec.workspace);
    if workspaces
        .iter()
        .any(|w| is_root_dir(w) || contains_any(w, &homes))
    {
        return Err("daily workspace must not equal or contain nunchiro home".into());
    }

    let acct_variants = validated_account_dir(spec, &homes)?;
    let (allow_subpaths, allow_literals) = collect_daily_allows(spec, &homes, &workspaces)?;
    render_daily_sbpl(
        spec,
        &homes,
        &workspaces,
        &acct_variants,
        &allow_subpaths,
        &allow_literals,
    )
}
