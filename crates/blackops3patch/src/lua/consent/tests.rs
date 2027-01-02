// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::session::SESSION_CAP;
use super::*;
use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::lua::loadlib::FILE_NAME_CAP;
use crate::lua::origin::ModOrigin;
use crate::protections::recording::switch;
use crate::protections::steam::require_path::REQUIRE_PATH_BUF;
use crate::protections::{CountOnly, check};
use crate::test_dir::TempDir;
use contracts::conf::FileStamp;

fn all(template: &[u8], name: &[u8]) -> Vec<Vec<u8>> {
    require_candidates(template, name).collect()
}

fn strs(v: &[&str]) -> Vec<Vec<u8>> {
    v.iter().map(|s| s.as_bytes().to_vec()).collect()
}

#[test]
fn require_candidates_follow_the_game_s_expansion() {
    let table: &[(&str, &[&str])] = &[
        ("a\\?.dll;b\\?.dll", &["a\\x.dll", "b\\x.dll"]),
        ("?.dll", &["x.dll"]),
        ("", &[]),
        ("noq;?.dll", &["noq", "x.dll"]),
        ("noq", &["noqx"]),
        ("a?;", &["ax", "x"]),
        (";;", &["x"]),
        ("a?b?c", &["axb?c"]),
        (" \t\r\n a?.dll ;  b?", &["ax.dll ", "bx"]),
        ("?", &["x"]),
        (";?;", &["x", "x"]),
    ];
    for (template, want) in table {
        assert_eq!(all(template.as_bytes(), b"x"), strs(want), "{template:?}");
    }
}

#[test]
fn require_candidates_never_panic_and_always_end() {
    let bytes: Vec<u8> = b"?;; \t\r\nab\\."
        .iter()
        .copied()
        .cycle()
        .take(600)
        .collect();
    for n in 0..bytes.len() {
        let t = &bytes[..n];
        let c: Vec<_> = require_candidates(t, b"mod").collect();
        assert!(c.len() <= n + 1);
    }
}

#[test]
fn library_paths_table() {
    let exe = Some("C:\\Games\\BO3");
    let cwd = Some("D:\\Work");
    type Row = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        &'static [&'static str],
    );
    let table: &[Row] = &[
        ("C:\\w\\x.dll", exe, cwd, &["C:\\w\\x.dll"]),
        ("c:/w/x.dll", exe, cwd, &["c:/w/x.dll"]),
        (
            "\\\\host\\share\\x.dll",
            exe,
            cwd,
            &["\\\\host\\share\\x.dll"],
        ),
        ("/abs/x.dll", exe, cwd, &["/abs/x.dll"]),
        (
            "mods\\x.dll",
            exe,
            cwd,
            &["C:\\Games\\BO3\\mods\\x.dll", "D:\\Work\\mods\\x.dll"],
        ),
        ("x", exe, cwd, &["C:\\Games\\BO3\\x.dll", "D:\\Work\\x.dll"]),
        ("x.", exe, cwd, &["C:\\Games\\BO3\\x.", "D:\\Work\\x."]),
        (".\\x.dll", exe, cwd, &["D:\\Work\\.\\x.dll"]),
        ("../m/x.dll", exe, cwd, &["D:\\Work\\../m/x.dll"]),
        ("dir.d\\x", None, None, &["dir.d\\x.dll"]),
        ("x.dll", Some("C:\\G\\"), None, &["C:\\G\\x.dll", "x.dll"]),
        ("x.dll", Some(""), Some(""), &["x.dll"]),
        ("", exe, cwd, &[]),
        (
            "\u{e9}.dll",
            exe,
            cwd,
            &["C:\\Games\\BO3\\\u{e9}.dll", "D:\\Work\\\u{e9}.dll"],
        ),
    ];
    for (path, exe, cwd, want) in table {
        let want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(library_paths(path, *exe, *cwd), want, "{path:?}");
    }
}

#[test]
fn rewrite_cpath_makes_the_loader_try_exactly_the_given_files() {
    let files = strs(&["C:\\G\\a.dll", "D:\\w\\b c.dll", "\\\\h\\s\\x.dll"]);
    let cpath = rewrite_cpath(&files).unwrap();
    assert_eq!(all(&cpath, b""), files);
    let one = strs(&["C:\\G\\a.dll"]);
    assert_eq!(all(&rewrite_cpath(&one).unwrap(), b""), one);
}

#[test]
fn rewrite_cpath_refuses_what_it_cannot_express() {
    let long = vec![b'a'; REQUIRE_PATH_BUF];
    let fits = vec![b'a'; REQUIRE_PATH_BUF - 1];
    assert!(rewrite_cpath(&[]).is_none());
    assert!(rewrite_cpath(&[long]).is_none());
    assert!(rewrite_cpath(&[fits]).is_some());
    for bad in ["C:\\a;b.dll", "C:\\a?.dll", " C:\\a.dll", "", "C:\\a\0.dll"] {
        assert!(rewrite_cpath(&strs(&[bad])).is_none(), "{bad:?}");
    }
}

#[test]
fn session_answers_keep_set_replace_and_bound() {
    let mut s = SessionAnswers::new();
    assert_eq!(s.get(b"a"), None);
    s.set(b"a", Answer::Deny, true);
    s.set(b"a", Answer::Allow, true);
    assert_eq!(s.get(b"a"), Some(Answer::Deny), "only_if_absent keeps it");
    s.set(b"a", Answer::Allow, false);
    assert_eq!(s.get(b"a"), Some(Answer::Allow));
    s.remove(b"a");
    assert_eq!(s.get(b"a"), None);
    for i in 0..SESSION_CAP + 5 {
        s.set(i.to_string().as_bytes(), Answer::Deny, false);
    }
    for i in 0..SESSION_CAP + 5 {
        let kept = s.get(i.to_string().as_bytes()).is_some();
        assert_eq!(
            kept,
            i >= 5,
            "exactly the newest {SESSION_CAP} are kept: {i}"
        );
    }
}

#[test]
fn loads_that_were_not_asked_about_never_push_out_an_answer() {
    let mut s = SessionAnswers::new();
    s.set(b"no", Answer::Deny, false);
    for i in 0..SESSION_CAP + 5 {
        s.set_not_asked(i.to_string().as_bytes());
    }
    for i in 0..SESSION_CAP - 1 {
        s.set(format!("answer {i}").as_bytes(), Answer::Deny, false);
    }
    s.set_not_asked(b"one more");
    assert_eq!(s.get(b"one more"), None, "no room among the answers");
    s.clear_not_asked();
    assert_eq!(s.get(b"no"), Some(Answer::Deny));
    assert_eq!(s.get(b"answer 0"), Some(Answer::Deny));
}

#[test]
fn prompt_text_names_the_file_and_content_but_no_path_or_hash() {
    let t = prompt_text(
        b"T7Overcharged.dll",
        ModOrigin::Usermap(b"1128166280"),
        true,
    );
    assert!(t.contains("File: T7Overcharged.dll"), "{t}");
    assert!(t.contains("Loaded content: custom map 1128166280"), "{t}");
    assert!(t.contains("remembered"), "{t}");
    assert!(t.contains("60 seconds"), "{t}");
    assert!(!t.contains('\\'), "{t}");
    let t = prompt_text(b"x.dll", ModOrigin::Mod(b"zm_x"), false);
    assert!(t.contains("Loaded content: mod zm_x"), "{t}");
    assert!(t.contains("until the game is closed"), "{t}");
    let t = prompt_text(b"", ModOrigin::Unknown, true);
    assert!(t.contains("File: -\nLoaded content: unknown"), "{t}");
}

