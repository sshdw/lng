//! WinEvent hook, UIA thread, and caret placement.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use windows::core::{IUnknown, Interface, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::{VARIANT, VT_BOOL};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement,
    IUIAutomationTextPattern2, IUIAutomationTextRange, UIA_IsPasswordPropertyId, UIA_IsReadOnlyAttributeId,
    IUIAutomationValuePattern, SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK,
    UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_SplitButtonControlTypeId,
    UIA_ToolBarControlTypeId, UIA_ThumbControlTypeId, UIA_SliderControlTypeId, UIA_MenuControlTypeId,
    UIA_ButtonControlTypeId, UIA_ComboBoxControlTypeId,
    UIA_EditControlTypeId, UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId,
    UIA_MenuItemControlTypeId, UIA_PaneControlTypeId, UIA_PATTERN_ID, UIA_TabItemControlTypeId,
    UIA_TextPattern2Id, UIA_TreeItemControlTypeId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetCursorPos, GetGUIThreadInfo, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsChild, IsWindow, KillTimer, PeekMessageW, PostMessageW, PostThreadMessageW, SetTimer,
    ES_PASSWORD, ES_READONLY, GA_ROOT, GUI_CARETBLINKING, GUITHREADINFO, GWL_STYLE, OBJID_CARET, OBJID_CLIENT, OBJID_WINDOW,
    EVENT_OBJECT_INVOKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_SYSTEM_FOREGROUND, MSG, PM_NOREMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_APP, WM_QUIT,
};

use crate::pill_geom::Rect;
use crate::present;
use crate::switch_layout;
use crate::tray;

pub const WM_APP_WAKE: u32 = WM_APP + 1;
pub const WM_APP_UIA: u32 = WM_APP + 2;

const UIA_WAKE: u32 = WM_APP + 1;
const UIA_CORRECT: u32 = WM_APP + 9;

pub(crate) fn post_correction(serial: usize) {
    let thread = UIA_TID.load(Ordering::Acquire);
    if thread != 0 {
        unsafe { let _ = PostThreadMessageW(thread, UIA_CORRECT, WPARAM(serial), LPARAM(0)); }
    }
}
const QUEUE_CAP: usize = 128;
const HIDE_DELAY_MS: u64 = 80;
const V_NEG: u8 = 0;
const V_POS: u8 = 1;
const V_MAYBE: u8 = 2;

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SafeArrayAccessData(psa: *mut c_void, ppv: *mut *mut c_void) -> i32;
    fn SafeArrayUnaccessData(psa: *mut c_void) -> i32;
    fn SafeArrayGetLBound(psa: *mut c_void, dim: u32, bound: *mut i32) -> i32;
    fn SafeArrayGetUBound(psa: *mut c_void, dim: u32, bound: *mut i32) -> i32;
    fn SafeArrayDestroy(psa: *mut c_void);
}

#[derive(Clone, Copy)]
enum QueueKind {
    Focus,
    Foreground,
    Invoked,
    Hide,
    Destroy,
}

#[derive(Clone, Copy)]
struct Queued {
    kind: QueueKind,
    hwnd: isize,
    id_object: i32,
    child: i32,
    time: u32,
}

#[derive(Clone, Copy)]
struct Moved {
    hwnd: isize,
    id_object: i32,
    time: u32,
}

struct EventQueue {
    items: VecDeque<Queued>,
    moved: Option<Moved>,
    wake: bool,
}

#[derive(Clone, Copy)]
struct Job {
    generation: u64,
    hwnd: isize,
    refine: bool,
    external_focus: isize,
}

struct Slot {
    pending: Option<Job>,
    busy: bool,
    again: Option<Job>,
}

