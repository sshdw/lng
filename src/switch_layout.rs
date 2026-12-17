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
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileActivationSink,
    ITfInputProcessorProfileActivationSink_Impl, ITfInputProcessorProfileMgr, ITfSource,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, PostMessageW, WM_APP, WM_INPUTLANGCHANGEREQUEST,
};

use crate::focus_track;
use crate::layout_codes::{self, LayoutIn};
use crate::present::{self, PillLabel};
use crate::tray;

pub const WM_APP_LAYOUT: u32 = WM_APP + 3;

const MOVE_MS: u64 = 160;

/// Captured together on the UI thread; a reused HWND is not a reused focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusOwner {
    pub(crate) hwnd: isize,
    pub(crate) epoch: u64,
}

impl FocusOwner {
    fn window(self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }
}

struct Saved {
    owner: FocusOwner,
    pills: Vec<PillLabel>,
    active: usize,
    active_low: u32,
}

struct Optimistic {
    until: Instant,
    previous: u32,
    requested: u32,
}

struct TsfHold {
    source: ITfSource,
    sink: ITfInputProcessorProfileActivationSink,
    cookie: u32,
}

static TARGET: AtomicIsize = AtomicIsize::new(0);
static LAYOUTS: Mutex<Option<Saved>> = Mutex::new(None);
static OPT: Mutex<Option<Optimistic>> = Mutex::new(None);
static TSF: AtomicPtr<TsfHold> = AtomicPtr::new(std::ptr::null_mut());

pub fn remember_target(hwnd: HWND) {
    TARGET.store(hwnd.0 as isize, Ordering::Release);
    if let Ok(mut optimistic) = OPT.lock() {
        *optimistic = None;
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
    publish(owner, keyboard_list(), active_hkl(owner.window()))
}

pub fn on_layout_msg() {
    let target = target_hwnd();
    if target.0.is_null() || !window_alive(target) {
        present::hide();
        return;
    }
    let list = keyboard_list();
    let active = active_hkl(target);
    if let Ok(mut optimistic) = OPT.lock() {
        if defer_previous(&mut optimistic, active.map(hkl_low), Instant::now()) {
            return;
        }
    }
    if let Some(owner) = active_owner().filter(|owner| owner.window() == target) {
        let _ = publish(owner, list, active);
    }
}

pub fn settle_optimistic() {
    let settled = OPT.lock().ok().is_some_and(|mut pending| {
        if pending.as_ref().is_some_and(|p| Instant::now() >= p.until) {
            *pending = None;
            true
        } else {
            false
        }
    });
    // No extra timer: make a single authoritative read at the end of the
    // capsule's existing animated move if TSF has not already resolved it.
    if settled && focus_track::has_text_focus() {
        on_layout_msg();
    }
}

pub fn request(owner: FocusOwner, hkl: isize) {
    let target = owner.window();
    if Some(owner) != active_owner() || !window_alive(target) {
        return;
    }
    let (pills, index, previous) = {
        let Ok(mut saved) = LAYOUTS.lock() else {
            return;
        };
        let Some(saved) = saved.as_mut() else {
            return;
        };
        let Some(index) = clickable_index(saved, owner, hkl) else {
            return;
        };
        if unsafe {
            PostMessageW(Some(target), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl)).is_err()
        } {
            return;
        }
        let previous = saved.active_low;
        saved.active = index;
        saved.active_low = hkl as u32;
        (saved.pills.clone(), index, previous)
    };
    if let Ok(mut optimistic) = OPT.lock() {
        *optimistic = Some(Optimistic {
            until: Instant::now() + Duration::from_millis(MOVE_MS),
            previous,
            requested: hkl as u32,
        });
    }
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

fn publish(owner: FocusOwner, list: Option<Vec<HKL>>, active: Option<HKL>) -> bool {
    let Some(snapshot) = list.and_then(|list| layout_snapshot(owner, list, active)) else {
        if let Ok(mut saved) = LAYOUTS.lock() {
            *saved = None;
        }
        present::hide();
        return false;
    };
    let pills = snapshot.pills.clone();
    let index = snapshot.active;
    if let Ok(mut saved) = LAYOUTS.lock() {
        *saved = Some(snapshot);
    }
    present::set_labels(owner, pills, index);
    true
}

fn layout_snapshot(owner: FocusOwner, mut list: Vec<HKL>, active: Option<HKL>) -> Option<Saved> {
    let installed_count = list.len();
    if installed_count == 0 {
        return None;
    }
    let index = match active {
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
        pills: pills_for(&list, installed_count),
        active: index,
        active_low: hkl_low(list[index]),
    })
}