#[test]
fn confirm_text_names_the_same_file_and_says_what_each_button_does() {
    let t = confirm_text(b"a\r\nb.dll", ModOrigin::Mod(b"zm_x"));
    assert!(
        t.contains("File: a\\x0D\\x0Ab.dll\nLoaded content: mod zm_x"),
        "{t}"
    );
    assert!(t.contains("OK: allow it."), "{t}");
    assert!(t.contains("until the game is closed"), "{t}");
    let t = confirm_text(&[b'n'; 300], ModOrigin::Unknown);
    let line = t.lines().find(|l| l.starts_with("File: ")).unwrap();
    assert_eq!(line, format!("File: {}...", "n".repeat(FILE_NAME_CAP)));
}

#[test]
fn prompt_text_escapes_and_bounds_what_a_script_chose() {
    let mut long = vec![b'n'; 300];
    long.extend_from_slice(b"\r\n.dll");
    let t = prompt_text(&long, ModOrigin::Unknown, true);
    let line = t.lines().find(|l| l.starts_with("File: ")).unwrap();
    assert_eq!(line, format!("File: {}...", "n".repeat(FILE_NAME_CAP)));
    let t = prompt_text(b"a\r\nb\xff.dll", ModOrigin::Unknown, true);
    assert!(t.contains("File: a\\x0D\\x0Ab\\xFF.dll"), "{t}");
}

type Asked = (Vec<u8>, Option<[u8; 32]>, Vec<u8>);

struct Fake {
    mode: Mode,
    answers: RefCell<Answers>,
    session: RefCell<SessionAnswers>,
    asked: RefCell<Vec<Asked>>,
    reply: Option<Answer>,
    gated: RefCell<Vec<Option<Answer>>>,
    located: Cell<u32>,
    nameless: bool,
    unhashable: bool,
    behind_another_box: bool,
    unnameable: Cell<u32>,
    unidentified: Cell<u32>,
}

impl Fake {
    fn new(mode: Mode, reply: Option<Answer>) -> Self {
        Fake {
            mode,
            answers: RefCell::new(Answers::default()),
            session: RefCell::new(SessionAnswers::new()),
            asked: RefCell::new(Vec::new()),
            reply,
            gated: RefCell::new(Vec::new()),
            located: Cell::new(0),
            nameless: false,
            unhashable: false,
            behind_another_box: false,
            unnameable: Cell::new(0),
            unidentified: Cell::new(0),
        }
    }
}

impl ConsentEnv for Fake {
    fn mode(&self) -> Mode {
        self.mode
    }
    fn locate(&self, path: &[u8]) -> Located {
        self.located.set(self.located.get() + 1);
        let Ok(path) = core::str::from_utf8(path) else {
            return Located::Unreadable;
        };
        locate_in(
            library_paths(path, None, None),
            |p| {
                File::options()
                    .read(!self.unhashable)
                    .write(self.unhashable)
                    .open(p)
            },
            |p| (!self.nameless).then(|| p.as_bytes().to_vec()),
        )
    }
    fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer> {
        self.answers.borrow().lookup(sha256)
    }
    fn session_get(&self, key: &[u8]) -> Option<Answer> {
        self.session.borrow().get(key)
    }
    fn session_set(&self, key: &[u8], answer: Answer, only_if_absent: bool) {
        self.session.borrow_mut().set(key, answer, only_if_absent);
    }
    fn ask(&self, file: &[u8], sha256: Option<[u8; 32]>, key: &[u8]) -> Prompted {
        if self.behind_another_box {
            self.session.borrow_mut().set_not_asked(key);
            return Prompted::NotAsked;
        }
        self.asked
            .borrow_mut()
            .push((file.to_vec(), sha256, key.to_vec()));
        match (self.reply, sha256) {
            (Some(a), Some(h)) => self.answers.borrow_mut().set(h, a, file),
            (Some(a), None) => self.session.borrow_mut().set(key, a, false),
            (None, _) => {}
        }
        self.reply.map_or(Prompted::NoAnswer, Prompted::Answered)
    }
    fn unnameable(&self) {
        self.unnameable.set(self.unnameable.get() + 1);
    }
    fn unidentified(&self) -> Decision {
        self.unidentified.set(self.unidentified.get() + 1);
        let sw = switch("STEAM-027", self.mode);
        crate::protections::steam::native_load::unidentified(&sw, &CountOnly)
    }
    fn gate(&self, answer: Option<Answer>) -> Decision {
        use crate::protections::sites::NativeLoadInput;
        use crate::protections::steam::native_load::NativeLoad;
        self.gated.borrow_mut().push(answer);
        let sw = switch("STEAM-027", self.mode);
        check::<NativeLoad>(&sw, &NativeLoadInput { answer }, &CountOnly)
    }
}

fn lib_dir(tag: &str) -> TempDir {
    TempDir::new(&format!("consent-{tag}"))
}

fn screen_once(path: &[u8], env: &Fake) -> Verdict {
    screen(path, Missing::Unanswered, env, &mut Vec::new())
}

fn lib(tag: &str, content: &[u8]) -> (TempDir, Vec<u8>) {
    let dir = lib_dir(tag);
    let p = dir.join("lib.dll");
    std::fs::write(&p, content).unwrap();
    let bytes = p.to_str().unwrap().as_bytes().to_vec();
    (dir, bytes)
}

#[test]
fn off_locates_nothing_and_asks_nothing() {
    let (_d, path) = lib("off", b"MZ");
    let env = Fake::new(Mode::Off, Some(Answer::Deny));
    let mut held = Vec::new();
    assert_eq!(
        screen(&path, Missing::Unanswered, &env, &mut held),
        Verdict::Pass
    );
    assert_eq!(env.located.get(), 0);
    assert!(env.asked.borrow().is_empty());
    assert!(env.gated.borrow().is_empty());
    assert!(held.is_empty());
}

#[test]
fn observe_only_reports_and_touches_no_file() {
    let (_d, path) = lib("observe", b"MZ observe");
    let env = Fake::new(Mode::Observe, Some(Answer::Allow));
    env.answers.borrow_mut().set(
        contracts::sha256::sha256(b"MZ observe"),
        Answer::Allow,
        b"lib.dll",
    );
    let mut held = Vec::new();
    assert_eq!(
        screen(&path, Missing::Unanswered, &env, &mut held),
        Verdict::Pass
    );
    assert_eq!(env.located.get(), 0);
    assert!(held.is_empty());
    assert!(env.asked.borrow().is_empty());
    assert_eq!(env.gated.borrow().as_slice(), [None]);
}

