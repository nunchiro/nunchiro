//! The Assistant's folder grants in the registry (`folder_grant` has the rules): a folder the owner names in a message
//! typed in the window becomes a working folder of that run (Claude's `/add-dir`, its two questions answered by the
//! core for exactly that folder), read and write for the conversation. The owner's message waits until the folder is
//! added (`granting` holds every send to the seat), so the seat reads it with the folder in reach.
use super::*;
use crate::folder_grant::{self, Step};
use std::time::{Duration, Instant};

/// One run's folders on their way in: the queue, and the one being added now.
#[derive(Default)]
pub(crate) struct Granting {
    /// Each folder with the time it was offered: the deadline counts from there, typed or not.
    pending: Vec<(PathBuf, Instant)>,
    now: Option<Adding>,
    /// Named paths that are not there yet (a file to write, a folder to make), each with the folder Claude must hold
    /// to reach it: that folder is added as no grant (`folder_grant::carry`), and the path is granted once it is in.
    carried: Vec<(PathBuf, PathBuf)>,
}
impl Granting {
    /// The paths waiting for `folder`, taken out.
    fn carried_by(&mut self, folder: &Path) -> Vec<PathBuf> {
        let (mine, rest) = std::mem::take(&mut self.carried)
            .into_iter()
            .partition(|(at, _)| at == folder);
        self.carried = rest;
        mine.into_iter().map(|(_, path)| path).collect()
    }
    fn offer(&mut self, folder: PathBuf, at: Instant) {
        let busy = self.now.as_ref().is_some_and(|a| a.folder == folder);
        if !busy && !self.pending.iter().any(|(f, _)| *f == folder) {
            self.pending.push((folder, at));
        }
    }
    /// The offers past `GIVE_UP` that were never typed (no box showed in time) leave the queue.
    fn expire(&mut self, at: Instant) -> Vec<PathBuf> {
        let (old, keep) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(_, offered)| at.duration_since(*offered) > GIVE_UP);
        self.pending = keep;
        old.into_iter().map(|(f, _)| f).collect()
    }
    /// `/add-dir` is on the screen now: its questions are the core's, not cards.
    pub(super) fn adding(&self) -> bool {
        self.now.is_some()
    }
}
struct Adding {
    folder: PathBuf,
    offered: Instant,
    entered: bool,
    /// The core's Down went out for the first question (Enter only after it).
    downed: bool,
    key: Instant,
}
/// How long the line and its Enter, and each answer, wait for Claude to draw; and when an add is given up (the folder
/// then stays out, and the owner's message goes on).
const ENTER_AFTER: Duration = Duration::from_millis(600);
const KEY_GAP: Duration = Duration::from_millis(800);
const GIVE_UP: Duration = Duration::from_secs(30);

