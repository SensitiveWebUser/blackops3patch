// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fs::File;

use contracts::conf::{ChangeDetector, Stat};
use contracts::mods_answers::{Answer, Answers, Entry, HASH_CAP, hash_capped};

use crate::lua::origin::file_name;
use crate::protections::steam::native_load::{Action, decide};
use crate::protections::{Decision, Mode};

mod candidates;
mod prompt;
mod session;

pub use candidates::{
    REQUIRE_NAME_BUF, RequireCandidates, require_candidates, require_candidates_at, rewrite_cpath,
};
pub use prompt::{OnePrompt, PROMPT_TIMEOUT_MS, prompt_text};
pub use session::{SESSION_CAP, SessionAnswers};

const DEFAULT_EXT: &str = ".dll";

pub fn is_rooted(p: &str) -> bool {
    let b = p.as_bytes();
    matches!(b.first(), Some(b'\\' | b'/'))
        || (b.first().is_some_and(u8::is_ascii_alphabetic) && b.get(1) == Some(&b':'))
}

fn join(dir: &str, p: &str) -> String {
    let mut s = dir.to_owned();
    if !s.ends_with(['\\', '/']) {
        s.push('\\');
    }
    s.push_str(p);
    s
}

/// The files `LoadLibraryA(path)` would load from Workshop content, in search order. System dirs
/// and `PATH` are skipped: an allowed load is rewritten to the file found.
pub fn library_paths(path: &str, exe_dir: Option<&str>, cwd: Option<&str>) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    let mut p = path.to_owned();
    if !file_name(path.as_bytes()).contains(&b'.') {
        p.push_str(DEFAULT_EXT);
    }
    if is_rooted(&p) {
        return vec![p];
    }
    let dotted = ["./", ".\\", "../", "..\\"]
        .iter()
        .any(|d| p.starts_with(d));
    let exe = exe_dir.filter(|d| !d.is_empty() && !dotted);
    let cwd = cwd.filter(|d| !d.is_empty());
    let mut out: Vec<String> = exe.into_iter().map(|d| join(d, &p)).collect();
    out.push(cwd.map_or_else(|| p.clone(), |d| join(d, &p)));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompted {
    Answered(Answer),
    NoAnswer,
    NotAsked,
}

#[derive(Debug)]
pub enum Located {
    Found { file: File, at: Option<Vec<u8>> },
    NotFound,
    Unreadable,
}

