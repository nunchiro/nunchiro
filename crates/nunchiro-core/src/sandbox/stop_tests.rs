use super::*;

#[test]
fn execute_refuses_plugin_part_stopped_before_spawn() {
    let dir = std::env::temp_dir().join(format!("ns-plugoff-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("cache")).unwrap();
    let owner = dir.canonicalize().unwrap();
    let before = live()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .subject_epoch(&owner, "plugin__p__c");
    stop_subjects(&owner, "plugin__p__");
    let marker = dir.join("ran");
    let fake = dir.join("sandbox-exec");
    fs::write(&fake, format!("#!/bin/sh\n: > '{}'\n", marker.display())).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let mut p = Profile::new(dir.clone(), dir.join("cache"), dir.clone());
    p.executable = fake;
    let c = base(&p, "(version 1)", 9, &dir, &dir).unwrap();
    let got = execute(
        c,
        Duration::from_secs(2),
        8192,
        Some(&owner),
        Some("plugin__p__c"),
        Some(before),
    );
    let ran = marker.exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("subject was stopped")),
        "expected stopped-subject refusal, got {got:?}"
    );
    assert!(!ran, "stopped plugin part must never spawn");
}

#[test]
fn run_env_at_refuses_subject_stopped_before_entry() {
    let dir = std::env::temp_dir().join(format!("ns-runenv-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let pdir = dir.join("plugins/p");
    fs::create_dir_all(&pdir).unwrap();
    fs::write(
        pdir.join("plugin.toml"),
        "id = \"p\"\nname = \"P\"\nversion = \"1.0.0\"\n\n[[command]]\nname = \"c\"\ncommand = [\"/bin/sh\", \"c.sh\"]\nshow = \"note\"\n",
    )
    .unwrap();
    fs::write(pdir.join("c.sh"), "#!/bin/sh\necho ran\n").unwrap();
    let owner = dir.canonicalize().unwrap();
    let view = crate::approval::status(&owner, "plugin:p").unwrap();
    crate::approval::grant(&owner, "plugin:p", crate::approval::Level::Read, &view.hash).unwrap();
    let proof = crate::approval::check(&owner, "plugin__p__c").unwrap();
    // Epoch captured before stop_subjects (as widgets::run_now / plugins::gates do before plugins::on).
    let before = subject_epoch(&owner, proof.name());
    stop_subjects(&owner, "plugin__p__");
    let marker = owner.join("ran");
    let fake = owner.join("sandbox-exec");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\ncase \"$*\" in *self-check*|*setsid*) exit 0 ;; esac\n: > '{}'\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let cache = owner.join("cache/plugins/p/c");
    fs::create_dir_all(&cache).unwrap();
    let mut p = Profile::new(owner.clone(), cache, owner.clone());
    p.executable = fake;
    let got = run_env_at(&p, &proof, &[], Some(before));
    let ran = marker.exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("subject was stopped")),
        "expected stopped-subject refusal, got {got:?}"
    );
    assert!(!ran, "subject stopped before run_env_at must never spawn");
}
