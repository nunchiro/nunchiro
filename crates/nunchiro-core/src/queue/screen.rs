//! Screen frames: resize graces, screen items, and whether a frame shows a held request.
use super::*;

impl Queue {
    /// Ticket 396: the session is inside its resize grace, so a blank screen may still be redrawn.
    pub fn redrawing(&self, id: &str) -> bool {
        self.resized
            .get(id)
            .is_some_and(|(at, _)| in_grace(*at, now_ms()))
    }
    /// v1a-71: the session's terminal was resized at `now`; its agent is about to redraw the prompt.
    /// v1a-77: one grace per prompt. An active grace is never moved or extended, and a session arms only while it
    /// holds a redrawable item whose grace is not spent, so resize spam cannot keep a gone prompt's card alive.
    pub fn resized(&mut self, id: &str, now: u64) {
        if self
            .resized
            .get(id)
            .is_some_and(|(at, _)| in_grace(*at, now))
        {
            return;
        }
        // An unfinished grace that is over before `end_graces` ran is spent; its clear (if any) stays for the tick.
        if self.resized.contains_key(id) {
            self.spend(id);
        }
        let fresh = self.disk.sessions.get(id).is_some_and(|s| {
            s.items
                .iter()
                .any(|i| redrawable(i) && !self.graced.contains(&i.id))
        });
        if fresh {
            self.resized.insert(id.into(), (now, false));
        }
    }
    /// v1a-77: the session's redrawable items have used (or missed) their one grace.
    fn spend(&mut self, id: &str) {
        if let Some(s) = self.disk.sessions.get(id) {
            let ids = s
                .items
                .iter()
                .filter(|i| redrawable(i))
                .map(|i| i.id.clone());
            self.graced.extend(ids);
        }
    }
    /// Seventh look (B S1-1): the agent drew nothing after the resize, so its prompt is still what the terminal shows
    /// (sessions.rs `restore_undrawn`), in the new size's layout. The grace starts again for the read that follows, so
    /// that read is "the same prompt redrawn" (`screen`): the card stays, with its id, and takes the new layout's text.
    pub fn undrawn(&mut self, id: &str, now: u64) {
        self.resized.insert(id.into(), (now, false));
    }
    /// v1a-71: ends the graces that are over; a session whose prompt went away during its grace is cleared now.
    pub(super) fn end_graces(&mut self, now: u64) -> Result<(), String> {
        let over: Vec<_> = self
            .resized
            .iter()
            .filter(|(_, (at, _))| !in_grace(*at, now))
            .map(|(id, (_, cleared))| (id.clone(), *cleared))
            .collect();
        for (id, cleared) in over {
            self.resized.remove(&id);
            self.spend(&id); // v1a-77
            if cleared && self.disk.sessions.contains_key(&id) {
                self.clear_screen(&id)?;
            }
        }
        Ok(())
    }
    pub fn clear_screen(&mut self, id: &str) -> Result<(), String> {
        self.hook_hidden.remove(id);
        let items = &self
            .disk
            .sessions
            .get(id)
            .ok_or("queue session missing")?
            .items;
        // v1a-71: within the grace a blank or partial redraw keeps the item; the answer path still checks the screen.
        let keep = self
            .resized
            .get(id)
            .is_some_and(|(at, _)| in_grace(*at, now_ms()))
            && !holds(items, &self.stacked);
        let stale = |i: &Decision| {
            i.sources.contains("screen")
                && matches!(i.kind, Kind::Permission | Kind::Question | Kind::Dialog)
                && !(keep && redrawable(i))
        };
        let kept = keep && items.iter().any(redrawable);
        let any = items.iter().any(stale);
        if kept && let Some((_, cleared)) = self.resized.get_mut(id) {
            *cleared = true; // `end_graces` clears it unless the prompt comes back first
        }
        if !any {
            return Ok(());
        }
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            s.items.retain(|i| !stale(i));
            s.attention.waiting = waits(&s.items);
            Ok(())
        })
    }
    pub fn screen(
        &mut self,
        id: &str,
        kind: Kind,
        text: String,
        choices: Vec<Choice>,
        now: u64,
    ) -> Result<(), String> {
        // v1a-71: the first prompt seen after a resize, if it is the same prompt redrawn (`same_prompt`, same kind
        // and choices), keeps its item and id; anything else, or any later frame, takes the usual rules.
        if let Some((at, _)) = self.resized.remove(id) {
            let items = &self
                .disk
                .sessions
                .get(id)
                .ok_or("queue session missing")?
                .items;
            if in_grace(at, now)
                && !holds(items, &self.stacked)
                && let Some(n) = items.iter().position(|i| {
                    redrawable(i)
                        && i.kind == kind
                        && i.choices == choices
                        && i.screen_text
                            .as_deref()
                            .is_some_and(|t| same_prompt(t, &text))
                })
            {
                return self.change(|q| {
                    let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
                    s.attention.last_activity = now;
                    let item = &mut s.items[n];
                    if !asked_on_screen(&item.kind, &item.text, &text) {
                        item.text = text.clone(); // the card shows what is on screen
                    }
                    item.screen_text = Some(text);
                    item.choices = choices;
                    let kept = item.id.clone();
                    q.graced.insert(kept); // v1a-77: its one redraw is used
                    Ok(())
                });
            }
            self.spend(id); // v1a-77: the mark is dropped without a match: that grace is used up
        }
        if self
            .disk
            .sessions
            .get(id)
            .ok_or("queue session missing")?
            .items
            .iter()
            .any(|i| {
                i.kind == kind
                    && !i.reconciled
                    && i.sources.contains("screen")
                    && if i.actionable {
                        i.screen_text.as_ref() == Some(&text) && i.choices == choices
                    } else {
                        // v1b-32 r5: a view-only card beside a held item, redrawn.
                        i.hook_event_id.is_none() && i.text == text
                    }
            })
        {
            return self.activity(id, now);
        }
        // One request, one card: a permission frame drawn between Claude's PreToolUse hook and its held
        // PermissionRequest hook makes no card of its own; the hook's item is the card, and its later frames pair with
        // it. With no permission item yet and the hook still expected, wait: the tick reads the screen again when the
        // wait is over (`hide_over`), so the frame becomes a card then (no hook installed, or it failed).
        let live_permission = self
            .disk
            .sessions
            .get(id)
            .ok_or("queue session missing")?
            .items
            .iter()
            .any(|i| i.kind == Kind::Permission && !i.reconciled);
        if kind == Kind::Permission
            && !live_permission
            && self.hook_expected.get(id).is_some_and(|until| *until > now)
        {
            let since = *self.hook_hidden.entry(id.into()).or_insert(now);
            if now.saturating_sub(since) < HOOK_EXPECTED_MS {
                return Ok(());
            }
        }
        self.hook_hidden.remove(id);
        self.change(|q| {
            q.disk
                .sessions
                .get_mut(id)
                .ok_or("queue session missing")?
                .attention
                .last_activity = now;
            let pending: Vec<_> = q
                .disk
                .sessions
                .get(id)
                .ok_or("queue session missing")?
                .items
                .iter()
                .filter(|i| i.kind == kind && i.kind != Kind::Stale)
                .collect();
            let scope = if pending.len() == 1 {
                pending[0].scope.clone()
            } else {
                "main".into()
            };
            q.upsert(
                id,
                &scope,
                kind,
                text,
                choices,
                Evidence {
                    source: "screen",
                    at: now,
                    hook: None,
                },
            )
        })
    }
}

