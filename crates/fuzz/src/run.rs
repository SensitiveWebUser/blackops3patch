// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cover::Cover;
use crate::mutate::{Rng, mutate, random};

pub struct Target {
    pub name: &'static str,
    pub seeds: fn() -> Vec<Vec<u8>>,
    pub dict: &'static [&'static [u8]],
    pub max_len: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub gate_runs: usize,
    pub run: fn(&[u8]),
}

const CORPUS_MAX: usize = 4096;
const SLOW: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
const HUNG: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 60 });

struct Corpus {
    inputs: Vec<Vec<u8>>,
    seeds: usize,
}

impl Corpus {
    fn new(t: &Target) -> Self {
        let mut inputs = (t.seeds)();
        inputs.push(Vec::new());
        Self {
            seeds: inputs.len(),
            inputs,
        }
    }

    fn next(&self, t: &Target, rng: &mut Rng) -> Vec<u8> {
        if rng.below(32) == 0 {
            return random(rng, t.max_len);
        }
        let n = self.inputs.len();
        let at = if rng.below(2) == 0 {
            n - 1 - rng.below(n.min(32))
        } else {
            rng.below(n)
        };
        let mut b = self.inputs[at].clone();
        let other = &self.inputs[rng.below(n)];
        mutate(rng, &mut b, other, t.dict, t.max_len);
        b
    }

    fn keep(&mut self, rng: &mut Rng, b: Vec<u8>) {
        if self.inputs.len() < CORPUS_MAX {
            self.inputs.push(b);
        } else {
            let at = self.seeds + rng.below(CORPUS_MAX - self.seeds);
            self.inputs[at] = b;
        }
    }
}

pub fn with_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        let t = std::thread::Builder::new().stack_size(64 << 20);
        match t.spawn_scoped(s, f).expect("a thread").join() {
            Ok(r) => r,
            Err(e) => std::panic::resume_unwind(e),
        }
    })
}

#[cfg(test)]
pub fn gate(t: &Target) {
    let mut rng = Rng::new(0);
    let mut corpus = Corpus::new(t);
    let check = |b: &[u8]| {
        if catch_unwind(AssertUnwindSafe(|| (t.run)(b))).is_err() {
            panic!("{} fails on {}", t.name, hex(b));
        }
    };
    for b in &corpus.inputs {
        check(b);
    }
    for _ in 0..t.gate_runs {
        let b = corpus.next(t, &mut rng);
        check(&b);
        if rng.below(16) == 0 {
            corpus.keep(&mut rng, b);
        }
    }
}

