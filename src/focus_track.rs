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
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange,
    IUIAutomationValuePattern, SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK,
    UIA_ButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId,
    UIA_MenuItemControlTypeId, UIA_PaneControlTypeId, UIA_PATTERN_ID, UIA_TabItemControlTypeId,
    UIA_TextPattern2Id, UIA_TextPatternId, UIA_TreeItemControlTypeId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetCursorPos, GetGUIThreadInfo,
    GetWindowThreadProcessId, KillTimer, PeekMessageW, PostMessageW, PostThreadMessageW, SetTimer,
    GA_ROOT, GUI_CARETBLINKING, GUITHREADINFO, OBJID_CARET, OBJID_CLIENT, OBJID_WINDOW,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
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
    Hide,
    Destroy,
}

#[derive(Clone, Copy)]
struct Queued {
    kind: QueueKind,
    hwnd: isize,
    id_object: i32,
}

#[derive(Clone, Copy)]
struct Moved {
    hwnd: isize,
    id_object: i32,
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
static HOOK_OBJ: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static FOCUS_HWND: AtomicIsize = AtomicIsize::new(0);
static HIDE_DEADLINE: AtomicU64 = AtomicU64::new(0);
static UIA_RESULT: Mutex<Option<UiaPod>> = Mutex::new(None);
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
    if pod.refine == 1 {
        if TEXT_KNOWN.load(Ordering::Acquire) && pod.has_rect == 1 {
            present::show_at(pod_rect(&pod), false);
        }
        return;
    }
    match pod.verdict {
        V_POS => show_classified(pod_rect_opt(&pod), pod.generation),
        V_NEG => arm_hide(),
        _ => {
            let caret = read_caret(switch_layout::target_hwnd());
            if caret.positive {
                place_caret_or_cursor(&caret, pod.generation);
            } else {
                arm_hide();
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
            QueueKind::Hide | QueueKind::Destroy => on_gone(item.hwnd, item.id_object),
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

fn on_focus(hwnd: isize, foreground: bool) {
    let generation = GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    FOCUS_HWND.store(hwnd, Ordering::Release);
    let window = hwnd_from(hwnd);
    let root = ancestor_root(window);
    switch_layout::remember_target(root);
    TEXT_KNOWN.store(false, Ordering::Release);
    let caret = read_caret(root);
    if caret.positive {
        place_caret_or_cursor(&caret, generation);
    } else if foreground {
        arm_hide();
    }
    enqueue(Job {
        generation,
        hwnd,
        refine: false,
    });
}

fn on_gone(hwnd: isize, id_object: i32) {
    if id_object != OBJID_WINDOW.0 && id_object != OBJID_CLIENT.0 {
        return;
    }
    if !same_focus(hwnd) {
        return;
    }
    GEN.fetch_add(1, Ordering::AcqRel);
    cancel_pending();
    arm_hide();
}

fn apply_move(moved: Moved) {
    let focus = FOCUS_HWND.load(Ordering::Acquire);
    let text = TEXT_KNOWN.load(Ordering::Acquire);
    let caret_object = moved.id_object == OBJID_CARET.0 && text;
    if !text || (moved.hwnd != focus && !caret_object) {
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
        });
    }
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
    arm_hide();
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
    kill_hide_timer();
    TEXT_KNOWN.store(true, Ordering::Release);
    if LABELS_FOR.swap(generation, Ordering::AcqRel) != generation
        && !switch_layout::on_applied_focus()
    {
        TEXT_KNOWN.store(false, Ordering::Release);
        present::hide();
        return;
    }
    present::show_at(anchor, cursor);
}

fn arm_hide() {
    TEXT_KNOWN.store(false, Ordering::Release);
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
    let root = ancestor_root(hwnd_from(hwnd)).0 as isize;
    root != 0 && (root == focus || root == target.0 as isize)
}

fn read_caret(root: HWND) -> CaretRead {
    let empty = CaretRead {
        positive: false,
        rect: None,
    };
    if root.0.is_null() {
        return empty;
    }
    let thread = unsafe { GetWindowThreadProcessId(root, None) };
    if thread == 0 {
        return empty;
    }
    let mut info = GUITHREADINFO::default();
    info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    if unsafe { GetGUIThreadInfo(thread, &mut info) }.is_err() {
        return empty;
    }
    if info.hwndCaret.0.is_null() || ancestor_root(info.hwndCaret) != root {
        return empty;
    }
    let class_ok = class_matches(info.hwndCaret);
    let rect = screen_caret(&info);
    let blinking = info.flags.contains(GUI_CARETBLINKING);
    CaretRead {
        positive: class_ok && (rect.is_some() || blinking),
        rect,
    }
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
    for slot in [&HOOK_FG, &HOOK_OBJ] {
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
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if STOPPED.load(Ordering::Acquire) || is_our_window(hwnd) {
        return;
    }
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return;
    }
    let kept = event == EVENT_OBJECT_FOCUS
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
        if raw != focus && !(id_object == OBJID_CARET.0 && text) {
            return;
        }
        queue.moved = Some(Moved {
            hwnd: raw,
            id_object,
        });
    } else {
        let kind = if event == EVENT_OBJECT_FOCUS {
            QueueKind::Focus
        } else if event == EVENT_SYSTEM_FOREGROUND {
            QueueKind::Foreground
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
        verdict: if job.refine { V_POS } else { V_MAYBE },
        refine: u8::from(job.refine),
        has_rect: 0,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    }
}

fn resolve(auto: &IUIAutomation, job: &Job) -> UiaPod {
    let mut pod = empty_pod(job);
    let Some(element) = choose_element(auto, hwnd_from(job.hwnd)) else {
        return pod;
    };
    let (verdict, rect) = classify(auto, &element);
    if job.refine {
        pod.verdict = V_POS;
        if verdict == V_POS {
            write_rect(&mut pod, rect);
        }
    } else {
        pod.verdict = verdict;
        if verdict == V_POS {
            write_rect(&mut pod, rect);
        }
    }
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

fn choose_element(auto: &IUIAutomation, hwnd: HWND) -> Option<IUIAutomationElement> {
    if hwnd.0.is_null() {
        return None;
    }
    let event_root = ancestor_root(hwnd).0 as isize;
    if let Ok(focused) = unsafe { auto.GetFocusedElement() } {
        if event_root != 0 && element_root(auto, &focused) == event_root {
            return Some(focused);
        }
    }
    unsafe { auto.ElementFromHandle(hwnd) }.ok()
}

fn element_root(auto: &IUIAutomation, element: &IUIAutomationElement) -> isize {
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
    ancestor_root(hwnd).0 as isize
}

fn classify(auto: &IUIAutomation, element: &IUIAutomationElement) -> (u8, Option<Rect>) {
    let text2 = pattern::<IUIAutomationTextPattern2>(element, UIA_TextPattern2Id);
    let text = text2.is_some()
        || pattern::<IUIAutomationTextPattern>(element, UIA_TextPatternId).is_some();
    let anchor = text2.as_ref().and_then(caret_from).or_else(|| element_anchor(element));
    if text {
        return (V_POS, anchor);
    }
    let Ok(kind) = (unsafe { element.CurrentControlType() }) else {
        return (V_MAYBE, None);
    };
    if kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId {
        return (V_POS, anchor);
    }
    if kind == UIA_ComboBoxControlTypeId && value_editable(element) {
        return (V_POS, anchor);
    }
    if is_desktop(auto, element) || is_negative_type(kind) {
        return (V_NEG, None);
    }
    (V_MAYBE, None)
}

fn is_negative_type(kind: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> bool {
    kind == UIA_ButtonControlTypeId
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

fn value_editable(element: &IUIAutomationElement) -> bool {
    let Some(value) = pattern::<IUIAutomationValuePattern>(element, UIA_ValuePatternId) else {
        return false;
    };
    match unsafe { value.CurrentIsReadOnly() } {
        Ok(read_only) => !read_only.as_bool(),
        Err(_) => false,
    }
}

fn pattern<T: Interface>(element: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    let unknown = unsafe { element.GetCurrentPattern(id) }.ok()?;
    unknown.cast().ok()
}

fn caret_from(pattern: &IUIAutomationTextPattern2) -> Option<Rect> {
    let mut active = BOOL(0);
    let range = unsafe { pattern.GetCaretRange(&mut active) }.ok()?;
    bounds(&range)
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
        if chunk.iter().all(|value| value.is_finite()) && chunk[2] > 0.0 && chunk[3] > 0.0 {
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
    use super::{first_positive, hide_due, nearest_native_root, supersedes};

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