#[test]
fn enforce_asks_once_then_loads_the_hashed_file_by_its_own_path() {
    let (_d, path) = lib("yes", b"MZ yes");
    let h = contracts::sha256::sha256(b"MZ yes");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    let mut held = Vec::new();
    assert_eq!(
        screen(&path, Missing::Unanswered, &env, &mut held),
        Verdict::Load {
            at: Some(path.clone())
        }
    );
    assert_eq!(held.len(), 1, "held until the original returns");
    assert_eq!(
        env.asked.borrow().as_slice(),
        [(b"lib.dll".to_vec(), Some(h), h.to_vec())]
    );
    assert_eq!(
        screen(&path, Missing::Unanswered, &env, &mut held),
        Verdict::Load {
            at: Some(path.clone())
        }
    );
    assert_eq!(env.asked.borrow().len(), 1, "remembered: not asked again");
}

#[test]
fn an_allowed_file_that_cannot_be_named_is_refused() {
    let (_d, path) = lib("nameless", b"MZ nameless");
    let mut env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.nameless = true;
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(env.unnameable.get(), 1, "the refusal is logged");
    assert_eq!(env.unidentified.get(), 1, "counted as blocked");
    assert!(env.gated.borrow().is_empty(), "never as passed");

    env.reply = Some(Answer::Deny);
    env.answers.take();
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(env.gated.borrow().as_slice(), [Some(Answer::Deny)]);
    assert_eq!((env.unnameable.get(), env.unidentified.get()), (1, 1));
}

#[test]
fn enforce_no_refuses_and_a_remembered_no_refuses_without_asking() {
    let (_d, path) = lib("no", b"MZ no");
    let env = Fake::new(Mode::Enforce, Some(Answer::Deny));
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(env.asked.borrow().len(), 1);
}

#[test]
fn a_timeout_refuses_and_repeats_are_refused_without_asking() {
    let (_d, path) = lib("timeout", b"MZ timeout");
    let h = contracts::sha256::sha256(b"MZ timeout");
    let env = Fake::new(Mode::Enforce, None);
    for _ in 0..3 {
        assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    }
    assert_eq!(env.asked.borrow().len(), 1);
    assert_eq!(env.session.borrow().get(&h), Some(Answer::Deny));
}

#[test]
fn a_file_refused_without_an_answer_stays_refused_under_another_path() {
    let (dir, path) = lib("other-path", b"MZ other path");
    let env = Fake::new(Mode::Enforce, None);
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    let copy = dir.join("copy.dll");
    std::fs::copy(dir.join("lib.dll"), &copy).unwrap();
    let respelled = dir.join(".").join(".").join("lib.dll");
    for other in [&copy, &respelled] {
        let other = other.to_str().unwrap().as_bytes();
        assert_ne!(other, path);
        assert_eq!(screen_once(other, &env), Verdict::Refuse);
    }
    assert_eq!(env.asked.borrow().len(), 1);
    std::fs::write(&copy, b"MZ new content").unwrap();
    let copy = copy.to_str().unwrap().as_bytes();
    assert_eq!(screen_once(copy, &env), Verdict::Refuse);
    assert_eq!(env.asked.borrow().len(), 2, "other content is asked about");
}

#[test]
fn an_unidentified_loadlib_is_asked_once_per_session() {
    let dir = lib_dir("missing");
    let gone = dir.join("gone.dll");
    let gone = gone.to_str().unwrap().as_bytes().to_vec();
    for (reply, verdict) in [
        (Some(Answer::Allow), Verdict::Load { at: None }),
        (Some(Answer::Deny), Verdict::Refuse),
    ] {
        let env = Fake::new(Mode::Enforce, reply);
        for _ in 0..3 {
            assert_eq!(screen_once(&gone, &env), verdict);
        }
        assert_eq!(
            env.asked.borrow().as_slice(),
            [(b"gone.dll".to_vec(), None, gone.clone())]
        );
    }
}

#[test]
fn a_found_file_that_cannot_be_hashed_is_asked_about_once_per_session() {
    let (_d, path) = lib("unhashable", b"MZ unhashable");
    let load = Verdict::Load {
        at: Some(path.clone()),
    };
    for missing in [Missing::Unanswered, Missing::Skip] {
        for (reply, verdict) in [
            (Some(Answer::Allow), &load),
            (Some(Answer::Deny), &Verdict::Refuse),
            (None, &Verdict::Refuse),
        ] {
            let mut env = Fake::new(Mode::Enforce, reply);
            env.unhashable = true;
            for _ in 0..2 {
                let mut held = Vec::new();
                assert_eq!(&screen(&path, missing, &env, &mut held), verdict);
                assert_eq!(held.len(), 1, "held until the original returns");
            }
            assert_eq!(
                env.asked.borrow().as_slice(),
                [(b"lib.dll".to_vec(), None, path.clone())]
            );
            assert!(env.answers.borrow().entries().is_empty());
        }
    }
}

#[cfg(windows)]
#[test]
fn a_located_file_cannot_be_replaced_while_it_is_held() {
    let (dir, path) = lib("locked", b"MZ locked");
    let file = dir.join("lib.dll");
    let moved = dir.join("moved.dll");
    let held = live::Live.locate(&path);
    assert_eq!(located_at(&held).as_deref(), Some(&path[..]));
    assert!(File::options().write(true).open(&file).is_err());
    assert!(std::fs::rename(&file, &moved).is_err());
    assert!(std::fs::remove_file(&file).is_err());
    drop(held);
    drop(File::options().write(true).open(&file).unwrap());
    std::fs::rename(&file, &moved).unwrap();
    std::fs::remove_file(&moved).unwrap();
}

#[cfg(windows)]
#[test]
fn only_an_absolute_path_is_pinned() {
    let file = std::env::current_dir().unwrap().join("Cargo.toml");
    let file = file.to_str().unwrap();
    let at = |path: &str| match live::Live.locate(path.as_bytes()) {
        Located::Found { at, .. } => at,
        other => panic!("{path:?}: {other:?}"),
    };
    assert_eq!(at(file).as_deref(), Some(file.as_bytes()));
    let (drive, from_root) = file.split_at(2);
    assert_eq!(at(from_root), None, "relative to the current drive");
    assert_eq!(
        at(&format!("{drive}Cargo.toml")),
        None,
        "relative to the drive's directory"
    );
}

#[test]
fn require_skips_missing_and_unopenable_candidates_without_asking() {
    let dir = lib_dir("skip");
    let gone = dir.join("gone.dll");
    let env = Fake::new(Mode::Enforce, Some(Answer::Deny));
    let skip = |p: &[u8]| screen(p, Missing::Skip, &env, &mut Vec::new());
    assert_eq!(skip(gone.to_str().unwrap().as_bytes()), Verdict::Pass);
    let mut odd = dir.to_str().unwrap().as_bytes().to_vec();
    odd.extend_from_slice(b"/\xff.dll");
    assert_eq!(skip(&odd), Verdict::Pass);
    std::fs::create_dir_all(dir.join("d.dll")).unwrap();
    assert_eq!(
        skip(dir.join("d.dll").to_str().unwrap().as_bytes()),
        Verdict::Pass
    );
    assert!(env.asked.borrow().is_empty() && env.gated.borrow().is_empty());
    assert_eq!(
        env.unidentified.get(),
        2,
        "each unopenable one is logged, not the missing one"
    );
}

