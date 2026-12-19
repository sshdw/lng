//! Keyboard layouts, PostMessage switch, and the TSF activation sink.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicPtr, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{implement, IUnknown, Interface, GUID};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoW, LOCALE_SISO3166CTRYNAME, LOCALE_SISO639LANGNAME, LOCALE_SISO639LANGNAME2,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, ITfInputProcessorProfileActivationSink,
    ITfInputProcessorProfileActivationSink_Impl, ITfSource, ITfThreadMgr, TF_IPSINK_FLAG_ACTIVE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, KillTimer, PostMessageW, SetTimer, WM_APP,
    WM_INPUTLANGCHANGEREQUEST,
};

use crate::focus_track;
use crate::layout_codes::{self, LayoutIn};
use crate::present::{self, PillLabel};
use crate::tray;

pub const WM_APP_LAYOUT: u32 = WM_APP + 3;

// Faster fallback detection while the exact foreground input witness lives.
// Keep the independent 45 ms validation window; do not accelerate by
// trusting one TSF event or one possibly stale HKL.
const SAMPLE_MS: u32 = 24;
const STABLE_FOR: Duration = Duration::from_millis(45);
const CLICK_GRACE: Duration = Duration::from_millis(480);

/// Captured together on the UI thread; a reused HWND is not a reused focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusOwner {
    pub(crate) hwnd: isize,
    pub(crate) epoch: u64,
}