fn clickable_index(saved: &Saved, owner: FocusOwner, hkl: isize) -> Option<usize> {
    if owner != saved.owner || hkl == 0 {
        return None;
    }
    let index = saved.pills.iter().position(|pill| pill.request_hkl == Some(hkl))?;
    layout_codes::click_target(index, saved.active)
}

fn defer_previous(pending: &mut Option<Optimistic>, active: Option<u32>, now: Instant) -> bool {
    if let Some(request) = pending.as_ref().filter(|p| now < p.until) {
        if active == Some(request.previous) && request.previous != request.requested {
            return true;
        }
        if active == Some(request.requested) {
            return false;
        }
    }
    *pending = None;
    false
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

fn active_hkl(target: HWND) -> Option<HKL> {
    let thread = unsafe { GetWindowThreadProcessId(target, None) };
    if thread == 0 {
        return None;
    }
    let hkl = unsafe { GetKeyboardLayout(thread) };
    if hkl.0.is_null() {
        None
    } else {
        Some(hkl)
    }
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

fn window_alive(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

unsafe fn try_advise() -> windows::core::Result<TsfHold> {
    unsafe {
        let manager: ITfInputProcessorProfileMgr = CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )?;
        let source: ITfSource = manager.cast()?;
        let sink: ITfInputProcessorProfileActivationSink = ProfileSink.into();
        let unknown: IUnknown = sink.cast()?;
        let cookie = source.AdviseSink(&ITfInputProcessorProfileActivationSink::IID, &unknown)?;
        Ok(TsfHold { source, sink, cookie })
    }
}

fn release_hold(ptr: *mut TsfHold) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let hold = Box::from_raw(ptr);
        let TsfHold { source, sink, cookie } = *hold;
        let _ = source.UnadviseSink(cookie);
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
        _flags: u32,
    ) -> windows::core::Result<()> {
        post_layout();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authoritative_third_layout_ends_old_suppression() {
        let now = Instant::now();
        let mut pending = Some(Optimistic {
            until: now + Duration::from_millis(160),
            previous: 1,
            requested: 2,
        });
        assert!(!defer_previous(&mut pending, Some(2), now));
        assert!(defer_previous(&mut pending, Some(1), now));
        assert!(!defer_previous(&mut pending, Some(3), now));
        assert!(pending.is_none());
        assert!(!defer_previous(&mut pending, Some(1), now));
    }

    #[test]
    fn previous_layout_is_authoritative_at_end_of_move() {
        let until = Instant::now() + Duration::from_millis(160);
        let mut pending = Some(Optimistic { until, previous: 1, requested: 2 });
        assert!(!defer_previous(&mut pending, Some(1), until));
        assert!(pending.is_none());
    }

    #[test]
    fn pill_click_rejects_an_old_owner_active_segment_and_unknown_layout() {
        let owner = FocusOwner { hwnd: 10, epoch: 3 };
        let saved = layout_snapshot(owner, vec![hkl(0x0409), hkl(0x0419)], None).unwrap();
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
            layout_snapshot(owner, vec![hkl(0x0409), hkl(0x0419)], Some(hkl(0x043F))).unwrap();
        assert_eq!(saved.pills.len(), 3);
        assert_eq!(saved.active, 2);
        assert_eq!(saved.active_low, 0x043F);
        assert!(!saved.pills[2].text.is_empty());
        assert_eq!(saved.pills[2].request_hkl, None);

        saved.active = clickable_index(&saved, owner, 0x0419).unwrap();
        saved.active_low = 0x0419;
        assert_eq!(saved.active, 1);
        assert_eq!(clickable_index(&saved, owner, 0x043F), None);
        assert_eq!(clickable_index(&saved, owner, 0x0409), Some(0));

        // It becomes a valid destination only when the OS actually lists it.
        let listed = layout_snapshot(owner, vec![hkl(0x0419), hkl(0x043F)], Some(hkl(0x0419)))
            .unwrap();
        assert_eq!(clickable_index(&listed, owner, 0x043F), Some(1));
    }

    fn hkl(value: usize) -> HKL {
        HKL(value as *mut c_void)
    }
}
