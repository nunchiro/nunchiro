//! The kind of work from the command line: what a coordinator reads when it names none, and that nothing starts then.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use serde_json::Value;
use std::{fs, path::PathBuf, time::Duration};

/// A core with one project and its coordinator, a shell session whose token the test holds.
struct Desk {
    core: home::ServeGuard,
    project: PathBuf,
    token: String,
}

impl Desk {
    fn new(tag: &str) -> Self {
        let home = home::short(tag);
        fs::create_dir_all(home.join("proj")).unwrap();
        let project = fs::canonicalize(home.join("proj")).unwrap();
        let mut desk = Self {
            core: home::spawn_serve(&home, &[]),
            project,
            token: String::new(),
        };
        let file = home.join("lead-token");
        let script = format!(
            "printf %s \"$NUNCHIRO_TOKEN\" > '{}'; exec sleep 60",
            file.display()
        );
        let p = desk.project.to_str().unwrap().to_string();
        let start = [
            "agent",
            "start",
            "Lead",
            "--kind",
            "shell",
            "--project",
            &p,
            "--",
            "/bin/sh",
            "-c",
            &script,
        ];
        let lead: Value = serde_json::from_str(&desk.user(&start).unwrap()).unwrap();
        let id = lead["session"]["id"].as_str().unwrap();
        home::wait_for("the token of the lead", Duration::from_secs(10), || {
            fs::read_to_string(&file).is_ok_and(|t| !t.is_empty())
        });
        desk.token = fs::read_to_string(&file).unwrap();
        desk.user(&["task", "coordinator", id, "--project", &p])
            .unwrap();
        desk
    }

    fn run(&self, token: Option<&str>, args: &[&str]) -> Result<String, String> {
        let mut command = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        command.args(args).current_dir(&self.project);
        command
            .env("NUNCHIRO_HOME", &self.core.home)
            .env_remove("NUNCHIRO_TOKEN");
        if let Some(token) = token {
            command.env("NUNCHIRO_TOKEN", token);
        }
        let out = command.output().unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if out.status.success() {
            Ok(text(&out.stdout))
        } else {
            Err(text(&out.stderr))
        }
    }

    fn user(&self, args: &[&str]) -> Result<String, String> {
        self.run(None, args)
    }

    fn lead(&self, args: &[&str]) -> Result<String, String> {
        self.run(Some(&self.token), args)
    }

    fn count(&self, args: &[&str], of: &str) -> usize {
        let list: Value = serde_json::from_str(&self.user(args).unwrap()).unwrap();
        list[of].as_array().or(list.as_array()).unwrap().len()
    }
}

#[test]
fn agent_without_a_kind_is_refused_with_the_list_and_the_command() {
    let desk = Desk::new("workcli");
    let refused = desk
        .lead(&[
            "task",
            "new",
            "Fix the user's lexer",
            "--accept",
            "tests pass",
        ])
        .unwrap_err();
    assert!(refused.contains("\n  security_review: "), "{refused}");
    let command =
        r"nunchiro task new 'Fix the user'\''s lexer' --accept 'tests pass' --work <kind>";
    assert!(refused.contains(command), "{refused}");
    let made = desk
        .lead(&["task", "new", "Fix the lexer", "--work", "code", "--json"])
        .unwrap();
    let made: Value = serde_json::from_str(&made).unwrap();
    assert_eq!(made["tasks"][0]["work"]["row"], "code");
    let id = made["tasks"][0]["id"].as_str().unwrap();
    let shown = desk.lead(&["task", "work", id, "writing"]).unwrap();
    assert!(shown.contains("kind of work: writing"), "{shown}");
    let p = desk.project.to_str().unwrap();
    desk.user(&["task", "new", "No kind", "--project", p])
        .unwrap();
}