impl FocusOwner {
    pub(crate) fn window(self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InputTarget {
    pub(crate) focus: isize,
    pub(crate) thread: u32,
}

struct Saved {
    owner: FocusOwner,
    input: Option<InputTarget>,
    pills: Vec<PillLabel>,
    active: usize,
    displayed: isize,
    sync: LayoutSync,
}

#[derive(Clone, Copy)]
struct Optimistic {
    until: Instant,
    previous: Option<u32>,
    requested: u32,
    superseded: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct LayoutSync {
    observed: Option<u32>,
    pending: Option<Optimistic>,
    candidate: Option<(u32, Instant)>,
}

#[derive(Debug, PartialEq, Eq)]
enum LayoutEvent {
    Unchanged,
    Confirmed,
    Baseline,
    External,
    Reverted,
}

impl LayoutSync {
    fn request(&mut self, requested: u32, actual: Option<u32>, now: Instant) {
        self.pending = Some(Optimistic {
            until: now + CLICK_GRACE,
            previous: actual.or(self.observed),
            superseded: self.pending.map(|old| old.requested),
            requested,
        });
        self.candidate = None;
    }

    fn observe(&mut self, actual: Option<u32>, now: Instant) -> LayoutEvent {
        let Some(actual) = actual else {
            // A missing result is not a different layout. In particular, do
            // not invent a new active segment when the target loses the input queue.
            self.candidate = None;
            return LayoutEvent::Unchanged;
        };
        let pending = self.pending;
        if let Some(request) = pending {
            if now < request.until && request.superseded.is_some() &&
                (request.superseded == Some(actual)
                    || (actual == request.requested && request.previous == Some(actual))) {
                // A -> B -> A: the first A can predate both queued requests,
                // and a later B can be the first request finally being handled.
                self.candidate = None;
                return LayoutEvent::Unchanged;
            }
            if actual == request.requested {
                self.observed = Some(actual);
                self.pending = None;
                self.candidate = None;
                return LayoutEvent::Confirmed;
            }
            if now < request.until && (request.previous.is_none() || request.previous == Some(actual)) {
                self.candidate = None;
                return LayoutEvent::Unchanged;
            }
        } else if self.observed == Some(actual) {
            self.candidate = None;
            return LayoutEvent::Unchanged;
        }

        // A TSF burst and a timer can both sample before the foreground
        // thread settles. Require an independently spaced matching read.
        match self.candidate {
            Some((candidate, since)) if candidate == actual => {
                if now.saturating_duration_since(since) < STABLE_FOR {
                    return LayoutEvent::Unchanged;
                }
            }
            _ => {
                self.candidate = Some((actual, now));
                return LayoutEvent::Unchanged;
            }
        }

        let previous = self.observed.replace(actual);
        self.pending = None;
        self.candidate = None;
        if pending.is_some_and(|request| request.previous.is_none() || request.previous == Some(actual)) {
            LayoutEvent::Reverted
        } else if previous.is_none() && pending.is_none() {
            LayoutEvent::Baseline
        } else {
            LayoutEvent::External
        }
    }
}

struct TsfHold {
    manager: ITfThreadMgr,
    source: ITfSource,
    sink: ITfInputProcessorProfileActivationSink,
    cookie: u32,
}

static TARGET: AtomicIsize = AtomicIsize::new(0);
static LAYOUTS: Mutex<Option<Saved>> = Mutex::new(None);
static TSF: AtomicPtr<TsfHold> = AtomicPtr::new(std::ptr::null_mut());

pub fn remember_target(hwnd: HWND) {
    if TARGET.swap(hwnd.0 as isize, Ordering::AcqRel) != hwnd.0 as isize {
        if let Ok(mut saved) = LAYOUTS.lock() {
            *saved = None;
        }
    }
}

pub fn target_hwnd() -> HWND {
    HWND(TARGET.load(Ordering::Acquire) as *mut c_void)
}

/// The current classified text focus, read only from the UI thread.
pub fn active_owner() -> Option<FocusOwner> {
    let epoch = focus_track::text_focus_epoch()?;
    let hwnd = TARGET.load(Ordering::Acquire);
    (hwnd != 0).then_some(FocusOwner { hwnd, epoch })
}

pub fn on_applied_focus() -> bool {
    let Some(owner) = active_owner().filter(|owner| window_alive(owner.window())) else {
        present::hide();
        return false;
    };
    let input = current_input(owner);
    let actual = input.and_then(read_layout);
    let Some(list) = keyboard_list() else {
        if let Ok(mut saved) = LAYOUTS.lock() {
            *saved = None;
        }
        present::hide();
        return false;
    };

    let Ok(mut stored) = LAYOUTS.lock() else {
        return false;
    };
    // Duplicate focus events can precede the app handling a layout request.
    // Move the layout state to the new paint epoch only for the same native
    // focus window/thread, never the old frame or its hit snapshot.
    let (display, sync) = initial_layout(owner, input, actual, stored.as_ref());
    let Some(saved) = layout_snapshot(owner, input, list, display, sync) else {
        return false;
    };
    let (pills, index) = (saved.pills.clone(), saved.active);
    *stored = Some(saved);
    drop(stored);
    present::set_labels(owner, pills, index);
    true
}

fn initial_layout(
    owner: FocusOwner,
    input: Option<InputTarget>,
    actual: Option<HKL>,
    saved: Option<&Saved>,
) -> (Option<HKL>, LayoutSync) {
    if let Some(old) = saved.filter(|s| s.owner.hwnd == owner.hwnd && input.is_some() && input == s.input) {
        (Some(hkl_from_full(old.displayed)), old.sync)
    } else {
        (actual, LayoutSync { observed: actual.map(hkl_low), ..LayoutSync::default() })
    }
}

pub fn start_watching() {
    let tray = tray::TRAY_HWND.load(Ordering::Acquire);
    if !tray.is_null() {
        unsafe { SetTimer(Some(HWND(tray)), tray::TIMER_LAYOUT as usize, SAMPLE_MS, None) };
    }
}

pub fn stop_watching() {
    let tray = tray::TRAY_HWND.load(Ordering::Acquire);
    if !tray.is_null() {
        let _ = unsafe { KillTimer(Some(HWND(tray)), tray::TIMER_LAYOUT as usize) };
    }
}

fn observation_matches(saved: &Saved, owner: FocusOwner, input: InputTarget) -> bool {
    saved.owner.hwnd == owner.hwnd && saved.input.is_none_or(|seen| seen == input)
}

pub fn on_layout_msg() {
    let Some(owner) = focus_track::observation_owner() else {
        return;
    };
    let Some(input) = current_input(owner) else {
        return;
    };
    let actual = read_layout(input);
    let Ok(mut stored) = LAYOUTS.lock() else {
        return;
    };
    // Native focus can move before the corresponding WinEvent is drained.
    // Do not sample a different HWND/thread against an older caret generation.
    // None is only possible when the initial focus query was unavailable;
    // bind it as a fresh baseline, never an external-layout event.
    let Some(saved) = stored.as_mut().filter(|s| observation_matches(s, owner, input)) else {
        return;
    };
    let unbound = saved.input.is_none();
    let mut sync = saved.sync;
    let event = sync.observe(actual.map(hkl_low), Instant::now());
    if matches!(event, LayoutEvent::Unchanged | LayoutEvent::Confirmed) {
        saved.sync = sync;
        return;
    }
    let Some(updated) = keyboard_list()
        .and_then(|list| layout_snapshot(owner, Some(input), list, actual, sync))
    else {
        return;
    };
    let (pills, index) = (updated.pills.clone(), updated.active);
    if Some(owner) != focus_track::observation_owner() || current_input(owner) != Some(input) {
        return;
    }
    *stored = Some(updated);
    drop(stored);
    if active_owner() == Some(owner) { present::set_labels(owner, pills, index); }
    if event == LayoutEvent::External && !unbound {
        focus_track::reveal_after_layout(owner, HWND(input.focus as *mut c_void));
    }
}

pub fn request(owner: FocusOwner, hkl: isize) {
    let target = owner.window();
    if Some(owner) != active_owner() || !window_alive(target) {
        return;
    }
    let Some(input) = current_input(owner) else {
        return;
    };
    let Some(installed) = keyboard_list() else {
        return;
    };
    if !installed.iter().any(|item| hkl_full(*item) == hkl) {
        return;
    }
    let actual = read_layout(input).map(hkl_low);
    let Ok(mut stored) = LAYOUTS.lock() else {
        return;
    };
    let Some(saved) = stored.as_mut().filter(|s| s.input == Some(input)) else {
        return;
    };
    let Some(index) = apply_click(saved, owner, hkl, actual, Instant::now(), || {
        current_input(owner) == Some(input)
            && unsafe {
                PostMessageW(Some(target), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl))
                    .is_ok()
            }
    }) else {
        return;
    };
    let pills = saved.pills.clone();
    drop(stored);
    // A manual pill click/drag switch is not an automatic correction: clear
    // any verified-edit cue instead of creating one. Automatic edits request
    // layout directly in auto_edit and never pass through this manual path;
    // LayoutSync still observes their real HKL as an External change.
    present::clear_edit_cue();
    present::set_labels(owner, pills, index);
}

pub fn advise() {
    let Ok(hold) = (unsafe { try_advise() }) else {
        return;
    };
    let previous = TSF.swap(Box::into_raw(Box::new(hold)), Ordering::AcqRel);
    if !previous.is_null() {
        release_hold(previous);
    }
}

pub fn unadvise() {
    let previous = TSF.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !previous.is_null() {
        release_hold(previous);
    }
}

fn layout_snapshot(
    owner: FocusOwner,
    input: Option<InputTarget>,
    mut list: Vec<HKL>,
    display: Option<HKL>,
    sync: LayoutSync,
) -> Option<Saved> {
    let installed_count = list.len();
    if installed_count == 0 {
        return None;
    }
    let index = match display {
        Some(hkl) => {
            let low = hkl_low(hkl);
            if let Some(index) = list.iter().position(|item| hkl_low(*item) == low) {
                index
            } else {
                list.push(hkl);
                list.len() - 1
            }
        }
        None => 0,
    };
    Some(Saved {
        owner,
        input,
        pills: pills_for(&list, installed_count),
        active: index,
        displayed: hkl_full(list[index]),
        sync,
    })
}

fn apply_click(
    saved: &mut Saved,
    owner: FocusOwner,
    hkl: isize,
    actual: Option<u32>,
    now: Instant,
    post: impl FnOnce() -> bool,
) -> Option<usize> {
    let index = clickable_index(saved, owner, hkl)?;
    // A quick click back can be intentional while the previous request is
    // still queued. Post it behind that request even if the OS has not moved.
    if (actual == Some(hkl as u32) && saved.sync.pending.is_none()) || !post() {
        return None;
    }
    saved.sync.request(hkl as u32, actual, now);
    saved.active = index;
    saved.displayed = hkl;
    Some(index)
}

fn clickable_index(saved: &Saved, owner: FocusOwner, hkl: isize) -> Option<usize> {
    if owner != saved.owner || hkl == 0 {
        return None;
    }
    let index = saved.pills.iter().position(|pill| pill.request_hkl == Some(hkl))?;
    layout_codes::click_target(index, saved.active)
}

fn keyboard_list() -> Option<Vec<HKL>> {
    let count = unsafe { GetKeyboardLayoutList(None) };
    if count <= 0 {
        return None;
    }
    let mut list = vec![HKL::default(); count as usize];
    let written = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    if written <= 0 {
        return None;
    }
    let count = (written as usize).min(list.len());
    list.truncate(count);
    list.retain(|hkl| !hkl.0.is_null());
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

pub(crate) fn active_input(owner: FocusOwner) -> Option<InputTarget> {
    (active_owner() == Some(owner)).then(|| current_input(owner)).flatten()
}

fn current_input(owner: FocusOwner) -> Option<InputTarget> {
    let focus = focus_track::foreground_input(owner.window())?;
    let thread = unsafe { GetWindowThreadProcessId(focus, None) };
    (thread != 0).then_some(InputTarget { focus: focus.0 as isize, thread })
}

fn read_layout(input: InputTarget) -> Option<HKL> {
    let hkl = unsafe { GetKeyboardLayout(input.thread) };
    (!hkl.0.is_null()).then_some(hkl)
}

/// Live language id for the window's owning thread: the low 16 bits of
/// `GetKeyboardLayout` (e.g. 0x0409 EN, 0x0419 RU, 0x043F KZ), returned
/// consistently as low-16-in-u32. Confirmation/cue gates compare the same
/// low-word convention. Does not touch `LayoutSync`'s manual click state.
pub(crate) fn current_layout_for_window(input: HWND) -> Option<u32> {
    let thread = unsafe { GetWindowThreadProcessId(input, None) };
    if thread == 0 {
        return None;
    }
    let hkl = unsafe { GetKeyboardLayout(thread) };
    (!hkl.0.is_null()).then(|| hkl_low(hkl) & 0xFFFF)
}

fn pills_for(list: &[HKL], installed_count: usize) -> Vec<PillLabel> {
    let inputs: Vec<LayoutIn> = list
        .iter()
        .map(|hkl| {
            let lang = hkl_lang(*hkl);
            LayoutIn {
                hkl_low: hkl_low(*hkl),
                lang,
                iso639: iso639(lang),
                iso3166: iso3166(lang),
            }
        })
        .collect();
    layout_codes::assign_labels(&inputs)
        .into_iter()
        .enumerate()
        .map(|(index, label)| {
            debug_assert_eq!(label.hkl_low, hkl_low(list[index]));
            PillLabel {
                text: label.text,
                // An appended GetKeyboardLayout result is just for display.
                request_hkl: (index < installed_count).then(|| hkl_full(list[index])),
            }
        })
        .collect()
}

fn iso639(lang: u16) -> Option<String> {
    let locale = lang as u32;
    match locale_string(locale, LOCALE_SISO639LANGNAME) {
        Some(value) => Some(value),
        None => locale_string(locale, LOCALE_SISO639LANGNAME2),
    }
}

fn iso3166(lang: u16) -> Option<String> {
    locale_string(lang as u32, LOCALE_SISO3166CTRYNAME)
}

fn locale_string(locale: u32, kind: u32) -> Option<String> {
    let mut buf = [0u16; 32];
    let written = unsafe { GetLocaleInfoW(locale, kind, Some(&mut buf)) };
    if written <= 1 {
        return None;
    }
    let count = (written as usize - 1).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..count]);
    let text = text.trim_end_matches('\0').trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn hkl_low(hkl: HKL) -> u32 {
    hkl.0 as usize as u32
}

fn hkl_lang(hkl: HKL) -> u16 {
    (hkl_low(hkl) & 0xFFFF) as u16
}

fn hkl_full(hkl: HKL) -> isize {
    hkl.0 as isize
}

fn hkl_from_full(value: isize) -> HKL {
    HKL(value as *mut c_void)
}

fn window_alive(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

unsafe fn try_advise() -> windows::core::Result<TsfHold> {
    unsafe {
        let manager: ITfThreadMgr = CoCreateInstance(
            &CLSID_TF_ThreadMgr,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )?;
        let source: ITfSource = manager.cast()?;
        let sink: ITfInputProcessorProfileActivationSink = ProfileSink.into();
        let unknown: IUnknown = sink.cast()?;
        manager.Activate()?;
        let cookie = match source.AdviseSink(&ITfInputProcessorProfileActivationSink::IID, &unknown) {
            Ok(cookie) => cookie,
            Err(err) => {
                let _ = manager.Deactivate();
                return Err(err);
            }
        };
        Ok(TsfHold { manager, source, sink, cookie })
    }
}

fn release_hold(ptr: *mut TsfHold) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let hold = Box::from_raw(ptr);
        let TsfHold { manager, source, sink, cookie } = *hold;
        let _ = source.UnadviseSink(cookie);
        let _ = manager.Deactivate();
        drop(sink);
    }
}

fn post_layout() {
    let raw = tray::TRAY_HWND.load(Ordering::Acquire);
    if raw.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(raw)), WM_APP_LAYOUT, WPARAM(0), LPARAM(0));
    }
}

