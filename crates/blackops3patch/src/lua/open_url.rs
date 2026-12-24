// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use contracts::mods_answers::Answer;

use crate::hooks::Hook;
use crate::lua::consent::{PROMPT_TIMEOUT_MS, Prompted};
use crate::protections::{
    Decision, Evidence, Protection, Switch, Telemetry, check_each, input_class, registry,
};

pub type LuaCFn = unsafe extern "system" fn(*mut c_void) -> i32;

pub const NO_RESULTS: i32 = 0;

pub const MAX_URL_LEN: usize = 512;

pub const HTTPS: &str = "https://";

pub static OPEN_URL: Hook<LuaCFn> =
    Hook::new("hkEngine_OpenURL", game_data::addr::LUA_ENGINE_OPEN_URL).protective();

input_class! {
    pub enum OpenUrlClass {
        Missing => "open-url-missing",
        NotWeb => "open-url-not-web",
        Malformed => "open-url-malformed",
        Declined => "open-url-declined",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpenUrlInput {
    pub refused: Option<OpenUrlClass>,
}

pub struct OpenUrl;

impl Protection for OpenUrl {
    const ID: &'static str = "STEAM-033";
    type Input<'a> = OpenUrlInput;
    type Class = OpenUrlClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_033
    }

    // STEAM-033: Scripts opening files, shares or programs as links.
    fn inspect(i: &OpenUrlInput) -> Option<Evidence<OpenUrlClass>> {
        i.refused.map(|class| Evidence { class, value: None })
    }
}

pub fn open_url_gate(i: &OpenUrlInput, t: &impl Telemetry) -> Decision {
    check_each::<OpenUrl>(&registry::STEAM_033, i, "script URL open", t)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WebUrl {
    pub url: String,
    pub host: String,
}

pub fn is_url_byte(b: u8) -> bool {
    (0x21..=0x7E).contains(&b)
        && !matches!(b, b'\\' | b'"' | b'\'' | b'<' | b'>' | b'^' | b'|' | b'`')
}

fn is_host_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

pub fn is_plain_host(h: &[u8]) -> bool {
    let edge_ok = |b: Option<&u8>| b.is_some_and(|&b| b != b'.' && b != b'-');
    !h.is_empty()
        && h.iter().all(|&b| is_host_byte(b))
        && h.contains(&b'.')
        && !h.windows(2).any(|w| w == b"..")
        && edge_ok(h.first())
        && edge_ok(h.last())
}

fn is_port(p: &[u8]) -> bool {
    !p.is_empty()
        && p.len() <= 5
        && p.iter().all(u8::is_ascii_digit)
        && (1..=65_535).contains(&p.iter().fold(0u32, |n, d| n * 10 + u32::from(d - b'0')))
}

/// The link to open for the script's argument, or why there is none (`None` is no argument).
/// Only the scheme is rewritten; the rest after `://` is kept as it is.
pub fn validate(arg: Option<&[u8]>) -> Result<WebUrl, OpenUrlClass> {
    let s = arg.filter(|s| !s.is_empty()).ok_or(OpenUrlClass::Missing)?;
    let rest = strip_prefix_ci(s, b"https://")
        .or_else(|| strip_prefix_ci(s, b"http://"))
        .ok_or(OpenUrlClass::NotWeb)?;
    let len = HTTPS.len().saturating_add(rest.len());
    if len > MAX_URL_LEN || !rest.iter().all(|&b| is_url_byte(b)) {
        return Err(OpenUrlClass::Malformed);
    }
    let end = rest
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(rest.len());
    let authority = rest.get(..end).unwrap_or(&[]);
    if authority.contains(&b'@') {
        return Err(OpenUrlClass::Malformed);
    }
    let (host, port) = match authority.iter().position(|&b| b == b':') {
        Some(i) => (
            authority.get(..i).unwrap_or(&[]),
            Some(authority.get(i.saturating_add(1)..).unwrap_or(&[])),
        ),
        None => (authority, None),
    };
    if !is_plain_host(host) || port.is_some_and(|p| !is_port(p)) {
        return Err(OpenUrlClass::Malformed);
    }
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    Ok(WebUrl {
        url: format!("{HTTPS}{}", text(rest)),
        host: text(host),
    })
}

fn strip_prefix_ci<'a>(s: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s.get(prefix.len()..).unwrap_or(&[]))
}

pub fn prompt_text(host: &str) -> String {
    format!(
        "A mod wants to open {host} in your browser. Open it?\n\nNo answer within {} seconds \
         counts as No.",
        PROMPT_TIMEOUT_MS / 1000
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Opened,
    OpenFailed,
    Refused(OpenUrlClass),
}

pub trait OpenUrlEnv {
    fn ask(&self, host: &str) -> Prompted;
    fn open(&self, url: &str) -> bool;
    fn gate(&self, i: &OpenUrlInput);
}

/// One `Engine.OpenURL` call. The gate only logs: refusals and the Yes rule hold in every mode.
pub fn handle(arg: Option<&[u8]>, env: &impl OpenUrlEnv) -> Outcome {
    let refuse = |class| {
        env.gate(&OpenUrlInput {
            refused: Some(class),
        });
        Outcome::Refused(class)
    };
    let web = match validate(arg) {
        Ok(w) => w,
        Err(class) => return refuse(class),
    };
    if env.ask(&web.host) != Prompted::Answered(Answer::Allow) {
        return refuse(OpenUrlClass::Declined);
    }
    env.gate(&OpenUrlInput { refused: None });
    if env.open(&web.url) {
        Outcome::Opened
    } else {
        Outcome::OpenFailed
    }
}

#[cfg(windows)]
pub use sys::hk_engine_open_url;

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::CStr;
    use std::time::Duration;

    use crate::lua::consent::OnePrompt;
    use crate::lua::require_loaders::first_argument;
    use crate::protections::LiveTelemetry;

    static PROMPT: OnePrompt = OnePrompt::new();

    struct Live;

    impl OpenUrlEnv for Live {
        fn ask(&self, host: &str) -> Prompted {
            let text = prompt_text(host);
            PROMPT.ask(
                Duration::from_millis(PROMPT_TIMEOUT_MS),
                || None,
                move || crate::lua::consent::live::sys::yes_no(&text),
                || {},
                || {},
            )
        }

        fn open(&self, url: &str) -> bool {
            shell_open(url)
        }

        fn gate(&self, i: &OpenUrlInput) {
            let _ = open_url_gate(i, &LiveTelemetry);
        }
    }

    // STEAM-033: Scripts opening files, shares or programs as links.
    pub unsafe extern "system" fn hk_engine_open_url(state: *mut c_void) -> i32 {
        // SAFETY: forwarded from this function's contract.
        let arg = unsafe { first_argument(state) };
        if handle(arg.map(CStr::to_bytes), &Live) == Outcome::OpenFailed {
            logging::warn!(
                "protect: STEAM-033: the browser could not be started for an approved link"
            );
        }
        NO_RESULTS
    }

    fn shell_open(url: &str) -> bool {
        use crate::lua::consent::live::sys::wide;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        type ShellExecuteWFn = unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            *const u16,
            *const u16,
            *const u16,
            i32,
        ) -> *mut c_void;
        const SW_SHOWNORMAL: i32 = 1;
        const SE_ERR_MAX: usize = 32;
        let module = wide("shell32.dll");
        // SAFETY: a NUL-terminated UTF-16 name; returns null when not loaded.
        let m = unsafe { GetModuleHandleW(module.as_ptr()) };
        if m.is_null() {
            return false;
        }
        // SAFETY: a valid module handle and a NUL-terminated name.
        let Some(f) = (unsafe { GetProcAddress(m, c"ShellExecuteW".as_ptr().cast()) }) else {
            return false;
        };
        // SAFETY: `ShellExecuteW`'s signature.
        let f: ShellExecuteWFn = unsafe { core::mem::transmute(f) };
        let verb = wide("open");
        let file = wide(url);
        // SAFETY: NUL-terminated UTF-16 buffers outlive the call; the null arguments are allowed.
        let r = unsafe {
            f(
                core::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        r as usize > SE_ERR_MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::activity::ClassTable;
    use core::cell::RefCell;
    use proptest::prelude::*;

    use crate::hooks::Slot;
    use crate::protections::recording::Recording;
    use crate::protections::{CountOnly, InputClass, Lock, Mode, Stage, checked};

    fn ok(s: &str) -> WebUrl {
        validate(Some(s.as_bytes())).unwrap_or_else(|c| panic!("{s:?} refused as {c:?}"))
    }

    fn err(s: &[u8]) -> OpenUrlClass {
        match validate(Some(s)) {
            Ok(w) => panic!("{:?} accepted as {w:?}", String::from_utf8_lossy(s)),
            Err(c) => c,
        }
    }

    #[test]
    fn accepts_web_links_and_upgrades_http() {
        let table = [
            ("https://example.com", "https://example.com", "example.com"),
            ("http://example.com", "https://example.com", "example.com"),
            (
                "HTTP://Example.COM/a",
                "https://Example.COM/a",
                "Example.COM",
            ),
            (
                "https://www.example.com/path/to?q=1&r=%20#frag",
                "https://www.example.com/path/to?q=1&r=%20#frag",
                "www.example.com",
            ),
            (
                "https://example.com:8443/x",
                "https://example.com:8443/x",
                "example.com",
            ),
            (
                "https://sub-domain.example.co.uk?x",
                "https://sub-domain.example.co.uk?x",
                "sub-domain.example.co.uk",
            ),
            (
                "https://example.com#top",
                "https://example.com#top",
                "example.com",
            ),
            ("http://192.168.1.1/", "https://192.168.1.1/", "192.168.1.1"),
            ("https://a.b:65535", "https://a.b:65535", "a.b"),
        ];
        for (input, url, host) in table {
            assert_eq!(
                ok(input),
                WebUrl {
                    url: url.into(),
                    host: host.into()
                },
                "{input}"
            );
        }
    }

    #[test]
    fn refuses_missing() {
        assert_eq!(validate(None), Err(OpenUrlClass::Missing));
        assert_eq!(validate(Some(b"")), Err(OpenUrlClass::Missing));
    }

    #[test]
    fn refuses_everything_that_is_not_a_web_link() {
        let table: [&[u8]; 16] = [
            b"C:\\Windows\\System32\\calc.exe",
            b"calc.exe",
            b"\\\\server\\share\\file.exe",
            b"//server/share",
            b"file:///C:/Windows/win.ini",
            b"file://server/share",
            b"ftp://example.com",
            b"steam://run/311210",
            b"ms-settings:",
            b"mailto:a@example.com",
            b"javascript:alert(1)",
            b"http:/example.com",
            b"http:\\\\example.com",
            b"https:example.com",
            b" https://example.com",
            b"httpx://example.com",
        ];
        for s in table {
            assert_eq!(
                err(s),
                OpenUrlClass::NotWeb,
                "{:?}",
                String::from_utf8_lossy(s)
            );
        }
    }

    #[test]
    fn refuses_malformed_web_links() {
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        let table: Vec<&[u8]> = vec![
            b"https://",
            b"https:///path",
            b"https://example.com\\..\\x",
            b"https://example.com/a b",
            b"https://example.com/\"x",
            b"https://example.com/'x",
            b"https://example.com/<x>",
            b"https://example.com/a^b",
            b"https://example.com/a|b",
            b"https://example.com/a`b",
            b"https://example.com/\xC3\xA9",
            b"https://example.com/\x7F",
            b"https://example.com/\t",
            b"https://user@example.com",
            b"https://user:pass@example.com/",
            b"https://localhost",
            b"https://.example.com",
            b"https://example.com.",
            b"https://-example.com",
            b"https://example.com-",
            b"https://example..com",
            b"https://exa_mple.com",
            b"https://[::1]/",
            b"https://example.com:",
            b"https://example.com:0",
            b"https://example.com:65536",
            b"https://example.com:123456",
            b"https://example.com:80a",
            b"https://example.com:80:80",
            long.as_bytes(),
        ];
        for s in table {
            assert_eq!(
                err(s),
                OpenUrlClass::Malformed,
                "{:?}",
                String::from_utf8_lossy(s)
            );
        }
    }

    #[test]
    fn the_length_limit_applies_after_the_upgrade() {
        let pad = |n: usize| "a".repeat(n);
        let base = "https://example.com/";
        let at_limit = format!("{base}{}", pad(MAX_URL_LEN - base.len()));
        assert_eq!(ok(&at_limit).url.len(), MAX_URL_LEN);
        let http = at_limit.replacen("https", "http", 1);
        assert_eq!(ok(&http).url, at_limit);
        let over = format!("http://example.com/{}", pad(MAX_URL_LEN - base.len() + 1));
        assert_eq!(over.len(), MAX_URL_LEN);
        assert_eq!(err(over.as_bytes()), OpenUrlClass::Malformed);
    }

    #[test]
    fn prompt_names_only_the_host() {
        let text = prompt_text("example.com");
        assert!(text.starts_with("A mod wants to open example.com in your browser. Open it?"));
        assert!(text.contains("60 seconds"));
        let w = ok("https://example.com/secret?token=1");
        assert!(!prompt_text(&w.host).contains("secret"));
    }

    #[test]
    fn class_names_are_fixed() {
        let names: Vec<_> = OpenUrlClass::VARIANTS.iter().map(|c| c.name()).collect();
        assert_eq!(
            names,
            [
                "open-url-missing",
                "open-url-not-web",
                "open-url-malformed",
                "open-url-declined"
            ]
        );
        for (i, c) in OpenUrlClass::VARIANTS.iter().enumerate() {
            assert_eq!(usize::from(c.code()), i);
        }
    }

    #[test]
    fn steam_033_is_stable_and_locked_enforce() {
        assert_eq!(OpenUrl::switch().id(), OpenUrl::ID);
        let sw = &registry::STEAM_033;
        assert_eq!(sw.stage(), Stage::Stable);
        assert_eq!(sw.lock(), Lock::Enforce);
        assert_eq!(sw.mode(), Mode::Enforce);
        assert!(
            sw.activity()
                .is_some_and(|a| core::ptr::eq(a, &crate::protections::activity::STEAM_033))
        );
        assert_eq!(OPEN_URL.target(), game_data::addr::LUA_ENGINE_OPEN_URL);
        assert!(Slot::protective(&OPEN_URL));
    }

    struct Fake {
        answer: Prompted,
        shell_ok: bool,
        sw: Switch,
        t: Recording,
        asked: RefCell<Vec<String>>,
        opened: RefCell<Vec<String>>,
        gated: RefCell<Vec<Option<OpenUrlClass>>>,
    }

    impl Fake {
        fn new(answer: Prompted, mode: Mode) -> Self {
            let sw = Switch::new("STEAM-033", Stage::Beta, Mode::Enforce, Lock::Free);
            let _ = sw.set(mode);
            let t = Recording::new();
            t.now.set(1);
            Fake {
                answer,
                shell_ok: true,
                sw,
                t,
                asked: RefCell::default(),
                opened: RefCell::default(),
                gated: RefCell::default(),
            }
        }
    }

    impl OpenUrlEnv for Fake {
        fn ask(&self, host: &str) -> Prompted {
            self.asked.borrow_mut().push(host.into());
            self.answer
        }
        fn open(&self, url: &str) -> bool {
            self.opened.borrow_mut().push(url.into());
            self.shell_ok
        }
        fn gate(&self, i: &OpenUrlInput) {
            self.gated.borrow_mut().push(i.refused);
            let _ = checked::<OpenUrl>(&self.sw, i, &self.t);
        }
    }

    const MODES: [Mode; 3] = [Mode::Off, Mode::Observe, Mode::Enforce];
    const ANSWERS: [Prompted; 4] = [
        Prompted::Answered(Answer::Allow),
        Prompted::Answered(Answer::Deny),
        Prompted::NoAnswer,
        Prompted::NotAsked,
    ];

    #[test]
    fn yes_opens_the_upgraded_link_after_asking_with_the_host() {
        for mode in MODES {
            let f = Fake::new(Prompted::Answered(Answer::Allow), mode);
            assert_eq!(handle(Some(b"http://example.com/a"), &f), Outcome::Opened);
            assert_eq!(*f.asked.borrow(), ["example.com"]);
            assert_eq!(*f.opened.borrow(), ["https://example.com/a"]);
            assert_eq!(*f.gated.borrow(), [None]);
        }
    }

    #[test]
    fn anything_but_yes_opens_nothing() {
        for mode in MODES {
            for answer in ANSWERS.into_iter().skip(1) {
                let f = Fake::new(answer, mode);
                assert_eq!(
                    handle(Some(b"https://example.com"), &f),
                    Outcome::Refused(OpenUrlClass::Declined),
                    "{mode:?} {answer:?}"
                );
                assert!(f.opened.borrow().is_empty());
                assert_eq!(*f.gated.borrow(), [Some(OpenUrlClass::Declined)]);
            }
        }
    }

    #[test]
    fn refused_classes_are_never_asked_or_opened_in_any_mode() {
        let inputs: [(Option<&[u8]>, OpenUrlClass); 4] = [
            (None, OpenUrlClass::Missing),
            (
                Some(b"C:\\Windows\\System32\\calc.exe"),
                OpenUrlClass::NotWeb,
            ),
            (Some(b"file:///C:/x"), OpenUrlClass::NotWeb),
            (Some(b"https://user@example.com"), OpenUrlClass::Malformed),
        ];
        for mode in MODES {
            for (arg, class) in inputs {
                let f = Fake::new(Prompted::Answered(Answer::Allow), mode);
                assert_eq!(handle(arg, &f), Outcome::Refused(class), "{mode:?}");
                assert!(f.asked.borrow().is_empty());
                assert!(f.opened.borrow().is_empty());
                assert_eq!(*f.gated.borrow(), [Some(class)]);
            }
        }
    }

    #[test]
    fn a_shell_failure_is_reported() {
        let mut f = Fake::new(Prompted::Answered(Answer::Allow), Mode::Enforce);
        f.shell_ok = false;
        assert_eq!(
            handle(Some(b"https://example.com"), &f),
            Outcome::OpenFailed
        );
    }

    #[test]
    fn the_log_line_carries_the_class_only() {
        let f = Fake::new(Prompted::Answered(Answer::Allow), Mode::Enforce);
        let _ = handle(Some(b"file:///C:/secret.txt"), &f);
        assert_eq!(
            f.t.lines(),
            ["protect: STEAM-033 enforce: blocked class=open-url-not-web (fired 1)"]
        );
        let f = Fake::new(Prompted::Answered(Answer::Allow), Mode::Off);
        let _ = handle(Some(b"file:///C:/secret.txt"), &f);
        assert!(f.t.lines().is_empty());
    }

    #[test]
    fn the_gate_blocks_every_refused_class() {
        for class in OpenUrlClass::VARIANTS {
            let i = OpenUrlInput {
                refused: Some(*class),
            };
            assert_eq!(
                checked::<OpenUrl>(&registry::STEAM_033, &i, &CountOnly).0,
                Decision::Block
            );
        }
        let i = OpenUrlInput { refused: None };
        assert_eq!(
            checked::<OpenUrl>(&registry::STEAM_033, &i, &CountOnly).0,
            Decision::Continue
        );
    }

    proptest! {
        #[test]
        fn validate_only_returns_safe_https(s in proptest::collection::vec(any::<u8>(), 0..600)) {
            if let Ok(w) = validate(Some(&s)) {
                prop_assert!(w.url.starts_with(HTTPS));
                prop_assert!(w.url.len() <= MAX_URL_LEN);
                prop_assert!(w.url.bytes().all(is_url_byte));
                prop_assert!(!w.url.contains('\\'));
                prop_assert!(is_plain_host(w.host.as_bytes()));
                prop_assert!(w.url[HTTPS.len()..].starts_with(&w.host));
            }
            prop_assert!(!s.contains(&b'\\') || validate(Some(&s)).is_err());
        }

        #[test]
        fn validate_on_near_valid_links(
            http in any::<bool>(),
            host in "[a-z0-9]{1,10}\\.[a-z]{2,5}",
            tail in "[ -~\\\\]{0,40}",
        ) {
            let scheme = if http { "http://" } else { "https://" };
            let s = format!("{scheme}{host}/{tail}");
            match validate(Some(s.as_bytes())) {
                Ok(w) => {
                    prop_assert_eq!(w.url, format!("https://{host}/{tail}"));
                    prop_assert_eq!(w.host, host);
                    prop_assert!(!tail.contains('\\'));
                }
                Err(c) => {
                    prop_assert_eq!(c, OpenUrlClass::Malformed);
                    prop_assert!(!tail.bytes().all(is_url_byte));
                }
            }
        }
    }
}