pub fn locate_in(
    paths: impl IntoIterator<Item = String>,
    open: impl Fn(&str) -> std::io::Result<File>,
    name: impl Fn(&str) -> Option<Vec<u8>>,
) -> Located {
    let mut failed = false;
    for p in paths {
        match open(&p) {
            Ok(file) if file.metadata().is_ok_and(|m| m.is_file()) => {
                let at = name(&p);
                return Located::Found { file, at };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) | Err(_) => failed = true,
        }
    }
    if failed {
        Located::Unreadable
    } else {
        Located::NotFound
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Refuse,
    Load { at: Option<Vec<u8>> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Missing {
    Unanswered,
    Skip,
}

pub trait ConsentEnv {
    fn mode(&self) -> Mode;
    fn locate(&self, path: &[u8]) -> Located;
    fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer>;
    fn session_get(&self, key: &[u8]) -> Option<Answer>;
    fn session_set(&self, key: &[u8], answer: Answer, only_if_absent: bool);
    fn ask(&self, file: &[u8], sha256: Option<[u8; 32]>, key: &[u8]) -> Prompted;
    fn gate(&self, answer: Option<Answer>) -> Decision;
    fn unidentified(&self) -> Decision;
    fn unnameable(&self);
}

pub fn screen(
    path: &[u8],
    missing: Missing,
    env: &impl ConsentEnv,
    held: &mut Vec<File>,
) -> Verdict {
    match env.mode() {
        Mode::Off => return Verdict::Pass,
        Mode::Observe => {
            let _ = env.gate(None);
            return Verdict::Pass;
        }
        Mode::Enforce => {}
    }
    let (sha256, at) = match env.locate(path) {
        Located::NotFound if missing == Missing::Skip => return Verdict::Pass,
        Located::Unreadable if missing == Missing::Skip => {
            let _ = env.unidentified();
            return Verdict::Pass;
        }
        Located::Found { at: None, .. } if missing == Missing::Skip => {
            return match env.unidentified() {
                Decision::Block => Verdict::Refuse,
                Decision::Continue => Verdict::Pass,
            };
        }
        Located::Found { mut file, at } => {
            let sha256 = hash_capped(&mut file, HASH_CAP);
            held.push(file);
            (sha256, Some(at))
        }
        Located::NotFound | Located::Unreadable => (None, None),
    };
    let mut answer = match sha256 {
        Some(h) => env
            .lookup(&h)
            .or_else(|| env.session_get(path).filter(|&a| a == Answer::Deny)),
        None => env.session_get(path),
    };
    if decide(answer, Mode::Enforce) == Action::Ask {
        answer = match env.ask(file_name(path), sha256, path) {
            Prompted::Answered(a) => Some(a),
            Prompted::NoAnswer => {
                env.session_set(path, Answer::Deny, true);
                None
            }
            Prompted::NotAsked => None,
        };
    }
    if env.gate(answer) == Decision::Block {
        return Verdict::Refuse;
    }
    match at {
        Some(None) => {
            env.unnameable();
            Verdict::Refuse
        }
        Some(Some(at)) => Verdict::Load { at: Some(at) },
        None => Verdict::Load { at: None },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequirePlan {
    Original,
    Refuse,
    Rewrite(Vec<u8>),
}

/// Screens every `require` candidate; one refusal refuses the call. In enforce the loader is
/// pointed at exactly the files hashed, held and allowed.
pub fn screen_require(
    cpath: &[u8],
    root: &[u8],
    env: &impl ConsentEnv,
    held: &mut Vec<File>,
) -> RequirePlan {
    match env.mode() {
        Mode::Off => return RequirePlan::Original,
        Mode::Observe => {
            let _ = env.gate(None);
            return RequirePlan::Original;
        }
        Mode::Enforce => {}
    }
    let mut files = Vec::new();
    for candidate in require_candidates(cpath, root) {
        match screen(&candidate, Missing::Skip, env, held) {
            Verdict::Refuse => return RequirePlan::Refuse,
            Verdict::Pass | Verdict::Load { at: None } => {}
            Verdict::Load { at: Some(at) } => files.push(at),
        }
    }
    rewrite_cpath(&files).map_or(RequirePlan::Refuse, RequirePlan::Rewrite)
}

pub fn narrow_flags(acp: u32) -> NarrowFlags {
    if acp == CP_UTF8 {
        NarrowFlags {
            flags: WC_ERR_INVALID_CHARS,
            check_default: false,
        }
    } else {
        NarrowFlags {
            flags: WC_NO_BEST_FIT_CHARS,
            check_default: true,
        }
    }
}

pub const CP_UTF8: u32 = 65001;
pub const WC_ERR_INVALID_CHARS: u32 = 0x80;
pub const WC_NO_BEST_FIT_CHARS: u32 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NarrowFlags {
    pub flags: u32,
    pub check_default: bool,
}

/// Keeps narrowed bytes only if they read back as the same text, so the hashed file is loaded.
pub fn round_trips(original: &str, back: Option<&str>) -> bool {
    back == Some(original)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAnswers {
    Read(Answers),
    TooLarge,
}

pub fn reload_tick(
    det: &mut ChangeDetector,
    stat: Stat,
    read: impl FnOnce() -> std::io::Result<Answers>,
) -> Option<FileAnswers> {
    if !det.observe(stat) {
        return None;
    }
    match read() {
        Ok(answers) => Some(FileAnswers::Read(answers)),
        Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => Some(FileAnswers::TooLarge),
        Err(_) => {
            det.forget();
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldAnswers {
    file: Answers,
    unsaved: Answers,
    too_large: bool,
}

impl HeldAnswers {
    pub const fn new() -> Self {
        Self {
            file: Answers::new(),
            unsaved: Answers::new(),
            too_large: false,
        }
    }

    pub fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer> {
        self.unsaved
            .lookup(sha256)
            .or_else(|| self.file.lookup(sha256))
    }

    pub fn file_too_large(&mut self) {
        self.file = Answers::new();
        self.too_large = true;
    }

    /// An answer gone from the file means the player cleared answers, so the unsaved go too: the
    /// installer cannot list them, and a Yes that outlived the clearing could not be taken back.
    /// A deny new in the file replaces an unsaved Yes. An allow may be the older answer: a No stays.
    /// After a file too large to read, what is gone cannot be told, so it counts as cleared.
    pub fn reloaded(&mut self, file: Answers) {
        let gone = |e: &Entry| file.lookup(&e.sha256).is_none();
        let cleared = self.too_large
            || (!self.unsaved.entries().is_empty() && self.file.entries().iter().any(gone));
        for e in self.unsaved.clone().entries() {
            let drop = match file.lookup(&e.sha256) {
                None => cleared,
                Some(Answer::Allow) => false,
                now => cleared || now != self.file.lookup(&e.sha256),
            };
            if drop {
                self.unsaved.remove(&e.sha256);
            }
        }
        self.file = file;
        self.too_large = false;
    }
}

/// The answers to hold after `add`, and whether they were saved, with any left unsaved before. A
/// file that cannot be read is not written: that would erase the answers in it.
pub fn save_answer(
    mut held: HeldAnswers,
    read: impl FnOnce() -> std::io::Result<Answers>,
    add: impl FnOnce(&mut Answers),
    write: impl FnOnce(&Answers) -> std::io::Result<()>,
) -> (HeldAnswers, std::io::Result<()>) {
    let read = read().map(|file| held.reloaded(file));
    add(&mut held.unsaved);
    let saved = read.and_then(|()| {
        let mut next = held.file.clone();
        for e in held.unsaved.entries() {
            next.set(e.sha256, e.answer, &e.name);
        }
        write(&next)?;
        held = HeldAnswers {
            file: next,
            unsaved: Answers::new(),
            too_large: false,
        };
        Ok(())
    });
    (held, saved)
}

#[cfg(windows)]
pub mod live;

#[cfg(test)]
mod tests;
