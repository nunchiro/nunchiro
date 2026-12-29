//! Two forms that need no card: the start of an agent whose quoted prompt holds a shift sign, and a plain read of one
//! repository with `gh repo view`. Both count only in the hook of a seat in a project; everywhere else they ask, and
//! everything near them asks as before. The commands are only read here, never run; every name is invented.
use nunchiro_safety::outward::{
    Kind, classify_tool, classify_tool_in_home, classify_tool_in_project, one_plain_command,
    tokenize_statements,
};

const STOP: Option<Kind> = Some(Kind::Publish);

/// Code in a prompt. Its words alone would ask.
const CODE: &str = "const MAX: u64 = 16 << 20;\nfn release_folder() { create_dir(); }";

/// The commands of `texts` that do not get the answer `right` everywhere.
fn wrong(texts: &[String], right: Option<Kind>) -> Vec<&String> {
    let differs = |text: &&String| {
        [
            classify_tool,
            classify_tool_in_home,
            classify_tool_in_project,
        ]
        .iter()
        .any(|judge| judge("Bash", Some(text)) != right)
    };
    texts.iter().filter(differs).collect()
}

fn quiet_only_in_the_hook_of_a_project(texts: &[String]) {
    for text in texts {
        let quiet = classify_tool_in_project("Bash", Some(text));
        assert_eq!(quiet, None, "{text}");
        assert_eq!(classify_tool("Bash", Some(text)), STOP, "{text}");
        assert_eq!(classify_tool_in_home("Bash", Some(text)), STOP, "{text}");
    }
}

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| text.to_string()).collect()
}

#[test]
fn a_start_with_a_quoted_shift_needs_no_card_only_in_the_hook_of_a_project() {
    let texts = [
        format!("nunchiro agent start wren --kind claude --prompt '{CODE}'"),
        format!("nunchiro agent start wren --kind codex --prompt \"{CODE}\""),
        format!("nunchiro agent start wren --agent acp:lark --read-only --prompt '{CODE}'"),
        format!("nunchiro agent start wren --prompt '{CODE}' --kind claude 2>/dev/null"),
        "nunchiro agent start wren --kind claude --prompt '1 << 2, then npm publish'".to_string(),
        // A backslash in the prompt itself.
        format!("nunchiro agent start wren --kind claude --prompt '{CODE} \\d'"),
        format!("nunchiro agent start wren --kind claude --prompt \"{CODE} \\d\" --read-only"),
        format!("nunchiro agent start wren --kind claude --prompt 'it'\\''s {CODE}' 2>/dev/null"),
    ];
    quiet_only_in_the_hook_of_a_project(&texts);
    // This word asks only in Home, with and without the sign.
    let text = "nunchiro agent start wren --kind claude --prompt '1 << 2, then osascript'";
    assert_eq!(classify_tool("Bash", Some(text)), None);
    assert_eq!(classify_tool_in_project("Bash", Some(text)), None);
    assert_eq!(classify_tool_in_home("Bash", Some(text)), STOP);
}

