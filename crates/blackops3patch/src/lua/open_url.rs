// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU64, Ordering};

use crate::hooks::Hook;
use crate::lua::LuaCFn;
use crate::protections::{
    Decision, Evidence, Protection, Switch, Telemetry, gate_each, input_class, registry,
};

pub const NO_RESULTS: i32 = 0;

pub const MAX_URL_LEN: usize = 512;

pub const HTTPS: &str = "https://";

pub const PAUSE_AFTER_NO_MS: u64 = 30_000;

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
        i.refused.map(Evidence::of)
    }
}

pub fn open_url_gate(i: &OpenUrlInput, t: &impl Telemetry) -> Decision {
    gate_each::<OpenUrl>(i, "script URL open", t)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WebUrl {
    pub url: String,
    pub host: String,
}

pub fn is_url_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'\\' | b'"' | b'\'' | b'<' | b'>' | b'^' | b'|' | b'`')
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
        && (1..=u32::from(u16::MAX))
            .contains(&p.iter().fold(0u32, |n, d| n * 10 + u32::from(d - b'0')))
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
    format!("A mod wants to open {host} in your browser. Open it?")
}

pub struct Pause(AtomicU64);

impl Default for Pause {
    fn default() -> Self {
        Self::new()
    }
}

impl Pause {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Whether links are asked about again: for a time after a refused one they are not.
    pub fn over(&self, now_ms: u64) -> bool {
        now_ms >= self.0.load(Ordering::Acquire)
    }