#[test]
fn refused_agent_start_starts_no_session() {
    let desk = Desk::new("workstart");
    let p = desk.project.to_str().unwrap();
    let start = |more: &[&str]| {
        let head = ["agent", "start", "w1", "--kind", "shell", "--project", p];
        let run = [
            "--env",
            "TASK_MODE=value-of-mode",
            "--",
            "/bin/sh",
            "-c",
            "exec sleep 60",
        ];
        desk.lead(&[&head[..], more, &run].concat())
    };
    let sessions = || desk.count(&["agent", "list", "--json"], "sessions");
    let tasks = || desk.count(&["task", "list", "--json"], "tasks");
    let before = sessions();
    // The same command with a kind starts below, so only the missing kind can stop this one.
    let refused = start(&["--item", "new:Fix the lexer"]).unwrap_err();
    assert!(refused.contains("work_needed: "), "{refused}");
    assert!(refused.contains("--item 'new:Fix the lexer'"), "{refused}");
    // The kind stands before the agent's own words, and no value of a variable is repeated.
    assert!(
        refused.contains("--env TASK_MODE=... --work <kind> -- /bin/sh"),
        "{refused}"
    );
    assert!(!refused.contains("value-of-mode"), "{refused}");
    let old = start(&["--work", "code"]).unwrap_err();
    assert!(old.contains("--work"), "{old}");
    assert_eq!((sessions(), tasks()), (before, 0));
    let started = start(&["--item", "new:Fix the lexer", "--work", "code"]).unwrap();
    let started: Value = serde_json::from_str(&started).unwrap();
    assert!(started["item"].is_string(), "{started}");
    assert_eq!((sessions(), tasks()), (before + 1, 1));
    // A child takes the kind of its parent.
    let parent = started["item"].as_str().unwrap();
    let shown = desk.user(&["task", "show", parent, "--json"]).unwrap();
    assert!(shown.contains(r#""work":{"row":"code"}"#), "{shown}");
}

#[test]
fn board_card_of_an_agent_reads_its_command_again() {
    let desk = Desk::new("workcard");
    let p = desk.project.to_str().unwrap();
    // A session writes cards only while a worker of its own runs.
    let worker = ["agent", "start", "w1", "--kind", "shell", "--project", p];
    let run = ["--", "/bin/sh", "-c", "exec sleep 60"];
    desk.lead(&[&worker[..], &run].concat()).unwrap();
    let refused = desk.lead(&["board", "add", "Fix the lexer"]).unwrap_err();
    assert!(refused.contains("work_needed: "), "{refused}");
    let command = "nunchiro board add 'Fix the lexer' --work <kind>";
    assert!(refused.contains(command), "{refused}");
    let list = || desk.user(&["board", "list", "--json"]).unwrap();
    assert!(!list().contains("Fix the lexer"), "nothing is created");
    desk.lead(&["board", "add", "Fix the lexer", "--work", "code"])
        .unwrap();
    assert!(list().contains("Fix the lexer"));
    desk.user(&["board", "add", "No kind"]).unwrap();
}

#[test]
fn preview_of_a_fanout_names_the_missing_kind_to_an_agent() {
    let desk = Desk::new("workpre");
    let plan = desk.project.join("plan.toml");
    fs::write(&plan, "[[agent]]\nid='a'\nprompt='Build'\n").unwrap();
    let preview = [
        "agent",
        "fanout",
        "--preview",
        "--plan",
        plan.to_str().unwrap(),
    ];
    let refused = desk.lead(&preview).unwrap_err();
    assert!(refused.contains("agent \"a\": work_needed: "), "{refused}");
    desk.user(&preview).unwrap();
}

#[test]
fn fanout_without_a_kind_starts_nothing() {
    let desk = Desk::new("workfan");
    let plan = desk.project.join("plan.toml");
    let send = |kind: &str| {
        fs::write(&plan, format!("[[agent]]\nid='a'\nprompt='Build'\n{kind}")).unwrap();
        desk.lead(&["agent", "fanout", "--plan", plan.to_str().unwrap()])
            .unwrap_err()
    };
    let before = desk.count(&["agent", "list", "--json"], "sessions");
    let refused = send("");
    assert!(
        refused.contains("agent \"a\": work_needed: ") && refused.contains("\n  code: "),
        "{refused}"
    );
    assert_eq!(desk.count(&["agent", "list", "--json"], "sessions"), before);
    assert_eq!(desk.count(&["task", "list", "--json"], "tasks"), 0);
    // With a kind the plan gets past that place: its task exists, and only an agent program is missing in this home.
    let later = send("work='code'\n");
    assert!(later.contains("Nothing can run Builder here"), "{later}");
    assert_eq!(desk.count(&["task", "list", "--json"], "tasks"), 1);
}