/// v1b-12: whether a screen frame shows the hook request whose tool input is `input` (the item text). Only the
/// prompt region counts: the lines below the last full-width rule Claude draws above every prompt, so scrollback and
/// agent prose never do; without a rule nothing matches. The region must hold the request's own prompt line (edit or
/// create/overwrite of that file, or a command prompt) and, between its dashed rules, exactly its body (every edit's
/// old and new text with no other change, the file content, or the command). Requests of any other shape never match.
/// v1b-27: a Codex screen is checked by `codex_request` instead.
/// v1b-30: a request the screen cannot prove (`unprovable`) never matches.
/// Look 11-17 N1: a question's own words (the tool input the transcript or a hook gave: the question and its
/// options) stay its card's text while a redraw of the screen still shows that question; the screen's text is the
/// dialog's tail (Claude 2.1.326 draws a rule above "4. Chat about this"), not the question.
/// Look 11-18 v9 B N-S2-1/2: a long question is wrapped inside Claude's box or cut short on screen, so the whole
/// question is never one run of the screen's words; its opening (the first 8 words, box gutters dropped) is enough.
pub(super) fn asked_on_screen(kind: &Kind, input: &str, screen: &str) -> bool {
    const OPENING: usize = 8;
    let words = |t: &str| {
        t.split(|c: char| c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c))
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    // Look 1117 v10 N10-S2-5: Claude draws the plan above a rule and its question below it ("Claude has written up a
    // plan … Would you like to proceed?"), so the prompt never shows the plan: the plan dialog is the plan's own. Claude
    // asks one plan at a time, and a newer plan's hook replaces the card's text.
    if *kind == Kind::Question
        && let Ok(v) = serde_json::from_str::<Value>(input)
        && v["plan"].is_string()
    {
        return crate::waiting::screen::plan_dialog(&words(screen).join(" ").to_lowercase());
    }
    *kind == Kind::Question
        && serde_json::from_str::<Value>(input).is_ok_and(|v| {
            v["questions"][0]["question"]
                .as_str()
                .or(v["question"].as_str())
                .is_some_and(|q| {
                    let q = words(q);
                    let n = q.len().min(OPENING);
                    let screen = words(screen);
                    // Codex look w16: from a matching opening the screen must go on with this question's words until
                    // it ends, is cut ("choose…") or leaves the text (a mark such as "❯" or "1."); another question
                    // that shares the opening differs at a word and is not this one.
                    n > 0
                        && (0..screen.len().saturating_sub(n - 1)).any(|i| {
                            screen[i..i + n] == q[..n] && {
                                let rest = &screen[i + n..];
                                let same =
                                    rest.iter().zip(&q[n..]).take_while(|(a, b)| a == b).count();
                                match rest.get(same) {
                                    None => true,
                                    Some(_) if same == q.len() - n => true,
                                    Some(w) => match w.strip_suffix('…') {
                                        Some(stem) => q[n + same].starts_with(stem),
                                        None => !w.starts_with(char::is_alphanumeric),
                                    },
                                }
                            }
                        })
                })
        })
}
/// Look C N5, Home look S2-8 (11-17): whether a permission frame `own_request` cannot prove still shows the hook's
/// command, wrapped by a narrower terminal: each command line is a run of whole screen lines that, without spaces and
/// the gutter, reads as that line without spaces. Another command (one with an extra flag) does not.
pub(super) fn redrawn(screen: &str, input: &str) -> bool {
    let bare = |t: &str| {
        t.chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{2502}')
            .collect::<String>()
    };
    let v = serde_json::from_str::<Value>(input).unwrap_or(Value::Null);
    // Look 11-17 v4 Home S2-8: a file tool's prompt (Write, Edit, NotebookEdit) whose body does not fit the screen. It
    // is its own when its question names the file and every body row it does show is a line of this request (a long
    // content cut short is fine; another content, or another line in it, is another request).
    if let Some(path) = v["file_path"].as_str().or(v["notebook_path"].as_str()) {
        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
        let flat = screen
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let asks = [
            "do you want to create ",
            "do you want to overwrite ",
            "make this edit to ",
        ]
        .iter()
        .any(|q| flat.contains(&format!("{q}{name}?")));
        let known: std::collections::BTreeSet<&str> =
            ["content", "new_string", "old_string", "new_source"]
                .iter()
                .filter_map(|k| v[*k].as_str())
                .flat_map(str::lines)
                .collect();
        let dashed =
            |l: &str| l.trim().chars().count() >= 20 && l.trim().chars().all(|c| c == '\u{254c}');
        let lines: Vec<&str> = screen.lines().collect();
        let marks: Vec<usize> = (0..lines.len()).filter(|&i| dashed(lines[i])).collect();
        let body = match (marks.first(), marks.last()) {
            (Some(&top), Some(&bottom)) if top < bottom => &lines[top + 1..bottom],
            _ => &lines[..0],
        };
        let shown = |row: &str| {
            let t = row.trim_start();
            let rest = t.trim_start_matches(|c: char| c.is_ascii_digit());
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            let bare = rest.strip_prefix(['+', '-', ' ']).unwrap_or(rest);
            t.is_empty()
                // Claude's own cut marks.
                || rest.trim_start().starts_with('\u{2026}')
                || rest.trim() == "..."
                || known.contains(rest)
                || known.contains(bare)
        };
        return asks && body.iter().all(|r| shown(r));
    }
    let Some(command) = v["command"].as_str().map(str::to_string) else {
        return false;
    };
    let rows: Vec<String> = screen.lines().map(bare).collect();
    let mut wanted = command
        .lines()
        .map(bare)
        .filter(|l| !l.is_empty())
        .peekable();
    wanted.peek().is_some()
        && wanted.all(|want| {
            (0..rows.len()).any(|from| {
                let mut run = String::new();
                !rows[from].is_empty()
                    && rows[from..].iter().any(|row| {
                        run.push_str(row);
                        run == want
                    })
            })
        })
}
/// Question card id: whether a Claude question frame is the dialog of the hook request `input` (the item's text),
/// drawn for the first time (Claude draws it a moment after its hooks), drawn further (its options and footer come
/// after its first lines) or with the cursor on another row: the same request, not a new one, so the card keeps its id
/// and takes the frame. All of these must hold:
/// - the request asks one question, and above the frame's first numbered row stand its header chip, on a line of its
///   own, and that whole question, word for word, and nothing else (a question cut short with `…`, or one that goes
///   on with other words, is not proven; a plan approval never is: the screen does not show which plan it asks about);
/// - every numbered row of the frame is one of `choices`, and they are the request's own options, in order, then
///   Claude's own two rows (a frame still being drawn may show fewer), each option with the request's description
///   under it and nothing else (the last row of a frame may show its description in part);
/// - what the card took before (`last`: the item's screen text and choices) is carried whole: each of its lines is
///   still there, in place (only the cursor mark may move), and each of its choices keeps its index, label and keys.
///
/// So every word of the request the agent wrote is compared, and a button the card showed still means the same row of
/// the same dialog. Any other frame takes the usual rules (a new id), and the answer still checks the item's screen
/// text against what is on screen now.
pub(super) fn question_redrawn(
    screen: &str,
    choices: &[Choice],
    input: &str,
    last: (Option<&str>, &[Choice]),
) -> bool {
    let v = serde_json::from_str::<Value>(input).unwrap_or(Value::Null);
    let Some([ask]) = v["questions"].as_array().map(Vec::as_slice) else {
        return false;
    };
    let words = |t: &str| {
        t.split(|c: char| c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c))
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    fn row<'a>(l: &&'a str) -> Option<&'a str> {
        crate::waiting::screen::choice_row(l).map(|(_, label, _)| label)
    }
    let lines: Vec<&str> = screen.lines().collect();
    // The numbered rows: (line, label).
    let shown: Vec<(usize, &str)> = lines
        .iter()
        .enumerate()
        .filter_map(|(n, l)| Some((n, row(l)?)))
        .collect();
    let first = shown.first().map_or(lines.len(), |(n, _)| *n);
    let chip = ask["header"]
        .as_str()
        .map(|header| [vec!["\u{2610}".to_string()], words(header)].concat());
    let question = words(ask["question"].as_str().unwrap_or(""));
    let mut above = lines[..first]
        .iter()
        .map(|l| words(l))
        .filter(|w| !w.is_empty());
    let asked = !question.is_empty()
        && (chip.is_none() || above.next() == chip)
        && above.flatten().eq(question);
    let options: Vec<&Value> = ask["options"].as_array().into_iter().flatten().collect();
    let own = options
        .iter()
        .map(|o| o["label"].as_str())
        .chain([Some("Type something."), Some("Chat about this")]);
    let labels = || choices.iter().map(|c| c.label.as_str());
    let told = shown
        .iter()
        .zip(&options)
        .enumerate()
        .all(|(i, ((at, _), o))| {
            let end = shown.get(i + 1).map_or(lines.len(), |next| next.0);
            let said = words(&lines[at + 1..end].join("\n"));
            let want = words(o["description"].as_str().unwrap_or(""));
            if i + 1 == shown.len() {
                want.starts_with(&said)
            } else {
                said == want
            }
        });
    // The cursor mark is Claude's `❯`; trailing blank rows are the screen's, not the dialog's.
    let bare = |t: &str| {
        let rows: Vec<String> = t
            .lines()
            .map(|l| l.replace('\u{276f}', " ").trim_end().to_string())
            .collect();
        let end = rows
            .iter()
            .rposition(|l| !l.is_empty())
            .map_or(0, |n| n + 1);
        rows[..end].to_vec()
    };
    asked
        && shown.iter().map(|(_, label)| *label).eq(labels())
        && choices.len() <= options.len() + 2
        && labels().map(Some).zip(own).all(|(shown, own)| shown == own)
        && told
        && last
            .0
            .is_none_or(|old| bare(screen).starts_with(&bare(old)))
        && choices.starts_with(last.1)
}
/// Question card id: a hook or transcript request that lands on the item of another question call is a new request,
/// with a new id: a permission request, or a question whose `questions` differ. The call's own later events (its
/// PermissionRequest after its PreToolUse, its transcript record) carry the same `questions` and keep the id. Before,
/// a new question's PreToolUse took the old item's text and the next frame ended the id (`other`), and a permission
/// hook was `foreign` to a question that had a frame; now that a frame of its own dialog keeps a question's id, the
/// request itself ends it. An item whose text is no question call (a screen-only item, a plan, an empty input) is
/// matched as before.
pub(super) fn another_request(source: &str, kind: &Kind, text: &str, item: &Decision) -> bool {
    let asks = |t: &str| {
        let v = serde_json::from_str::<Value>(t).unwrap_or(Value::Null);
        Some(v["questions"].clone()).filter(|q| q.as_array().is_some_and(|all| !all.is_empty()))
    };
    source != "screen"
        && item.kind == Kind::Question
        && asks(&item.text).is_some_and(|own| match kind {
            Kind::Permission => true,
            Kind::Question => asks(text) != Some(own),
            _ => false,
        })
}
/// A screen frame that shows the request of the hook-backed `item`, which then keeps its id and takes the frame: a
/// permission's by `own_request` (v1b-12), a Claude question's by `question_redrawn`.
pub(super) fn own_frame(
    agent: AgentKind,
    kind: &Kind,
    screen: &str,
    choices: &[Choice],
    item: &Decision,
) -> bool {
    let last = (item.screen_text.as_deref(), &item.choices[..]);
    item.kind == *kind
        && (!choices.is_empty() && own_request(agent, screen, &item.text)
            || (agent, kind) == (AgentKind::Claude, &Kind::Question)
                && question_redrawn(screen, choices, &item.text, last))
}
pub(super) fn own_request(agent: AgentKind, screen: &str, input: &str) -> bool {
    if unprovable(input) {
        return false;
    }
    if agent == AgentKind::Codex {
        return codex_request(screen, input);
    }
    let flat = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let lines: Vec<&str> = screen.lines().collect();
    let Some(rule) = lines.iter().rposition(|l| {
        let t = l.trim();
        t.chars().count() >= 20 && t.chars().all(|c| c == '\u{2500}')
    }) else {
        return false;
    };
    let region_lines = &lines[rule + 1..];
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return false;
    };
    // The body sits between the first and last dashed rule of the region (Claude draws one above and one below it);
    // without both nothing matches.
    let dashed = |l: &str| {
        let t = l.trim();
        t.chars().count() >= 20 && t.chars().all(|c| c == '\u{254c}')
    };
    let marks: Vec<usize> = (0..region_lines.len())
        .filter(|&i| dashed(region_lines[i]))
        .collect();
    let (Some(&top), Some(&bottom)) = (marks.first(), marks.last()) else {
        return false;
    };
    // Exactly one rule above and one below the body; any other dashed line inside is not proven to be this request.
    if marks.len() != 2 {
        return false;
    }
    // v1b-27: the prompt's question is read whole from below the body; the body (the agent's own text) never decides
    // what kind of prompt this is. Ticket 991 B7: Claude 2.1.325 may put a note line between the body and the question
    // ("This command requires approval"), so it is the last line above the first option.
    let below = &region_lines[bottom + 1..];
    let options = below
        .iter()
        .position(|l| crate::waiting::screen::choice_row(l).is_some())
        .unwrap_or(below.len());
    let question = below[..options]
        .iter()
        .rfind(|l| !l.trim().is_empty())
        .map(|l| flat(l))
        .unwrap_or_default();
    // The block between the rules, without blank padding at its ends. Text is compared exactly (indentation and
    // blank lines count); only the screen's trailing spaces go, as it draws none (v1b-30: see `unprovable`).
    let mut inner: Vec<&str> = region_lines[top + 1..bottom]
        .iter()
        .copied()
        .filter(|l| !dashed(l))
        .collect();
    while inner.first().is_some_and(|l| l.trim().is_empty()) {
        inner.remove(0);
    }
    while inner.last().is_some_and(|l| l.trim().is_empty()) {
        inner.pop();
    }
    // v1b-30: request lines are taken as they are; one with trailing whitespace never reaches here.
    let lines = |t: &Value| -> Option<Vec<String>> {
        Some(t.as_str()?.lines().map(str::to_string).collect())
    };
    // Claude's diff gutter, by position: the line number, one space, one marker column (`+` new, `-` old, ` `
    // context in both files), then the line's own text. A line without that gutter (a fold marker such as `…`,
    // "+N lines", any other text) makes the block unproven.
    // v1b-27: the gutter is a column: every row's right-aligned number ends where the first row's does, so a
    // wrapped continuation whose text starts `12 +foo` is no row. Trailing spaces go (the screen draws none).
    let number_end = |l: &str| {
        let rest = l.trim_start_matches(' ');
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        (digits > 0).then_some(l.len() - rest.len() + digits)
    };
    let column = inner.first().and_then(|l| number_end(l));
    let gutter = |l: &str| -> Option<(char, String)> {
        let end = number_end(l).filter(|e| Some(*e) == column)?;
        let rest = &l[end..];
        if rest.is_empty() {
            return Some((' ', String::new()));
        }
        let mut chars = rest.strip_prefix(' ')?.chars();
        let mark = match chars.next() {
            None => ' ',
            Some(c @ ('+' | '-' | ' ')) => c,
            Some(_) => return None,
        };
        Some((mark, chars.as_str().trim_end().to_string()))
    };
    let block: Option<Vec<(char, String)>> = inner.iter().map(|l| gutter(l)).collect();
    if let Some(path) = v["file_path"].as_str() {
        let name = flat(path.rsplit('/').next().unwrap_or(path));
        let Some(block) = block else {
            return false;
        };
        if name.is_empty() {
            return false;
        }
        if v.get("content").is_some() {
            let Some(want) = lines(&v["content"]) else {
                return false;
            };
            // A create shows the new file's lines, and nothing removed.
            if question == format!("do you want to create {name}?") {
                return block.iter().all(|(m, _)| *m != '-')
                    && block.iter().map(|(_, t)| t.clone()).eq(want);
            }
            // v1b-27: an overwrite shows one old->new hunk with 3 context lines. Its new side (context and `+`) must
            // be the whole new file: the hunk starts at line 1 and ends with fewer than 3 context rows (3 could hide
            // more unchanged lines below). The removed lines are the old file's and do not change what is written.
            let trailing = block.iter().rev().take_while(|(m, _)| *m == ' ').count();
            return question == format!("do you want to overwrite {name}?")
                && inner
                    .first()
                    .is_some_and(|l| l.trim_start().starts_with("1 "))
                && trailing < 3
                && side_text(&block, '+') == want;
        }
        let edits: Vec<&Value> = match v["edits"].as_array() {
            Some(edits) if !edits.is_empty() => edits.iter().collect(),
            Some(_) => return false,
            None => vec![&v],
        };
        let mut want = vec![];
        for e in edits {
            let (Some(old), Some(new)) = (lines(&e["old_string"]), lines(&e["new_string"])) else {
                return false;
            };
            if old.is_empty() && new.is_empty() {
                return false;
            }
            want.push((old, new));
        }
        return question == format!("do you want to make this edit to {name}?")
            && edits_shown(&block, &want);
    }
    if v["command"].is_string() {
        // The command fills the block, line for line, after the one column Claude indents it by (its own
        // indentation counts: a heredoc or `python -c` shifted further is another command).
        let shown: Option<Vec<String>> = inner
            .iter()
            .map(|l| match l.trim_end() {
                "" => Some(String::new()),
                t => t.strip_prefix(' ').map(str::to_string),
            })
            .collect();
        let Some(shown) = shown else {
            return false;
        };
        return question == "do you want to proceed?"
            && lines(&v["command"]).is_some_and(|c| !c.is_empty() && shown == c);
    }
    false
}