#[test]
fn require_refuses_an_unpinnable_candidate_unasked() {
    let (_d, path) = lib("req-nameless", b"MZ nameless");
    let mut env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.nameless = true;
    assert_eq!(
        screen(&path, Missing::Skip, &env, &mut Vec::new()),
        Verdict::Refuse
    );
    assert!(env.asked.borrow().is_empty(), "never asked");
    assert_eq!(env.unidentified.get(), 1, "the refusal is logged");
    assert_eq!(env.unnameable.get(), 0);
}

#[test]
fn require_still_asks_about_an_identified_candidate() {
    let (_d, path) = lib("req-identified", b"MZ identified");
    let h = contracts::sha256::sha256(b"MZ identified");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    assert_eq!(
        screen(&path, Missing::Skip, &env, &mut Vec::new()),
        Verdict::Load {
            at: Some(path.clone())
        }
    );
    assert_eq!(
        env.asked.borrow().as_slice(),
        [(b"lib.dll".to_vec(), Some(h), h.to_vec())]
    );
    assert_eq!(env.unidentified.get(), 0);
}

#[test]
fn an_unopenable_require_candidate_is_never_loaded_but_package_loadlib_still_asks() {
    let dir = lib_dir("req-unreadable");
    std::fs::create_dir_all(dir.join("d.dll")).unwrap();
    let d = dir.join("d.dll");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.session
        .borrow_mut()
        .set(d.to_str().unwrap().as_bytes(), Answer::Allow, false);
    assert_eq!(
        screen(
            d.to_str().unwrap().as_bytes(),
            Missing::Skip,
            &env,
            &mut Vec::new()
        ),
        Verdict::Pass,
        "skipped: not even a session Yes puts it on the rewritten path"
    );
    assert!(env.asked.borrow().is_empty());
    assert_eq!(
        screen(
            d.to_str().unwrap().as_bytes(),
            Missing::Unanswered,
            &env,
            &mut Vec::new()
        ),
        Verdict::Load { at: None },
        "package.loadlib still takes the session answer"
    );
}

#[test]
fn the_answer_follows_the_content_not_the_name() {
    let (dir, path) = lib("rename", b"MZ same");
    let env = Fake::new(Mode::Enforce, Some(Answer::Deny));
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    let other = dir.join("renamed.dll");
    std::fs::write(&other, b"MZ same").unwrap();
    assert_eq!(
        screen_once(other.to_str().unwrap().as_bytes(), &env),
        Verdict::Refuse
    );
    assert_eq!(env.asked.borrow().len(), 1);
}

fn template_in(dir: &std::path::Path) -> Vec<u8> {
    format!(
        "{0}/?.dll;{0}/sub/?.dll;{0}/none/?.dll",
        dir.to_str().unwrap()
    )
    .into_bytes()
}

fn require_dir(tag: &str) -> TempDir {
    let dir = lib_dir(tag);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("m.dll"), b"MZ one").unwrap();
    std::fs::write(dir.join("sub/m.dll"), b"MZ two").unwrap();
    dir
}

fn paths_in(dir: &std::path::Path, rels: &[&str]) -> Vec<Vec<u8>> {
    let d = dir.to_str().unwrap();
    rels.iter()
        .map(|r| format!("{d}/{r}").into_bytes())
        .collect()
}

#[test]
fn screen_require_off_and_observe_pass_through() {
    let dir = lib_dir("req-obs");
    std::fs::write(dir.join("m.dll"), b"MZ").unwrap();
    for (mode, gated) in [(Mode::Off, &[][..]), (Mode::Observe, &[None])] {
        let env = Fake::new(mode, Some(Answer::Deny));
        let mut held = Vec::new();
        assert_eq!(
            screen_require(&template_in(&dir), b"m", &env, &mut held),
            RequirePlan::Original
        );
        assert_eq!(env.located.get(), 0);
        assert!(held.is_empty());
        assert_eq!(env.gated.borrow().as_slice(), gated, "{mode:?}");
    }
}

#[test]
fn screen_require_rewrites_to_the_allowed_files() {
    let dir = require_dir("req-yes");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    let mut held = Vec::new();
    let plan = screen_require(&template_in(&dir), b"m", &env, &mut held);
    let want = paths_in(&dir, &["m.dll", "sub/m.dll"]);
    let RequirePlan::Rewrite(cpath) = plan else {
        panic!("{plan:?}");
    };
    assert_eq!(all(&cpath, b""), want);
    assert_eq!(held.len(), 2);
    assert_eq!(env.asked.borrow().len(), 2);
}

#[test]
fn screen_require_refuses_when_any_candidate_is_refused() {
    let dir = require_dir("req-no");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.answers
        .borrow_mut()
        .set(contracts::sha256::sha256(b"MZ two"), Answer::Deny, b"m.dll");
    assert_eq!(
        screen_require(&template_in(&dir), b"m", &env, &mut Vec::new()),
        RequirePlan::Refuse
    );
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    assert!(matches!(
        screen_require(&template_in(&dir), b"m", &env, &mut Vec::new()),
        RequirePlan::Rewrite(_)
    ));
}

#[test]
fn screen_require_with_nothing_found_returns_nothing_loaded() {
    let dir = lib_dir("req-none");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    assert_eq!(
        screen_require(&template_in(&dir), b"m", &env, &mut Vec::new()),
        RequirePlan::Refuse
    );
    assert!(env.asked.borrow().is_empty());
}

#[test]
fn screen_require_skips_an_unopenable_candidate_unasked() {
    let dir = lib_dir("req-unopenable");
    std::fs::create_dir_all(dir.join("m.dll")).unwrap();
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    assert_eq!(
        screen_require(&template_in(&dir), b"m", &env, &mut Vec::new()),
        RequirePlan::Refuse,
        "nothing loadable found"
    );
    assert!(
        env.asked.borrow().is_empty(),
        "no box for a file a Yes could not load"
    );
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/m.dll"), b"MZ pinned").unwrap();
    let RequirePlan::Rewrite(path) =
        screen_require(&template_in(&dir), b"m", &env, &mut Vec::new())
    else {
        panic!("the openable candidate still loads");
    };
    let path = String::from_utf8(path).unwrap();
    let unopenable = dir.join("m.dll");
    assert!(path.contains("sub") && !path.contains(unopenable.to_str().unwrap()));
    assert_eq!(
        env.asked.borrow().len(),
        1,
        "asked only about the openable one"
    );
}

#[test]
fn a_session_yes_never_approves_a_hashed_file() {
    let dir = lib_dir("session-yes");
    let path = dir.join("late.dll");
    let key = path.to_str().unwrap().as_bytes().to_vec();
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    assert_eq!(screen_once(&key, &env), Verdict::Load { at: None });
    assert_eq!(env.session.borrow().get(&key), Some(Answer::Allow));
    std::fs::write(&path, b"MZ late").unwrap();
    assert_eq!(
        screen_once(&key, &env),
        Verdict::Load {
            at: Some(key.clone())
        },
        "asked again, and loaded by the hashed file's path"
    );
    let asked = env.asked.borrow();
    assert_eq!(asked.len(), 2, "asked again");
    assert_eq!(asked[1].1, Some(contracts::sha256::sha256(b"MZ late")));
}

#[test]
fn a_session_no_still_refuses_a_hashed_file() {
    let (_d, path) = lib("session-no", b"MZ no answer");
    let env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.session.borrow_mut().set(&path, Answer::Deny, false);
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert!(env.asked.borrow().is_empty());
}

