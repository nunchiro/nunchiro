//! `nunchiro trigger add|provider|list|fire|pause|resume|remove|propose` (docs/triggers.md). Everything but `fire` and
//! `propose` is the owner's; `fire` also works with a token of the `trigger` scope (`NUNCHIRO_TOKEN`), which can do
//! nothing else; `propose` is a project lead's, from its session, and only asks the user on a card.
use nunchiro_core::{
    api::*,
    schedule::{
        Run,
        triggers::{Action, Github, GithubEvent, Mode, Provider, Source},
    },
};
use std::io::Read;
use std::path::Path;

const USAGE: &str = "usage: nunchiro trigger add <name> --on cli|webhook|github [--provider github|slack|linear|plain] [--repo <owner/name> --event checks_failed|changes_requested|labeled|mentioned [--issue-label <l>] [--any-author]] --kind claude|codex --project <dir> --task <text> [--label <name>] [--model <m>] [--effort <e>] [--auto] | provider <name> github|slack|linear|plain | list [--json] | fire <name> [--data @<file>|-] | pause <name> | resume <name> | remove <name> | propose <name> --on cli|github [--repo <owner/name> --event <e> [--issue-label <l>] [--any-author]] [--kind claude|codex] --task <text>";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let action = match words.as_slice() {
        ["list"] | ["list", "--json"] => Action::List,
        ["fire", name] => fire(name, None)?,
        ["fire", name, "--data", from] => fire(name, Some(from))?,
        ["pause", name] => Action::Pause {
            name: name.to_string(),
            paused: true,
        },
        ["resume", name] => Action::Pause {
            name: name.to_string(),
            paused: false,
        },
        ["provider", name, provider] => Action::Provider {
            name: name.to_string(),
            provider: provider_of(provider)?,
        },
        ["remove", name] => Action::Remove {
            name: name.to_string(),
        },
        ["add", name, rest @ ..] => add(name, rest)?,
        ["propose", name, rest @ ..] => return propose(home, name, rest),
        _ => return Err(USAGE.into()),
    };
    let fires = matches!(action, Action::Fire { .. });
    super::ensure_core(home)?;
    match super::call(home, Request::Trigger { action })? {
        Reply::Ack if fires => {
            println!("fired");
            Ok(())
        }
        Reply::Triggers { triggers } if words.last() == Some(&"--json") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&triggers).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Reply::Triggers { triggers } => {
            if triggers.is_empty() {
                println!("no triggers");
            }
            for t in triggers {
                let on = match t.on {
                    Source::Cli => "cli",
                    Source::Webhook => "webhook",
                    Source::Github => "github",
                };
                let mode = if t.mode == Mode::Auto { "auto" } else { "ask" };
                let state = if t.paused { "off" } else { "on" };
                let last = t
                    .last
                    .and_then(|l| l.reason.or(l.session))
                    .unwrap_or_else(|| "-".into());
                // A webhook trigger with no provider takes any provider's header: say how to pin it.
                let unpinned = match (t.on, t.provider) {
                    (Source::Webhook, None) => format!(
                        "\tprovider not set: nunchiro trigger provider {} github|slack|linear|plain",
                        t.name
                    ),
                    _ => String::new(),
                };
                println!(
                    "{}\t{on}\t{mode}\t{state}\t{}\t{last}{unpinned}",
                    t.name,
                    t.run.project.display()
                );
            }
            Ok(())
        }
        _ => Err("unexpected reply".into()),
    }
}

fn fire(name: &str, from: Option<&str>) -> Result<Action, String> {
    let data = match from {
        None => None,
        Some("-") => {
            let mut s = String::new();
            std::io::stdin()
                .take(256 * 1024)
                .read_to_string(&mut s)
                .map_err(|e| e.to_string())?;
            Some(s)
        }
        Some(file) => Some(
            std::fs::read_to_string(file.strip_prefix('@').ok_or("--data takes @<file> or -")?)
                .map_err(|e| e.to_string())?,
        ),
    };
    Ok(Action::Fire {
        name: name.into(),
        data,
    })
}