/// v1b-30: whether the screen cannot prove this request whatever it shows, so a late answer is refused and the card
/// waits for its hook or the terminal: a line the screen must match (Edit old/new text, Write content, the command)
/// ends in whitespace (the screen drops it, so `a ` and `a` would look the same; `\r` of a CRLF counts), or the
/// command spans lines. Other fields (a Bash description) are not matched and do not count.
pub(super) fn unprovable(input: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return false;
    };
    let mut body: Vec<&Value> = vec![&v["content"], &v["old_string"], &v["new_string"]];
    if let Some(edits) = v["edits"].as_array() {
        body.extend(
            edits
                .iter()
                .flat_map(|e| [&e["old_string"], &e["new_string"]]),
        );
    }
    if v["command"]
        .as_str()
        .is_some_and(|c| c.contains(['\n', '\r']))
    {
        return true;
    }
    body.push(&v["command"]);
    body.iter()
        .filter_map(|t| t.as_str())
        .flat_map(|t| t.split('\n'))
        .any(|l| l.ends_with(char::is_whitespace))
}

/// v1b-32: whether a Claude frame provably shows a prompt that is none of these held hook requests (tool, input), by
/// the question Claude asks. The tool decides which question its own prompt asks: Edit, MultiEdit and Write name
/// their file, Bash asks "Do you want to proceed?"; any other tool may ask that, or name any string of its input,
/// however nested (r2, r3). A held name the screen cannot draw as it is (a mark the screen drops, a character outside
/// `delivery::shown`, a `\` path) proves nothing, nor does a held item whose tool was never recorded (r3). No line
/// anywhere on the screen may ask a held request's question, and every permission question on it must be read whole (cut off, another form, or a name cut short with `…`
/// refuse). A permission frame's prompt is a question below the last full-width rule. A dialog proves itself only
/// with no permission question, no dashed body rule and no tool header (it can only be answered with Esc), and so
/// does a question frame. Codex never proves it. r5: this decides only whether a frame shows as a card beside a held
/// item (its own prompt does not); the card never answers anything but a dialog's Esc (see `upsert`).
pub(super) fn other_prompt(
    agent: AgentKind,
    kind: &Kind,
    screen: &str,
    held: &[(Option<&str>, &str)],
) -> bool {
    if agent != AgentKind::Claude || held.is_empty() {
        return false;
    }
    let flat = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let base = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
    // v1b-32 r2: a held name, as the screen would draw it, or `None` when the screen could not draw it as it is.
    let name = |path: &str| {
        let drawn = path.chars().all(|c| {
            crate::delivery::shown(c) && !('\u{300}'..='\u{36f}').contains(&c) && c != '\\'
        });
        Some(base(&flat(path))).filter(|n| drawn && !n.is_empty())
    };
    // What each held request's question names: its file, or "" for "Do you want to proceed?".
    let mut own = vec![];
    for (tool, input) in held {
        let Ok(v) = serde_json::from_str::<Value>(input) else {
            return false;
        };
        // v1b-32 r3: a tool never recorded (no event id, restart, re-identified item) proves nothing.
        let Some(tool) = tool else {
            return false;
        };
        match *tool {
            "Edit" | "MultiEdit" | "Write" => {
                let Some(file) = v["file_path"].as_str().and_then(name) else {
                    return false;
                };
                own.push(file);
            }
            "Bash" => own.push(String::new()),
            _ => {
                own.push(String::new());
                // v1b-32 r3: every string of the input, however nested; past 8 levels or 256 values it may name
                // anything.
                let mut walk = vec![(&v, 0)];
                let mut seen = 0;
                while let Some((value, depth)) = walk.pop() {
                    seen += 1;
                    if depth > 8 || seen > 256 {
                        return false;
                    }
                    // v1b-32 r4: numbers, booleans and object keys are its own too.
                    let mut texts = vec![];
                    match value {
                        Value::String(text) => texts.push(text.clone()),
                        Value::Number(n) => texts.push(n.to_string()),
                        Value::Bool(b) => texts.push(b.to_string()),
                        Value::Array(items) => walk.extend(items.iter().map(|i| (i, depth + 1))),
                        Value::Object(fields) => {
                            texts.extend(fields.keys().cloned());
                            walk.extend(fields.values().map(|i| (i, depth + 1)))
                        }
                        Value::Null => {}
                    }
                    for text in texts {
                        let Some(file) = name(&text) else {
                            return false;
                        };
                        own.push(file);
                    }
                }
            }
        }
    }
    // A line's permission question: what it names, `Some(None)` when it asks one that cannot be read whole.
    let ask = |l: &str| -> Option<Option<String>> {
        if l.contains("do you want to proceed?") {
            return Some(Some(String::new()));
        }
        for p in [
            "do you want to make this edit to ",
            "do you want to create ",
            "do you want to overwrite ",
        ] {
            if let Some(at) = l.find(p) {
                return Some(
                    l[at + p.len()..]
                        .strip_suffix('?')
                        .filter(|n| !n.contains('\u{2026}'))
                        .map(base)
                        .filter(|n| !n.is_empty()),
                );
            }
        }
        // A question cut off mid-draw, or one of another form, is not read.
        ["do you want to", "would you like to run", "this time"]
            .iter()
            .any(|p| l.contains(p))
            .then_some(None)
    };
    let lines: Vec<String> = screen.lines().map(flat).collect();
    let mut asked = vec![];
    for l in &lines {
        match ask(l) {
            Some(Some(q)) => asked.push(q),
            Some(None) => return false,
            None => {}
        }
    }
    if asked.iter().any(|q| own.contains(q)) {
        return false;
    }
    if *kind != Kind::Permission {
        // v1b-32 r2: a held prompt in a wording not known here still shows its body rules or tool header.
        let prompt_part = |l: &String| {
            (l.chars().count() >= 20 && l.chars().all(|c| c == '\u{254c}'))
                || [
                    "bash command",
                    "edit file",
                    "create file",
                    "overwrite file",
                    "read file",
                    "tool use",
                ]
                .contains(&l.as_str())
        };
        return asked.is_empty() && !lines.iter().any(prompt_part);
    }
    let Some(rule) = screen.lines().collect::<Vec<_>>().iter().rposition(|l| {
        let t = l.trim();
        t.chars().count() >= 20 && t.chars().all(|c| c == '\u{2500}')
    }) else {
        return false;
    };
    lines[rule + 1..].iter().any(|l| ask(l).is_some())
}