thread_local! {
    static WHERE: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn failure(t: &Target, b: &[u8], current: &Current) -> Option<String> {
    let start = Instant::now();
    *current.lock().unwrap() = Some((start, b.to_vec()));
    let ran = catch_unwind(AssertUnwindSafe(|| (t.run)(b)));
    *current.lock().unwrap() = None;
    if ran.is_err() {
        return Some(WHERE.take().unwrap_or_default());
    }
    slow(start)
}

fn slow(start: Instant) -> Option<String> {
    (start.elapsed() > SLOW).then(|| "slow input".to_owned())
}

fn place(why: &str) -> &str {
    why.split(' ').next().unwrap_or(why)
}

fn shrink(t: &Target, mut b: Vec<u8>, why: &str, current: &Current) -> Vec<u8> {
    let end = Instant::now() + Duration::from_secs(20);
    let mut size = b.len().div_ceil(2);
    while size > 0 && Instant::now() < end {
        let mut at = 0;
        while at < b.len() && Instant::now() < end {
            let mut c = b.clone();
            c.drain(at..(at + size).min(b.len()));
            if failure(t, &c, current).is_some_and(|w| place(&w) == place(why)) {
                b = c;
            } else {
                at += size;
            }
        }
        size /= 2;
    }
    b
}

fn save(t: &Target, b: &[u8]) -> String {
    let hash = b.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &x| {
        (h ^ u64::from(x)).wrapping_mul(0x100_0000_01B3)
    });
    let dir = std::env::var_os("BO3P_FUZZ_OUT").map_or_else(std::env::temp_dir, PathBuf::from);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{}-{hash:016x}", t.name));
    if let Err(e) = std::fs::write(&path, b) {
        eprintln!("{}: {e}", path.display());
    }
    format!("{}: {}", path.display(), hex(b))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

type Current = Arc<Mutex<Option<(Instant, Vec<u8>)>>>;

fn watch(t: &'static Target, current: &Current) {
    let current = Arc::downgrade(current);
    std::thread::spawn(move || {
        while let Some(c) = current.upgrade() {
            if let Some((since, b)) = &*c.lock().unwrap()
                && since.elapsed() > HUNG
            {
                eprintln!("{}: hangs; input {}", t.name, save(t, b));
                std::process::exit(1);
            }
            drop(c);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

pub fn timed(t: &'static Target, seed: u64, time: Duration) -> bool {
    std::panic::set_hook(Box::new(|p| {
        let at = p.location().map(ToString::to_string).unwrap_or_default();
        let what = p.payload_as_str().unwrap_or_default();
        WHERE.set(Some(format!("{at} {what}")));
    }));
    catch_unwind(|| drive(t, seed, time)).unwrap_or_else(|_| {
        let why = WHERE.take().unwrap_or_default();
        println!("{}: FAILED outside its runs: {why}", t.name);
        false
    })
}

fn drive(t: &'static Target, seed: u64, time: Duration) -> bool {
    let current = Current::default();
    watch(t, &current);
    let (mut rng, mut corpus, mut cover) = (Rng::new(seed), Corpus::new(t), Cover::new());
    let start = Instant::now();
    let mut runs = 0u64;
    let mut seeds = corpus.inputs.clone();
    while start.elapsed() < time {
        let b = seeds.pop().unwrap_or_else(|| corpus.next(t, &mut rng));
        let failed = failure(t, &b, &current);
        runs += 1;
        if let Some(why) = failed {
            println!("{}: FAILED after {runs} runs: {why}", t.name);
            println!("  input {}", save(t, &b));
            println!("  shrunk {}", save(t, &shrink(t, b, &why, &current)));
            return false;
        }
        let new = cover.take();
        if new || (cover.reached().is_none() && rng.below(64) == 0) {
            corpus.keep(&mut rng, b);
        }
    }
    let covered = cover
        .reached()
        .map_or("no coverage feedback".to_owned(), |n| {
            format!("{n} regions")
        });
    println!(
        "{}: ok, {runs} runs in {} s, corpus {}, {covered}",
        t.name,
        time.as_secs(),
        corpus.inputs.len(),
    );
    true
}

pub fn repro(t: &Target, b: &[u8]) -> bool {
    let start = Instant::now();
    (t.run)(b);
    let slow = slow(start);
    println!("{}: {}", t.name, slow.as_deref().unwrap_or("passes"));
    slow.is_none()
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::thread::sleep;

    use super::*;

    const fn target(name: &'static str, seeds: fn() -> Vec<Vec<u8>>, run: fn(&[u8])) -> Target {
        Target {
            name,
            seeds,
            dict: &[],
            max_len: 32,
            gate_runs: 0,
            run,
        }
    }

    fn hang() {
        loop {
            sleep(Duration::from_secs(1));
        }
    }

    static TARGETS: [Target; 4] = [
        target(
            "panics-then-hangs",
            || vec![vec![1; 20]],
            |b| match b.len() {
                0 => {}
                1..20 => hang(),
                _ => panic!("too long"),
            },
        ),
        target("bad-seeds", || panic!("a broken seed"), |_| {}),
        target(
            "hangs",
            || vec![vec![0xAB; 3]],
            |b| {
                if !b.is_empty() {
                    hang();
                }
            },
        ),
        target(
            "slow",
            || vec![vec![1]],
            |b| {
                if !b.is_empty() {
                    sleep(SLOW + SLOW / 2);
                }
            },
        ),
    ];

    const CHILD: &str = "BO3P_FUZZ_TEST_TARGET";

    #[test]
    #[ignore = "started by the tests below"]
    fn child() {
        if let Ok(name) = std::env::var(CHILD) {
            let t = TARGETS.iter().find(|t| t.name == name).unwrap();
            std::process::exit(i32::from(!timed(t, 0, Duration::from_secs(5))));
        }
    }

    fn run_child(name: &str) -> (Option<i32>, String, Vec<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("bo3p-fuzz-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "run::tests::child", "--nocapture"])
            .env(CHILD, name)
            .env("BO3P_FUZZ_OUT", &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > end {
                child.kill().unwrap();
            }
            sleep(Duration::from_millis(50));
        }
        let out = child.wait_with_output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        let saved = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| std::fs::read(f.unwrap().path()).unwrap())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&text).into_owned(),
            saved,
        )
    }

    #[test]
    fn a_failure_outlives_a_hang_while_shrinking_it() {
        let (code, text, saved) = run_child("panics-then-hangs");
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("too long"), "{text}");
        assert!(text.contains(&hex(&[1; 20])), "{text}");
        assert!(saved.contains(&vec![1; 20]), "{saved:?}");
        assert!(text.contains("hangs"), "{text}");
    }

    #[test]
    fn a_broken_seed_is_reported() {
        let (code, text, _) = run_child("bad-seeds");
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("bad-seeds: FAILED") && text.contains("a broken seed"),
            "{text}"
        );
    }

    #[test]
    fn a_hang_prints_and_saves_its_input() {
        let (code, text, saved) = run_child("hangs");
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("hangs") && text.contains("ababab"), "{text}");
        assert_eq!(saved, [[0xAB; 3]]);
    }

    #[test]
    fn a_slow_input_fails_its_replay_too() {
        let (code, text, saved) = run_child("slow");
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("slow input"), "{text}");
        assert!(!repro(&TARGETS[3], &saved[0]));
        assert!(repro(&TARGETS[3], &[]));
    }
}