#[derive(Clone, Copy)]
struct UiaPod {
    generation: u64,
    verdict: u8,
    refine: u8,
    input: isize,
    external_focus: isize,
    has_rect: u8,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

struct CaretRead {
    positive: bool,
    rect: Option<Rect>,
}

static EVENTS: Mutex<EventQueue> = Mutex::new(EventQueue {
    items: VecDeque::new(),
    moved: None,
    wake: false,
});
static SLOT: Mutex<Slot> = Mutex::new(Slot {
    pending: None,
    busy: false,
    again: None,
});
static JOIN: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static HOOK_FG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_INVOKED: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_OBJ: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static FOCUS_HWND: AtomicIsize = AtomicIsize::new(0);
static HIDE_DEADLINE: AtomicU64 = AtomicU64::new(0);
static UIA_RESULT: Mutex<Option<UiaPod>> = Mutex::new(None);
// Observation is not authorization to paint or click. Keep only OS input
// identity and no field value, UIA object, coordinates, or key history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Witness { root: isize, input: isize, thread: u32 }
static WITNESS: Mutex<Option<Witness>> = Mutex::new(None);
// Zero means unarmed; otherwise store the last invocation's WinEvent tick + 1.
static RECOVERY_SINCE: AtomicU64 = AtomicU64::new(0);
static TEXT_KNOWN: AtomicBool = AtomicBool::new(false);
static GEN: AtomicU64 = AtomicU64::new(0);
static LABELS_FOR: AtomicU64 = AtomicU64::new(0);
static UIA_TID: AtomicU32 = AtomicU32::new(0);
static STOPPED: AtomicBool = AtomicBool::new(false);

pub unsafe fn install() {
    STOPPED.store(false, Ordering::Release);
    spawn_uia();
    install_hooks();
}

pub unsafe fn shutdown() {
    if STOPPED.swap(true, Ordering::AcqRel) {
        return;
    }
    switch_layout::stop_watching();
    kill_hide_timer();
    remove_hooks();
    join_uia();
}

pub fn on_wake() -> bool {
    if STOPPED.load(Ordering::Acquire) {
        return false;
    }
    let mut saw_foreground = false;
    loop {
        let batch = {
            let Ok(mut queue) = EVENTS.lock() else {
                return saw_foreground;
            };
            queue.wake = false;
            if queue.items.is_empty() && queue.moved.is_none() {
                break;
            }
            let items = std::mem::take(&mut queue.items);
            let moved = queue.moved.take();
            (items, moved)
        };
        if STOPPED.load(Ordering::Acquire) {
            break;
        }
        if apply_batch(batch.0, batch.1) {
            saw_foreground = true;
        }
    }
    saw_foreground
}

pub fn on_uia() {
    let Some(pod) = UIA_RESULT.lock().ok().and_then(|mut slot| slot.take()) else {
        return;
    };
    if STOPPED.load(Ordering::Acquire) || pod.generation != GEN.load(Ordering::Acquire) {
        return;
    }
    if pod.input == 0 || foreground_input(switch_layout::target_hwnd()) != Some(hwnd_from(pod.input)) { return; }
    if pod.external_focus != 0 {
        if pod.verdict == V_NEG { arm_hide(false); return; }
        if let Some(owner) = observation_owner() {
            if external_reveal_allowed(
                foreground_input(owner.window()),
                hwnd_from(pod.external_focus),
                if pod.has_rect == 1 { Some(false) } else { None },
            ) && (!has_text_focus() || present::needs_reveal()) {
                reveal(pod_rect(&pod), false, pod.generation);
            }
        }
        return;
    }
    if pod.refine == 1 {
        if pod.verdict == V_NEG { arm_hide(false); return; }
        if TEXT_KNOWN.load(Ordering::Acquire) && pod.has_rect == 1 {
            present::show_at(pod_rect(&pod), false);
        }
        return;
    }
    match pod.verdict {
        V_POS => show_classified(pod_rect_opt(&pod), pod.generation),
        V_NEG => arm_hide(false),
        _ => {
            let caret = read_caret(switch_layout::target_hwnd());
            if caret.positive {
                place_caret_or_cursor(&caret, pod.generation);
            } else {
                arm_hide(true);
            }
        }
    }
}

pub fn on_hide_timer() {
    if STOPPED.load(Ordering::Acquire)
        || !hide_due(HIDE_DEADLINE.load(Ordering::Acquire), present::ticks())
    {
        return;
    }
    kill_hide_timer();
    if !TEXT_KNOWN.load(Ordering::Acquire) {
        present::hide();
    }
}

fn hide_due(deadline: u64, now: u64) -> bool {
    deadline != 0 && now >= deadline
}

pub fn has_text_focus() -> bool {
    !STOPPED.load(Ordering::Acquire) && TEXT_KNOWN.load(Ordering::Acquire)
}

fn native_witness(root: HWND) -> Option<Witness> {
    let input = foreground_input(root)?;
    let thread = unsafe { GetWindowThreadProcessId(input, None) };
    (thread != 0).then_some(Witness { root: root.0 as isize, input: input.0 as isize, thread })
}

fn keep_witness(known: Option<Witness>, current: Option<Witness>) -> bool {
    known.is_some() && known == current
}

fn drop_witness() {
    RECOVERY_SINCE.store(0, Ordering::Release);
    if let Ok(mut witness) = WITNESS.lock() { *witness = None; }
    switch_layout::stop_watching();
}

pub(crate) fn observation_owner() -> Option<switch_layout::FocusOwner> {
    if STOPPED.load(Ordering::Acquire) { return None; }
    let known = WITNESS.lock().ok().and_then(|w| *w)?;
    if !keep_witness(Some(known), native_witness(hwnd_from(known.root))) {
        drop_witness();
        TEXT_KNOWN.store(false, Ordering::Release);
        present::hide();
        return None;
    }
    Some(switch_layout::FocusOwner { hwnd: known.root, epoch: GEN.load(Ordering::Acquire) })
}

pub fn text_focus_epoch() -> Option<u64> {
    has_text_focus().then(|| GEN.load(Ordering::Acquire))
}

fn apply_batch(items: VecDeque<Queued>, moved: Option<Moved>) -> bool {
    let mut saw_foreground = false;
    let mut queued_full = false;
    for item in items {
        match item.kind {
            QueueKind::Focus => {
                on_focus(item.hwnd, false);
                queued_full = true;
            }
            QueueKind::Foreground => {
                on_focus(item.hwnd, true);
                saw_foreground = true;
                queued_full = true;
            }
            QueueKind::Invoked => {
                // Default-action accessibility notification (not a mouse/key hook).
                // Toolbars can invoke a button without giving up the editor's HWND.
                let target = switch_layout::target_hwnd();
                if ancestor_root(hwnd_from(item.hwnd)) == target && foreground_input(target).is_some() {
                    GEN.fetch_add(1, Ordering::AcqRel);
                    cancel_pending();
                    arm_hide(true);
                    if observation_owner().is_some() {
                        RECOVERY_SINCE.store(u64::from(item.time) + 1, Ordering::Release);
                    }
                    queued_full = true;
                }
            }
            QueueKind::Hide | QueueKind::Destroy => on_gone(item.hwnd, item.id_object, item.child),
        }
    }
    if let Some(moved) = moved {
        if !queued_full {
            apply_move(moved);
        } else if TEXT_KNOWN.load(Ordering::Acquire) {
            if let Some(rect) = read_caret(switch_layout::target_hwnd()).rect {
                present::show_at(rect, false);
            }
        }
    }
    saw_foreground
}

fn on_focus(hwnd: isize, _foreground: bool) {
    let window = hwnd_from(hwnd);
    let root = ancestor_root(window);
    // A WinEvent identifies what emitted the notification, not necessarily
    // the input window. A late notification from an unrelated sibling or an
    // outgoing window cannot supersede the live foreground queue's focus.
    let Some(input) = foreground_input(root) else {
        let _ = observation_owner(); // revoke any witness that really lost native focus
        return;
    };
    if !event_can_describe_input(hwnd, root.0 as isize, Some(input.0 as isize)) {
        let _ = observation_owner();
        return;
    }
    present::cancel_interaction();
    RECOVERY_SINCE.store(0, Ordering::Release);
    let generation = GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    TEXT_KNOWN.store(false, Ordering::Release);
    FOCUS_HWND.store(input.0 as isize, Ordering::Release);
    switch_layout::remember_target(root);
    if observation_owner().is_none() { drop_witness(); }
    let caret = read_caret(root);
    if caret.positive {
        place_caret_or_cursor(&caret, generation);
    } else {
        // Provider calls may hang: revoke paint immediately, even for
        // same-root focus events, until the focused field is classified.
        arm_hide(true);
    }
    enqueue(Job {
        generation,
        hwnd,
        refine: false,
        external_focus: 0,
    });
}

fn on_gone(hwnd: isize, id_object: i32, child: i32) {
    if id_object != OBJID_WINDOW.0 && id_object != OBJID_CLIENT.0 {
        return;
    }
    if !same_focus(hwnd) {
        return;
    }
    GEN.fetch_add(1, Ordering::AcqRel);
    RECOVERY_SINCE.store(0, Ordering::Release);
    cancel_pending();
    // A disappearing virtual child under a shared native HWND doesn't mean
    // that the focused native input was destroyed. Paint still ends now.
    arm_hide(child != 0 && id_object == OBJID_CLIENT.0);
}

fn apply_move(moved: Moved) {
    let focus = FOCUS_HWND.load(Ordering::Acquire);
    let text = TEXT_KNOWN.load(Ordering::Acquire);
    let caret_object = moved.id_object == OBJID_CARET.0;
    if !text {
        recover_on_caret(moved);
        return;
    }
    if moved.hwnd != focus && !caret_object {
        return;
    }
    if let Some(rect) = read_caret(switch_layout::target_hwnd()).rect {
        present::show_at(rect, false);
    }
    let generation = GEN.load(Ordering::Acquire);
    let hwnd = FOCUS_HWND.load(Ordering::Acquire);
    if generation != 0 && hwnd != 0 {
        enqueue(Job {
            generation,
            hwnd,
            refine: true,
            external_focus: 0,
        });
    }
}

fn recovery_event(moved: Moved, armed: u64, input: isize) -> bool {
    if armed == 0 || moved.id_object != OBJID_CARET.0 || moved.hwnd != input { return false; }
    // WinEvent ticks wrap at 32 bits. Reject stale events and action-driven
    // displacements within the dismissal period, even when delivered late.
    let elapsed = moved.time.wrapping_sub((armed - 1) as u32);
    elapsed >= HIDE_DELAY_MS as u32 && elapsed < (1 << 31)
}

fn recover_on_caret(moved: Moved) {
    let armed = RECOVERY_SINCE.load(Ordering::Acquire);
    if armed == 0 || moved.id_object != OBJID_CARET.0 { return; }
    let Some(owner) = observation_owner() else { return; };
    let Some(input) = foreground_input(owner.window()) else { return; };
    if !recovery_event(moved, armed, input.0 as isize) { return; }
    if let Some(rect) = read_caret(owner.window()).rect {
        reveal(rect, false, owner.epoch);
    } else {
        // Same revalidation as layout-triggered reveal: a virtual editor
        // must provide a fresh active rect, with no element/cursor fallback.
        reveal_after_layout(owner, input);
    }
}

pub(crate) fn labels_need_refresh(newly_authorized: bool, published: u64, generation: u64) -> bool {
    newly_authorized || published != generation
}

fn show_classified(uia: Option<Rect>, generation: u64) {
    if let Some(rect) = uia {
        reveal(rect, false, generation);
        return;
    }
    let caret = read_caret(switch_layout::target_hwnd());
    if let Some(rect) = caret.rect {
        reveal(rect, false, generation);
        return;
    }
    if let Some(rect) = cursor_anchor() {
        reveal(rect, true, generation);
        return;
    }
    arm_hide(true);
}

fn place_caret_or_cursor(caret: &CaretRead, generation: u64) {
    if let Some(rect) = caret.rect {
        reveal(rect, false, generation);
    } else if let Some(rect) = cursor_anchor() {
        reveal(rect, true, generation);
    }
}

fn reveal(anchor: Rect, cursor: bool, generation: u64) {
    if STOPPED.load(Ordering::Acquire) {
        return;
    }
    let Some(identity) = native_witness(switch_layout::target_hwnd()) else { arm_hide(false); return; };
    kill_hide_timer();
    RECOVERY_SINCE.store(0, Ordering::Release);
    let newly_authorized = !TEXT_KNOWN.swap(true, Ordering::AcqRel);
    if let Ok(mut slot) = WITNESS.lock() { *slot = Some(identity); }
    // An observed layout can change while the field is temporarily hidden
    // without creating a new focus epoch. Publish that model before painting.
    if labels_need_refresh(newly_authorized, LABELS_FOR.load(Ordering::Acquire), generation) {
        if !switch_layout::on_applied_focus() {
            TEXT_KNOWN.store(false, Ordering::Release);
            drop_witness();
            present::hide();
            return;
        }
        LABELS_FOR.store(generation, Ordering::Release);
    }
    if newly_authorized { switch_layout::start_watching(); }
    present::show_at(anchor, cursor);
}

pub fn foreground_input(root: HWND) -> Option<HWND> {
    focus_in_root(root, &gui_thread(0)?)
}

fn focus_in_root(root: HWND, info: &GUITHREADINFO) -> Option<HWND> {
    // Thread zero already selects the foreground input queue. An owned
    // popup/transition can report a different (or empty) hwndActive; the
    // live focused HWND, not the active caption window, owns text input.
    (!root.0.is_null() && !info.hwndFocus.0.is_null()
        && unsafe { IsWindow(Some(info.hwndFocus)) }.as_bool()
        && ancestor_root(info.hwndFocus) == root).then_some(info.hwndFocus)
}

pub fn reveal_after_layout(owner: switch_layout::FocusOwner, input: HWND) {
    if Some(owner) != observation_owner()
        || foreground_input(owner.window()) != Some(input)
        || (has_text_focus() && !present::needs_reveal())
    {
        return;
    }
    if class_matches(input) {
        let style = unsafe { GetWindowLongPtrW(input, GWL_STYLE) };
        if style == 0 || style & (ES_PASSWORD | ES_READONLY) as isize != 0 {
            return;
        }
        let thread = unsafe { GetWindowThreadProcessId(input, None) };
        if let Some(rect) = (thread != 0).then(|| gui_thread(thread)).flatten()
            .filter(|info| native_caret_matches(input, info.hwndFocus, info.hwndCaret)).as_ref().and_then(screen_caret)
        {
            reveal(rect, false, owner.epoch);
            return;
        }
    }
    // A virtual field (browser, Electron) needs fresh geometry and a
    // non-password verdict from its focused UIA element, never a cursor fallback.
    enqueue(Job {
        generation: owner.epoch,
        hwnd: owner.hwnd,
        refine: true,
        external_focus: input.0 as isize,
    });
}

fn external_reveal_allowed(current: Option<HWND>, input: HWND, is_password: Option<bool>) -> bool {
    current == Some(input) && is_password == Some(false)
}

fn arm_hide(may_observe_same_input: bool) {
    present::cancel_interaction();
    TEXT_KNOWN.store(false, Ordering::Release);
    if !may_observe_same_input || observation_owner().is_none() { drop_witness(); }
    let tray = tray_hwnd();
    if tray.0.is_null() || HIDE_DEADLINE.load(Ordering::Acquire) != 0 {
        return;
    }
    let deadline = present::ticks().saturating_add(HIDE_DELAY_MS);
    if unsafe { SetTimer(Some(tray), tray::TIMER_HIDE as usize, HIDE_DELAY_MS as u32, None) }
        != 0
    {
        HIDE_DEADLINE.store(deadline, Ordering::Release);
    } else {
        present::hide();
    }
}

fn kill_hide_timer() {
    HIDE_DEADLINE.store(0, Ordering::Release);
    let tray = tray_hwnd();
    if !tray.0.is_null() {
        unsafe {
            let _ = KillTimer(Some(tray), tray::TIMER_HIDE as usize);
        }
    }
}

fn same_focus(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let focus = FOCUS_HWND.load(Ordering::Acquire);
    let target = switch_layout::target_hwnd();
    if hwnd == focus || (!target.0.is_null() && hwnd == target.0 as isize) {
        return hwnd != 0;
    }
    foreground_input(target).is_some_and(|input| input.0 as isize == hwnd)
}

fn native_related(a: HWND, b: HWND) -> bool {
    !a.0.is_null() && !b.0.is_null()
        && (a == b || unsafe { IsChild(a, b).as_bool() || IsChild(b, a).as_bool() })
}

fn event_can_describe_input(event: isize, root: isize, focused: Option<isize>) -> bool {
    root != 0 && focused.is_some_and(|input| event == root || native_related(hwnd_from(event), hwnd_from(input)))
}

fn read_caret(root: HWND) -> CaretRead {
    let empty = CaretRead {
        positive: false,
        rect: None,
    };
    if root.0.is_null() {
        return empty;
    }
    let Some(input) = foreground_input(root) else { return empty; };
    let thread = unsafe { GetWindowThreadProcessId(input, None) };
    if thread == 0 {
        return empty;
    }
    let Some(info) = gui_thread(thread) else {
        return empty;
    };
    classify_native_caret(input, &info)
}

fn classify_native_caret(input: HWND, info: &GUITHREADINFO) -> CaretRead {
    if !native_caret_matches(input, info.hwndFocus, info.hwndCaret) || !class_matches(input)
        || unsafe { GetWindowLongPtrW(input, GWL_STYLE) } & ES_READONLY as isize != 0 {
        return CaretRead { positive: false, rect: None };
    }
    let rect = screen_caret(info);
    let blinking = info.flags.contains(GUI_CARETBLINKING);
    CaretRead {
        positive: rect.is_some() || blinking,
        rect,
    }
}

fn native_caret_matches(input: HWND, focus: HWND, caret: HWND) -> bool {
    !input.0.is_null() && input == focus && input == caret
}

fn gui_thread(thread: u32) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
    Some(info)
}