impl Sessions {
    /// The owner typed `text` to session `id` in the window's composer (`folder_offer`): the folders it names
    /// (`folder_grant::named`) are added to
    /// the run when it is the Assistant's (Home) Claude seat. Every other sender and seat gets none.
    pub(crate) fn grant_named_folders(&mut self, id: &str, text: &str) -> Vec<PathBuf> {
        let Some(entry) = self.entries.get(id) else {
            return vec![];
        };
        let meta = &entry.meta;
        if !meta.home_lock
            || meta.kind != AgentKind::Claude
            || meta.side_chat
            || !entry.agent_live()
            || entry.pty.is_none()
        {
            return vec![];
        }
        let had = meta.folders.clone();
        // A program the owner names is a send command for this run: its runs go through an Outbox card.
        let commands = crate::send_command::named(text, &self.settings.user_home);
        // A folder holding a send command (named now, in an earlier message, or set in Settings) is not granted: a
        // send command in a folder the run can write is refused. Folders already granted stay.
        let sends = [
            commands.clone(),
            folder_grant::load(&self.home, id).commands,
            crate::send_command::configured(&self.home),
        ]
        .concat();
        let mut named = folder_grant::named(text, &self.settings.user_home, &self.home);
        named.retain(|f| had.contains(f) || !sends.iter().any(|c| c.starts_with(f)));
        if !commands.is_empty() {
            let mut grants = folder_grant::load(&self.home, id);
            grants.start = Some(std::fs::canonicalize(&meta.cwd).unwrap_or(meta.cwd.clone()));
            for c in commands {
                if !grants.commands.contains(&c) {
                    grants.commands.push(c);
                }
            }
            if let Err(e) = folder_grant::save(&self.home, id, &grants) {
                eprintln!("session {id}: send command: {e}");
            }
        }
        // A folder the owner removed in this run is still one of Claude's working folders, and so is one that only
        // carries a named path: naming it, or a folder inside it, gives that back at once, with no `/add-dir` (Claude
        // does not add what it has).
        let mut grants = folder_grant::load(&self.home, id);
        let back: Vec<PathBuf> = named
            .iter()
            .filter(|f| !had.contains(f) && folder_grant::kept(&grants, f))
            .cloned()
            .collect();
        if !back.is_empty() {
            grants.removed.retain(|r| !back.contains(r));
            if let Ok(entry) = self.entry(id) {
                entry.meta.folders.extend(back.iter().cloned());
                grants.granted = entry.meta.folders.clone();
            }
            if let Err(e) = folder_grant::save(&self.home, id, &grants).and_then(|()| self.save()) {
                eprintln!("session {id}: folder access: {e}");
            }
        }
        // A named path still to be made (a folder, or a file to write) cannot be added itself: Claude adds existing
        // folders only, and its file tools reach its working folders only. So the path is in force once Claude holds
        // the folder it goes in. Where Claude holds that already (a folder given back above, or one that carries
        // another path), the path is the run's at once. Otherwise that folder is added first, as no grant
        // (`folder_grant::carry`), and the path is granted, and shown, when it is in (`advance_grant`).
        let held: Vec<PathBuf> = had.iter().chain(&named).cloned().collect();
        let grants = folder_grant::load(&self.home, id);
        let (made, carried): (Vec<PathBuf>, Vec<PathBuf>) =
            folder_grant::to_create(text, &self.settings.user_home, &self.home, &held)
                .into_iter()
                .filter(|f| !had.contains(f))
                .partition(|f| {
                    f.ancestors()
                        .find(|a| a.is_dir())
                        .is_none_or(|at| folder_grant::kept(&grants, at))
                });
        if !made.is_empty() {
            if let Ok(entry) = self.entry(id) {
                entry.meta.folders.extend(made.iter().cloned());
            }
            if let Err(e) = self.save_folders(id).and_then(|()| self.save()) {
                eprintln!("session {id}: folder access: {e}");
            }
        }
        let at = Instant::now();
        let g = self.folder_grants.entry(id.to_string()).or_default();
        let mut coming = back.clone();
        for folder in named
            .into_iter()
            .filter(|f| !had.contains(f) && !back.contains(f))
        {
            g.offer(folder.clone(), at);
            coming.push(folder);
        }
        coming.extend(made);
        // After the named folders: Claude does not add a folder inside one it holds.
        for path in carried {
            let Some(folder) = path.ancestors().find(|a| a.is_dir()).map(Path::to_path_buf) else {
                continue;
            };
            g.offer(folder.clone(), at);
            if !g.carried.iter().any(|(_, p)| *p == path) {
                g.carried.push((folder, path.clone()));
            }
            coming.push(path);
        }
        coming
    }
    /// A folder is on its way in: the seat takes no other input until it is added or given up.
    pub(crate) fn granting(&self, id: &str) -> bool {
        self.folder_grants
            .get(id)
            .is_some_and(|g| g.now.is_some() || !g.pending.is_empty())
    }
    /// Each tick: types `/add-dir <folder>` into an idle seat, answers its two questions for exactly that folder, and
    /// records the folder once Claude says it was added.
    pub(super) fn advance_grants(&mut self) {
        let ids: Vec<String> = self.folder_grants.keys().cloned().collect();
        for id in ids {
            if let Err(e) = self.advance_grant(&id) {
                eprintln!("session {id}: folder access: {e}");
                self.folder_grants.remove(&id);
            }
        }
    }
    fn advance_grant(&mut self, id: &str) -> Result<(), String> {
        let at = Instant::now();
        let live = self.entries.get(id).is_some_and(|e| e.agent_live());
        if !live {
            self.folder_grants.remove(id);
            return Ok(());
        }
        let working = self.queue.attention(id).working;
        let entry = self.entry(id)?;
        let idle = !working && entry.delivery.pending_enter.is_none();
        let text = entry.observer.screen.text();
        // An empty box, or one that shows only Claude's faint suggested prompt (typing replaces it).
        let at_box = composer(&text, entry.meta.kind)
            .is_some_and(|b| b.trim().is_empty() || entry.observer.screen.composer_faint());
        let (user_home, home) = (self.settings.user_home.clone(), self.home.clone());
        let g = self.folder_grants.entry(id.to_string()).or_default();
        for folder in g.expire(at) {
            // Never typed, so never marked (`carry`): the paths it would have carried are dropped with it.
            g.carried_by(&folder);
            eprintln!(
                "session {id}: {} was never added (no input box in time)",
                folder.display()
            );
        }
        let mut keys: Vec<u8> = vec![];
        let mut done: Option<(PathBuf, bool)> = None;
        // Claude answered that it did not add the folder (not: no answer in time).
        let mut said_no = false;
        match &mut g.now {
            None if g.pending.is_empty() => {
                self.folder_grants.remove(id);
                return Ok(());
            }
            None if idle && at_box => {
                let (folder, offered) = g.pending.remove(0);
                // Checked again now: the path may lead elsewhere since it was named (a folder swapped for a link).
                if !folder_grant::still(&folder, &user_home, &home) {
                    eprintln!(
                        "session {id}: {} changed since it was named",
                        folder.display()
                    );
                    g.carried_by(&folder);
                    return Ok(());
                }
                if folder_grant::kept(&folder_grant::load(&home, id), &folder) {
                    // Claude holds a folder above it by now (one added to carry a path): nothing to type.
                    done = Some((folder, true));
                } else {
                    if g.carried.iter().any(|(a, _)| *a == folder) {
                        // The mark first: once Claude has the folder, the hook already refuses it but for the grants.
                        // An `Err` leaves nothing typed and nothing open; this run's queue is dropped (logged), and
                        // the owner's next message that names the path offers it again.
                        folder_grant::carry(&home, id, &folder)?;
                    }
                    keys.extend(format!("/add-dir {}", folder.display()).bytes());
                    g.now = Some(Adding {
                        folder,
                        offered,
                        entered: false,
                        downed: false,
                        key: at,
                    });
                }
            }
            None => {}
            Some(a) if at.duration_since(a.offered) > GIVE_UP => {
                keys.push(0x1b); // a question still open is left with Esc
                done = Some((a.folder.clone(), false));
            }
            Some(a) if !a.entered => {
                if at.duration_since(a.key) >= ENTER_AFTER {
                    keys.push(b'\r');
                    a.entered = true;
                    a.key = at;
                }
            }
            Some(a) => match folder_grant::step(&text, &a.folder, a.downed) {
                Step::Added => done = Some((a.folder.clone(), true)),
                Step::Failed => {
                    said_no = true;
                    done = Some((a.folder.clone(), false));
                }
                Step::Keys(k) if at.duration_since(a.key) >= KEY_GAP => {
                    a.downed |= k == b"\x1b[B";
                    a.key = at;
                    keys.extend_from_slice(k);
                }
                Step::Keys(_) | Step::Wait => {}
            },
        }
        // The paths this folder was added for; with any, the folder itself is no grant.
        let paths = match &done {
            Some((folder, _)) => {
                g.now = None;
                g.carried_by(folder)
            }
            None => vec![],
        };
        if !keys.is_empty() {
            // An `Err` after `carry`'s mark: the mark stays, so the folder is refused whether or not Claude got the
            // line; the queue is dropped (logged) and the owner's next message offers the path again.
            let entry = self.entry(id)?;
            entry.observer.recheck = true;
            let pty = entry.pty.as_mut().ok_or("the seat has no terminal")?;
            crate::pty::write_seat_text(pty, id, &keys)?;
        }
        match done {
            Some((folder, added)) => self.grant_ended(id, folder, added, said_no, paths),
            None => Ok(()),
        }
    }
    /// An add ended: Claude holds `folder` (`added`), said that it did not add it (`said_no`), or gave no answer in
    /// time. `paths`: the named paths it was added for; with any, they are the grant and the folder is none.
    fn grant_ended(
        &mut self,
        id: &str,
        folder: PathBuf,
        added: bool,
        said_no: bool,
        paths: Vec<PathBuf>,
    ) -> Result<(), String> {
        let (user_home, home) = (self.settings.user_home.clone(), self.home.clone());
        if !added {
            eprintln!(
                "session {id}: {} was not added as a working folder",
                folder.display()
            );
            if said_no && !paths.is_empty() {
                // Claude does not hold it: the mark goes, so a later grant of it is added the usual way. An `Err`
                // leaves the mark: the folder stays refused, and naming it later shows a line Claude cannot reach
                // until the owner names it in a new conversation.
                folder_grant::uncarry(&home, id, &folder)?;
            }
            return Ok(());
        }
        if !folder_grant::still(&folder, &user_home, &home) {
            eprintln!(
                "session {id}: {} changed while it was added",
                folder.display()
            );
            // Claude has it now: it, and where it leads, are refused for the run.
            let mut grants = folder_grant::load(&home, id);
            folder_grant::changed(&mut grants, &folder);
            return folder_grant::save(&home, id, &grants);
        }
        let carried = !paths.is_empty();
        let entry = self.entry(id)?;
        let before = entry.meta.folders.clone();
        for f in if carried { paths } else { vec![folder] } {
            if !entry.meta.folders.contains(&f) {
                entry.meta.folders.push(f);
            }
        }
        if let Err(e) = self.save_folders(id) {
            // The hook's file was not written. For carried paths it still refuses their whole folder (`carry`'s
            // mark), so their lines must not show: they are taken back, and the owner's next message that names
            // them grants them at once (Claude holds the folder now). A folder added as a grant keeps its line:
            // Claude has it, and its own mode decides there until a save succeeds.
            if carried {
                self.entry(id)?.meta.folders = before;
            }
            return Err(e);
        }
        // An `Err` here: the grant is in force and shown (the hook's file has it); only the registry's own file is
        // behind, and its next save writes it.
        self.save()
    }
    /// The window's Remove on a folder's line: the grant ends. Claude keeps the folder among its working folders for
    /// this run, so the lock hook refuses its file tools there from now on.
    pub(crate) fn remove_folder(&mut self, id: &str, folder: &Path) -> Response {
        let entry = self.entry(id)?;
        let before = entry.meta.folders.len();
        entry.meta.folders.retain(|f| f != folder);
        if entry.meta.folders.len() == before {
            return Err("this conversation has no access to that folder".into());
        }
        let mut grants = folder_grant::load(&self.home, id);
        if !grants.removed.iter().any(|f| f == folder) {
            grants.removed.push(folder.to_path_buf());
        }
        grants.granted = self.entry(id)?.meta.folders.clone();
        folder_grant::save(&self.home, id, &grants)?;
        self.save()?;
        Ok(Reply::Ack)
    }
    /// The hook's file for run `id`: its granted folders now, and the removed ones it keeps refusing.
    fn save_folders(&mut self, id: &str) -> Result<(), String> {
        let mut grants = folder_grant::load(&self.home, id);
        grants.granted = self.entry(id)?.meta.folders.clone();
        grants.removed.retain(|r| !grants.granted.contains(r));
        folder_grant::save(&self.home, id, &grants)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A folder offered but never typed (no box ever showed) is dropped at the same deadline as one typed, so it cannot
    // hold the seat's sends for ever.
    #[test]
    fn an_offer_never_typed_is_dropped_at_the_deadline() {
        let at = Instant::now();
        let mut g = Granting::default();
        g.offer(
            PathBuf::from("/x/old"),
            at - GIVE_UP - Duration::from_secs(1),
        );
        g.offer(PathBuf::from("/x/new"), at);
        assert_eq!(g.expire(at), vec![PathBuf::from("/x/old")]);
        assert_eq!(
            g.expire(at + GIVE_UP + Duration::from_secs(1)),
            vec![PathBuf::from("/x/new")]
        );
        assert!(g.pending.is_empty());
    }
}