#[test]
fn a_load_that_never_got_a_box_is_asked_after_the_other_box_closes() {
    let (_d, path) = lib("not-asked", b"MZ waiting");
    let mut env = Fake::new(Mode::Enforce, Some(Answer::Allow));
    env.behind_another_box = true;
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(
        screen_once(&path, &env),
        Verdict::Refuse,
        "refused at once while the other box is up"
    );
    env.session.borrow_mut().clear_not_asked();
    env.behind_another_box = false;
    assert_eq!(
        screen_once(&path, &env),
        Verdict::Load {
            at: Some(path.clone())
        }
    );
    assert_eq!(env.asked.borrow().len(), 1);
}

#[test]
fn not_asked_entries_are_replaced_by_answers_and_cleared_on_close() {
    let mut s = SessionAnswers::new();
    s.set_not_asked(b"a");
    assert_eq!(s.get(b"a"), Some(Answer::Deny));
    s.set(b"a", Answer::Allow, true);
    assert_eq!(s.get(b"a"), Some(Answer::Allow));
    s.set_not_asked(b"a");
    assert_eq!(
        s.get(b"a"),
        Some(Answer::Allow),
        "never overwrites an answer"
    );
    s.set_not_asked(b"b");
    s.set(b"c", Answer::Deny, false);
    s.clear_not_asked();
    assert_eq!(s.get(b"b"), None);
    assert_eq!(s.get(b"a"), Some(Answer::Allow));
    assert_eq!(s.get(b"c"), Some(Answer::Deny));
}

fn counter() -> (Arc<AtomicU32>, impl Fn() + Send + 'static) {
    let n = Arc::new(AtomicU32::new(0));
    let bump = Arc::clone(&n);
    (n, move || {
        bump.fetch_add(1, Ordering::SeqCst);
    })
}

fn leaked() -> &'static OnePrompt {
    Box::leak(Box::new(OnePrompt::new()))
}

const LONG: Duration = Duration::from_secs(10);

fn ask(
    p: &'static OnePrompt,
    timeout: Duration,
    recheck: impl FnOnce() -> Option<Answer>,
    show: impl FnOnce() -> Option<Answer> + Send + 'static,
) -> Prompted {
    p.ask(timeout, recheck, show, || {}, || {})
}

#[test]
fn one_prompt_returns_the_box_s_answer_and_frees_the_slot() {
    let p = leaked();
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Allow)),
        Prompted::Answered(Answer::Allow)
    );
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
    assert_eq!(ask(p, LONG, || None, || None), Prompted::NoAnswer);
}

#[test]
fn one_prompt_uses_an_answer_found_on_recheck_without_a_box() {
    let p = leaked();
    let (shown, show) = counter();
    let a = ask(
        p,
        LONG,
        || Some(Answer::Deny),
        move || {
            show();
            Some(Answer::Allow)
        },
    );
    assert_eq!(a, Prompted::Answered(Answer::Deny));
    assert_eq!(shown.load(Ordering::SeqCst), 0);
}

#[test]
fn a_timeout_is_no_answer_and_the_next_load_waits_then_rechecks() {
    let p = leaked();
    let recorded = Arc::new(Mutex::new(None));
    let r = Arc::clone(&recorded);
    let (answer, answered) = mpsc::channel::<()>();
    let first = ask(
        p,
        Duration::from_millis(20),
        || None,
        move || {
            let _ = answered.recv();
            *r.lock().unwrap() = Some(Answer::Allow);
            Some(Answer::Allow)
        },
    );
    assert_eq!(first, Prompted::NoAnswer);
    answer.send(()).unwrap();
    let r = Arc::clone(&recorded);
    let second = ask(p, LONG, move || *r.lock().unwrap(), || Some(Answer::Deny));
    assert_eq!(second, Prompted::Answered(Answer::Allow));
}

#[test]
fn a_load_waiting_on_a_box_gives_up_as_not_asked_and_the_close_comes_after() {
    let p = leaked();
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let g = Arc::clone(&gate);
    let events = Arc::new(Mutex::new(Vec::new()));
    let e = Arc::clone(&events);
    let first = p.ask(
        Duration::from_millis(10),
        || None,
        move || {
            let _wait = g.lock().unwrap();
            Some(Answer::Allow)
        },
        || panic!("the first load got its box"),
        move || e.lock().unwrap().push("close"),
    );
    assert_eq!(first, Prompted::NoAnswer);
    let start = Instant::now();
    let e = Arc::clone(&events);
    let second = p.ask(
        Duration::from_millis(50),
        || None,
        || Some(Answer::Allow),
        move || e.lock().unwrap().push("give up"),
        || panic!("the second load never got a box"),
    );
    assert_eq!(second, Prompted::NotAsked);
    assert!(start.elapsed() >= Duration::from_millis(50));
    drop(held);
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
    assert_eq!(events.lock().unwrap().as_slice(), ["give up", "close"]);
}

/// Starts a link box that stays open until the sender is used or dropped.
fn open_link_box(
    p: &'static OnePrompt,
    on_close: impl FnOnce() + Send + 'static,
) -> mpsc::Sender<()> {
    let (close, closed) = mpsc::channel::<()>();
    let hold = move || {
        let _ = closed.recv();
    };
    assert!(p.start(|| true, hold, on_close));
    close
}

fn close_link_box(p: &'static OnePrompt, close: &mpsc::Sender<()>) {
    close.send(()).unwrap();
    let until = Instant::now() + LONG;
    let mut closed = false;
    while !closed {
        assert!(Instant::now() < until, "the box never closed");
        let see = || {
            closed = true;
            false
        };
        assert!(!p.start(see, || panic!("not ready"), || {}));
    }
}

#[test]
fn starting_a_box_never_waits_and_only_one_is_up() {
    let p = leaked();
    let close = open_link_box(p, || {});
    for _ in 0..100 {
        assert!(!p.start(
            || panic!("asked while a box is open"),
            || panic!("a second box was shown"),
            || panic!("a box that never opened was closed"),
        ));
    }
    close_link_box(p, &close);
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
    let (ran, done) = mpsc::channel();
    assert!(p.start(|| true, move || ran.send(()).unwrap(), || {}));
    assert_eq!(done.recv_timeout(LONG), Ok(()));
}

#[test]
fn a_box_starts_only_when_ready_and_sees_what_the_last_one_left() {
    let p = leaked();
    assert!(!p.start(|| false, || panic!("not ready"), || panic!("no box")));
    for round in 1..=200 {
        let left = Arc::new(AtomicU32::new(0));
        let (l, until) = (Arc::clone(&left), Instant::now() + LONG);
        assert!(p.start(|| true, move || l.store(round, Ordering::Relaxed), || {}));
        let mut seen = None;
        while seen.is_none() && Instant::now() < until {
            let see = || {
                seen = Some(left.load(Ordering::Relaxed));
                false
            };
            assert!(!p.start(see, || panic!("not ready"), || {}));
        }
        assert_eq!(seen, Some(round));
    }
}

#[test]
fn a_library_question_never_waits_for_a_link_box() {
    let p = leaked();
    let close = open_link_box(p, || {});
    let start = Instant::now();
    let over = || panic!("shown over the link box");
    assert_eq!(ask(p, LONG, || None, over), Prompted::NotAsked);
    assert_eq!(
        ask(p, LONG, || Some(Answer::Allow), over),
        Prompted::Answered(Answer::Allow),
        "answered before"
    );
    assert!(start.elapsed() < LONG / 2);
    close_link_box(p, &close);
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
}