fn screen_caret(info: &GUITHREADINFO) -> Option<Rect> {
    let area = info.rcCaret;
    let width = area.right.saturating_sub(area.left);
    let height = area.bottom.saturating_sub(area.top);
    if width <= 0 && height <= 0 {
        return None;
    }
    let hwnd = info.hwndCaret;
    if hwnd.0.is_null() {
        return None;
    }
    let mut top_left = POINT {
        x: area.left,
        y: area.top,
    };
    let mut bottom_right = POINT {
        x: area.right,
        y: area.bottom,
    };
    if !to_screen(hwnd, &mut top_left) || !to_screen(hwnd, &mut bottom_right) {
        return None;
    }
    let width = bottom_right.x.saturating_sub(top_left.x);
    let height = bottom_right.y.saturating_sub(top_left.y);
    if width <= 0 && height <= 0 {
        return None;
    }
    Some(Rect {
        x: top_left.x,
        y: top_left.y,
        w: width.max(0),
        h: height.max(0),
    })
}

fn to_screen(hwnd: HWND, point: &mut POINT) -> bool {
    unsafe { ClientToScreen(hwnd, point).as_bool() }
}

fn class_matches(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut buf = [0u16; 64];
    let written = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if written == 0 || written > buf.len() {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..written]).to_ascii_lowercase();
    name == "edit" || name.starts_with("richedit")
}