/// v1b-27: one side of a diff block: its context lines and those with `mark` (`-` old file, `+` new file).
fn side_text(span: &[(char, String)], mark: char) -> Vec<String> {
    span.iter()
        .filter(|(m, _)| *m == ' ' || *m == mark)
        .map(|(_, t)| t.clone())
        .collect()
}

/// v1b-27: whether a Codex screen shows its approval prompt for exactly this one-line command. The region is what
/// follows the last "Would you like to run the following command?" line: its only `$ ` line, the last before the
/// choices, is the command; below the choices only choices and the confirm hint, which ends the screen. Anything
/// else (a multi-line or wrapped command, a second `$ ` line, another prompt drawn below) is unproven.
fn codex_request(screen: &str, input: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return false;
    };
    let Some(command) = v["command"].as_str().map(str::trim_end) else {
        return false;
    };
    if command.is_empty() || command.contains('\n') {
        return false;
    }
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let Some(prompt) = lines
        .iter()
        .rposition(|l| *l == "Would you like to run the following command?")
    else {
        return false;
    };
    let region: Vec<&str> = lines[prompt + 1..]
        .iter()
        .copied()
        .filter(|l| !l.is_empty())
        .collect();
    let choice = |l: &str| {
        let l = l.trim_start_matches(['›', ' ']);
        let digits = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        digits > 0 && l[digits..].starts_with(". ")
    };
    let Some(first) = region.iter().position(|l| choice(l)) else {
        return false;
    };
    let shown: Vec<&str> = region[..first]
        .iter()
        .filter(|l| l.starts_with("$ "))
        .copied()
        .collect();
    let (choices, hint) = region[first..].split_at(region.len() - first - 1);
    // One `$ ` line before the choices means `first` > 0.
    shown.len() == 1
        && region[first - 1] == shown[0]
        && shown[0] == format!("$ {command}")
        && choices.iter().all(|l| choice(l))
        && *hint == ["Press enter to confirm or esc to cancel"]
}