/// The owner's trigger. A webhook trigger's secret is read from stdin (one line), never from the command line.
fn add(name: &str, rest: &[&str]) -> Result<Action, String> {
    let (mut on, mut kind, mut project, mut task, mut label, mut model, mut effort, mut mode) =
        (None, None, None, None, None, None, None, Mode::Ask);
    let (mut repo, mut event, mut gh_label, mut any_author) = (None, None, None, false);
    let mut provider = None;
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == "--auto" || rest[i] == "--any-author" {
            match rest[i] {
                "--auto" => mode = Mode::Auto,
                _ => any_author = true,
            }
            i += 1;
            continue;
        }
        let value = rest.get(i + 1).copied().ok_or(USAGE)?;
        match rest[i] {
            "--on" => {
                on = Some(match value {
                    "cli" => Source::Cli,
                    "webhook" => Source::Webhook,
                    "github" => Source::Github,
                    _ => return Err("--on is cli, webhook or github".into()),
                })
            }
            "--kind" => {
                kind = Some(
                    serde_json::from_value(value.into())
                        .map_err(|_| "--kind is claude or codex")?,
                )
            }
            "--project" => project = Some(std::path::absolute(value).map_err(|e| e.to_string())?),
            "--task" => task = Some(value.to_string()),
            "--label" => label = Some(value.to_string()),
            "--issue-label" => gh_label = Some(value.to_string()),
            "--model" => model = Some(value.to_string()),
            "--effort" => effort = Some(value.to_string()),
            "--repo" => repo = Some(value.to_string()),
            "--provider" => provider = Some(provider_of(value)?),
            "--event" => {
                event = Some(match value {
                    "checks_failed" => GithubEvent::ChecksFailed,
                    "changes_requested" => GithubEvent::ChangesRequested,
                    "labeled" => GithubEvent::Labeled,
                    "mentioned" => GithubEvent::Mentioned,
                    _ => {
                        return Err(
                            "--event is checks_failed, changes_requested, labeled or mentioned"
                                .into(),
                        );
                    }
                })
            }
            _ => return Err(USAGE.into()),
        }
        i += 2;
    }
    let on = on.ok_or("--on cli|webhook is required")?;
    let secret = match on {
        Source::Webhook => {
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            Some(line.trim().to_string())
        }
        Source::Cli | Source::Github => None,
    };
    let github = match (on, repo, event) {
        (Source::Github, Some(repo), Some(event)) => Some(Github {
            repo,
            event,
            label: gh_label,
            any_author,
        }),
        (Source::Github, ..) => return Err("--on github needs --repo and --event".into()),
        _ => None,
    };
    Ok(Action::Add {
        name: name.into(),
        on,
        run: Run {
            kind: kind.ok_or("--kind claude|codex is required")?,
            project: project.ok_or("--project is required")?,
            label: label.unwrap_or_else(|| name.into()),
            model,
            effort,
            task: Some(task.ok_or("--task is required")?),
            teammate: None,
            level: None,
        },
        mode,
        secret,
        github,
        provider,
    })
}

/// A project lead's proposal: the user is asked on a card; only the user's yes adds the trigger, asking first.
fn propose(home: &Path, name: &str, rest: &[&str]) -> Result<(), String> {
    let (mut on, mut kind, mut task) = (None, AgentKind::Claude, None);
    let (mut repo, mut event, mut gh_label, mut any_author) = (None, None, None, false);
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == "--any-author" {
            any_author = true;
            i += 1;
            continue;
        }
        let value = rest.get(i + 1).copied().ok_or(USAGE)?;
        match rest[i] {
            "--on" => {
                on = Some(match value {
                    "cli" => Source::Cli,
                    "github" => Source::Github,
                    "webhook" => {
                        return Err(
                            "a webhook trigger needs its secret from the user: ask them to add it"
                                .into(),
                        );
                    }
                    _ => return Err("--on is cli or github".into()),
                })
            }
            "--kind" => {
                kind =
                    serde_json::from_value(value.into()).map_err(|_| "--kind is claude or codex")?
            }
            "--task" => task = Some(value.to_string()),
            "--repo" => repo = Some(value.to_string()),
            "--issue-label" => gh_label = Some(value.to_string()),
            "--event" => {
                event = Some(match value {
                    "checks_failed" => GithubEvent::ChecksFailed,
                    "changes_requested" => GithubEvent::ChangesRequested,
                    "labeled" => GithubEvent::Labeled,
                    "mentioned" => GithubEvent::Mentioned,
                    _ => {
                        return Err(
                            "--event is checks_failed, changes_requested, labeled or mentioned"
                                .into(),
                        );
                    }
                })
            }
            _ => return Err(USAGE.into()),
        }
        i += 2;
    }
    let on = on.ok_or("--on cli|github is required")?;
    let github = match (on, repo, event) {
        (Source::Github, Some(repo), Some(event)) => Some(Github {
            repo,
            event,
            label: gh_label,
            any_author,
        }),
        (Source::Github, ..) => return Err("--on github needs --repo and --event".into()),
        _ => None,
    };
    let request = Request::TriggerPropose {
        name: name.into(),
        on,
        github,
        kind,
        task: task.ok_or("--task is required")?,
    };
    super::ensure_core(home)?;
    match super::call(home, request)? {
        Reply::Text { text } => {
            println!("The user is asked on a card: {text}");
            Ok(())
        }
        _ => Err("unexpected reply".into()),
    }
}

fn provider_of(word: &str) -> Result<Provider, String> {
    serde_json::from_value(word.into())
        .map_err(|_| "--provider is github, slack, linear or plain".into())
}