fn cursor_anchor() -> Option<Rect> {
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return None;
    }
    Some(Rect {
        x: point.x,
        y: point.y,
        w: 0,
        h: 0,
    })
}

fn ancestor_root(hwnd: HWND) -> HWND {
    if hwnd.0.is_null() {
        return hwnd;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if root.0.is_null() {
        hwnd
    } else {
        root
    }
}

fn hwnd_from(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn tray_hwnd() -> HWND {
    HWND(tray::TRAY_HWND.load(Ordering::Acquire))
}

fn pod_rect(pod: &UiaPod) -> Rect {
    Rect {
        x: pod.x,
        y: pod.y,
        w: pod.w,
        h: pod.h,
    }
}

fn pod_rect_opt(pod: &UiaPod) -> Option<Rect> {
    if pod.has_rect == 1 {
        Some(pod_rect(pod))
    } else {
        None
    }
}

fn install_hooks() {
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    store_hook(
        &HOOK_FG,
        hook_range(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, flags),
    );
    store_hook(&HOOK_INVOKED, hook_range(EVENT_OBJECT_INVOKED, EVENT_OBJECT_INVOKED, flags));
    store_hook(
        &HOOK_OBJ,
        hook_range(EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, flags),
    );
}

fn hook_range(min: u32, max: u32, flags: u32) -> HWINEVENTHOOK {
    unsafe {
        SetWinEventHook(
            min,
            max,
            None,
            Some(hook_proc),
            0,
            0,
            flags,
        )
    }
}

fn store_hook(slot: &AtomicPtr<c_void>, hook: HWINEVENTHOOK) {
    if hook.0.is_null() {
        return;
    }
    slot.store(hook.0, Ordering::Release);
}

fn remove_hooks() {
    for slot in [&HOOK_FG, &HOOK_OBJ, &HOOK_INVOKED] {
        let raw = slot.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if raw.is_null() {
            continue;
        }
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(raw));
        }
    }
}