    pub fn begin(&self, now_ms: u64) {
        self.0
            .store(now_ms.saturating_add(PAUSE_AFTER_NO_MS), Ordering::Release);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Asking,
    NotAsked,
    Opened,
    OpenFailed,
    Refused(OpenUrlClass),
}

pub trait OpenUrlEnv {
    /// Has [`answer`] run for the link on another thread. False if the link is dropped.
    fn start(&self, web: WebUrl) -> bool;
    fn ask(&self, host: &str) -> bool;
    fn pause(&self);
    fn open(&self, url: &str) -> bool;
    fn gate(&self, i: &OpenUrlInput);
}

fn refuse(class: OpenUrlClass, env: &impl OpenUrlEnv) -> Outcome {
    env.gate(&OpenUrlInput {
        refused: Some(class),
    });
    Outcome::Refused(class)
}

/// One `Engine.OpenURL` call. Never waits for the player.
pub fn handle(arg: Option<&[u8]>, env: &impl OpenUrlEnv) -> Outcome {
    match validate(arg) {
        Err(class) => refuse(class, env),
        Ok(web) => {
            if env.start(web) {
                Outcome::Asking
            } else {
                Outcome::NotAsked
            }
        }
    }
}

/// Asks, then opens the link only after OK. The gate only logs: this holds in every mode.
pub fn answer(web: &WebUrl, env: &impl OpenUrlEnv) -> Outcome {
    if !env.ask(&web.host) {
        env.pause();
        return refuse(OpenUrlClass::Declined, env);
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
    use core::ffi::{CStr, c_void};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::front::wide;
    use crate::hooks::fn_at;
    use crate::lua::consent::live::start_link_question;
    use crate::lua::require_loaders::first_argument;
    use crate::net::live::now_ms;
    use crate::paths::proc_address;
    use crate::protections::LiveTelemetry;

    static PAUSE: Pause = Pause::new();

    struct Live;

    impl OpenUrlEnv for Live {
        fn start(&self, web: WebUrl) -> bool {
            start_link_question(
                || PAUSE.over(now_ms()),
                move || {
                    if answer(&web, &Live) == Outcome::OpenFailed {
                        logging::warn!(
                            "protect: STEAM-033: the browser could not be started for an approved link"
                        );
                    }
                },
            )
        }

        fn ask(&self, host: &str) -> bool {
            crate::report::ok_cancel(&prompt_text(host))
        }

        fn pause(&self) {
            PAUSE.begin(now_ms());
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
        // SAFETY: the game calls this hook with its own live `lua_State`.
        let arg = unsafe { first_argument(state) };
        let _ = handle(arg.map(CStr::to_bytes), &Live);
        NO_RESULTS
    }

    type ShellExecuteExWFn = unsafe extern "system" fn(*mut SHELLEXECUTEINFOW) -> i32;
    type CoInitializeExFn = unsafe extern "system" fn(*const c_void, u32) -> i32;
    type CoUninitializeFn = unsafe extern "system" fn();

    struct Com(CoUninitializeFn);

    impl Com {
        /// COM for this thread, until the result is dropped.
        fn start() -> Option<Self> {
            let init = proc_address(c"ole32.dll", c"CoInitializeEx");
            // SAFETY: `CoInitializeEx`'s signature.
            let init = unsafe { fn_at::<CoInitializeExFn>(init) }?;
            let end = proc_address(c"ole32.dll", c"CoUninitialize");
            // SAFETY: `CoUninitialize`'s signature.
            let end = unsafe { fn_at::<CoUninitializeFn>(end) }?;
            let mode = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
            // SAFETY: the reserved argument must be null.
            let started = unsafe { init(core::ptr::null(), mode as u32) } >= 0;
            started.then_some(Self(end))
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: `start` initialised COM on this thread, and this ends it once.
            unsafe { (self.0)() }
        }
    }

    /// Only for a thread of our own: it sets the thread's COM mode.
    fn shell_open(url: &str) -> bool {
        let f = proc_address(c"shell32.dll", c"ShellExecuteExW");
        // SAFETY: `ShellExecuteExW`'s signature.
        let Some(f) = (unsafe { fn_at::<ShellExecuteExWFn>(f) }) else {
            return false;
        };
        let _com = Com::start();
        let (verb, file) = (wide("open"), wide(url));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: a filled-in structure whose NUL-terminated strings outlive the call.
        unsafe { f(&mut info) != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::activity::ClassTable;
    use core::cell::{Cell, RefCell};
    use proptest::prelude::*;

    use crate::hooks::Slot;
    use crate::protections::recording::{Recording, switch};
    use crate::protections::{CountOnly, Mode, checked};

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
        assert_eq!(
            prompt_text("example.com"),
            "A mod wants to open example.com in your browser. Open it?"
        );
        let w = ok("https://example.com/secret?token=1");
        assert!(!prompt_text(&w.host).contains("secret"));
    }

    #[test]
    fn the_hook_is_protective_and_at_its_address() {
        assert_eq!(OPEN_URL.target(), game_data::addr::LUA_ENGINE_OPEN_URL);
        assert!(Slot::protective(&OPEN_URL));
    }

    struct Fake {
        says_ok: bool,
        slot_free: bool,
        shell_ok: bool,
        sw: Switch,
        t: Recording,
        started: RefCell<Vec<WebUrl>>,
        asked: RefCell<Vec<String>>,
        pauses: Cell<u32>,
        opened: RefCell<Vec<String>>,
        gated: RefCell<Vec<Option<OpenUrlClass>>>,
    }

    impl Fake {
        fn new(says_ok: bool, mode: Mode) -> Self {
            let t = Recording::new();
            t.now.set(1);
            Fake {
                says_ok,
                slot_free: true,
                shell_ok: true,
                sw: switch("STEAM-033", mode),
                t,
                started: RefCell::default(),
                asked: RefCell::default(),
                pauses: Cell::new(0),
                opened: RefCell::default(),
                gated: RefCell::default(),
            }
        }

        /// Runs the box's thread for the one link that was started.
        fn answered(&self) -> Outcome {
            let web = self.started.borrow_mut().pop().expect("a started link");
            assert!(self.started.borrow().is_empty());
            answer(&web, self)
        }
    }

    impl OpenUrlEnv for Fake {
        fn start(&self, web: WebUrl) -> bool {
            if self.slot_free {
                self.started.borrow_mut().push(web);
            }
            self.slot_free
        }
        fn ask(&self, host: &str) -> bool {
            self.asked.borrow_mut().push(host.into());
            self.says_ok
        }
        fn pause(&self) {
            self.pauses.set(self.pauses.get() + 1);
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

    #[test]
    fn a_link_is_only_asked_about_when_the_script_returns() {
        for mode in MODES {
            let f = Fake::new(true, mode);
            assert_eq!(handle(Some(b"http://example.com/a"), &f), Outcome::Asking);
            assert!(f.asked.borrow().is_empty());
            assert!(f.opened.borrow().is_empty());
            assert!(f.gated.borrow().is_empty());
        }
    }

    #[test]
    fn a_link_that_cannot_be_asked_about_is_dropped() {
        for mode in MODES {
            let mut f = Fake::new(true, mode);
            f.slot_free = false;
            for _ in 0..1000 {
                assert_eq!(handle(Some(b"https://example.com"), &f), Outcome::NotAsked);
            }
            assert!(f.asked.borrow().is_empty());
            assert!(f.opened.borrow().is_empty());
            assert!(f.gated.borrow().is_empty());
            assert!(f.t.lines().is_empty());
        }
    }

    #[test]
    fn the_pause_ends_after_its_time() {
        let p = Pause::new();
        assert!(p.over(0));
        p.begin(1_000);
        assert!(!p.over(1_000));
        assert!(!p.over(1_000 + PAUSE_AFTER_NO_MS - 1));
        assert!(p.over(1_000 + PAUSE_AFTER_NO_MS));
        p.begin(u64::MAX - 1);
        assert!(!p.over(u64::MAX - 1));
        assert!(p.over(u64::MAX));
    }

    #[test]
    fn ok_opens_the_upgraded_link_after_asking_with_the_host() {
        for mode in MODES {
            let f = Fake::new(true, mode);
            assert_eq!(handle(Some(b"http://example.com/a"), &f), Outcome::Asking);
            assert_eq!(f.answered(), Outcome::Opened);
            assert_eq!(*f.asked.borrow(), ["example.com"]);
            assert_eq!(*f.opened.borrow(), ["https://example.com/a"]);
            assert_eq!(*f.gated.borrow(), [None]);
            assert_eq!(f.pauses.get(), 0);
        }
    }

    #[test]
    fn anything_but_ok_opens_nothing_and_begins_the_pause() {
        for mode in MODES {
            let f = Fake::new(false, mode);
            assert_eq!(handle(Some(b"https://example.com"), &f), Outcome::Asking);
            assert_eq!(
                f.answered(),
                Outcome::Refused(OpenUrlClass::Declined),
                "{mode:?}"
            );
            assert!(f.opened.borrow().is_empty());
            assert_eq!(*f.gated.borrow(), [Some(OpenUrlClass::Declined)]);
            assert_eq!(f.pauses.get(), 1);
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
                let f = Fake::new(true, mode);
                assert_eq!(handle(arg, &f), Outcome::Refused(class), "{mode:?}");
                assert!(f.started.borrow().is_empty());
                assert!(f.asked.borrow().is_empty());
                assert!(f.opened.borrow().is_empty());
                assert_eq!(*f.gated.borrow(), [Some(class)]);
                assert_eq!(f.pauses.get(), 0);
            }
        }
    }

    #[test]
    fn a_shell_failure_is_reported() {
        let mut f = Fake::new(true, Mode::Enforce);
        f.shell_ok = false;
        assert_eq!(handle(Some(b"https://example.com"), &f), Outcome::Asking);
        assert_eq!(f.answered(), Outcome::OpenFailed);
    }

    #[test]
    fn the_log_line_carries_the_class_only() {
        let f = Fake::new(true, Mode::Enforce);
        let _ = handle(Some(b"file:///C:/secret.txt"), &f);
        assert_eq!(
            f.t.lines(),
            ["protect: STEAM-033 enforce: blocked class=open-url-not-web (fired 1)"]
        );
        let f = Fake::new(true, Mode::Off);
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
        fn validate_only_returns_safe_https(
            start in prop_oneof![
                3 => "(?i:https?)://([a-z0-9]{1,9}\\.[a-z]{2,5}|[a-z0-9.:@-]{1,30})".prop_map(String::into_bytes),
                1 => Just(Vec::new()),
            ],
            tail in prop_oneof![
                4 => "/[!-~]{0,20}".prop_map(String::into_bytes),
                2 => (MAX_URL_LEN - 50..MAX_URL_LEN + 2).prop_map(|n| vec![b'/'; n]),
                1 => proptest::collection::vec(any::<u8>(), 0..600),
            ],
        ) {
            let s = [start, tail].concat();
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