#[test]
fn a_quoted_shift_near_a_start_asks_as_before() {
    let start = format!("nunchiro agent start wren --kind claude --prompt '{CODE}'");
    let texts = [
        // `agent prompt` and `agent send` keep their rule.
        format!("nunchiro agent prompt wren '{CODE}'"),
        format!("nunchiro agent prompt wren \"{CODE}\" --wait"),
        format!("nunchiro agent send wren '{CODE}'"),
        format!("nunchiro agent start wren --prompt '{CODE}'"),
        format!("nunchiro agent start wren --kind shell --prompt '{CODE}'"),
        format!("nunchiro agent start wren --kind claude --prompt '!{CODE}'"),
        format!("nunchiro agent start wren --kind claude --unknown --prompt '{CODE}'"),
        format!("nunchiro agent start wren --kind claude --label '{CODE}' --prompt 'x'"),
        format!("nunchiro --machine lark agent start wren --kind claude --prompt '{CODE}'"),
        // More than the one statement.
        format!("{start}; true"),
        format!("{start}\ntrue"),
        format!("true && {start}"),
        format!("{start} | cat"),
        format!("{start} || true"),
        format!("{start} &"),
        format!("{start} > out.txt"),
        // Inside another program.
        format!("env {start}"),
        format!("LARK=1 {start}"),
        format!("command {start}"),
        format!("sh -c \"{start}\""),
        format!("env sh -c \"{start}\""),
        // The sign outside quotes.
        format!("{start} <<'E'\ntext\nE"),
        "nunchiro agent start wren --kind claude --prompt 'release create' <<'E'\ntext\nE".into(),
        "nunchiro agent start wren --kind claude --prompt release << create".into(),
        "nunchiro agent start wren --kind claude --prompt \"$(cat <<'E'\nrelease create\nE\n)\""
            .into(),
        // A backslash outside the prompt: a shell can read another program, flag or value there.
        "\"nunchir\\o\" agent start wren --kind claude --prompt '1 << 2, then npm publish'".into(),
        format!("nunchiro agent start wren \"--ki\\nd\" claude --prompt '{CODE}'"),
        format!("nunchiro agent start wren --kind \"clau\\de\" --prompt '{CODE}'"),
        "nunchiro agent start wren --kind claude \"--promp\\t\" '1 << 2, npm publish'".into(),
        format!("nunchiro agent start wren --prompt '{CODE}' --kind \"clau\\de\""),
        format!("nunchiro agent start wren --prompt '{CODE}' \"--ki\\nd\" claude"),
        // Words of an act outside the prompt.
        "nunchiro agent start wren --kind claude --item release --label create --prompt '1 << 2'"
            .into(),
        "nunchiro agent start wren --kind claude --label publish --prompt '1 << 2'".into(),
        // Any other program.
        format!("larkrun '{CODE}'"),
        format!("echo '{CODE}'"),
        format!("git commit -m '{CODE}'"),
    ];
    let missed = wrong(&texts, STOP);
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The script of `sh -c` is read again by itself. It is not the whole command, so its quoted sign stays unread.
#[test]
fn a_start_inside_a_shell_script_asks_in_home_as_before() {
    let text =
        "sh -c 'nunchiro agent start wren --kind claude --prompt \"1 <''< 2 open\\\n-a Lark\"'";
    assert_eq!(classify_tool_in_home("Bash", Some(text)), STOP);
}

/// The shared reader, which other checks use too, still reads no command that holds the sign.
#[test]
fn the_shared_reader_gives_the_same_answer_for_a_quoted_shift() {
    for text in [
        "nunchiro agent start wren --kind claude --prompt '16 << 20'",
        "nunchiro agent start wren --kind claude --prompt \"16 << 20\"",
        "nunchiro agent prompt wren '16 << 20'",
        "npm publish '16 << 20'",
        "git fetch origin '<<'",
        "cat <<'E'\ntext\nE",
    ] {
        assert_eq!(tokenize_statements(text), None, "{text:?}");
        assert!(!one_plain_command(text), "{text:?}");
    }
}

#[test]
fn a_plain_read_of_one_repository_needs_no_card_only_in_the_hook_of_a_project() {
    let texts = owned(&[
        "gh repo view wren/lark --json visibility,isPrivate",
        "gh repo view --json visibility,isPrivate wren/lark",
        "gh repo view wren/lark --json visibility",
        "gh repo view Wren-1/lark_2.x --json name,visibility 2>/dev/null",
        "gh repo view 'wren/lark' --json 'visibility'",
    ]);
    quiet_only_in_the_hook_of_a_project(&texts);
}

#[test]
fn every_other_form_of_the_repository_read_asks_as_before() {
    let texts = owned(&[
        // Another host, or not two plain parts.
        "gh repo view evil.example/o/r --json visibility",
        "gh repo view https://evil.example/wren/lark --json visibility",
        "gh repo view git@evil.example:wren/lark --json visibility",
        "gh repo view lark --json visibility",
        "gh repo view --json visibility",
        "gh repo view wren/ --json visibility",
        "gh repo view /lark --json visibility",
        "gh repo view -wren/lark --json visibility",
        "gh repo view wren/-lark --json visibility",
        "gh repo view ./lark --json visibility",
        "gh repo view wren/.. --json visibility",
        "gh repo view 'wren/la rk' --json visibility",
        "gh repo view wren/l* --json visibility",
        "gh repo view \"$X/lark\" --json visibility",
        // Another flag, or the fields in another form.
        "gh repo view wren/lark --json visibility -w",
        "gh repo view wren/lark --json visibility --web",
        "gh repo view wren/lark --json visibility --jq .visibility",
        "gh repo view wren/lark --json visibility -q .visibility",
        "gh repo view wren/lark --json visibility --template '{{.visibility}}'",
        "gh repo view wren/lark --json visibility -t x",
        "gh repo view wren/lark --json visibility --branch main",
        "gh repo view wren/lark --json visibility -R wren/lark",
        "gh repo view -R wren/lark --json visibility",
        "gh -R wren/lark repo view --json visibility",
        "gh repo view wren/lark --json=visibility",
        "gh repo view wren/lark --json visibility,",
        "gh repo view wren/lark --json 'visibility, name'",
        "gh repo view wren/lark --json visibility --json name",
        "gh repo view wren/lark --unknown visibility",
        "gh repo view -- wren/lark --json visibility",
        "gh repo view wren/lark --json visibility --",
        "gh repo view wren/lark wren/robin --json visibility",
        // Another program, or something in front.
        "\"g\\h\" repo view wren/lark --json visibility",
        "gh \"re\\po\" view wren/lark --json visibility",
        "gh repo view \"wren\\/lark\" --json visibility",
        "gh repo view wren/lark --json \"visibilit\\y\"",
        "GH_HOST=x gh repo view wren/lark --json visibility",
        "env GH_HOST=x gh repo view wren/lark --json visibility",
        "command gh repo view wren/lark --json visibility",
        "/opt/lark/gh repo view wren/lark --json visibility",
        "GH repo view wren/lark --json visibility",
        "=gh repo view wren/lark --json visibility",
        "sh -c 'gh repo view wren/lark --json visibility'",
        "ssh lark gh repo view wren/lark --json visibility",
        // More than the one statement.
        "gh repo view wren/lark --json visibility | cat",
        "gh repo view wren/lark --json visibility || true",
        "gh repo view wren/lark --json visibility; true",
        "gh repo view wren/lark --json visibility && true",
        "gh repo view wren/lark --json visibility\ntrue",
        "true; gh repo view wren/lark --json visibility",
        "gh repo view wren/lark --json visibility &",
        "gh repo view wren/lark --json visibility > out.txt",
        "gh repo view wren/lark --json visibility 2>&1",
        "gh repo view wren/$(lark) --json visibility",
        // An act.
        "gh repo edit wren/lark --visibility public",
        "gh repo edit wren/lark --visibility public --json visibility",
        "gh repo create wren/lark --json visibility",
    ]);
    let missed = wrong(&texts, STOP);
    assert!(missed.is_empty(), "{missed:#?}");
}