unsafe extern "system" fn hook_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    time: u32,
) {
    if STOPPED.load(Ordering::Acquire) || is_our_window(hwnd) {
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_FOCUS {
        crate::auto_edit::cancel();
    }
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return;
    }
    let kept = event == EVENT_OBJECT_INVOKED || event == EVENT_OBJECT_FOCUS
        || event == EVENT_OBJECT_LOCATIONCHANGE
        || event == EVENT_SYSTEM_FOREGROUND
        || event == EVENT_OBJECT_HIDE
        || event == EVENT_OBJECT_DESTROY;
    if !kept {
        return;
    }
    let Ok(mut queue) = EVENTS.lock() else {
        return;
    };
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        let focus = FOCUS_HWND.load(Ordering::Acquire);
        let text = TEXT_KNOWN.load(Ordering::Acquire);
        let moved = Moved { hwnd: raw, id_object, time };
        if text {
            if raw != focus && id_object != OBJID_CARET.0 { return; }
        } else if RECOVERY_SINCE.load(Ordering::Acquire) == 0
            || id_object != OBJID_CARET.0
            || !WITNESS.lock().ok().and_then(|w| *w).is_some_and(|w|
                recovery_event(moved, RECOVERY_SINCE.load(Ordering::Acquire), w.input))
        {
            return;
        }
        queue.moved = Some(moved);
    } else {
        let kind = if event == EVENT_OBJECT_FOCUS {
            QueueKind::Focus
        } else if event == EVENT_SYSTEM_FOREGROUND {
            QueueKind::Foreground
        } else if event == EVENT_OBJECT_INVOKED {
            QueueKind::Invoked
        } else if event == EVENT_OBJECT_HIDE {
            QueueKind::Hide
        } else {
            QueueKind::Destroy
        };
        if queue.items.len() == QUEUE_CAP {
            queue.items.pop_front();
        }
        queue.items.push_back(Queued {
            kind,
            hwnd: raw,
            id_object,
            child: id_child,
            time,
        });
    }
    queue.wake = true;
    drop(queue);
    post_wake();
}

fn is_our_window(hwnd: HWND) -> bool {
    let raw = hwnd.0;
    !raw.is_null()
        && (raw == present::PILL_HWND.load(Ordering::Acquire)
            || raw == tray::TRAY_HWND.load(Ordering::Acquire))
}

fn post_wake() {
    let tray = tray_hwnd();
    if tray.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(tray), WM_APP_WAKE, WPARAM(0), LPARAM(0));
    }
}

fn enqueue(job: Job) {
    let Ok(mut slot) = SLOT.lock() else {
        return;
    };
    let pending = if slot.busy { &mut slot.again } else { &mut slot.pending };
    if pending.is_some_and(|old| !supersedes(old.generation, old.refine, job.generation, job.refine)) {
        return;
    }
    *pending = Some(job);
    drop(slot);
    wake_uia();
}

fn supersedes(old_generation: u64, old_refine: bool, generation: u64, refine: bool) -> bool {
    generation != old_generation || old_refine || !refine
}

fn cancel_pending() {
    let Ok(mut slot) = SLOT.lock() else {
        return;
    };
    slot.pending = None;
    slot.again = None;
}

fn wake_uia() {
    let thread = UIA_TID.load(Ordering::Acquire);
    if thread == 0 {
        return;
    }
    unsafe {
        let _ = PostThreadMessageW(thread, UIA_WAKE, WPARAM(0), LPARAM(0));
    }
}

fn spawn_uia() {
    let (tx, rx) = mpsc::channel();
    let handle = match std::thread::Builder::new()
        .name("lng-uia".to_string())
        .spawn(move || uia_thread(tx))
    {
        Ok(handle) => handle,
        Err(_) => return,
    };
    if rx.recv().is_err() {
        let _ = handle.join();
        return;
    }
    if let Ok(mut slot) = JOIN.lock() {
        *slot = Some(handle);
    }
}

fn join_uia() {
    let handle = JOIN.lock().ok().and_then(|mut slot| slot.take());
    let Some(handle) = handle else {
        return;
    };
    let thread = UIA_TID.load(Ordering::Acquire);
    if thread != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    let _ = handle.join();
    UIA_TID.store(0, Ordering::Release);
}

fn uia_thread(ready: mpsc::Sender<()>) {
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    UIA_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    let _ = ready.send(());
    if !com {
        return;
    }
    let auto = unsafe {
        CoCreateInstance(&CUIAutomation, None::<&IUnknown>, CLSCTX_INPROC_SERVER).ok()
    };
    unsafe { message_loop(auto) };
    unsafe { CoUninitialize() };
}

