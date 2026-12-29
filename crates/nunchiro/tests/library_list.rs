//! What the window gets for the found skills of the Skill Library: `library` with `do: list`, asked as the owner.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
};

fn skill(root: &Path, name: &str, text: &str) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), text).unwrap();
    root.canonicalize().unwrap()
}

/// The reply of `list` for `project`, with `home/user` as the home of the user.
fn list(home: &Path, project: &Path) -> Value {
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let mut s = UnixStream::connect(home.join("core.sock")).unwrap();
    let request = json!({"op": "library", "action": {"do": "list", "project": project}});
    writeln!(s, "{}", json!({"token": owner, "request": request})).unwrap();
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    let text = reply["Ok"]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{reply}"));
    serde_json::from_str(text).unwrap()
}

fn named<'a>(reply: &'a Value, name: &str) -> &'a Value {
    let skills = reply["skills"].as_array().unwrap();
    skills.iter().find(|s| s["name"] == name).unwrap()
}

#[test]
fn library_list_sends_the_description() {
    let home = home::short("libdesc");
    let user = home.join("user");
    let project = home.join("p");
    let long = "word ".repeat(100);
    skill(
        &user.join(".claude/skills"),
        "notes",
        "---\nname: notes\ndescription: Writes the notes\n---\nDo it",
    );
    skill(
        &project.join(".codex/skills"),
        "long",
        &format!("---\nname: long\ndescription: {long}\n---\nDo it"),
    );
    skill(&project.join(".codex/skills"), "bare", "\n");
    let _core = home::spawn_serve(&home, &[("HOME", user.to_str().unwrap())]);
    let reply = list(&home, &project);
    assert_eq!(named(&reply, "notes")["description"], "Writes the notes");
    // One line of at most 160 characters, whatever the file holds.
    let cut = named(&reply, "long")["description"].as_str().unwrap();
    assert_eq!(cut.chars().count(), 160, "{cut}");
    assert_eq!(named(&reply, "bare")["description"], "");
}

/// The list keeps one skill for each name. A choice of one folder must still find a skill that another folder hides.
#[test]
fn library_list_names_every_folder_of_a_skill() {
    let home = home::short("libdirs");
    let user = home.join("user");
    let project = home.join("p");
    let text = "---\nname: x\ndescription: One\n---\nDo it";
    let claude = skill(&user.join(".claude/skills"), "shared", text);
    // The second folder has a link with this name, to a skill that says something else.
    let codex = skill(
        &user.join(".codex/skills"),
        "alone",
        "---\nname: x\ndescription: Two\n---\nDo it",
    );
    std::os::unix::fs::symlink(codex.join("alone"), codex.join("shared")).unwrap();
    // A folder with the name but without a skill is no place of it.
    fs::create_dir_all(project.join(".agents/skills/shared")).unwrap();
    let _core = home::spawn_serve(&home, &[("HOME", user.to_str().unwrap())]);
    let reply = list(&home, &project);
    let place = |folder: &Path, name: &str, full: bool, description: &str| json!({"folder": folder, "source": folder.join(name), "full": full, "description": description});
    let first = place(&claude, "shared", true, "One");
    let link = json!({"folder": codex, "source": codex.join("alone"), "full": false, "description": "Two"});
    assert_eq!(named(&reply, "shared")["folders"], json!([first, link]));
    assert_eq!(
        named(&reply, "alone")["folders"],
        json!([place(&codex, "alone", true, "Two")])
    );
    // Each folder is one of the listed roots, so the window can offer it as a choice.
    let roots = reply["roots"].as_array().unwrap();
    assert!(
        roots.contains(&json!(claude)) && roots.contains(&json!(codex)),
        "{reply}"
    );
}