#[test]
fn a_load_that_gave_up_behind_a_link_box_is_cleared_when_it_closes() {
    let p = leaked();
    let session = Arc::new(Mutex::new(SessionAnswers::new()));
    let s = Arc::clone(&session);
    let close = open_link_box(p, move || s.lock().unwrap().clear_not_asked());
    let a = p.ask(
        LONG,
        || None,
        || panic!("shown over the link box"),
        || session.lock().unwrap().set_not_asked(b"x.dll"),
        || panic!("no box was up to close"),
    );
    assert_eq!(a, Prompted::NotAsked);
    assert_eq!(session.lock().unwrap().get(b"x.dll"), Some(Answer::Deny));
    close_link_box(p, &close);
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
    assert_eq!(session.lock().unwrap().get(b"x.dll"), None);
}

#[test]
fn a_link_is_dropped_while_a_library_question_is_up() {
    let p = leaked();
    let (close, closed) = mpsc::channel::<()>();
    let first = ask(
        p,
        Duration::from_millis(10),
        || None,
        move || {
            let _ = closed.recv();
            None
        },
    );
    assert_eq!(first, Prompted::NoAnswer);
    assert!(!p.start(|| true, || panic!("a second box was shown"), || {}));
    close.send(()).unwrap();
}

#[test]
fn a_yes_counts_only_once_it_is_confirmed() {
    use Answer::{Allow, Deny};
    assert_eq!(confirmed(Some(Allow), || true), Some(Allow));
    assert_eq!(confirmed(Some(Allow), || false), None, "not a lasting No");
    for first in [Some(Deny), None] {
        assert_eq!(confirmed(first, || panic!("nothing to confirm")), first);
    }
}

#[test]
fn a_yes_that_is_not_confirmed_refuses_for_this_session_only() {
    let (_dir, path) = lib("unconfirmed", b"native");
    let env = Fake::new(Mode::Enforce, confirmed(Some(Answer::Allow), || false));
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(screen_once(&path, &env), Verdict::Refuse);
    assert_eq!(env.asked.borrow().len(), 1);
    assert!(env.answers.borrow().entries().is_empty());
    let h = contracts::sha256::sha256(b"native");
    assert_eq!(env.session.borrow().get(&h), Some(Answer::Deny));
}

#[test]
fn waiting_behind_a_box_and_for_one_s_own_share_one_deadline() {
    const WAIT: Duration = Duration::from_secs(1);
    let once = || {
        let p = leaked();
        let (go, started) = mpsc::channel::<()>();
        let first = ask(
            p,
            Duration::from_millis(20),
            || None,
            move || {
                let _ = started.recv();
                std::thread::sleep(Duration::from_millis(700));
                None
            },
        );
        assert_eq!(first, Prompted::NoAnswer);
        let (shown, show) = counter();
        let (_close, closed) = mpsc::channel::<()>();
        let start = Instant::now();
        go.send(()).unwrap();
        let second = ask(
            p,
            WAIT,
            || None,
            move || {
                show();
                let _ = closed.recv();
                None
            },
        );
        let waited = start.elapsed();
        assert!(waited >= WAIT, "{waited:?}");
        (second, shown.load(Ordering::SeqCst), waited)
    };
    let mut tries = Vec::new();
    let one_deadline = (0..8).any(|_| {
        let (second, shown, waited) = once();
        tries.push((second, shown, waited));
        second == Prompted::NoAnswer && shown == 1 && waited < Duration::from_millis(1600)
    });
    assert!(one_deadline, "{tries:?}");
}

#[test]
fn no_time_left_is_not_asked_without_a_box() {
    let p = leaked();
    let (shown, show) = counter();
    let a = p.ask(
        Duration::ZERO,
        || None,
        move || {
            show();
            Some(Answer::Allow)
        },
        || panic!("no box was up to give up behind"),
        || {},
    );
    assert_eq!(a, Prompted::NotAsked);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(shown.load(Ordering::SeqCst), 0);
    assert_eq!(
        ask(p, LONG, || None, || Some(Answer::Deny)),
        Prompted::Answered(Answer::Deny)
    );
}

#[test]
fn only_one_box_is_up_at_a_time() {
    let p = leaked();
    let up = Arc::new(AtomicU32::new(0));
    let most = Arc::new(AtomicU32::new(0));
    let threads: Vec<_> = (0..6)
        .map(|_| {
            let (up, most) = (Arc::clone(&up), Arc::clone(&most));
            std::thread::spawn(move || {
                ask(
                    p,
                    LONG,
                    || None,
                    move || {
                        let n = up.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(5));
                        up.fetch_sub(1, Ordering::SeqCst);
                        Some(Answer::Allow)
                    },
                )
            })
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap(), Prompted::Answered(Answer::Allow));
    }
    assert_eq!(most.load(Ordering::SeqCst), 1);
}

#[test]
fn reload_tick_loads_on_change_and_retries_an_unreadable_file() {
    let mut det = ChangeDetector::new();
    let mut one = Answers::default();
    one.set([1; 32], Answer::Allow, b"x.dll");
    let o = one.clone();
    assert_eq!(
        reload_tick(&mut det, Stat::Present(FileStamp::new(1, 0)), move || Ok(o)),
        Some(FileAnswers::Read(one.clone()))
    );
    assert_eq!(
        reload_tick(&mut det, Stat::Present(FileStamp::new(1, 0)), || panic!(
            "unchanged"
        )),
        None
    );
    assert_eq!(
        reload_tick(&mut det, Stat::Error, || panic!("an error is no change")),
        None
    );
    let newer = Stat::Present(FileStamp::new(2, 0));
    for _ in 0..3 {
        assert_eq!(
            reload_tick(&mut det, newer, || Err(std::io::Error::other("locked"))),
            None,
            "the answers held stay in force"
        );
    }
    let o = one.clone();
    assert_eq!(
        reload_tick(&mut det, newer, move || Ok(o)),
        Some(FileAnswers::Read(one.clone())),
        "read once the lock is gone, though the file did not change again"
    );
    assert_eq!(
        reload_tick(&mut det, Stat::Missing, || Ok(Answers::default())),
        Some(FileAnswers::Read(Answers::default()))
    );
    assert_eq!(
        reload_tick(&mut det, Stat::Missing, || panic!("still missing")),
        None
    );
}

#[test]
fn an_answer_joins_the_file_s_and_never_overwrites_a_file_it_could_not_read() {
    let add = |a: &mut Answers| a.set([9; 32], Answer::Allow, b"x.dll");
    let held = |file: &[u8], unsaved: &[u8]| HeldAnswers {
        file: allowed(file),
        unsaved: allowed(unsaved),
        too_large: false,
    };
    let (next, written) = saved_with(held(&[1], &[]), allowed(&[1, 2]));
    assert_eq!(next, held(&[1, 2, 9], &[]), "the file is the newer copy");
    assert_eq!(written, allowed(&[1, 2, 9]));

    let (next, saved) = save_answer(
        held(&[1], &[]),
        || Err(std::io::Error::other("locked")),
        add,
        |_| panic!("would drop the answers in the file"),
    );
    assert_eq!(next, held(&[1], &[9]), "still counts for this session");
    assert_eq!(saved.unwrap_err().to_string(), "locked");

    let (next, saved) = save_answer(
        HeldAnswers::new(),
        || Ok(allowed(&[1])),
        add,
        |_| Err(std::io::Error::other("full")),
    );
    assert_eq!(next, held(&[1], &[9]));
    assert_eq!(saved.unwrap_err().to_string(), "full");
}