unsafe fn message_loop(auto: Option<IUIAutomation>) {
    unsafe {
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, None, 0, 0).0;
            if status == 0 || status < 0 {
                break;
            }
            if msg.message == UIA_WAKE {
                service(&auto);
                continue;
            }
            if msg.message == UIA_CORRECT {
                if let Some(a) = &auto { crate::auto_edit::apply(a, msg.wParam.0); }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn service(auto: &Option<IUIAutomation>) {
    loop {
        let job = {
            let Ok(mut slot) = SLOT.lock() else {
                return;
            };
            if let Some(job) = slot.pending.take() {
                slot.busy = true;
                job
            } else {
                slot.busy = false;
                return;
            }
        };
        let pod = match auto {
            Some(auto) => resolve(auto, &job),
            None => empty_pod(&job),
        };
        post_pod(pod);
        let Ok(mut slot) = SLOT.lock() else {
            return;
        };
        slot.busy = false;
        if let Some(next) = slot.again.take() {
            slot.pending = Some(next);
        } else {
            return;
        }
    }
}

fn empty_pod(job: &Job) -> UiaPod {
    UiaPod {
        generation: job.generation,
        verdict: V_MAYBE,
        refine: u8::from(job.refine),
        input: 0,
        external_focus: job.external_focus,
        has_rect: 0,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    }
}

// Scintilla frequently has no native caret or UIA text range. Query only
// scalar position/geometry from the exact focused control on our UIA worker.
fn scintilla_caret(input:HWND)->Option<Rect> {
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect,SendMessageTimeoutW,SMTO_ABORTIFHUNG,SMTO_ERRORONEXIT};
    let mut name=[0u16;32];
    let n=unsafe{GetClassNameW(input,&mut name)} as usize;
    if !name[..n].iter().copied().eq("Scintilla".encode_utf16()) {return None}
    let read=|msg,l|{
        let mut value=0;
        let ok=unsafe{SendMessageTimeoutW(input,msg,WPARAM(0),LPARAM(l),SMTO_ABORTIFHUNG|SMTO_ERRORONEXIT,12,Some(&mut value))};
        (ok.0!=0).then_some(value as isize)
    };
    if read(2140,0)?!=0 {return None}
    let pos=read(2008,0)?;
    if pos<0{return None}
    let mut pt=POINT{x:i32::try_from(read(2164,pos)?).ok()?,y:i32::try_from(read(2165,pos)?).ok()?};
    let mut client=windows::Win32::Foundation::RECT::default();
    unsafe{GetClientRect(input,&mut client)}.ok()?;
    if pt.x<0 || pt.x>=client.right || pt.y<0 || pt.y>=client.bottom || !to_screen(input,&mut pt) {return None}
    Some(Rect{x:pt.x,y:pt.y,w:1,h:1})
}

fn resolve(auto: &IUIAutomation, job: &Job) -> UiaPod {
    let mut pod = empty_pod(job);
    let root = ancestor_root(hwnd_from(job.hwnd));
    let Some(input) = foreground_input(root) else { return pod; };
    pod.input = input.0 as isize;
    if !event_can_describe_input(job.hwnd, root.0 as isize, Some(pod.input))
        || (job.external_focus != 0 && job.external_focus != pod.input) { return pod; }
    if job.external_focus==0 {
        if let Some(rect)=scintilla_caret(input) {
            if foreground_input(root)==Some(input) {
                pod.verdict=V_POS;
                write_rect(&mut pod,Some(rect));
            }
            return pod;
        }
    }
    let Ok(element) = (unsafe { auto.GetFocusedElement() }) else { return pod; };
    let host = hwnd_from(element_host(auto, &element));
    if !native_related(host, input) || ancestor_root(host) != root { return pod; }
    let external = job.external_focus != 0;
    let (verdict, rect) = classify(auto, &element, external);
    let rect = if external && explicit_password(&element) != Some(false) { None } else { rect };
    // Provider queries can cross a virtual button/editor change within one HWND.
    if !unsafe { auto.GetFocusedElement().and_then(|now| auto.CompareElements(&now, &element)) }
        .is_ok_and(|same| same.as_bool()) || foreground_input(root) != Some(input) { return pod; }
    pod.verdict = verdict;
    if verdict == V_POS { write_rect(&mut pod, rect); }
    pod
}

fn write_rect(pod: &mut UiaPod, rect: Option<Rect>) {
    if let Some(rect) = rect {
        pod.has_rect = 1;
        pod.x = rect.x;
        pod.y = rect.y;
        pod.w = rect.w;
        pod.h = rect.h;
    }
}

pub(crate) fn element_host(auto: &IUIAutomation, element: &IUIAutomationElement) -> isize {
    let walker = unsafe { auto.ControlViewWalker() }.ok();
    nearest_native_root(element.clone(), native_root, |node| {
        unsafe { walker.as_ref()?.GetParentElement(node) }.ok()
    })
}

fn nearest_native_root<T>(
    mut node: T,
    mut root: impl FnMut(&T) -> isize,
    mut parent: impl FnMut(&T) -> Option<T>,
) -> isize {
    for depth in 0..=48 {
        let hwnd = root(&node);
        if hwnd != 0 {
            // Stop at the control's nearest native host. Walking past it can
            // replace the owner with the Desktop HWND at the top of UIA.
            return hwnd;
        }
        if depth == 48 {
            break;
        }
        let Some(next) = parent(&node) else {
            break;
        };
        node = next;
    }
    0
}

fn native_root(element: &IUIAutomationElement) -> isize {
    let Ok(hwnd) = (unsafe { element.CurrentNativeWindowHandle() }) else {
        return 0;
    };
    if hwnd.0.is_null() {
        return 0;
    }
    hwnd.0 as isize
}

pub(crate) fn explicit_bool(value: &VARIANT) -> Option<bool> {
    // A provider's reserved "not supported" is VT_UNKNOWN; do not coerce it.
    let data = unsafe { &*value.Anonymous.Anonymous };
    (data.vt == VT_BOOL).then(|| unsafe { data.Anonymous.boolVal.0 != 0 })
}

pub(crate) fn explicit_password(element: &IUIAutomationElement) -> Option<bool> {
    unsafe { element.GetCurrentPropertyValueEx(UIA_IsPasswordPropertyId, true) }
        .ok().and_then(|v| explicit_bool(&v))
}

fn classify(auto: &IUIAutomation, element: &IUIAutomationElement, external: bool) -> (u8, Option<Rect>) {
    let Ok(kind) = (unsafe { element.CurrentControlType() }) else { return (V_MAYBE, None); };
    if is_negative_type(kind) || is_desktop(auto, element) { return (V_NEG, None); }
    // TextPattern exposes readable text on many non-editors. Only an active
    // insertion range can supply caret geometry, never its inactive selection.
    let caret = pattern::<IUIAutomationTextPattern2>(element, UIA_TextPattern2Id)
        .as_ref().and_then(active_range);
    let read_only = value_readonly(element).or_else(|| caret.as_ref().and_then(|range|
        unsafe { range.GetAttributeValue(UIA_IsReadOnlyAttributeId) }.ok().and_then(|v| explicit_bool(&v))));
    let verdict = text_verdict(kind, read_only, caret.is_some());
    if verdict != V_POS { return (verdict, None); }
    let rect = caret.as_ref().and_then(bounds);
    (verdict, if external { rect } else { rect.or_else(|| element_anchor(element)) })
}

fn text_verdict(kind: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID,
    readonly: Option<bool>, active_caret: bool) -> u8 {
    if is_negative_type(kind) || readonly == Some(true) { return V_NEG; }
    if kind == UIA_EditControlTypeId || (kind == UIA_ComboBoxControlTypeId && readonly == Some(false)) {
        return V_POS;
    }
    if active_caret && readonly == Some(false) { return V_POS; }
    V_MAYBE
}

fn is_negative_type(kind: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> bool {
    kind == UIA_CheckBoxControlTypeId || kind == UIA_RadioButtonControlTypeId
        || kind == UIA_SplitButtonControlTypeId || kind == UIA_ToolBarControlTypeId
        || kind == UIA_ThumbControlTypeId || kind == UIA_SliderControlTypeId || kind == UIA_MenuControlTypeId
        || kind == UIA_ButtonControlTypeId
        || kind == UIA_HyperlinkControlTypeId
        || kind == UIA_ListItemControlTypeId
        || kind == UIA_MenuItemControlTypeId
        || kind == UIA_TreeItemControlTypeId
        || kind == UIA_TabItemControlTypeId
        || kind == UIA_PaneControlTypeId
}

fn is_desktop(auto: &IUIAutomation, element: &IUIAutomationElement) -> bool {
    let Ok(root) = (unsafe { auto.GetRootElement() }) else {
        return false;
    };
    match unsafe { auto.CompareElements(element, &root) } {
        Ok(same) => same.as_bool(),
        Err(_) => false,
    }
}

pub(crate) fn value_readonly(element: &IUIAutomationElement) -> Option<bool> {
    let value = pattern::<IUIAutomationValuePattern>(element, UIA_ValuePatternId)?;
    unsafe { value.CurrentIsReadOnly() }.ok().map(|v| v.as_bool())
}

fn pattern<T: Interface>(element: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    let unknown = unsafe { element.GetCurrentPattern(id) }.ok()?;
    unknown.cast().ok()
}

fn active_range(pattern: &IUIAutomationTextPattern2) -> Option<IUIAutomationTextRange> {
    let mut active = BOOL(0);
    let range = unsafe { pattern.GetCaretRange(&mut active) }.ok()?;
    active.as_bool().then_some(range)
}

fn bounds(range: &IUIAutomationTextRange) -> Option<Rect> {
    let array = unsafe { range.GetBoundingRectangles() }.ok()?;
    read_bounds(array)
}

fn read_bounds<T>(array: *mut T) -> Option<Rect> {
    if array.is_null() {
        return None;
    }
    read_doubles(array as *mut c_void)
}

fn read_doubles(array: *mut c_void) -> Option<Rect> {
    let mut lower = 0i32;
    let mut upper = -1i32;
    let rect = unsafe {
        let bounds_ok = SafeArrayGetLBound(array, 1, &mut lower) == 0
            && SafeArrayGetUBound(array, 1, &mut upper) == 0;
        let mut data = std::ptr::null_mut();
        let access_ok = bounds_ok && SafeArrayAccessData(array, &mut data) == 0;
        let rect = if access_ok && !data.is_null() {
            let count = (i64::from(upper) - i64::from(lower) + 1).clamp(0, 256) as usize;
            if count >= 4 {
                let values = std::slice::from_raw_parts(data as *const f64, count);
                first_positive(values)
            } else {
                None
            }
        } else {
            None
        };
        if access_ok {
            let _ = SafeArrayUnaccessData(array);
        }
        rect
    };
    unsafe { SafeArrayDestroy(array) };
    rect
}

fn first_positive(values: &[f64]) -> Option<Rect> {
    for chunk in values.chunks_exact(4) {
        if chunk.iter().all(|value| value.is_finite()) && chunk[2] >= 0.0 && chunk[3] > 0.0 {
            return Some(Rect {
                x: phys(chunk[0]),
                y: phys(chunk[1]),
                w: phys(chunk[2]).max(1),
                h: phys(chunk[3]).max(1),
            });
        }
    }
    None
}

fn phys(value: f64) -> i32 {
    value.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

fn element_anchor(element: &IUIAutomationElement) -> Option<Rect> {
    let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    let width = rect.right.saturating_sub(rect.left);
    let height = rect.bottom.saturating_sub(rect.top);
    if width > 0 && height > 0 && height <= 80 {
        Some(Rect {
            x: rect.left,
            y: rect.top,
            w: width,
            h: height,
        })
    } else {
        None
    }
}

fn post_pod(pod: UiaPod) {
    let tray = tray_hwnd();
    if tray.0.is_null() || STOPPED.load(Ordering::Acquire)
        || pod.generation != GEN.load(Ordering::Acquire)
    {
        return;
    }
    let Ok(mut slot) = UIA_RESULT.lock() else {
        return;
    };
    if slot.is_some_and(|old| !supersedes(
        old.generation, old.refine != 0, pod.generation, pod.refine != 0,
    )) {
        return;
    }
    let needs_wake = slot.is_none();
    *slot = Some(pod);
    // Cross-thread result stays in one owned mailbox. A window message is
    // only a wake-up, never interpreted as a process pointer.
    if needs_wake && unsafe { PostMessageW(Some(tray), WM_APP_UIA, WPARAM(0), LPARAM(0)) }.is_err() {
        *slot = None;
    }
}

use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage};

#[cfg(test)]
mod tests {
    use super::{external_reveal_allowed, first_positive, hide_due, hwnd_from, nearest_native_root, supersedes};

    #[test]
    fn isolated_native_edit_path_never_uses_a_sibling_button_caret() {
        use super::*;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{HANDLE, HINSTANCE};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateCaret, CreateWindowExW, DestroyWindow, SetCaretPos, ShowWindow,
            SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateDesktopW(name: PCWSTR, device: PCWSTR, mode: *mut c_void, flags: u32,
                access: u32, attributes: *mut c_void) -> HANDLE;
            fn SetThreadDesktop(desktop: HANDLE) -> BOOL;
            fn CloseDesktop(desktop: HANDLE) -> BOOL;
        }
        let name: Vec<u16> = format!("LngNativeFixture_{}", std::process::id())
            .encode_utf16().chain(Some(0)).collect();
        let desktop = unsafe {
            CreateDesktopW(PCWSTR(name.as_ptr()), PCWSTR::null(), std::ptr::null_mut(),
                0, 0x01ff, std::ptr::null_mut())
        };
        assert!(!desktop.0.is_null(), "create data-free test desktop");
        let raw = desktop.0 as usize;
        let result = std::thread::spawn(move || unsafe {
            assert!(SetThreadDesktop(HANDLE(raw as *mut c_void)).as_bool());
            let instance = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap().0);
            let create = |class, parent, style, y| CreateWindowExW(
                WINDOW_EX_STYLE(0), class, w!(""), style, 12, y, 260, 120,
                parent, None, Some(instance), None,
            ).unwrap();
            let root = create(w!("STATIC"), None, WS_OVERLAPPEDWINDOW, 0);
            let host = create(w!("STATIC"), Some(root), WS_CHILD | WS_VISIBLE, 2);
            let edit = create(w!("EDIT"), Some(host), WS_CHILD | WS_VISIBLE, 0);
            let multi = create(w!("EDIT"), Some(host), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(4), 35);
            let button = create(w!("BUTTON"), Some(host), WS_CHILD | WS_VISIBLE, 70);
            let _ = ShowWindow(root, SW_SHOW);
            let _ = SetActiveWindow(root);
            for field in [edit, multi] {
                let _ = SetFocus(Some(field));
                let own = gui_thread(GetCurrentThreadId()).unwrap();
                assert_eq!(own.hwndFocus, field);
                assert_eq!(own.hwndCaret, field);
                assert!(event_can_describe_input(host.0 as isize, root.0 as isize, Some(field.0 as isize)));
                assert!(event_can_describe_input(field.0 as isize, root.0 as isize, Some(host.0 as isize)));
                assert!(!event_can_describe_input(button.0 as isize, root.0 as isize, Some(field.0 as isize)));
                assert_eq!(focus_in_root(root, &own), Some(field));
                assert_eq!(focus_in_root(root, &GUITHREADINFO { hwndActive: HWND::default(), ..own }), Some(field));
                assert_eq!(focus_in_root(button, &own), None);
                let proof = classify_native_caret(field, &own);
                assert!(proof.positive && proof.rect.is_some(), "real empty edit gets real caret geometry");
            }
            let _ = SetFocus(Some(button));
            // Recreate a lingering but real HWND caret under the same container.
            CreateCaret(edit, None, 1, 15).unwrap();
            SetCaretPos(4, 4).unwrap();
            let own = gui_thread(GetCurrentThreadId()).unwrap();
            assert_eq!(own.hwndFocus, button);
            assert_eq!(own.hwndCaret, edit);
            assert!(!classify_native_caret(button, &own).positive);
            assert!(!classify_native_caret(edit, &own).positive);
            DestroyWindow(root).unwrap();
        }).join();
        unsafe { let _ = CloseDesktop(desktop); }
        result.unwrap();
    }

    #[test]
    fn action_surfaces_never_win_even_with_text_and_stale_caret() {
        use super::*;
        for kind in [UIA_ButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_MenuItemControlTypeId,
            UIA_HyperlinkControlTypeId, UIA_CheckBoxControlTypeId, UIA_TabItemControlTypeId] {
            assert_eq!(text_verdict(kind, Some(false), true), V_NEG);
        }
        use windows::Win32::UI::Accessibility::UIA_DocumentControlTypeId as Doc;
        assert_ne!(text_verdict(Doc, None, false), V_POS);
        assert_ne!(text_verdict(Doc, None, true), V_POS);
        assert_eq!(text_verdict(Doc, Some(true), true), V_NEG);
        assert_eq!(text_verdict(Doc, Some(false), true), V_POS);
        assert_eq!(text_verdict(UIA_EditControlTypeId, None, false), V_POS);
        assert_eq!(text_verdict(UIA_EditControlTypeId, Some(true), true), V_NEG);
        let (root, editor, button) = (10, 11, 12);
        assert!(event_can_describe_input(root, root, Some(editor)));
        assert!(!event_can_describe_input(button, root, Some(editor)));
        assert!(!native_caret_matches(hwnd_from(button), hwnd_from(button), hwnd_from(editor)));
        assert!(!native_caret_matches(hwnd_from(editor), hwnd_from(button), hwnd_from(editor)));
        assert!(native_caret_matches(hwnd_from(editor), hwnd_from(editor), hwnd_from(editor)));
    }

    #[test]
    fn action_dismissal_only_rearms_on_new_same_input_caret_activity() {
        use super::*;
        let input = 11;
        let t = u32::MAX - 39;
        let armed = u64::from(t) + 1;
        let moved = Moved { hwnd: input, id_object: OBJID_CARET.0, time: 41 };
        assert!(recovery_event(moved, armed, input)); // wrap + quiet interval
        assert!(!recovery_event(moved, 0, input));
        assert!(!recovery_event(moved, armed, 12));
        for time in [t - 1, t, 39] {
            assert!(!recovery_event(Moved { time, ..moved }, armed, input));
        }
        assert!(!recovery_event(Moved { id_object: OBJID_CLIENT.0, ..moved }, armed, input));
    }

    #[test]
    fn dormant_same_field_can_observe_but_only_fresh_safe_evidence_can_reveal() {
        use super::*;
        let old = Witness { root: 10, input: 11, thread: 12 };
        assert!(keep_witness(Some(old), Some(old)));
        for changed in [None, Some(Witness { root: 14, ..old }), Some(Witness { input: 13, ..old }),
            Some(Witness { thread: 13, ..old })] { assert!(!keep_witness(Some(old), changed)); }
        assert!(!keep_witness(None, Some(old))); // definite button/loss revoked the witness
        let input = hwnd_from(old.input);
        for unsupported in [VARIANT::default(), VARIANT::from(0i32)] {
            assert!(!external_reveal_allowed(Some(input), input, explicit_bool(&unsupported)));
        }
        assert!(!external_reveal_allowed(Some(input), input, explicit_bool(&VARIANT::from(true))));
        assert!(external_reveal_allowed(Some(input), input, explicit_bool(&VARIANT::from(false))));
        assert!(first_positive(&[10., 20., 0., 15.]).is_some()); // zero-width active insertion caret
    }

    #[test]
    fn external_change_only_reveals_the_same_proven_nonpassword_focus() {
        let focused = hwnd_from(1);
        assert!(external_reveal_allowed(Some(focused), focused, Some(false)));
        assert!(!external_reveal_allowed(Some(focused), focused, Some(true)));
        assert!(!external_reveal_allowed(Some(focused), focused, None));
        assert!(!external_reveal_allowed(Some(hwnd_from(2)), focused, Some(false)));
        assert!(!external_reveal_allowed(None, focused, Some(false)));
    }

    #[test]
    fn stale_hide_tick_cannot_hide_newly_classified_focus() {
        assert!(!hide_due(0, 1000));
        assert!(!hide_due(1080, 1000));
        assert!(!hide_due(1080, 1079));
        assert!(hide_due(1080, 1080));
    }

    #[test]
    fn caret_refinement_never_discards_pending_full_focus_result() {
        assert!(!supersedes(7, false, 7, true));
        assert!(supersedes(7, true, 7, false));
        assert!(supersedes(7, false, 8, true));
    }

    #[test]
    fn caret_geometry_requires_finite_coordinates_and_positive_area() {
        let rect = first_positive(&[f64::NAN, 20.0, 4.0, 8.0, 8.0, 20.0, 0.1, 8.0])
            .expect("second rectangle is usable");
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (8, 20, 1, 8));
    }

    #[test]
    fn virtual_focused_field_uses_nearest_host_not_desktop() {
        let roots = [0, 0, 12, 34];
        let mut inspected = Vec::new();
        let root = nearest_native_root(
            0,
            |idx| {
                inspected.push(*idx);
                roots[*idx]
            },
            |idx| (idx + 1 < roots.len()).then_some(idx + 1),
        );
        assert_eq!(root, 12);
        assert_eq!(inspected, [0, 1, 2]);
    }

    #[test]
    fn inaccessible_uia_ancestry_does_not_guess_an_owner() {
        assert_eq!(nearest_native_root(0, |_| 0, |_| None::<i32>), 0);
        assert_eq!(nearest_native_root(0, |_| 0, |_| Some(0)), 0);
    }
}
