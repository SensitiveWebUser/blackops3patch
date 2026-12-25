// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const TICK_MS: u32 = 2_000;
pub const ASK_TIMEOUT_MS: u32 = 3_000;
pub const MISSES_TO_DUMP: u32 = 4;
pub const PASS_GAP_MS: u32 = 1_000;
pub const STACK_BYTES: usize = 16 * 1024;
pub const FRAMES_MAX: usize = 24;
pub const TRIGGER_FILE: &str = "blackops3patch.threads";

#[derive(Default, Debug)]
pub struct Detector {
    misses: u32,
    dumped: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tick {
    Nothing,
    Dump,
    Recovered,
}

impl Detector {
    pub fn tick(&mut self, answered: bool) -> Tick {
        if answered {
            let was = self.dumped;
            *self = Self::default();
            return if was { Tick::Recovered } else { Tick::Nothing };
        }
        self.misses = self.misses.saturating_add(1);
        if !self.dumped && self.misses >= MISSES_TO_DUMP {
            self.dumped = true;
            return Tick::Dump;
        }
        Tick::Nothing
    }

    pub fn retry(&mut self) {
        self.dumped = false;
    }
}

#[derive(Clone, Debug)]
pub struct Image {
    pub tag: &'static str,
    pub base: usize,
    pub exec: Vec<(usize, usize)>,
}

use game_data::arxan::IMAGE_SCN_MEM_EXECUTE as SCN_MEM_EXECUTE;

impl Image {
    pub fn new(tag: &'static str, base: usize, sections: &[pe::Section]) -> Self {
        let exec = sections
            .iter()
            .filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0 && s.virtual_size != 0)
            .filter_map(|s| {
                let start = base.checked_add(s.virtual_address as usize)?;
                Some((start, start.checked_add(s.virtual_size as usize)?))
            })
            .collect();
        Self { tag, base, exec }
    }

    fn contains(&self, v: usize) -> bool {
        self.exec.iter().any(|&(s, e)| (s..e).contains(&v))
    }
}

pub fn locate(images: &[Image], v: u64) -> Option<(usize, usize)> {
    let v = usize::try_from(v).ok()?;
    images
        .iter()
        .enumerate()
        .find(|(_, i)| i.contains(v))
        .map(|(n, i)| (n, v.wrapping_sub(i.base)))
}

pub fn return_candidates(stack: &[u8], images: &[Image], max: usize) -> Vec<(usize, usize)> {
    let (words, _) = stack.as_chunks::<8>();
    words
        .iter()
        .filter_map(|w| locate(images, u64::from_le_bytes(*w)))
        .take(max)
        .collect()
}

pub struct Position<'a> {
    pub images: &'a [Image],
    pub image: usize,
    pub offset: usize,
}

impl core::fmt::Display for Position<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let tag = self.images.get(self.image).map_or("?", |i| i.tag);
        write!(f, "{tag}+{:#x}", self.offset)
    }
}

pub fn render(
    tid: u32,
    pass: u32,
    rip: &str,
    frames: &[(usize, usize)],
    images: &[Image],
) -> String {
    use core::fmt::Write;
    let mut s = String::with_capacity(64 + frames.len() * 16);
    let _ = write!(s, "hang: t{tid} pass {pass} at {rip} |");
    for &(image, offset) in frames {
        let at = Position {
            images,
            image,
            offset,
        };
        let _ = write!(s, " {at}");
    }
    s
}

#[cfg(all(windows, feature = "devdump"))]
pub use sys::start;

#[cfg(all(windows, feature = "devdump"))]
mod sys {
    use super::*;
    use core::ffi::c_void;