#[implement(ITfInputProcessorProfileActivationSink)]
struct ProfileSink;

impl ITfInputProcessorProfileActivationSink_Impl for ProfileSink_Impl {
    fn OnActivated(
        &self,
        _profile_type: u32,
        _lang: u16,
        _class_id: *const GUID,
        _catalog: *const GUID,
        _profile: *const GUID,
        _hkl: HKL,
        flags: u32,
    ) -> windows::core::Result<()> {
        if flags & TF_IPSINK_FLAG_ACTIVE != 0 {
            post_layout();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_tsf_burst_and_poll_resolve_a_real_external_switch() {
        let now = Instant::now();
        let mut sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        assert_eq!(sync.observe(Some(2), now), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(2), now), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(1), now + STABLE_FOR), LayoutEvent::Unchanged);
        let poll = now + Duration::from_millis(u64::from(SAMPLE_MS));
        assert_eq!(sync.observe(Some(3), poll), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(3), poll + STABLE_FOR), LayoutEvent::External);
        assert_eq!(sync.observe(Some(3), poll + STABLE_FOR), LayoutEvent::Unchanged);
    }

    #[test]
    fn focused_external_change_starts_motion_on_the_first_stable_faster_sample() {
        let now = Instant::now();
        let step = Duration::from_millis(u64::from(SAMPLE_MS));
        let owner = FocusOwner { hwnd: 10, epoch: 7 };
        let input = InputTarget { focus: 11, thread: 12 };
        let sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        let mut saved = layout_snapshot(owner, Some(input), vec![hkl(1), hkl(2), hkl(3)], Some(hkl(1)), sync).unwrap();
        assert!(observation_matches(&saved, owner, input));
        assert!(!observation_matches(&saved, FocusOwner { hwnd: 42, ..owner }, input));
        assert!(!observation_matches(&saved, owner, InputTarget { focus: 13, ..input }));
        assert!(!observation_matches(&saved, owner, InputTarget { thread: 14, ..input }));
        // An isolated stale report and a missing sample cannot start motion.
        assert_eq!(saved.sync.observe(Some(3), now), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(None, now + step), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(1), now + step * 2), LayoutEvent::Unchanged);
        let switched = now + step * 2; // OS changes just after that last read
        assert_eq!(saved.sync.observe(Some(2), switched + step), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(2), switched + step * 2), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(2), switched + step * 3), LayoutEvent::External);
        assert!(step * 3 <= Duration::from_millis(72));
        assert!(step * 2 >= STABLE_FOR && step < STABLE_FOR);
        assert_eq!(saved.sync.observed, Some(2));
    }

    #[test]
    fn successful_click_waits_out_old_layout_and_never_flashes_back_on_one_stale_read() {
        let now = Instant::now();
        let mut sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        sync.request(2, Some(1), now);
        assert_eq!(sync.observe(Some(1), now + Duration::from_millis(170)), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(None, now + Duration::from_millis(240)), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(2), now + Duration::from_millis(320)), LayoutEvent::Confirmed);
        assert_eq!(sync.observe(Some(1), now + Duration::from_millis(390)), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(2), now + Duration::from_millis(470)), LayoutEvent::Unchanged);
        assert_eq!(sync.observed, Some(2));
        assert!(sync.pending.is_none());
    }

    #[test]
    fn ignored_click_settles_once_and_external_third_layout_is_not_suppressed() {
        let now = Instant::now();
        let mut sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        sync.request(2, Some(1), now);
        let end = now + CLICK_GRACE;
        assert_eq!(sync.observe(None, end), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(1), end), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(1), end + STABLE_FOR), LayoutEvent::Reverted);
        assert_eq!(sync.observe(Some(1), end + STABLE_FOR), LayoutEvent::Unchanged);
        sync.request(2, Some(1), end);
        assert_eq!(sync.observe(Some(3), end), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(3), end + STABLE_FOR), LayoutEvent::External);
        assert_eq!(sync.observed, Some(3));
        assert!(sync.pending.is_none());
    }

    #[test]
    fn duplicate_focus_carries_click_only_for_the_same_native_input_target() {
        let first = FocusOwner { hwnd: 10, epoch: 1 };
        let next = FocusOwner { epoch: 2, ..first };
        let input = InputTarget { focus: 11, thread: 12 };
        let mut sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        sync.request(2, Some(1), Instant::now());
        let saved = layout_snapshot(first, Some(input), vec![hkl(1), hkl(2)], Some(hkl(2)), sync).unwrap();
        let (display, state) = initial_layout(next, Some(input), Some(hkl(1)), Some(&saved));
        assert_eq!(display.map(hkl_low), Some(2));
        assert!(state.pending.is_some());

        for changed in [None, Some(InputTarget { focus: 13, ..input }), Some(InputTarget { thread: 13, ..input })] {
            let (display, state) = initial_layout(next, changed, Some(hkl(1)), Some(&saved));
            assert_eq!(display.map(hkl_low), Some(1));
            assert!(state.pending.is_none());
        }
    }

    #[test]
    fn click_moves_only_after_post_and_rapid_back_click_keeps_the_latest_intent() {
        let now = Instant::now();
        let owner = FocusOwner { hwnd: 10, epoch: 1 };
        let sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        let mut saved = layout_snapshot(owner, None, vec![hkl(1), hkl(2)], Some(hkl(1)), sync).unwrap();
        assert_eq!(apply_click(&mut saved, owner, 2, Some(1), now, || false), None);
        assert_eq!(saved.active, 0);
        assert!(saved.sync.pending.is_none());
        let mut deliveries = 0;
        let mut post = || { deliveries += 1; true };
        assert_eq!(apply_click(&mut saved, owner, 2, Some(1), now, &mut post), Some(1));
        assert_eq!(apply_click(&mut saved, owner, 1, Some(1), now, &mut post), Some(0));
        assert_eq!(apply_click(&mut saved, owner, 1, Some(1), now, &mut post), None);
        assert_eq!(deliveries, 2);
        assert_eq!(saved.sync.observe(Some(1), now), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(2), now + STABLE_FOR), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(2), now + STABLE_FOR * 3), LayoutEvent::Unchanged);
        assert_eq!(saved.sync.observe(Some(1), now + CLICK_GRACE), LayoutEvent::Confirmed);
        assert_eq!(saved.sync.observed, Some(1));
    }

    #[test]
    fn same_generation_reauthorization_publishes_layout_observed_while_hidden() {
        let owner = FocusOwner { hwnd: 10, epoch: 7 };
        let input = Some(InputTarget { focus: 11, thread: 12 });
        let list = vec![hkl(1), hkl(2)];
        let now = Instant::now();
        let mut sync = LayoutSync { observed: Some(1), ..LayoutSync::default() };
        let first_paint = layout_snapshot(owner, input, list.clone(), Some(hkl(1)), sync).unwrap();
        assert_eq!((first_paint.active, clickable_index(&first_paint, owner, 2)), (0, Some(1)));
        assert!(!focus_track::labels_need_refresh(false, owner.epoch, owner.epoch));

        // V_MAYBE dismisses a frame but retains its exact native layout witness.
        assert_eq!(sync.observe(Some(2), now), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(2), now + STABLE_FOR), LayoutEvent::External);
        let observed_hidden = layout_snapshot(owner, input, list.clone(), Some(hkl(2)), sync).unwrap();
        assert!(focus_track::labels_need_refresh(true, owner.epoch, owner.epoch));
        // Re-authorization prefers the confirmed store, not a new stale sample.
        let (display, sync) = initial_layout(owner, input, Some(hkl(1)), Some(&observed_hidden));
        let new_paint = layout_snapshot(owner, input, list, display, sync).unwrap();
        assert_eq!(new_paint.owner, owner);
        assert_eq!((new_paint.displayed, new_paint.active), (2, 1));
        assert_eq!(new_paint.pills[new_paint.active].request_hkl, Some(2));
        assert_eq!(clickable_index(&new_paint, owner, 2), None); // active
        assert_eq!(clickable_index(&new_paint, owner, 1), Some(0)); // now selectable
    }

    #[test]
    fn first_read_after_missing_input_is_baseline_not_external_change() {
        let now = Instant::now();
        let mut sync = LayoutSync::default();
        assert_eq!(sync.observe(None, now), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(1), now), LayoutEvent::Unchanged);
        assert_eq!(sync.observe(Some(1), now + STABLE_FOR), LayoutEvent::Baseline);
    }

    #[test]
    fn pill_click_rejects_an_old_owner_active_segment_and_unknown_layout() {
        let owner = FocusOwner { hwnd: 10, epoch: 3 };
        let saved = layout_snapshot(owner, None, vec![hkl(0x0409), hkl(0x0419)], None, LayoutSync::default()).unwrap();
        assert_eq!(clickable_index(&saved, owner, 0x0419), Some(1));
        assert_eq!(clickable_index(&saved, FocusOwner { hwnd: 11, ..owner }, 0x0419), None);
        assert_eq!(clickable_index(&saved, FocusOwner { epoch: 4, ..owner }, 0x0419), None);
        assert_eq!(clickable_index(&saved, owner, 0x0409), None);
        assert_eq!(clickable_index(&saved, owner, 0x043F), None);
    }

    #[test]
    fn unlisted_active_layout_is_display_only_even_after_an_optimistic_move() {
        let owner = FocusOwner { hwnd: 10, epoch: 3 };
        let mut saved =
            layout_snapshot(owner, None, vec![hkl(0x0409), hkl(0x0419)], Some(hkl(0x043F)), LayoutSync::default()).unwrap();
        assert_eq!(saved.pills.len(), 3);
        assert_eq!(saved.active, 2);
        assert_eq!(saved.displayed, 0x043F);
        assert!(!saved.pills[2].text.is_empty());
        assert_eq!(saved.pills[2].request_hkl, None);

        saved.active = clickable_index(&saved, owner, 0x0419).unwrap();
        saved.displayed = 0x0419;
        assert_eq!(saved.active, 1);
        assert_eq!(clickable_index(&saved, owner, 0x043F), None);
        assert_eq!(clickable_index(&saved, owner, 0x0409), Some(0));

        // It becomes a valid destination only when the OS actually lists it.
        let listed = layout_snapshot(owner, None, vec![hkl(0x0419), hkl(0x043F)], Some(hkl(0x0419)), LayoutSync::default())
            .unwrap();
        assert_eq!(clickable_index(&listed, owner, 0x043F), Some(1));
    }

    fn hkl(value: usize) -> HKL {
        HKL(value as *mut c_void)
    }
}