/// v1b-12: whether a diff block shows exactly these edits: each as one span, in order, whose old-file lines
/// (context and `-`) are its old text and whose new-file lines (context and `+`) are its new text; every `+` or `-`
/// line of the block belongs to one of the spans (only unchanged context may sit outside them). v1b-27: both sides come from `side_text`.
fn edits_shown(block: &[(char, String)], edits: &[(Vec<String>, Vec<String>)]) -> bool {
    let mut at = 0;
    let mut covered = vec![false; block.len()];
    for (old, new) in edits {
        let span = (at..block.len()).find_map(|p| {
            (p + 1..=block.len())
                .find(|&q| {
                    side_text(&block[p..q], '-') == *old && side_text(&block[p..q], '+') == *new
                })
                .map(|q| (p, q))
        });
        let Some((p, q)) = span else {
            return false;
        };
        covered[p..q].fill(true);
        at = q;
    }
    // Outside the edits only unchanged file context (a gutter row marked ` `): Claude 2.1.325 draws up to 3 lines of it
    // around each change (ticket 991 B3). Every `+`/`-` row still belongs to a span, and a fold marker or other text has
    // no gutter, so `block` already refused it.
    covered
        .iter()
        .zip(block)
        .all(|(inside, (mark, _))| *inside || *mark == ' ')
}