    use game_data::{MappedImage, Memory};
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        CONTEXT, CONTEXT_CONTROL_AMD64, GetThreadContext,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, Sleep, SuspendThread,
        THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, IsWindow, IsWindowVisible, SMTO_BLOCK,
        SendMessageTimeoutW, WM_NULL,
    };

    use crate::mem::ProbedMemory;
    use crate::state::{GAME, LIFECYCLE};

    pub fn start() {
        core::hint::black_box(contracts::files::HANG_MARKER);
        let spawned = std::thread::Builder::new()
            .name(String::from("blackops3patch-hang"))
            .spawn(run);
        if let Err(e) = spawned {
            logging::warn!("hang: watchdog thread not started ({e})");
        }
    }

    fn run() {
        let mut det = Detector::default();
        let mut window: Option<HWND> = None;
        let mut announced = false;
        let mut asked = false;
        let mut told = false;
        loop {
            // SAFETY: no preconditions.
            unsafe { Sleep(TICK_MS) };
            if !logging::enabled() {
                det = Detector::default();
                continue;
            }
            asked |= take_trigger();
            if asked {
                asked = !dump("asked for by the trigger file", &mut told);
            }
            // SAFETY: IsWindow accepts any value.
            if window.is_none_or(|w| unsafe { IsWindow(w) } == 0) {
                window = find_window();
                det = Detector::default();
                if window.is_some() && !announced {
                    announced = true;
                    logging::info!(
                        "hang: watchdog is watching the game window; create {TRIGGER_FILE} \
                         in the {} folder for a thread dump",
                        contracts::files::DATA_DIR
                    );
                }
            }
            let Some(w) = window else { continue };
            let answered = answers(w);
            told &= asked || !answered;
            match det.tick(answered) {
                Tick::Nothing => {}
                Tick::Recovered => logging::warn!("hang: the game window answers again"),
                Tick::Dump => {
                    if !dump("the game window has not answered for about 20 s", &mut told) {
                        det.retry();
                    }
                }
            }
        }
    }

    fn take_trigger() -> bool {
        crate::paths::known_data_dir()
            .is_some_and(|d| std::fs::remove_file(d.join(TRIGGER_FILE)).is_ok())
    }

    fn answers(w: HWND) -> bool {
        let mut result = 0usize;
        // SAFETY: a no-op message with a bounded wait; `result` is a local.
        unsafe {
            SendMessageTimeoutW(w, WM_NULL, 0, 0, SMTO_BLOCK, ASK_TIMEOUT_MS, &mut result) != 0
        }
    }

    fn find_window() -> Option<HWND> {
        unsafe extern "system" fn each(w: HWND, out: LPARAM) -> i32 {
            // SAFETY: `w` comes from EnumWindows.
            let ours = crate::front::is_this_process(w)
                && unsafe { IsWindowVisible(w) } != 0
                && unsafe { GetWindow(w, GW_OWNER) }.is_null();
            if ours {
                // SAFETY: `out` is the `Option<HWND>` passed below, alive for the whole call.
                unsafe { *(out as *mut Option<HWND>) = Some(w) };
                return 0;
            }
            TRUE
        }
        let mut found: Option<HWND> = None;
        // SAFETY: the callback writes only through the pointer to `found`.
        unsafe { EnumWindows(Some(each), &raw mut found as LPARAM) };
        found
    }

    fn images() -> Vec<Image> {
        let mut v = Vec::new();
        let mut add = |tag: &'static str, base: usize| {
            let src = MappedImage {
                mem: &ProbedMemory,
                base,
            };
            if let Ok(p) = pe::Pe::parse(&src, pe::Layout::Mapped) {
                v.push(Image::new(tag, base, p.sections()));
            }
        };
        if let Some(g) = GAME.get() {
            add("exe", g.base);
        }
        if let Some(b) = module_of(start as *const () as usize) {
            add("dll", b);
        }
        v
    }

    fn module_of(addr: usize) -> Option<usize> {
        let mut m = core::ptr::null_mut();
        // SAFETY: lookup by address without taking a reference; `m` is a local.
        let ok = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                addr as *const u16,
                &mut m,
            )
        };
        (ok != 0 && !m.is_null()).then_some(m as usize)
    }

    fn label(rip: u64, images: &[Image]) -> String {
        if let Some((image, offset)) = locate(images, rip) {
            return Position {
                images,
                image,
                offset,
            }
            .to_string();
        }
        let Some(base) = usize::try_from(rip).ok().and_then(module_of) else {
            return String::from("?");
        };
        let mut name = [0u16; 260];
        // SAFETY: `base` is a loaded module; `name` is a local buffer of its stated length.
        let n = unsafe { GetModuleFileNameW(base as *mut c_void, name.as_mut_ptr(), 260) };
        let path = String::from_utf16_lossy(name.get(..n as usize).unwrap_or_default());
        let file = path.rsplit(['\\', '/']).next().unwrap_or("?");
        format!("{file}+{:#x}", (rip as usize).wrapping_sub(base))
    }

    #[repr(C, align(16))]
    struct AlignedContext(CONTEXT);

    struct Snapshot {
        tid: u32,
        rip: u64,
        stack_len: usize,
    }

    fn thread_ids() -> Vec<u32> {
        let mut out = Vec::new();
        // SAFETY: a thread snapshot of the whole system, filtered to this process below.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        // SAFETY: no preconditions.
        let (pid, me) = unsafe { (GetCurrentProcessId(), GetCurrentThreadId()) };
        // SAFETY: a zeroed THREADENTRY32 with its size set, as the API requires.
        let mut e: THREADENTRY32 = unsafe { core::mem::zeroed() };
        e.dwSize = core::mem::size_of::<THREADENTRY32>() as u32;
        // SAFETY: `snap` is a live snapshot handle and `e` is initialised.
        let mut more = unsafe { Thread32First(snap, &mut e) } != 0;
        while more {
            if e.th32OwnerProcessID == pid && e.th32ThreadID != me {
                out.push(e.th32ThreadID);
            }
            // SAFETY: as above.
            more = unsafe { Thread32Next(snap, &mut e) } != 0;
        }
        // SAFETY: our own handle, closed once.
        unsafe { CloseHandle(snap) };
        out
    }

    /// Nothing is allocated or logged while the thread is suspended.
    fn snapshot(tid: u32, stack: &mut [u8; STACK_BYTES]) -> Option<Snapshot> {
        // SAFETY: opening a thread of this process by id; a stale id fails.
        let h = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                tid,
            )
        };
        if h.is_null() {
            return None;
        }
        let mut out = None;
        // SAFETY: `h` is a live thread handle with suspend rights.
        if unsafe { SuspendThread(h) } != u32::MAX {
            // SAFETY: CONTEXT is plain data; zeroed is a valid starting value.
            let mut aligned: AlignedContext = unsafe { core::mem::zeroed() };
            let ctx = &mut aligned.0;
            ctx.ContextFlags = CONTEXT_CONTROL_AMD64;
            // SAFETY: the thread is suspended and `ctx` is aligned and writable.
            if unsafe { GetThreadContext(h, ctx) } != 0 {
                let len = copy_stack(ctx.Rsp as usize, stack);
                out = Some(Snapshot {
                    tid,
                    rip: ctx.Rip,
                    stack_len: len,
                });
            }
            // SAFETY: balances the suspend above.
            unsafe { ResumeThread(h) };
        }
        // SAFETY: our own handle, closed once.
        unsafe { CloseHandle(h) };
        out
    }

    fn copy_stack(rsp: usize, stack: &mut [u8; STACK_BYTES]) -> usize {
        const PAGE: usize = 0x1000;
        let mut done = 0usize;
        while done < STACK_BYTES {
            let at = rsp.wrapping_add(done);
            let n = (PAGE - at % PAGE).min(STACK_BYTES - done);
            let Some(dst) = stack.get_mut(done..done + n) else {
                break;
            };
            if ProbedMemory.read(at, dst).is_err() {
                break;
            }
            done += n;
        }
        done
    }

    fn dump(why: &str, told: &mut bool) -> bool {
        let Some(_g) = LIFECYCLE.try_guard() else {
            if !core::mem::replace(told, true) {
                logging::warn!("hang: thread dump waits for the lifecycle lock, {why}");
            }
            return false;
        };
        *told = false;
        let images = images();
        let tids = thread_ids();
        logging::warn!("hang: thread dump, {why}; {} threads follow", tids.len());
        let mut stack = Box::new([0u8; STACK_BYTES]);
        let mut unread = 0usize;
        for pass in 1..=2u32 {
            for &tid in &tids {
                let Some(s) = snapshot(tid, &mut stack) else {
                    unread = unread.saturating_add(1);
                    continue;
                };
                let frames = return_candidates(
                    stack.get(..s.stack_len).unwrap_or_default(),
                    &images,
                    FRAMES_MAX,
                );
                let line = render(s.tid, pass, &label(s.rip, &images), &frames, &images);
                logging::warn!("{line}");
            }
            if pass == 1 {
                // SAFETY: no preconditions.
                unsafe { Sleep(PASS_GAP_MS) };
            }
        }
        logging::warn!("hang: end of thread dump, {unread} reads failed");
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::mpsc::channel;

        #[test]
        fn another_thread_is_read_through_an_aligned_context() {
            assert_eq!(core::mem::align_of::<AlignedContext>(), 16);
            let (send, tid) = channel();
            let (done, wait) = channel::<()>();
            let other = std::thread::spawn(move || {
                // SAFETY: no preconditions.
                send.send(unsafe { GetCurrentThreadId() }).unwrap();
                let _ = wait.recv();
            });
            let tid = tid.recv().unwrap();
            let s = snapshot(tid, &mut [0u8; STACK_BYTES]).expect("snapshot");
            drop(done);
            other.join().unwrap();
            assert_eq!(s.tid, tid);
            assert!(s.rip != 0 && s.stack_len != 0);
        }

        #[test]
        fn a_busy_lifecycle_lock_leaves_the_dump_undone() {
            let _held = LIFECYCLE.lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut told = false;
            let ran = std::thread::scope(|s| s.spawn(|| dump("test", &mut told)).join().unwrap());
            assert!(!ran);
            assert!(told);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(va: u32, size: u32, ch: u32) -> pe::Section {
        pe::Section {
            name: *b".text\0\0\0",
            virtual_address: va,
            virtual_size: size,
            raw_offset: 0,
            raw_size: 0,
            characteristics: ch,
        }
    }

    fn images() -> Vec<Image> {
        vec![
            Image::new(
                "exe",
                0x1_4000_0000,
                &[
                    section(0x1000, 0x1000, SCN_MEM_EXECUTE),
                    section(0x2000, 0x1000, 0x4000_0000),
                ],
            ),
            Image::new(
                "dll",
                0x7FF0_0000_0000,
                &[section(0x1000, 0x10, SCN_MEM_EXECUTE)],
            ),
        ]
    }

    #[test]
    fn dumps_once_after_enough_misses_and_rearms_on_an_answer() {
        let mut d = Detector::default();
        for _ in 1..MISSES_TO_DUMP {
            assert_eq!(d.tick(false), Tick::Nothing);
        }
        assert_eq!(d.tick(false), Tick::Dump);
        for _ in 0..10 {
            assert_eq!(d.tick(false), Tick::Nothing);
        }
        assert_eq!(d.tick(true), Tick::Recovered);
        assert_eq!(d.tick(true), Tick::Nothing);
        for _ in 1..MISSES_TO_DUMP {
            assert_eq!(d.tick(false), Tick::Nothing);
        }
        assert_eq!(d.tick(false), Tick::Dump);
    }

    #[test]
    fn a_dump_that_could_not_run_is_asked_for_again() {
        let mut d = Detector::default();
        for _ in 1..MISSES_TO_DUMP {
            assert_eq!(d.tick(false), Tick::Nothing);
        }
        for _ in 0..3 {
            assert_eq!(d.tick(false), Tick::Dump);
            d.retry();
        }
        assert_eq!(d.tick(false), Tick::Dump);
        assert_eq!(d.tick(false), Tick::Nothing);
    }

    #[test]
    fn an_answer_between_misses_resets_the_count() {
        let mut d = Detector::default();
        for _ in 0..3 {
            for _ in 1..MISSES_TO_DUMP {
                assert_eq!(d.tick(false), Tick::Nothing);
            }
            assert_eq!(d.tick(true), Tick::Nothing);
        }
    }

    #[test]
    fn only_executable_sections_match() {
        let i = images();
        assert_eq!(locate(&i, 0x1_4000_1000), Some((0, 0x1000)));
        assert_eq!(locate(&i, 0x1_4000_1FFF), Some((0, 0x1FFF)));
        assert_eq!(locate(&i, 0x1_4000_2000), None);
        assert_eq!(locate(&i, 0x1_4000_0FFF), None);
        assert_eq!(locate(&i, 0x7FF0_0000_100F), Some((1, 0x100F)));
        assert_eq!(locate(&i, 0x7FF0_0000_1010), None);
        assert_eq!(locate(&i, 0), None);
    }

    #[test]
    fn candidates_keep_stack_order_and_the_cap() {
        let i = images();
        let words: [u64; 5] = [
            0x1234,
            0x1_4000_1010,
            0x7FF0_0000_1004,
            0x1_4000_2010,
            0x1_4000_1020,
        ];
        let stack: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(
            return_candidates(&stack, &i, 10),
            vec![(0, 0x1010), (1, 0x1004), (0, 0x1020)]
        );
        assert_eq!(
            return_candidates(&stack, &i, 2),
            vec![(0, 0x1010), (1, 0x1004)]
        );
        assert_eq!(return_candidates(&stack[..15], &i, 10), vec![]);
    }

    #[test]
    fn line_names_thread_pass_position_and_frames() {
        let i = images();
        assert_eq!(
            render(588, 2, "ntdll.dll+0x9f", &[(0, 0x1010), (1, 0x1004)], &i),
            "hang: t588 pass 2 at ntdll.dll+0x9f | exe+0x1010 dll+0x1004"
        );
    }

    #[test]
    fn a_position_outside_the_image_list_is_unnamed() {
        let images = images();
        let at = |image| Position {
            images: &images,
            image,
            offset: 0x20,
        };
        assert_eq!(at(1).to_string(), "dll+0x20");
        assert_eq!(at(9).to_string(), "?+0x20");
    }
}