#[test]
fn an_unsaved_answer_outlives_a_reload_and_is_saved_with_the_next() {
    let mut file = Answers::default();
    file.set([1; 32], Answer::Allow, b"one.dll");
    let (mut held, saved) = save_answer(
        HeldAnswers::new(),
        || Err(std::io::Error::other("locked")),
        |a| a.set([8; 32], Answer::Deny, b"no.dll"),
        |_| panic!("the file could not be read"),
    );
    assert!(saved.is_err());

    held.reloaded(file.clone());
    assert_eq!(held.lookup(&[8; 32]), Some(Answer::Deny));
    assert_eq!(held.lookup(&[1; 32]), Some(Answer::Allow));

    let (mut held, written) = saved_with(held, file);
    assert_eq!(written.lookup(&[1; 32]), Some(Answer::Allow));
    assert_eq!(written.lookup(&[8; 32]), Some(Answer::Deny));
    assert_eq!(written.lookup(&[9; 32]), Some(Answer::Allow));

    held.reloaded(Answers::default());
    assert_eq!(
        held.lookup(&[8; 32]),
        None,
        "once saved, clearing it in the file clears it"
    );
}

#[test]
fn an_answer_that_could_not_be_saved_is_saved_by_a_later_tick() {
    use contracts::mods_answers::{read_file, write_file};
    let dir = lib_dir("owed");
    let path = dir.join("answers");
    let other = allowed(&[1]);
    write_file(&path, &other).unwrap();
    let retry = |held, write: &dyn Fn(&Answers) -> std::io::Result<()>| {
        save_answer(held, || read_file(&path), |_| {}, write)
    };
    let busy = |_: &Answers| Err(std::io::Error::other("locked"));

    let held = unsaved(Some(other.clone()), &[(8, Answer::Deny)]);
    assert!(held.owes_save());
    let (held, saved) = retry(held, &busy);
    assert!(saved.is_err() && held.owes_save(), "still owed");
    assert_eq!(read_file(&path).unwrap(), other);
    let (held, saved) = retry(held, &|a| write_file(&path, a));
    assert!(saved.is_ok() && !held.owes_save());
    let file = read_file(&path).unwrap();
    assert_eq!(file.lookup(&[1; 32]), Some(Answer::Allow));
    assert_eq!(file.lookup(&[8; 32]), Some(Answer::Deny));

    std::fs::remove_file(&path).unwrap();
    let held = unsaved(Some(other), &[(8, Answer::Deny)]);
    let (held, saved) = retry(held, &|_| panic!("the player cleared the answers"));
    assert!(saved.is_ok() && !held.owes_save());

    let mut held = unsaved(None, &[(8, Answer::Deny)]);
    held.file_too_large();
    assert!(!held.owes_save(), "no retry into a file that is too large");
}

#[test]
fn a_file_that_is_never_writable_is_tried_less_and_less_often() {
    let stat = Stat::Present(FileStamp::new(1, 9));
    let file = allowed(&[1]);
    let mut held = unsaved(Some(file.clone()), &[(8, Answer::Deny)]);
    let mut retry = SaveRetry::new();
    let mut tick = |now_s: u64, stat, works: bool| {
        if !(held.owes_save() && retry.due(stat, now_s * 1000)) {
            return false;
        }
        let refused = || std::io::Error::other("read-only");
        let write = |_: &Answers| works.then_some(()).ok_or_else(refused);
        let (next, saved) = save_answer(held.clone(), || Ok(file.clone()), |_| {}, write);
        held = next;
        match saved {
            Ok(()) => retry.restart(),
            Err(_) => retry.failed(now_s * 1000),
        }
        true
    };

    let tried: Vec<u64> = (0..300).filter(|&s| tick(s, stat, false)).collect();
    assert_eq!(tried, [0, 1, 3, 7, 15, 31, 63, 123, 183, 243]);
    let changed = Stat::Present(FileStamp::new(2, 9));
    assert!(tick(300, changed, false), "the file has changed");
    assert!(!tick(300, changed, false));
    assert!(tick(301, changed, true), "the wait started again at 1 s");
    assert!(!tick(302, changed, true), "nothing left to save");
    assert_eq!(retry.wait_ms, 0, "a save clears the wait");
}

#[test]
fn a_new_answer_ends_the_wait_for_the_next_save() {
    let stat = Stat::Present(FileStamp::new(1, 9));
    let mut retry = SaveRetry::new();
    assert!(retry.due(stat, 0));
    for _ in 0..9 {
        retry.failed(0);
    }
    assert!(!retry.due(stat, RETRY_MAX_MS - 1));
    retry.restart();
    retry.failed(0);
    assert!(!retry.due(stat, RETRY_MIN_MS - 1) && retry.due(stat, RETRY_MIN_MS));
}

#[test]
fn clearing_answers_in_the_file_also_drops_the_unsaved_ones() {
    let held = || HeldAnswers {
        file: allowed(&[1, 2]),
        unsaved: allowed(&[8]),
        too_large: false,
    };

    let mut grown = held();
    grown.reloaded(allowed(&[1, 2, 3]));
    assert_eq!(grown.lookup(&[8; 32]), Some(Answer::Allow));

    for left in [&[][..], &[2]] {
        let mut h = held();
        h.reloaded(allowed(left));
        assert_eq!(h.lookup(&[8; 32]), None, "asked again");
    }

    let (next, written) = saved_with(held(), Answers::default());
    assert_eq!(
        written,
        allowed(&[9]),
        "cleared since the last reload: only the new answer is saved"
    );
    assert_eq!(next.lookup(&[8; 32]), None);
}

fn answers(entries: &[(u8, Answer)]) -> Answers {
    let mut a = Answers::default();
    for &(h, answer) in entries {
        a.set([h; 32], answer, b"x.dll");
    }
    a
}

fn allowed(hashes: &[u8]) -> Answers {
    let given: Vec<_> = hashes.iter().map(|&h| (h, Answer::Allow)).collect();
    answers(&given)
}

/// Allows one more library while the file can be read and written. Gives what is held and written.
fn saved_with(held: HeldAnswers, file: Answers) -> (HeldAnswers, Answers) {
    let mut written = None;
    let (held, saved) = save_answer(
        held,
        || Ok(file),
        |a| a.set([9; 32], Answer::Allow, b"x.dll"),
        |a| {
            written = Some(a.clone());
            Ok(())
        },
    );
    assert!(saved.is_ok());
    (held, written.expect("written"))
}

fn unsaved(file: Option<Answers>, given: &[(u8, Answer)]) -> HeldAnswers {
    let locked = || std::io::Error::other("locked");
    let (held, saved) = save_answer(
        HeldAnswers::new(),
        || file.ok_or_else(locked),
        |a| *a = answers(given),
        |_| Err(locked()),
    );
    assert!(saved.is_err());
    held
}

#[test]
fn a_newer_deny_in_the_file_replaces_an_unsaved_yes() {
    let given = [(7, Answer::Allow), (8, Answer::Allow)];
    let file = answers(&[(7, Answer::Deny)]);
    let mut held = unsaved(None, &given);
    held.reloaded(file.clone());
    assert_eq!(held.lookup(&[7; 32]), Some(Answer::Deny));
    assert_eq!(held.lookup(&[8; 32]), Some(Answer::Allow), "still unsaved");

    let (_, written) = saved_with(held, file.clone());
    assert_eq!(written.lookup(&[7; 32]), Some(Answer::Deny));
    assert_eq!(written.lookup(&[8; 32]), Some(Answer::Allow));

    let mut held = unsaved(Some(file.clone()), &given);
    assert_eq!(held.lookup(&[7; 32]), Some(Answer::Allow));
    held.reloaded(file);
    assert_eq!(held.lookup(&[7; 32]), Some(Answer::Allow), "same file");
}

#[test]
fn an_unsaved_no_outlasts_an_allow_in_the_file() {
    let x = (7, Answer::Allow);
    let y = (1, Answer::Allow);
    let no = [(7, Answer::Deny)];
    for read in [
        None,
        Some(vec![x]),
        Some(vec![]),
        Some(vec![y]),
        Some(vec![x, y]),
    ] {
        let mut held = unsaved(read.as_deref().map(answers), &no);
        held.reloaded(answers(&[x]));
        assert_eq!(held.lookup(&[7; 32]), Some(Answer::Deny), "{read:?}");

        let (_, written) = saved_with(held, answers(&[x]));
        assert_eq!(written.lookup(&[7; 32]), Some(Answer::Deny), "{read:?}");
    }
}

#[test]
fn an_answers_file_past_the_read_cap_is_never_rewritten() {
    use contracts::mods_answers::{READ_CAP, hex, read_file, write_file};
    let dir = lib_dir("over-cap");
    let path = dir.join("answers");
    let mut bytes = vec![b'\n'; usize::try_from(READ_CAP).unwrap()];
    bytes.extend_from_slice(format!("sha256={} deny name=late.dll\n", hex(&[1; 32])).as_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let (held, saved) = save_answer(
        HeldAnswers::new(),
        || read_file(&path),
        |a| a.set([9; 32], Answer::Allow, b"x.dll"),
        |a| write_file(&path, a),
    );
    assert!(std::fs::read(&path).unwrap() == bytes, "untouched");
    assert_eq!(saved.unwrap_err().kind(), std::io::ErrorKind::FileTooLarge);
    assert_eq!(held.lookup(&[9; 32]), Some(Answer::Allow));
}

#[test]
fn an_answers_file_past_the_read_cap_answers_nothing() {
    use contracts::mods_answers::{READ_CAP, hex, read_file};
    let dir = lib_dir("over-cap-reload");
    let path = dir.join("answers");
    let mut bytes = format!("sha256={} allow name=late.dll\n", hex(&[1; 32])).into_bytes();
    bytes.resize(usize::try_from(READ_CAP).unwrap(), b'\n');
    bytes.extend_from_slice(format!("sha256={} deny name=late.dll\n", hex(&[1; 32])).as_bytes());
    std::fs::write(&path, &bytes).unwrap();

    let mut det = ChangeDetector::new();
    let stat = Stat::Present(FileStamp::new(1, 0));
    let mut held = HeldAnswers::new();
    held.file.set([1; 32], Answer::Allow, b"late.dll");
    held.unsaved.set([2; 32], Answer::Deny, b"no.dll");
    held.unsaved.set([3; 32], Answer::Allow, b"yes.dll");
    assert_eq!(
        reload_tick(&mut det, stat, || read_file(&path)),
        Some(FileAnswers::TooLarge)
    );
    held.file_too_large();
    assert_eq!(held.lookup(&[1; 32]), None, "asked again");
    assert_eq!(held.lookup(&[2; 32]), Some(Answer::Deny));
    assert_eq!(held.lookup(&[3; 32]), Some(Answer::Allow));
    assert_eq!(
        reload_tick(&mut det, stat, || panic!("read once per change")),
        None
    );

    held.reloaded(Answers::default());
    assert_eq!(
        held.lookup(&[3; 32]),
        None,
        "deleting the file clears a Yes"
    );
    held.unsaved.set([4; 32], Answer::Deny, b"no.dll");
    held.reloaded(Answers::default());
    assert_eq!(
        held.lookup(&[4; 32]),
        Some(Answer::Deny),
        "the file is readable again"
    );
}

fn open_file(p: &str) -> std::io::Result<File> {
    File::open(p)
}

fn locate_paths(dir: &std::path::Path, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|n| dir.join(n).to_str().unwrap().to_owned())
        .collect()
}

fn located_at(l: &Located) -> Option<Vec<u8>> {
    match l {
        Located::Found { at, .. } => at.clone(),
        _ => None,
    }
}

#[test]
fn locate_in_returns_the_first_file_found() {
    let dir = lib_dir("locate-first");
    std::fs::write(dir.join("a.dll"), b"MZ a").unwrap();
    std::fs::write(dir.join("b.dll"), b"MZ b").unwrap();
    let paths = locate_paths(&dir, &["gone.dll", "a.dll", "b.dll"]);
    let l = locate_in(paths.clone(), open_file, |p| Some(p.as_bytes().to_vec()));
    assert_eq!(located_at(&l), Some(paths[1].clone().into_bytes()));
    let l = locate_in(paths, open_file, |_| None);
    assert!(matches!(l, Located::Found { at: None, .. }));
}

#[test]
fn locate_in_a_directory_candidate_is_unreadable() {
    let dir = lib_dir("locate-dir");
    std::fs::create_dir_all(dir.join("d.dll")).unwrap();
    let l = locate_in(
        locate_paths(&dir, &["d.dll", "gone.dll"]),
        open_file,
        |_| None,
    );
    assert!(matches!(l, Located::Unreadable), "{l:?}");
}

#[test]
fn locate_in_with_nothing_found_is_not_found() {
    let dir = lib_dir("locate-none");
    let l = locate_in(locate_paths(&dir, &["a.dll", "b.dll"]), open_file, |_| None);
    assert!(matches!(l, Located::NotFound), "{l:?}");
    assert!(matches!(
        locate_in(Vec::new(), open_file, |_| None),
        Located::NotFound
    ));
}

#[test]
fn locate_in_an_early_error_then_a_later_hit_is_found() {
    let dir = lib_dir("locate-late");
    std::fs::create_dir_all(dir.join("d.dll")).unwrap();
    std::fs::write(dir.join("x.dll"), b"MZ x").unwrap();
    let paths = locate_paths(&dir, &["d.dll", "x.dll"]);
    let opened = RefCell::new(Vec::new());
    let open = |p: &str| {
        opened.borrow_mut().push(p.to_owned());
        if p.ends_with("d.dll") {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        File::open(p)
    };
    let l = locate_in(paths.clone(), open, |p| Some(p.as_bytes().to_vec()));
    assert_eq!(located_at(&l), Some(paths[1].clone().into_bytes()));
    assert_eq!(*opened.borrow(), paths);
}
