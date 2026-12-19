//! WinEvent hook, UIA thread, and caret placement.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::{IUnknown, Interface, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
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
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetClientRect, GetGUIThreadInfo, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsChild, IsIconic, IsWindow, IsWindowVisible, KillTimer, PeekMessageW,
    PostMessageW, PostThreadMessageW, SetTimer,
    ES_PASSWORD, ES_READONLY, GA_ROOT, GUI_CARETBLINKING, GUI_INMENUMODE, GUI_INMOVESIZE,
    GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE, GUITHREADINFO, GWL_STYLE, OBJID_CARET, OBJID_CLIENT, OBJID_WINDOW,
    EVENT_OBJECT_INVOKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_CONTENTSCROLLED, EVENT_SYSTEM_SCROLLINGEND,
    EVENT_SYSTEM_SCROLLINGSTART, MSG, PM_NOREMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_APP, WM_QUIT,
};

use crate::pill_geom::{
    AnchorBounds, AnchorEvidence, AnchorSource, Rect,
};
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
const UIA_STARTUP_TIMEOUT: Duration = Duration::from_millis(1000);
const UIA_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1000);
const V_NEG: u8 = 0;
const V_POS: u8 = 1;
const V_MAYBE: u8 = 2;
// Bounded requeue budget for transient provider/identity failures on an
// event-driven focus/caret/layout job. No timer, sleep, or polling loop is
// added; each requeue is a fresh UIA resolve with a new start timestamp.
const MAX_TRANSIENT_RETRIES: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RevealPath {
    // Full classification for a newly focused epoch. SPEC allows the pill to
    // show on ordinary focus of a password field.
    OrdinaryFocus,
    // Same-focus caret move/refinement.
    Refine,
    // External layout-change recovery while hidden/hiding.
    External,
    // Native caret recovery after dismissal or while hidden/hiding.
    Recovery,
}

/// Canonical password representation is always the raw UIA IsPassword value:
/// `Some(true)` = password, `Some(false)` = explicitly non-password,
/// `None` = unknown/unsupported. Only an explicit non-password may re-show a
/// hidden/hiding pill; ordinary initial focus may still show a password pill.
fn reveal_allowed(
    path: RevealPath,
    hidden_or_hiding: bool,
    explicit_password: Option<bool>,
    ordinary_focus: bool,
) -> bool {
    match path {
        RevealPath::External => explicit_password == Some(false),
        RevealPath::OrdinaryFocus => {
            !hidden_or_hiding || ordinary_focus || explicit_password == Some(false)
        }
        RevealPath::Refine | RevealPath::Recovery => {
            !hidden_or_hiding || explicit_password == Some(false)
        }
    }
}

/// Recovery is a dismissed/hidden re-show path even when the 80 ms hide timer
/// has not yet run and `present::needs_reveal()` is still false. An armed
/// recovery therefore counts as hidden for password/unknown gating.
fn reveal_hidden_gate(path: RevealPath, hidden_or_hiding: bool, recovery_armed: bool) -> bool {
    hidden_or_hiding || (path == RevealPath::Recovery && recovery_armed)
}

fn reveal_gate(
    path: RevealPath,
    hidden_or_hiding: bool,
    recovery_armed: bool,
    explicit_password: Option<bool>,
    ordinary_focus: bool,
) -> bool {
    reveal_allowed(
        path,
        reveal_hidden_gate(path, hidden_or_hiding, recovery_armed),
        explicit_password,
        ordinary_focus,
    )
}

/// Raw UIA IsPassword is already the canonical password boolean; never negate
/// it at the resolve boundary.
fn canonical_password_evidence(raw_is_password: Option<bool>) -> Option<bool> {
    raw_is_password
}

fn ordinary_focus_after_focus(generation: u64) -> u64 {
    generation
}

fn ordinary_focus_after_arm_hide(token: u64, may_observe_same_input: bool) -> u64 {
    if may_observe_same_input {
        token
    } else {
        0
    }
}

fn ordinary_focus_after_consume(token: u64, generation: u64) -> u64 {
    if token == generation {
        0
    } else {
        token
    }
}

fn ordinary_focus_after_revoke(token: u64, old_generation: u64, new_generation: u64) -> u64 {
    if old_generation != 0 && token == old_generation {
        new_generation
    } else {
        0
    }
}

fn external_evidence_allowed(explicit_password: Option<bool>) -> bool {
    explicit_password == Some(false)
}

fn external_rect_filter(
    external: bool,
    rect: Option<Rect>,
    explicit_password: Option<bool>,
) -> Option<Rect> {
    if external && !external_evidence_allowed(explicit_password) {
        None
    } else {
        rect
    }
}

fn external_reveal_anchor(
    explicit_password: Option<bool>,
    anchor: Option<(Rect, AnchorSource)>,
) -> Option<(Rect, AnchorSource)> {
    if external_evidence_allowed(explicit_password) {
        anchor
    } else {
        None
    }
}

fn native_style_password(style: isize) -> Option<bool> {
    if style == 0 || style & ES_READONLY as isize != 0 {
        return None;
    }
    Some(style & ES_PASSWORD as isize != 0)
}

fn transient_retry_allowed(
    stopped: bool,
    same_generation: bool,
    same_input: bool,
    observer_ok: bool,
    verdict: u8,
    has_anchor: bool,
    anchor_required: bool,
    attempt: u8,
) -> bool {
    if stopped || !same_generation || !same_input || !observer_ok {
        return false;
    }
    if attempt >= MAX_TRANSIENT_RETRIES {
        return false;
    }
    match verdict {
        V_NEG => false,
        V_MAYBE => true,
        V_POS => anchor_required && !has_anchor,
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct UiaEnv {
    stopped: bool,
    same_generation: bool,
    same_input: bool,
    observer_ok: bool,
    hidden: bool,
    has_text_focus: bool,
    ordinary_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiaDispatch {
    Ignore,
    Hide,
    Retry,
    RevealExternal {
        rect: Rect,
        source: AnchorSource,
    },
    RevealRefine {
        rect: Rect,
        source: AnchorSource,
    },
    ShowFull,
    FallbackNative,
}

fn uia_dispatch(pod: &UiaPod, env: UiaEnv) -> UiaDispatch {
    if env.stopped || !env.same_generation || !env.same_input {
        return UiaDispatch::Ignore;
    }
    if pod.external_focus != 0 {
        if pod.verdict == V_NEG {
            return UiaDispatch::Hide;
        }
        if !env.observer_ok {
            return UiaDispatch::Ignore;
        }
        if pod.verdict == V_MAYBE {
            return if transient_retry_allowed(
                env.stopped,
                env.same_generation,
                env.same_input,
                env.observer_ok,
                pod.verdict,
                pod.has_rect == 1,
                true,
                pod.attempt,
            ) {
                UiaDispatch::Retry
            } else {
                UiaDispatch::Ignore
            };
        }
        let current_input = hwnd_from(pod.input);
        let external_input = hwnd_from(pod.external_focus);
        if pod.verdict != V_POS
            || !external_reveal_allowed(
                Some(current_input),
                external_input,
                pod.explicit_password,
            )
            || !(!env.has_text_focus || env.hidden)
        {
            return UiaDispatch::Ignore;
        }
        let Some((rect, source)) =
            external_reveal_anchor(pod.explicit_password, pod_anchor(pod))
        else {
            return if transient_retry_allowed(
                env.stopped,
                env.same_generation,
                env.same_input,
                env.observer_ok,
                pod.verdict,
                pod.has_rect == 1,
                true,
                pod.attempt,
            ) {
                UiaDispatch::Retry
            } else {
                UiaDispatch::Ignore
            };
        };
        return UiaDispatch::RevealExternal { rect, source };
    }
    if pod.refine == 1 {
        if pod.verdict == V_NEG {
            return UiaDispatch::Hide;
        }
        // Refine needs the live observation witness just like external
        // recovery and retry; a definite negative above may still hide.
        if !env.observer_ok {
            return UiaDispatch::Ignore;
        }
        if pod.verdict == V_POS {
            let Some((rect, source)) = pod_anchor(pod) else {
                if env.hidden && pod.explicit_password != Some(false) {
                    return UiaDispatch::Ignore;
                }
                return if transient_retry_allowed(
                    env.stopped,
                    env.same_generation,
                    env.same_input,
                    env.observer_ok,
                    pod.verdict,
                    false,
                    true,
                    pod.attempt,
                ) {
                    UiaDispatch::Retry
                } else {
                    UiaDispatch::Ignore
                };
            };
            if !reveal_allowed(
                RevealPath::Refine,
                env.hidden,
                pod.explicit_password,
                false,
            ) {
                return UiaDispatch::Ignore;
            }
            return UiaDispatch::RevealRefine { rect, source };
        }
        return if transient_retry_allowed(
            env.stopped,
            env.same_generation,
            env.same_input,
            env.observer_ok,
            pod.verdict,
            pod.has_rect == 1,
            true,
            pod.attempt,
        ) {
            UiaDispatch::Retry
        } else {
            UiaDispatch::Ignore
        };
    }
    match pod.verdict {
        V_POS => {
            if env.hidden && !env.ordinary_focus && pod.explicit_password == Some(true) {
                UiaDispatch::Ignore
            } else {
                UiaDispatch::ShowFull
            }
        }
        V_NEG => UiaDispatch::Hide,
        _ => {
            if transient_retry_allowed(
                env.stopped,
                env.same_generation,
                env.same_input,
                env.observer_ok,
                pod.verdict,
                pod.has_rect == 1,
                false,
                pod.attempt,
            ) {
                UiaDispatch::Retry
            } else {
                UiaDispatch::FallbackNative
            }
        }
    }
}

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
    invalidate_backdrop: bool,
}

#[derive(Clone, Copy)]
struct Job {
    generation: u64,
    hwnd: isize,
    refine: bool,
    external_focus: isize,
    attempt: u8,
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
    started_ms: u64,
    source: Option<AnchorSource>,
    explicit_password: Option<bool>,
    job_hwnd: isize,
    attempt: u8,
}

#[derive(Clone, Copy)]
struct CaretRead {
    positive: bool,
    rect: Option<Rect>,
    explicit_password: Option<bool>,
}

static EVENTS: Mutex<EventQueue> = Mutex::new(EventQueue {
    items: VecDeque::new(),
    moved: None,
    wake: false,
    invalidate_backdrop: false,
});
static SLOT: Mutex<Slot> = Mutex::new(Slot {
    pending: None,
    busy: false,
    again: None,
});
static JOIN: Mutex<Option<(JoinHandle<()>, mpsc::Receiver<()>)>> = Mutex::new(None);
static LAYOUT_POLLING: AtomicBool = AtomicBool::new(false);
static HOOK_FG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_INVOKED: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_OBJ: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_SCROLL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_CONTENT_SCROLL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static FOCUS_HWND: AtomicIsize = AtomicIsize::new(0);
static HIDE_DEADLINE: AtomicU64 = AtomicU64::new(0);
static LAST_CARET_MOVE_MS: AtomicU64 = AtomicU64::new(0);
static LAST_FOCUS_TIME: AtomicU32 = AtomicU32::new(0);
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
// Generation of the ordinary initial focus that has not yet performed its
// first reveal. Once consumed, a hidden/hiding re-show in the same epoch must
// carry explicit non-password evidence. Zero means no fresh focus token.
static ORDINARY_FOCUS_GEN: AtomicU64 = AtomicU64::new(0);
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
    LAYOUT_POLLING.store(false, Ordering::Release);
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
        let (items, moved, invalidate) = {
            let Ok(mut queue) = EVENTS.lock() else {
                return saw_foreground;
            };
            queue.wake = false;
            if queue.items.is_empty() && queue.moved.is_none() && !queue.invalidate_backdrop {
                break;
            }
            let items = std::mem::take(&mut queue.items);
            let moved = queue.moved.take();
            let invalidate = std::mem::take(&mut queue.invalidate_backdrop);
            (items, moved, invalidate)
        };
        if STOPPED.load(Ordering::Acquire) {
            break;
        }
        if invalidate {
            invalidate_backdrop_on_ui();
        }
        if apply_batch(items, moved) {
            saw_foreground = true;
        }
    }
    saw_foreground
}

fn invalidate_backdrop_on_ui() {
    crate::present::invalidate_backdrop();
}

fn fresh_ordinary_focus(generation: u64) -> bool {
    generation != 0 && ORDINARY_FOCUS_GEN.load(Ordering::Acquire) == generation
}

fn consume_ordinary_focus(generation: u64) {
    let token = ORDINARY_FOCUS_GEN.load(Ordering::Acquire);
    let next = ordinary_focus_after_consume(token, generation);
    if next != token {
        let _ = ORDINARY_FOCUS_GEN.compare_exchange(
            token,
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

fn enqueue_retry(pod: &UiaPod) {
    if STOPPED.load(Ordering::Acquire) {
        return;
    }
    enqueue(Job {
        generation: pod.generation,
        hwnd: pod.job_hwnd,
        refine: pod.refine != 0,
        external_focus: pod.external_focus,
        attempt: pod.attempt.saturating_add(1),
    });
}

pub fn on_uia() {
    let Some(pod) = UIA_RESULT.lock().ok().and_then(|mut slot| slot.take()) else {
        return;
    };
    let stopped = STOPPED.load(Ordering::Acquire);
    let same_generation = pod.generation == GEN.load(Ordering::Acquire);
    let target = switch_layout::target_hwnd();
    let same_input = !stopped
        && same_generation
        && pod.input != 0
        && foreground_input(target) == Some(hwnd_from(pod.input));
    let observer_ok = if stopped || !same_generation || !same_input {
        false
    } else if pod.external_focus != 0 || pod.refine == 1 {
        observation_owner().is_some()
    } else {
        true
    };
    let env = UiaEnv {
        stopped,
        same_generation,
        same_input,
        observer_ok,
        hidden: present::needs_reveal(),
        has_text_focus: has_text_focus(),
        ordinary_focus: fresh_ordinary_focus(pod.generation),
    };
    match uia_dispatch(&pod, env) {
        UiaDispatch::Ignore => {}
        UiaDispatch::Hide => {
            cancel_pending();
            arm_hide(false);
        }
        UiaDispatch::Retry => enqueue_retry(&pod),
        UiaDispatch::RevealExternal { rect, source } => {
            let _ = reveal(
                rect,
                source,
                pod.started_ms,
                true,
                pod.generation,
                RevealPath::External,
                pod.explicit_password,
            );
        }
        UiaDispatch::RevealRefine { rect, source } => {
            let _ = reveal(
                rect,
                source,
                pod.started_ms,
                true,
                pod.generation,
                RevealPath::Refine,
                pod.explicit_password,
            );
        }
        UiaDispatch::ShowFull => show_classified(&pod),
        UiaDispatch::FallbackNative => {
            let caret = read_caret(target);
            if caret.positive {
                place_native_caret(&caret, pod.generation);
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
        update_layout_polling(false);
        present::hide();
    }
}

fn hide_due(deadline: u64, now: u64) -> bool {
    deadline != 0 && now >= deadline
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PollingChange {
    None,
    Start,
    Stop,
}

fn polling_change(watching: bool, authorized: bool) -> PollingChange {
    match (watching, authorized) {
        (false, true) => PollingChange::Start,
        (true, false) => PollingChange::Stop,
        _ => PollingChange::None,
    }
}

/// The 24 ms layout poll is authorized text-focus work, not observation: it
/// must stop as soon as the pill is hidden/unauthorized and start again on
/// reveal. Keeping its state here avoids resetting an already-running timer
/// on every caret refinement.
fn update_layout_polling(authorized: bool) {
    loop {
        let watching = LAYOUT_POLLING.load(Ordering::Acquire);
        match polling_change(watching, authorized) {
            PollingChange::None => return,
            PollingChange::Start => {
                if LAYOUT_POLLING
                    .compare_exchange(watching, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    switch_layout::start_watching();
                    return;
                }
            }
            PollingChange::Stop => {
                if LAYOUT_POLLING
                    .compare_exchange(watching, false, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    switch_layout::stop_watching();
                    return;
                }
            }
        }
    }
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
    update_layout_polling(false);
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
                if on_focus(item.hwnd, false, item.time) { queued_full = true; }
            }
            QueueKind::Foreground => {
                if on_focus(item.hwnd, true, item.time) { queued_full = true; }
                saw_foreground = true;
            }
            QueueKind::Invoked => {
                // Default-action accessibility notification (not a mouse/key hook).
                // Toolbars can invoke a button without giving up the editor's HWND.
                let target = switch_layout::target_hwnd();
                if !event_older(item.time, LAST_FOCUS_TIME.load(Ordering::Acquire))
                    && ancestor_root(hwnd_from(item.hwnd)) == target
                    && foreground_input(target).is_some()
                {
                    GEN.fetch_add(1, Ordering::AcqRel);
                    ORDINARY_FOCUS_GEN.store(0, Ordering::Release);
                    cancel_pending();
                    arm_hide(true);
                    if observation_owner().is_some() {
                        RECOVERY_SINCE.store(u64::from(item.time) + 1, Ordering::Release);
                    }
                    queued_full = true;
                }
            }
            QueueKind::Hide | QueueKind::Destroy => {
                on_gone(item.hwnd, item.id_object, item.child, item.time)
            }
        }
    }
    if let Some(moved) = moved {
        if !queued_full {
            apply_move(moved);
        } else if TEXT_KNOWN.load(Ordering::Acquire) {
            refresh_live_caret();
        }
    }
    saw_foreground
}

fn refresh_live_caret() {
    let Some(owner) = observation_owner() else { return; };
    let Some(input) = foreground_input(owner.window()) else { return; };
    let caret = read_caret(owner.window());
    if let Some(rect) = caret.rect {
        let _ = reveal(
            rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
            owner.epoch,
            RevealPath::Recovery,
            caret.explicit_password,
        );
    } else if class_matches(input) {
        arm_hide(true);
    }
}

fn on_focus(hwnd: isize, foreground: bool, time: u32) -> bool {
    let window = hwnd_from(hwnd);
    let root = ancestor_root(window);
    let target = switch_layout::target_hwnd();
    let tray = tray_hwnd();
    if event_older(time, LAST_FOCUS_TIME.load(Ordering::Acquire)) {
        return false;
    }
    if !tray.0.is_null() && hwnd == tray.0 as isize {
        // Our own tray/menu takes foreground: dismiss the pill immediately.
        LAST_FOCUS_TIME.store(time, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
        ORDINARY_FOCUS_GEN.store(0, Ordering::Release);
        cancel_pending();
        let _ = observation_owner();
        arm_hide(false);
        return true;
    }
    // A WinEvent identifies what emitted the notification, not necessarily
    // the input window. A late notification from an unrelated sibling or an
    // outgoing window cannot supersede the live foreground queue's focus.
    let Some(input) = foreground_input(root) else {
        let relevant = foreground || (!target.0.is_null() && root == target);
        if relevant {
            LAST_FOCUS_TIME.store(time, Ordering::Release);
            GEN.fetch_add(1, Ordering::AcqRel);
            ORDINARY_FOCUS_GEN.store(0, Ordering::Release);
            cancel_pending();
            let _ = observation_owner();
            arm_hide(false);
            return true;
        }
        let _ = observation_owner();
        return false;
    };
    if !event_can_describe_input(hwnd, root.0 as isize, Some(input.0 as isize)) {
        let _ = observation_owner();
        return false;
    }
    LAST_FOCUS_TIME.store(time, Ordering::Release);
    present::cancel_interaction();
    RECOVERY_SINCE.store(0, Ordering::Release);
    let generation = GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    ORDINARY_FOCUS_GEN.store(ordinary_focus_after_focus(generation), Ordering::Release);
    TEXT_KNOWN.store(false, Ordering::Release);
    update_layout_polling(false);
    FOCUS_HWND.store(input.0 as isize, Ordering::Release);
    switch_layout::remember_target(root);
    if observation_owner().is_none() { drop_witness(); }
    let caret = read_caret(root);
    if caret.positive {
        place_native_caret(&caret, generation);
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
        attempt: 0,
    });
    true
}

fn on_gone(hwnd: isize, id_object: i32, child: i32, time: u32) {
    if event_older(time, LAST_FOCUS_TIME.load(Ordering::Acquire)) {
        return;
    }
    let live_root = live_same_focus(hwnd);
    match gone_action(id_object, child, same_focus(hwnd), live_root) {
        GoneAction::Ignore => {}
        GoneAction::Reclassify => {
            // Shared-HWND virtual children (Chromium/Electron DOM changes)
            // hide/destroy constantly. Keep the frame and re-check the field
            // instead of treating the child event as native focus loss.
            reclassify_current();
        }
        GoneAction::ReclassifyRevoke => {
            // `OBJID_CLIENT child==0` and `OBJID_WINDOW` events on a live
            // same input/root used to drop the only layout witness forever.
            // Revoke paint authorization immediately (the existing 80 ms hide
            // timer/fade still governs pixels), invalidate in-flight
            // generations and reclassify: a positive same-focus result may
            // recover, while a definite non-text result still hides and drops
            // observation. Carry a still-unconsumed ordinary-focus allowance
            // to the new generation so a password field's initial focus is
            // not turned into a hidden re-show by early Chromium/Electron
            // churn; a consumed token stays clear.
            let old_generation = GEN.fetch_add(1, Ordering::AcqRel);
            let new_generation = old_generation.wrapping_add(1);
            let token = ORDINARY_FOCUS_GEN.load(Ordering::Acquire);
            ORDINARY_FOCUS_GEN.store(
                ordinary_focus_after_revoke(token, old_generation, new_generation),
                Ordering::Release,
            );
            RECOVERY_SINCE.store(0, Ordering::Release);
            cancel_pending();
            arm_hide(true);
            reclassify_current();
        }
        GoneAction::Hide => {
            GEN.fetch_add(1, Ordering::AcqRel);
            ORDINARY_FOCUS_GEN.store(0, Ordering::Release);
            RECOVERY_SINCE.store(0, Ordering::Release);
            cancel_pending();
            arm_hide(false);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoneAction {
    Ignore,
    Reclassify,
    ReclassifyRevoke,
    Hide,
}

fn gone_action(id_object: i32, child: i32, same_focus: bool, live_root: bool) -> GoneAction {
    if id_object != OBJID_WINDOW.0 && id_object != OBJID_CLIENT.0 {
        return GoneAction::Ignore;
    }
    if !same_focus {
        return GoneAction::Ignore;
    }
    if !live_root {
        return GoneAction::Hide;
    }
    if id_object == OBJID_CLIENT.0 && child != 0 {
        GoneAction::Reclassify
    } else {
        GoneAction::ReclassifyRevoke
    }
}

fn live_same_focus(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let window = hwnd_from(hwnd);
    if !unsafe { IsWindow(Some(window)) }.as_bool() {
        return false;
    }
    let target = switch_layout::target_hwnd();
    if target.0.is_null() {
        return false;
    }
    foreground_input(target).is_some_and(|input| input.0 as isize == hwnd || native_related(window, input))
}

fn reclassify_current() {
    let generation = GEN.load(Ordering::Acquire);
    let hwnd = FOCUS_HWND.load(Ordering::Acquire);
    if generation != 0 && hwnd != 0 {
        enqueue(Job {
            generation,
            hwnd,
            refine: false,
            external_focus: 0,
            attempt: 0,
        });
    }
}

fn apply_move(moved: Moved) {
    if !TEXT_KNOWN.load(Ordering::Acquire) {
        recover_on_caret(moved);
        return;
    }
    let Some(owner) = observation_owner() else { return; };
    let Some(input) = foreground_input(owner.window()) else { return; };
    // A LOCATIONCHANGE event, including OBJID_CARET, must belong to the
    // current focused input; foreign caret events are ignored here and in
    // the hook.
    if moved.hwnd != input.0 as isize {
        return;
    }
    let caret = read_caret(owner.window());
    if let Some(rect) = caret.rect {
        let _ = reveal(
            rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
            owner.epoch,
            RevealPath::Refine,
            caret.explicit_password,
        );
    } else if class_matches(input) {
        arm_hide(true);
    }
    enqueue(Job {
        generation: owner.epoch,
        hwnd: input.0 as isize,
        refine: true,
        external_focus: 0,
        attempt: 0,
    });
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
    let caret = read_caret(owner.window());
    if let Some(rect) = caret.rect.filter(|rect| {
        validate_geometry(
            owner.window(),
            input,
            *rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
        )
        .is_some()
    }) {
        let _ = reveal(
            rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
            owner.epoch,
            RevealPath::Recovery,
            caret.explicit_password,
        );
    } else {
        // Same revalidation as layout-triggered reveal: a virtual editor
        // must provide a fresh active rect, with no element/cursor fallback.
        reveal_after_layout(owner, input);
    }
}

/// Returns true when `time` is older than `latest` on the wrapping 32-bit
/// WinEvent tick clock. `latest == 0` is the "no previous event yet" sentinel
/// used by `LAST_FOCUS_TIME`, so nothing is considered stale at startup.
fn event_older(time: u32, latest: u32) -> bool {
    latest != 0 && time != latest && latest.wrapping_sub(time) < (1 << 31)
}

pub(crate) fn labels_need_refresh(newly_authorized: bool, published: u64, generation: u64) -> bool {
    newly_authorized || published != generation
}

fn show_classified(pod: &UiaPod) {
    let target = switch_layout::target_hwnd();
    if let Some((rect, source)) = pod_anchor(pod) {
        if validate_geometry(
            target,
            hwnd_from(pod.input),
            rect,
            source,
            pod.started_ms,
            true,
        )
        .is_some()
        {
            let _ = reveal(
                rect,
                source,
                pod.started_ms,
                true,
                pod.generation,
                RevealPath::OrdinaryFocus,
                pod.explicit_password,
            );
            return;
        }
    }
    // No usable UIA rectangle: only a freshly validated native caret may
    // reveal the pill. Never fall back to the mouse cursor.
    let caret = read_caret(target);
    if let Some(rect) = caret.rect {
        let _ = reveal(
            rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
            pod.generation,
            RevealPath::OrdinaryFocus,
            caret.explicit_password,
        );
        return;
    }
    arm_hide(true);
}

fn place_native_caret(caret: &CaretRead, generation: u64) {
    if let Some(rect) = caret.rect {
        let _ = reveal(
            rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
            generation,
            RevealPath::OrdinaryFocus,
            caret.explicit_password,
        );
    } else {
        // Blinking/positive caret without usable geometry is unreliable:
        // hide instead of painting at the pointer.
        arm_hide(true);
    }
}

fn reveal(
    anchor: Rect,
    source: AnchorSource,
    started_ms: u64,
    identity_checked: bool,
    generation: u64,
    path: RevealPath,
    explicit_password: Option<bool>,
) -> bool {
    if STOPPED.load(Ordering::Acquire) {
        return false;
    }
    if generation == 0 || generation != GEN.load(Ordering::Acquire) {
        return false;
    }
    let recovery_armed = RECOVERY_SINCE.load(Ordering::Acquire) != 0;
    if !reveal_gate(
        path,
        present::needs_reveal(),
        recovery_armed,
        explicit_password,
        fresh_ordinary_focus(generation),
    ) {
        return false;
    }
    let target = switch_layout::target_hwnd();
    let Some(identity) = native_witness(target) else {
        arm_hide(false);
        return false;
    };
    let input = hwnd_from(identity.input);
    if validate_geometry(target, input, anchor, source, started_ms, identity_checked).is_none() {
        let focus_lost = foreground_input(target) != Some(input)
            || !window_visible_ready(target)
            || gui_blocks_input(input);
        if focus_lost {
            arm_hide(false);
        } else {
            arm_hide(true);
        }
        return false;
    }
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
            return false;
        }
        LABELS_FOR.store(generation, Ordering::Release);
    }
    update_layout_polling(true);
    present::show_at(anchor, false);
    // The first authorized reveal of this epoch spent its ordinary-focus
    // allowance; any later hidden/hiding re-show needs explicit non-password
    // evidence.
    consume_ordinary_focus(generation);
    true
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
        let Some(explicit_password) = native_style_password(style) else {
            return;
        };
        if !external_evidence_allowed(Some(explicit_password)) {
            return;
        }
        let thread = unsafe { GetWindowThreadProcessId(input, None) };
        if let Some(rect) = (thread != 0).then(|| gui_thread(thread)).flatten()
            .filter(|info| native_caret_matches(input, info.hwndFocus, info.hwndCaret)
                && !gui_blocks_caret(info)).as_ref().and_then(screen_caret)
            .filter(|rect| {
                validate_geometry(
                    owner.window(),
                    input,
                    *rect,
                    AnchorSource::NativeCaret,
                    present::ticks(),
                    true,
                )
                .is_some()
            })
        {
            let _ = reveal(
                rect,
                AnchorSource::NativeCaret,
                present::ticks(),
                true,
                owner.epoch,
                RevealPath::External,
                Some(explicit_password),
            );
            return;
        }
    }
    // A virtual field (browser, Electron, Scintilla) needs fresh geometry
    // and a non-password verdict from its focused provider, never a cursor
    // fallback.
    enqueue(Job {
        generation: owner.epoch,
        hwnd: owner.hwnd,
        refine: true,
        external_focus: input.0 as isize,
        attempt: 0,
    });
}

fn external_reveal_allowed(
    current: Option<HWND>,
    input: HWND,
    explicit_password: Option<bool>,
) -> bool {
    current == Some(input) && external_evidence_allowed(explicit_password)
}

fn arm_hide(may_observe_same_input: bool) {
    present::cancel_interaction();
    TEXT_KNOWN.store(false, Ordering::Release);
    let token = ORDINARY_FOCUS_GEN.load(Ordering::Acquire);
    let next_token = ordinary_focus_after_arm_hide(token, may_observe_same_input);
    if next_token != token {
        ORDINARY_FOCUS_GEN.store(next_token, Ordering::Release);
    }
    update_layout_polling(false);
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
        explicit_password: None,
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
    const EMPTY: CaretRead = CaretRead {
        positive: false,
        rect: None,
        explicit_password: None,
    };
    if !native_caret_matches(input, info.hwndFocus, info.hwndCaret) || gui_blocks_caret(info) {
        return EMPTY;
    }
    if !class_matches(input) {
        return EMPTY;
    }
    let style = unsafe { GetWindowLongPtrW(input, GWL_STYLE) };
    let Some(explicit_password) = native_style_password(style) else {
        return EMPTY;
    };
    let root = ancestor_root(input);
    if !window_visible_ready(root) || !unsafe { IsWindowVisible(input) }.as_bool() {
        return EMPTY;
    }
    let rect = screen_caret(info);
    let rect = rect.filter(|rect| {
        validate_geometry(
            root,
            input,
            *rect,
            AnchorSource::NativeCaret,
            present::ticks(),
            true,
        )
        .is_some()
    });
    let blinking = info.flags.contains(GUI_CARETBLINKING);
    CaretRead {
        positive: rect.is_some() || blinking,
        rect,
        explicit_password: Some(explicit_password),
    }
}

fn gui_blocks_caret(info: &GUITHREADINFO) -> bool {
    const BLOCKING: u32 = GUI_INMOVESIZE.0
        | GUI_INMENUMODE.0
        | GUI_SYSTEMMENUMODE.0
        | GUI_POPUPMENUMODE.0;
    info.flags.0 & BLOCKING != 0
}

fn window_visible_ready(root: HWND) -> bool {
    !root.0.is_null()
        && unsafe { IsWindow(Some(root)) }.as_bool()
        && unsafe { IsWindowVisible(root) }.as_bool()
        && !unsafe { IsIconic(root) }.as_bool()
}

fn gui_blocks_input(input: HWND) -> bool {
    let thread = unsafe { GetWindowThreadProcessId(input, None) };
    thread == 0 || gui_thread(thread).is_none_or(|info| gui_blocks_caret(&info))
}

fn anchor_bounds_for(input: HWND, anchor: Rect) -> Option<AnchorBounds> {
    if input.0.is_null() {
        return None;
    }
    let mut client = RECT::default();
    unsafe { GetClientRect(input, &mut client) }.ok()?;
    let mut top_left = POINT { x: client.left, y: client.top };
    let mut bottom_right = POINT { x: client.right, y: client.bottom };
    if !to_screen(input, &mut top_left) || !to_screen(input, &mut bottom_right) {
        return None;
    }
    let host = Rect {
        x: top_left.x,
        y: top_left.y,
        w: bottom_right.x.checked_sub(top_left.x)?,
        h: bottom_right.y.checked_sub(top_left.y)?,
    };
    if host.w <= 0 || host.h <= 0 {
        return None;
    }
    let center_x = ((i64::from(anchor.x) + i64::from(anchor.w.max(0)) / 2)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX))) as i32;
    let center_y = ((i64::from(anchor.y) + i64::from(anchor.h.max(0)) / 2)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX))) as i32;
    let monitor = unsafe {
        MonitorFromPoint(
            POINT { x: center_x, y: center_y },
            MONITOR_DEFAULTTONEAREST,
        )
    };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let monitor_rect = Rect {
        x: info.rcMonitor.left,
        y: info.rcMonitor.top,
        w: info.rcMonitor.right.checked_sub(info.rcMonitor.left)?,
        h: info.rcMonitor.bottom.checked_sub(info.rcMonitor.top)?,
    };
    if monitor_rect.w <= 0 || monitor_rect.h <= 0 {
        return None;
    }
    Some(AnchorBounds { host, monitor: monitor_rect })
}

fn validate_geometry(
    root: HWND,
    input: HWND,
    rect: Rect,
    source: AnchorSource,
    started_ms: u64,
    identity_checked: bool,
) -> Option<u8> {
    if !window_visible_ready(root) || ancestor_root(input) != root {
        return None;
    }
    if !unsafe { IsWindowVisible(input) }.as_bool() || gui_blocks_input(input) {
        return None;
    }
    let bounds = anchor_bounds_for(input, rect)?;
    let evidence = AnchorEvidence {
        rect,
        source,
        job_started_ms: started_ms,
        last_caret_move_ms: LAST_CARET_MOVE_MS.load(Ordering::Acquire),
        now_ms: present::ticks(),
        element_identity_checked: identity_checked,
        non_password: None,
    };
    crate::pill_geom::validate_anchor(&evidence, &bounds)
        .filter(|confidence| *confidence >= crate::pill_geom::MIN_REVEAL_CONFIDENCE)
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
    let width = area.right.checked_sub(area.left)?;
    let height = area.bottom.checked_sub(area.top)?;
    if width < 0 || height <= 0 {
        return None;
    }
    if width > crate::pill_geom::CARET_MAX_WIDTH
        || height > crate::pill_geom::CARET_MAX_HEIGHT
    {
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
    let width = bottom_right.x.checked_sub(top_left.x)?;
    let height = bottom_right.y.checked_sub(top_left.y)?;
    if width < 0 || height <= 0 {
        return None;
    }
    if width > crate::pill_geom::CARET_MAX_WIDTH
        || height > crate::pill_geom::CARET_MAX_HEIGHT
    {
        return None;
    }
    Some(Rect {
        x: top_left.x,
        y: top_left.y,
        w: width,
        h: height,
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

fn pod_anchor(pod: &UiaPod) -> Option<(Rect, AnchorSource)> {
    let rect = pod_rect_opt(pod)?;
    Some((rect, pod.source.unwrap_or(AnchorSource::UiaCaret)))
}

fn is_scroll_invalidation(event: u32) -> bool {
    event == EVENT_SYSTEM_SCROLLINGSTART
        || event == EVENT_SYSTEM_SCROLLINGEND
        || event == EVENT_OBJECT_CONTENTSCROLLED
}

/// Window-level moves/show/hide of the active foreground root change the
/// pixels behind the pill. Caret/child/object churn must not trigger a
/// recomposition on every keystroke, so only `OBJID_WINDOW` events on the
/// target root (or a window rooted at it) qualify.
fn should_invalidate_backdrop(
    event: u32,
    id_object: i32,
    hwnd: isize,
    hwnd_root: isize,
    target_root: isize,
    text_known: bool,
) -> bool {
    if !text_known || target_root == 0 || hwnd == 0 {
        return false;
    }
    if event != EVENT_OBJECT_LOCATIONCHANGE
        && event != EVENT_OBJECT_SHOW
        && event != EVENT_OBJECT_HIDE
    {
        return false;
    }
    if id_object != OBJID_WINDOW.0 {
        return false;
    }
    hwnd == target_root || hwnd_root == target_root
}

fn mark_backdrop_invalidated() {
    let Ok(mut queue) = EVENTS.lock() else {
        return;
    };
    queue.invalidate_backdrop = true;
    queue.wake = true;
    drop(queue);
    post_wake();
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
    store_hook(
        &HOOK_SCROLL,
        hook_range(EVENT_SYSTEM_SCROLLINGSTART, EVENT_SYSTEM_SCROLLINGEND, flags),
    );
    store_hook(
        &HOOK_CONTENT_SCROLL,
        hook_range(EVENT_OBJECT_CONTENTSCROLLED, EVENT_OBJECT_CONTENTSCROLLED, flags),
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
    for slot in [
        &HOOK_FG,
        &HOOK_OBJ,
        &HOOK_INVOKED,
        &HOOK_SCROLL,
        &HOOK_CONTENT_SCROLL,
    ] {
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
    thread: u32,
    time: u32,
) {
    if STOPPED.load(Ordering::Acquire) {
        return;
    }
    let tray = tray_hwnd();
    let own = is_our_window(hwnd);
    // Our tray taking foreground (context menu) must dismiss the pill; every
    // other event for our own HWNDs is dropped.
    let tray_foreground = event == EVENT_SYSTEM_FOREGROUND
        && !tray.0.is_null()
        && hwnd.0 == tray.0;
    if own && !tray_foreground {
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_FOCUS {
        crate::auto_edit::cancel();
    }
    let raw = hwnd.0 as isize;
    if is_scroll_invalidation(event) {
        // The hook only marks the cached backdrop dirty and wakes the UI
        // thread; the actual invalidation runs in on_wake.
        let target = switch_layout::target_hwnd();
        let relevant = raw == 0
            || raw == FOCUS_HWND.load(Ordering::Acquire)
            || (!target.0.is_null()
                && (raw == target.0 as isize || ancestor_root(hwnd) == target));
        if relevant {
            mark_backdrop_invalidated();
        }
        return;
    }
    if raw == 0 {
        return;
    }
    let kept = event == EVENT_OBJECT_INVOKED || event == EVENT_OBJECT_FOCUS
        || event == EVENT_OBJECT_LOCATIONCHANGE
        || event == EVENT_OBJECT_SHOW
        || event == EVENT_SYSTEM_FOREGROUND
        || event == EVENT_OBJECT_HIDE
        || event == EVENT_OBJECT_DESTROY;
    if !kept {
        return;
    }
    let text_known = TEXT_KNOWN.load(Ordering::Acquire);
    let target = switch_layout::target_hwnd();
    let target_raw = target.0 as isize;
    let window_event = event == EVENT_OBJECT_LOCATIONCHANGE
        || event == EVENT_OBJECT_SHOW
        || event == EVENT_OBJECT_HIDE;
    let invalidate_window = if window_event && text_known && target_raw != 0
        && id_object == OBJID_WINDOW.0
    {
        let hwnd_root = if raw == target_raw {
            raw
        } else {
            ancestor_root(hwnd).0 as isize
        };
        should_invalidate_backdrop(
            event,
            id_object,
            raw,
            hwnd_root,
            target_raw,
            text_known,
        )
    } else {
        false
    };
    if event == EVENT_OBJECT_SHOW {
        if invalidate_window {
            mark_backdrop_invalidated();
        }
        return;
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE && invalidate_window {
        // Post the backdrop invalidation before the caret tracking below can
        // reject this window-level event as a non-caret movement.
        mark_backdrop_invalidated();
    }
    let Ok(mut queue) = EVENTS.lock() else {
        return;
    };
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if event_older(time, LAST_FOCUS_TIME.load(Ordering::Acquire)) {
            return;
        }
        let focus = FOCUS_HWND.load(Ordering::Acquire);
        let text = text_known;
        let moved = Moved { hwnd: raw, id_object, time };
        if text {
            let witness = WITNESS.lock().ok().and_then(|w| *w);
            if !text_move_allowed(&moved, thread, focus, witness) {
                return;
            }
        } else {
            let armed = RECOVERY_SINCE.load(Ordering::Acquire);
            let witness = WITNESS.lock().ok().and_then(|w| *w);
            let Some(w) = witness else { return; };
            if armed == 0
                || id_object != OBJID_CARET.0
                || (thread != 0 && thread != w.thread)
                || !recovery_event(moved, armed, w.input)
            {
                return;
            }
        }
        if queue.moved.is_some_and(|old| event_older(time, old.time)) {
            return;
        }
        queue.moved = Some(moved);
        LAST_CARET_MOVE_MS.store(present::ticks(), Ordering::Release);
    } else {
        let kind = if event == EVENT_OBJECT_FOCUS {
            QueueKind::Focus
        } else if event == EVENT_SYSTEM_FOREGROUND {
            queue.invalidate_backdrop = true;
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
        if invalidate_window {
            queue.invalidate_backdrop = true;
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

fn text_move_allowed(
    moved: &Moved,
    event_thread: u32,
    focus: isize,
    witness: Option<Witness>,
) -> bool {
    if moved.hwnd == 0 || focus == 0 || moved.hwnd != focus {
        return false;
    }
    if moved.id_object == OBJID_CARET.0 {
        return witness.is_some_and(|w| {
            w.input == moved.hwnd && (event_thread == 0 || event_thread == w.thread)
        });
    }
    witness.is_none_or(|w| {
        w.input == moved.hwnd && (event_thread == 0 || event_thread == w.thread)
    })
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
    let (ready_tx, ready_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = match std::thread::Builder::new()
        .name("lng-uia".to_string())
        .spawn(move || uia_thread(ready_tx, done_tx))
    {
        Ok(handle) => handle,
        Err(_) => return,
    };
    // Store the handle before waiting so a slow COM startup can still be
    // joined with a bound during shutdown.
    if let Ok(mut slot) = JOIN.lock() {
        *slot = Some((handle, done_rx));
    } else {
        return;
    }
    let _ = ready_rx.recv_timeout(UIA_STARTUP_TIMEOUT);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShutdownOutcome {
    Completed,
    Detached,
}

fn shutdown_outcome(wait: Result<(), mpsc::RecvTimeoutError>) -> ShutdownOutcome {
    match wait {
        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => ShutdownOutcome::Completed,
        Err(mpsc::RecvTimeoutError::Timeout) => ShutdownOutcome::Detached,
    }
}

fn join_uia() {
    let Some((handle, done)) = JOIN.lock().ok().and_then(|mut slot| slot.take()) else {
        return;
    };
    let thread = UIA_TID.load(Ordering::Acquire);
    if thread != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    let outcome = shutdown_outcome(done.recv_timeout(UIA_SHUTDOWN_TIMEOUT));
    UIA_TID.store(0, Ordering::Release);
    match outcome {
        ShutdownOutcome::Completed => {
            let _ = handle.join();
        }
        ShutdownOutcome::Detached => {
            // A hung provider call can block the UIA/COM thread indefinitely.
            // Detach instead of blocking exit; the thread owns only local COM
            // state plus process-lifetime statics and is terminated by process
            // exit if it never returns. A late completion still releases COM
            // and exits through the normal path.
            drop(handle);
        }
    }
}

fn uia_thread(ready: mpsc::Sender<()>, done: mpsc::Sender<()>) {
    struct DoneGuard(mpsc::Sender<()>);
    impl Drop for DoneGuard {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let _done = DoneGuard(done);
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
    if STOPPED.load(Ordering::Acquire) {
        unsafe { CoUninitialize() };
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
            if STOPPED.load(Ordering::Acquire) {
                break;
            }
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
        let started_ms = present::ticks();
        let mut pod = match auto {
            Some(auto) => resolve(auto, &job),
            None => empty_pod(&job),
        };
        pod.started_ms = started_ms;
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
        started_ms: 0,
        source: None,
        explicit_password: None,
        job_hwnd: job.hwnd,
        attempt: job.attempt,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScintillaRead {
    NotScintilla,
    Caret(Rect),
    ReadOnly,
    Unavailable,
}

/// Apply a Scintilla probe result to a pod. Caret geometry from an
/// unobstructed, writable Scintilla control is explicitly non-password
/// (`Some(false)` in the canonical raw-IsPassword convention); read-only is a
/// definite negative and unavailable is an uncertain retryable result.
fn apply_scintilla_read(pod: &mut UiaPod, read: ScintillaRead) -> bool {
    match read {
        ScintillaRead::Caret(rect) => {
            pod.verdict = V_POS;
            pod.source = Some(AnchorSource::Scintilla);
            pod.explicit_password = Some(false);
            write_rect(pod, Some(rect));
            true
        }
        ScintillaRead::ReadOnly => {
            pod.verdict = V_NEG;
            pod.explicit_password = None;
            true
        }
        ScintillaRead::Unavailable => {
            pod.verdict = V_MAYBE;
            pod.explicit_password = None;
            true
        }
        ScintillaRead::NotScintilla => false,
    }
}

// Scintilla frequently has no native caret or UIA text range. Query only
// scalar position/geometry from the exact focused control on our UIA worker.
fn scintilla_caret(input: HWND) -> ScintillaRead {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT};
    let mut name = [0u16; 32];
    let n = unsafe { GetClassNameW(input, &mut name) } as usize;
    if n == 0 || n > name.len() { return ScintillaRead::NotScintilla; }
    if !name[..n].iter().copied().eq("Scintilla".encode_utf16()) {
        return ScintillaRead::NotScintilla;
    }
    if !unsafe { IsWindowVisible(input) }.as_bool()
        || !unsafe { IsWindowEnabled(input) }.as_bool()
        || unsafe { IsIconic(ancestor_root(input)) }.as_bool()
    {
        return ScintillaRead::Unavailable;
    }
    let style = unsafe { GetWindowLongPtrW(input, GWL_STYLE) };
    if style == 0 { return ScintillaRead::Unavailable; }
    if style & (ES_READONLY | ES_PASSWORD) as isize != 0 {
        return ScintillaRead::ReadOnly;
    }
    let read = |msg, l| {
        let mut value = 0;
        let ok = unsafe {
            SendMessageTimeoutW(
                input,
                msg,
                WPARAM(0),
                LPARAM(l),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                12,
                Some(&mut value),
            )
        };
        (ok.0 != 0).then_some(value as isize)
    };
    let Some(readonly) = read(2140, 0) else { return ScintillaRead::Unavailable; };
    if readonly != 0 { return ScintillaRead::ReadOnly; }
    let Some(pos) = read(2008, 0) else { return ScintillaRead::Unavailable; };
    if pos < 0 { return ScintillaRead::Unavailable; }
    let Some(px) = read(2164, pos).and_then(|v| i32::try_from(v).ok()) else {
        return ScintillaRead::Unavailable;
    };
    let Some(py) = read(2165, pos).and_then(|v| i32::try_from(v).ok()) else {
        return ScintillaRead::Unavailable;
    };
    let mut pt = POINT { x: px, y: py };
    let mut client = RECT::default();
    if unsafe { GetClientRect(input, &mut client) }.is_err() {
        return ScintillaRead::Unavailable;
    }
    if pt.x < 0 || pt.x >= client.right || pt.y < 0 || pt.y >= client.bottom
        || !to_screen(input, &mut pt)
    {
        return ScintillaRead::Unavailable;
    }
    ScintillaRead::Caret(Rect { x: pt.x, y: pt.y, w: 1, h: 1 })
}

fn native_edit_read_only(input: HWND) -> bool {
    if !class_matches(input) { return false; }
    let style = unsafe { GetWindowLongPtrW(input, GWL_STYLE) };
    style == 0 || style & ES_READONLY as isize != 0
}

fn apply_classified_evidence(
    pod: &mut UiaPod,
    external: bool,
    verdict: u8,
    rect: Option<Rect>,
    source: Option<AnchorSource>,
    explicit_password: Option<bool>,
) {
    pod.verdict = verdict;
    pod.explicit_password = explicit_password;
    if verdict == V_POS {
        pod.source = source;
        write_rect(pod, external_rect_filter(external, rect, explicit_password));
    }
}

fn resolve(auto: &IUIAutomation, job: &Job) -> UiaPod {
    let mut pod = empty_pod(job);
    let root = ancestor_root(hwnd_from(job.hwnd));
    let Some(input) = foreground_input(root) else { return pod; };
    pod.input = input.0 as isize;
    if !event_can_describe_input(job.hwnd, root.0 as isize, Some(pod.input))
        || (job.external_focus != 0 && job.external_focus != pod.input) { return pod; }
    if native_edit_read_only(input) {
        pod.verdict = V_NEG;
        return pod;
    }
    let scintilla = scintilla_caret(input);
    if foreground_input(root) != Some(input) { return pod; }
    if apply_scintilla_read(&mut pod, scintilla) { return pod; }
    let Ok(element) = (unsafe { auto.GetFocusedElement() }) else { return pod; };
    let host = hwnd_from(element_host(auto, &element));
    if !native_related(host, input) || ancestor_root(host) != root { return pod; }
    let external = job.external_focus != 0;
    let (verdict, rect, source) = classify(auto, &element, external);
    let explicit_password = canonical_password_evidence(explicit_password(&element));
    // Provider queries can cross a virtual button/editor change within one HWND.
    if !unsafe { auto.GetFocusedElement().and_then(|now| auto.CompareElements(&now, &element)) }
        .is_ok_and(|same| same.as_bool()) || foreground_input(root) != Some(input) { return pod; }
    apply_classified_evidence(&mut pod, external, verdict, rect, source, explicit_password);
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

fn classify(
    auto: &IUIAutomation,
    element: &IUIAutomationElement,
    external: bool,
) -> (u8, Option<Rect>, Option<AnchorSource>) {
    let Ok(kind) = (unsafe { element.CurrentControlType() }) else {
        return (V_MAYBE, None, None);
    };
    if is_negative_type(kind) || is_desktop(auto, element) {
        return (V_NEG, None, None);
    }
    let enabled = unsafe { element.CurrentIsEnabled() }.ok().map(|v| v.as_bool());
    let focused = unsafe { element.CurrentHasKeyboardFocus() }.ok().map(|v| v.as_bool());
    let offscreen = unsafe { element.CurrentIsOffscreen() }.ok().map(|v| v.as_bool());
    match element_state_verdict(enabled, focused, offscreen) {
        V_NEG => return (V_NEG, None, None),
        V_MAYBE => return (V_MAYBE, None, None),
        _ => {}
    }
    // TextPattern exposes readable text on many non-editors. Only an active
    // insertion range can supply caret geometry, never its inactive selection.
    let caret = pattern::<IUIAutomationTextPattern2>(element, UIA_TextPattern2Id)
        .as_ref().and_then(active_range);
    let read_only = value_readonly(element).or_else(|| caret.as_ref().and_then(|range|
        unsafe { range.GetAttributeValue(UIA_IsReadOnlyAttributeId) }.ok().and_then(|v| explicit_bool(&v))));
    let verdict = text_verdict(kind, read_only, caret.is_some());
    if verdict != V_POS { return (verdict, None, None); }
    let (rect, source) = if let Some(rect) = caret.as_ref().and_then(bounds) {
        (Some(rect), Some(AnchorSource::UiaCaret))
    } else if external {
        (None, None)
    } else if let Some(rect) = element_anchor(element) {
        (Some(rect), Some(AnchorSource::UiaElement))
    } else {
        (None, None)
    };
    (verdict, rect, source)
}

fn element_state_verdict(enabled: Option<bool>, focused: Option<bool>, offscreen: Option<bool>) -> u8 {
    if enabled == Some(false) || focused == Some(false) || offscreen == Some(true) {
        return V_NEG;
    }
    if enabled == Some(true) && focused == Some(true) && offscreen == Some(false) {
        V_POS
    } else {
        V_MAYBE
    }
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
        if !chunk.iter().all(|value| value.is_finite()) || chunk[2] < 0.0 || chunk[3] <= 0.0 {
            continue;
        }
        let rect = Rect {
            x: phys(chunk[0]),
            y: phys(chunk[1]),
            w: phys(chunk[2]).max(1),
            h: phys(chunk[3]).max(1),
        };
        if crate::pill_geom::is_plausible_caret(rect) {
            return Some(rect);
        }
    }
    None
}

fn phys(value: f64) -> i32 {
    value.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

fn element_anchor(element: &IUIAutomationElement) -> Option<Rect> {
    let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    let width = i64::from(rect.right) - i64::from(rect.left);
    let height = i64::from(rect.bottom) - i64::from(rect.top);
    if width <= 0 || height <= 0 || height > i64::from(crate::pill_geom::ELEMENT_MAX_HEIGHT) {
        return None;
    }
    let rect = Rect {
        x: rect.left,
        y: rect.top,
        w: i32::try_from(width).ok()?,
        h: height as i32,
    };
    crate::pill_geom::is_plausible_element(rect).then_some(rect)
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
    use super::*;

    fn sample_pod(verdict: u8, explicit_password: Option<bool>) -> UiaPod {
        UiaPod {
            generation: 7,
            verdict,
            refine: 0,
            input: 11,
            external_focus: 0,
            has_rect: 0,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            started_ms: 1,
            source: None,
            explicit_password,
            job_hwnd: 10,
            attempt: 0,
        }
    }

    fn anchored_pod(verdict: u8, explicit_password: Option<bool>) -> UiaPod {
        let mut pod = sample_pod(verdict, explicit_password);
        pod.source = Some(AnchorSource::UiaCaret);
        write_rect(&mut pod, Some(Rect { x: 10, y: 20, w: 1, h: 18 }));
        pod
    }

    fn base_env() -> UiaEnv {
        UiaEnv {
            stopped: false,
            same_generation: true,
            same_input: true,
            observer_ok: true,
            hidden: true,
            has_text_focus: false,
            ordinary_focus: true,
        }
    }

    #[test]
    fn external_password_truth_table_traverses_rect_filter_and_dispatch() {
        use super::*;
        let rect = Rect { x: 10, y: 20, w: 1, h: 18 };
        for (explicit_password, allowed) in [
            (Some(false), true),
            (Some(true), false),
            (None, false),
        ] {
            assert_eq!(external_evidence_allowed(explicit_password), allowed);
            let filtered = external_rect_filter(true, Some(rect), explicit_password);
            assert_eq!(filtered.is_some(), allowed);
            // Non-external classification may use a password field's rect for
            // ordinary focus; only external evidence is filtered.
            assert_eq!(external_rect_filter(false, Some(rect), explicit_password), Some(rect));
            assert_eq!(
                external_reveal_anchor(explicit_password, Some((rect, AnchorSource::UiaCaret)))
                    .is_some(),
                allowed
            );

            let mut pod = sample_pod(V_MAYBE, None);
            pod.external_focus = pod.input;
            for source in [None, Some(AnchorSource::UiaCaret)] {
                let mut applied = pod;
                apply_classified_evidence(
                    &mut applied,
                    true,
                    V_POS,
                    Some(rect),
                    source,
                    explicit_password,
                );
                assert_eq!(applied.explicit_password, explicit_password);
                assert_eq!(applied.has_rect == 1, allowed);
                assert_eq!(pod_anchor(&applied).is_some(), allowed);
                let mut env = base_env();
                env.hidden = true;
                env.has_text_focus = false;
                env.ordinary_focus = true;
                let expected = if allowed {
                    UiaDispatch::RevealExternal {
                        rect,
                        source: source.unwrap_or(AnchorSource::UiaCaret),
                    }
                } else {
                    UiaDispatch::Ignore
                };
                assert_eq!(uia_dispatch(&applied, env), expected);
            }

            let current = hwnd_from(pod.input);
            assert_eq!(external_reveal_allowed(Some(current), current, explicit_password), allowed);
            assert!(!external_reveal_allowed(None, current, explicit_password));
            assert!(!external_reveal_allowed(
                Some(hwnd_from(pod.input + 1)),
                current,
                explicit_password
            ));

            // Non-external classification retains the ordinary-focus rect
            // (password fields are allowed to show on ordinary focus).
            let mut ordinary = sample_pod(V_MAYBE, None);
            apply_classified_evidence(
                &mut ordinary,
                false,
                V_POS,
                Some(rect),
                Some(AnchorSource::UiaCaret),
                explicit_password,
            );
            assert_eq!(ordinary.has_rect, 1);
            assert_eq!(ordinary.explicit_password, explicit_password);
        }
    }

    #[test]
    fn hidden_reshow_requires_explicit_nonpassword_unless_fresh_ordinary_focus() {
        use super::*;
        let rect = Rect { x: 10, y: 20, w: 1, h: 18 };
        for explicit_password in [Some(false), Some(true), None] {
            let proven = explicit_password == Some(false);
            assert!(reveal_allowed(RevealPath::OrdinaryFocus, false, explicit_password, false));
            // Ordinary initial focus of a password field may show the pill.
            assert!(reveal_allowed(RevealPath::OrdinaryFocus, true, explicit_password, true));
            // Once that epoch's ordinary token is spent, hidden re-show
            // requires explicit non-password evidence.
            assert_eq!(
                reveal_allowed(RevealPath::OrdinaryFocus, true, explicit_password, false),
                proven
            );
            assert!(reveal_allowed(RevealPath::Refine, false, explicit_password, false));
            assert_eq!(
                reveal_allowed(RevealPath::Refine, true, explicit_password, true),
                proven
            );
            assert_eq!(
                reveal_allowed(RevealPath::Recovery, true, explicit_password, true),
                proven
            );
            assert!(reveal_allowed(RevealPath::Recovery, false, explicit_password, false));
            // External layout recovery always requires Some(false), even if
            // another path says ordinary focus.
            assert_eq!(
                reveal_allowed(RevealPath::External, true, explicit_password, true),
                proven
            );
            assert_eq!(
                reveal_allowed(RevealPath::External, false, explicit_password, true),
                proven
            );

            let mut refine = anchored_pod(V_POS, explicit_password);
            refine.refine = 1;
            let mut env = base_env();
            env.hidden = true;
            env.ordinary_focus = true;
            assert_eq!(
                uia_dispatch(&refine, env),
                if proven {
                    UiaDispatch::RevealRefine { rect, source: AnchorSource::UiaCaret }
                } else {
                    UiaDispatch::Ignore
                }
            );
            env.hidden = false;
            assert_eq!(
                uia_dispatch(&refine, env),
                UiaDispatch::RevealRefine { rect, source: AnchorSource::UiaCaret }
            );

            let full = anchored_pod(V_POS, explicit_password);
            let mut env = base_env();
            env.hidden = true;
            env.ordinary_focus = true;
            assert_eq!(uia_dispatch(&full, env), UiaDispatch::ShowFull);
            env.ordinary_focus = false;
            assert_eq!(
                uia_dispatch(&full, env),
                if explicit_password == Some(true) {
                    UiaDispatch::Ignore
                } else {
                    UiaDispatch::ShowFull
                }
            );

            let mut external = anchored_pod(V_POS, explicit_password);
            external.external_focus = external.input;
            let mut env = base_env();
            env.hidden = true;
            env.ordinary_focus = true;
            assert_eq!(
                uia_dispatch(&external, env),
                if proven {
                    UiaDispatch::RevealExternal { rect, source: AnchorSource::UiaCaret }
                } else {
                    UiaDispatch::Ignore
                }
            );
        }
        assert_eq!(native_style_password(0), None);
        assert_eq!(native_style_password(ES_READONLY as isize), None);
        assert_eq!(native_style_password((ES_READONLY | ES_PASSWORD) as isize), None);
        assert_eq!(native_style_password(ES_PASSWORD as isize), Some(true));
        assert_eq!(native_style_password(0x100), Some(false));
    }

    #[test]
    fn reclassify_revoke_preserves_only_unconsumed_ordinary_focus_token() {
        use super::*;
        let generation = 7;
        // on_focus stores the fresh ordinary token for the new generation.
        let fresh = ordinary_focus_after_focus(generation);
        assert_eq!(fresh, generation);
        // arm_hide(true) during revocation preserves that unconsumed token.
        let after_arm = ordinary_focus_after_arm_hide(fresh, true);
        assert_eq!(after_arm, generation);
        let revoked = 8;
        let carried = ordinary_focus_after_revoke(after_arm, generation, revoked);
        assert_eq!(carried, revoked);

        // Initial hidden password focus remains ordinary focus after early
        // Chromium/Electron churn.
        let password = anchored_pod(V_POS, Some(true));
        let mut env = base_env();
        env.hidden = true;
        env.ordinary_focus = carried == revoked;
        assert_eq!(uia_dispatch(&password, env), UiaDispatch::ShowFull);
        assert!(reveal_gate(
            RevealPath::OrdinaryFocus,
            true,
            false,
            Some(true),
            carried == revoked
        ));

        // Once revealed/consumed, a later revocation must not re-arm it.
        let consumed = ordinary_focus_after_consume(carried, revoked);
        assert_eq!(consumed, 0);
        let after_arm_again = ordinary_focus_after_arm_hide(consumed, true);
        assert_eq!(after_arm_again, 0);
        let after_second_revoke =
            ordinary_focus_after_revoke(after_arm_again, revoked, revoked + 1);
        assert_eq!(after_second_revoke, 0);
        assert!(!reveal_gate(
            RevealPath::OrdinaryFocus,
            true,
            false,
            Some(true),
            after_second_revoke == revoked + 1
        ));
        env.ordinary_focus = after_second_revoke == revoked + 1;
        assert_eq!(uia_dispatch(&password, env), UiaDispatch::Ignore);

        // A token already consumed before revocation stays clear, and a stale
        // token from a previous generation is never carried.
        assert_eq!(ordinary_focus_after_revoke(0, generation, revoked), 0);
        assert_eq!(ordinary_focus_after_revoke(generation + 99, generation, revoked), 0);
        // arm_hide(false) clears an unconsumed ordinary token.
        assert_eq!(ordinary_focus_after_arm_hide(fresh, false), 0);
    }

    #[test]
    fn refine_reveal_requires_observer_witness_but_negative_still_hides() {
        use super::*;
        let rect = Rect { x: 10, y: 20, w: 1, h: 18 };
        let mut refine = anchored_pod(V_POS, Some(false));
        refine.refine = 1;
        let mut env = base_env();
        env.hidden = false;
        env.observer_ok = false;
        assert_eq!(uia_dispatch(&refine, env), UiaDispatch::Ignore);
        env.observer_ok = true;
        assert_eq!(
            uia_dispatch(&refine, env),
            UiaDispatch::RevealRefine { rect, source: AnchorSource::UiaCaret }
        );
        env.observer_ok = false;
        let mut negative = sample_pod(V_NEG, None);
        negative.refine = 1;
        assert_eq!(uia_dispatch(&negative, env), UiaDispatch::Hide);
    }

    #[test]
    fn recovery_armed_counts_as_hidden_even_before_hide_timer() {
        use super::*;
        // present::needs_reveal() can still be false when WM_APP_WAKE beats
        // the hide timer, but an armed recovery is already a dismissed path.
        assert!(reveal_hidden_gate(RevealPath::Recovery, false, true));
        assert!(!reveal_gate(RevealPath::Recovery, false, true, Some(true), false));
        assert!(!reveal_gate(RevealPath::Recovery, false, true, None, false));
        assert!(reveal_gate(RevealPath::Recovery, false, true, Some(false), false));
        assert!(reveal_gate(RevealPath::Recovery, false, false, Some(true), false));
        assert!(!reveal_hidden_gate(RevealPath::Refine, false, true));
    }

    #[test]
    fn evidence_mapping_seam_preserves_raw_is_password_and_filters_external_rect() {
        use super::*;
        let rect = Rect { x: 10, y: 20, w: 1, h: 18 };
        for raw_is_password in [Some(true), Some(false), None] {
            let mapped = canonical_password_evidence(raw_is_password);
            assert_eq!(mapped, raw_is_password);

            let mut external = sample_pod(V_MAYBE, None);
            external.external_focus = external.input;
            apply_classified_evidence(
                &mut external,
                true,
                V_POS,
                Some(rect),
                Some(AnchorSource::UiaCaret),
                mapped,
            );
            assert_eq!(external.explicit_password, raw_is_password);
            assert_eq!(external.has_rect == 1, raw_is_password == Some(false));
            let mut env = base_env();
            env.hidden = true;
            env.has_text_focus = false;
            assert_eq!(
                uia_dispatch(&external, env),
                if raw_is_password == Some(false) {
                    UiaDispatch::RevealExternal { rect, source: AnchorSource::UiaCaret }
                } else {
                    UiaDispatch::Ignore
                }
            );

            let mut ordinary = sample_pod(V_MAYBE, None);
            apply_classified_evidence(
                &mut ordinary,
                false,
                V_POS,
                Some(rect),
                Some(AnchorSource::UiaCaret),
                mapped,
            );
            assert_eq!(ordinary.explicit_password, raw_is_password);
            assert_eq!(ordinary.has_rect, 1);
        }
    }

    #[test]
    fn hidden_ordinary_show_full_once_token_spent_denies_in_reveal_path() {
        use super::*;
        for explicit_password in [Some(true), None] {
            let pod = anchored_pod(V_POS, explicit_password);
            let mut env = base_env();
            env.hidden = true;
            env.ordinary_focus = false;
            let dispatched = uia_dispatch(&pod, env);
            if explicit_password == Some(true) {
                assert_eq!(dispatched, UiaDispatch::Ignore);
            } else {
                // Unknown evidence may still dispatch ShowFull, but reveal()
                // must deny it once the ordinary-focus token is spent.
                assert_eq!(dispatched, UiaDispatch::ShowFull);
            }
            assert!(!reveal_gate(
                RevealPath::OrdinaryFocus,
                true,
                false,
                explicit_password,
                false
            ));
            assert!(reveal_gate(
                RevealPath::OrdinaryFocus,
                true,
                false,
                explicit_password,
                true
            ));
        }
        assert!(reveal_gate(
            RevealPath::OrdinaryFocus,
            true,
            false,
            Some(false),
            false
        ));
    }

    #[test]
    fn transient_retry_is_bounded_and_scintilla_evidence_is_canonical() {
        use super::*;
        let retry = |verdict, has_anchor, anchor_required, attempt| {
            transient_retry_allowed(
                false,
                true,
                true,
                true,
                verdict,
                has_anchor,
                anchor_required,
                attempt,
            )
        };
        assert!(retry(V_MAYBE, false, false, 0));
        assert!(retry(V_MAYBE, false, false, MAX_TRANSIENT_RETRIES - 1));
        assert!(!retry(V_MAYBE, false, false, MAX_TRANSIENT_RETRIES));
        assert!(!retry(V_NEG, false, false, 0));
        assert!(retry(V_POS, false, true, 0));
        assert!(!retry(V_POS, true, true, 0));
        assert!(!retry(V_POS, false, false, 0));
        assert!(!transient_retry_allowed(
            true, true, true, true, V_MAYBE, false, false, 0
        ));
        assert!(!transient_retry_allowed(
            false, false, true, true, V_MAYBE, false, false, 0
        ));
        assert!(!transient_retry_allowed(
            false, true, false, true, V_MAYBE, false, false, 0
        ));
        assert!(!transient_retry_allowed(
            false, true, true, false, V_MAYBE, false, false, 0
        ));

        let rect = Rect { x: 1, y: 2, w: 1, h: 1 };
        let mut caret = sample_pod(V_MAYBE, None);
        assert!(apply_scintilla_read(&mut caret, ScintillaRead::Caret(rect)));
        assert_eq!(caret.verdict, V_POS);
        assert_eq!(caret.explicit_password, Some(false));
        assert_eq!(pod_anchor(&caret), Some((rect, AnchorSource::Scintilla)));
        assert!(external_reveal_allowed(
            Some(hwnd_from(caret.input)),
            hwnd_from(caret.input),
            caret.explicit_password
        ));
        let mut read_only = sample_pod(V_MAYBE, None);
        assert!(apply_scintilla_read(&mut read_only, ScintillaRead::ReadOnly));
        assert_eq!(read_only.verdict, V_NEG);
        assert!(!external_reveal_allowed(
            Some(hwnd_from(read_only.input)),
            hwnd_from(read_only.input),
            read_only.explicit_password
        ));
        let mut unavailable = sample_pod(V_MAYBE, Some(false));
        assert!(apply_scintilla_read(&mut unavailable, ScintillaRead::Unavailable));
        assert_eq!(unavailable.verdict, V_MAYBE);
        assert_eq!(unavailable.explicit_password, None);
        unavailable.external_focus = unavailable.input;
        let mut env = base_env();
        assert_eq!(uia_dispatch(&unavailable, env), UiaDispatch::Retry);
        unavailable.attempt = MAX_TRANSIENT_RETRIES;
        assert_eq!(uia_dispatch(&unavailable, env), UiaDispatch::Ignore);
        unavailable.attempt = 0;
        env.observer_ok = false;
        assert_eq!(uia_dispatch(&unavailable, env), UiaDispatch::Ignore);

        let mut refine = sample_pod(V_MAYBE, None);
        refine.refine = 1;
        let mut env = base_env();
        assert_eq!(uia_dispatch(&refine, env), UiaDispatch::Retry);
        env.same_generation = false;
        assert_eq!(uia_dispatch(&refine, env), UiaDispatch::Ignore);
        let mut env = base_env();
        env.stopped = true;
        assert_eq!(uia_dispatch(&refine, env), UiaDispatch::Ignore);
        let negative = sample_pod(V_NEG, None);
        assert_eq!(uia_dispatch(&negative, base_env()), UiaDispatch::Hide);

        let full = sample_pod(V_MAYBE, None);
        assert_eq!(uia_dispatch(&full, base_env()), UiaDispatch::Retry);
        let mut exhausted = full;
        exhausted.attempt = MAX_TRANSIENT_RETRIES;
        assert_eq!(uia_dispatch(&exhausted, base_env()), UiaDispatch::FallbackNative);
    }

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
                assert_eq!(proof.explicit_password, Some(false));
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

    #[cfg(windows)]
    #[test]
    fn real_native_password_edit_evidence_never_reshows_hidden_pill() {
        use super::*;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{HANDLE, HINSTANCE};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE,
            WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateDesktopW(name: PCWSTR, device: PCWSTR, mode: *mut c_void, flags: u32,
                access: u32, attributes: *mut c_void) -> HANDLE;
            fn SetThreadDesktop(desktop: HANDLE) -> BOOL;
            fn CloseDesktop(desktop: HANDLE) -> BOOL;
        }
        let name: Vec<u16> = format!("LngPasswordFixture_{}", std::process::id())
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
            let plain = create(w!("EDIT"), Some(host), WS_CHILD | WS_VISIBLE, 0);
            let password = create(
                w!("EDIT"),
                Some(host),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_PASSWORD as u32),
                35,
            );
            let readonly = create(
                w!("EDIT"),
                Some(host),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_READONLY as u32),
                70,
            );
            let _ = ShowWindow(root, SW_SHOW);
            let _ = SetActiveWindow(root);
            for (field, expected) in [(plain, Some(false)), (password, Some(true))] {
                let _ = SetFocus(Some(field));
                let own = gui_thread(GetCurrentThreadId()).unwrap();
                let proof = classify_native_caret(field, &own);
                assert!(proof.positive && proof.rect.is_some());
                assert_eq!(proof.explicit_password, expected);
                let mut pod = sample_pod(V_POS, proof.explicit_password);
                pod.refine = 1;
                pod.input = field.0 as isize;
                pod.job_hwnd = root.0 as isize;
                write_rect(&mut pod, proof.rect);
                let mut env = base_env();
                env.hidden = true;
                env.ordinary_focus = false;
                if expected == Some(false) {
                    assert!(matches!(uia_dispatch(&pod, env), UiaDispatch::RevealRefine { .. }));
                } else {
                    assert_eq!(uia_dispatch(&pod, env), UiaDispatch::Ignore);
                    assert!(!reveal_allowed(
                        RevealPath::Recovery,
                        true,
                        proof.explicit_password,
                        false
                    ));
                    let mut ordinary = pod;
                    ordinary.refine = 0;
                    let mut env = base_env();
                    env.hidden = true;
                    env.ordinary_focus = true;
                    assert_eq!(uia_dispatch(&ordinary, env), UiaDispatch::ShowFull);
                    env.ordinary_focus = false;
                    assert_eq!(uia_dispatch(&ordinary, env), UiaDispatch::Ignore);
                }
            }
            let _ = SetFocus(Some(readonly));
            let own = gui_thread(GetCurrentThreadId()).unwrap();
            let proof = classify_native_caret(readonly, &own);
            assert!(!proof.positive);
            assert_eq!(proof.explicit_password, None);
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

    #[test]
    fn caret_geometry_rejects_absurd_and_offscreen_rectangles() {
        use super::*;
        assert_eq!(first_positive(&[1e12, 20.0, 1.0, 18.0]), None);
        assert_eq!(first_positive(&[-32000.0, -32000.0, 1.0, 18.0]), None);
        assert_eq!(first_positive(&[10.0, 20.0, 1.0, 300.0]), None);
        assert_eq!(first_positive(&[10.0, 20.0, 65.0, 18.0]), None);
        assert_eq!(first_positive(&[f64::INFINITY, 20.0, 1.0, 18.0]), None);
        assert_eq!(
            first_positive(&[8.0, 20.0, 0.1, 8.0]),
            Some(Rect { x: 8, y: 20, w: 1, h: 8 })
        );
        assert!(first_positive(&[10.0, 20.0, 0.0, 15.0]).is_some());
        assert_eq!(
            first_positive(&[-1900.0, 500.0, 1.0, 18.0]),
            Some(Rect { x: -1900, y: 500, w: 1, h: 18 })
        );
    }

    #[test]
    fn shared_child_and_window_gone_reclassify_while_real_gone_hides() {
        use super::*;
        assert_eq!(
            gone_action(OBJID_CLIENT.0, 7, true, true),
            GoneAction::Reclassify
        );
        assert_eq!(
            gone_action(OBJID_CLIENT.0, 7, true, false),
            GoneAction::Hide
        );
        assert_eq!(
            gone_action(OBJID_CLIENT.0, 0, true, true),
            GoneAction::ReclassifyRevoke
        );
        assert_eq!(
            gone_action(OBJID_CLIENT.0, 0, true, false),
            GoneAction::Hide
        );
        assert_eq!(
            gone_action(OBJID_WINDOW.0, 0, true, true),
            GoneAction::ReclassifyRevoke
        );
        assert_eq!(
            gone_action(OBJID_WINDOW.0, 0, true, false),
            GoneAction::Hide
        );
        assert_eq!(
            gone_action(OBJID_WINDOW.0, 0, false, true),
            GoneAction::Ignore
        );
        assert_eq!(gone_action(OBJID_CARET.0, 0, true, true), GoneAction::Ignore);
    }

    #[test]
    fn event_timestamps_order_wrap_and_reject_stale_notifications() {
        use super::*;
        assert!(!event_older(0, 0));
        assert!(!event_older(100, 100));
        assert!(!event_older(101, 100));
        assert!(event_older(99, 100));
        // 0 is the unset startup sentinel for LAST_FOCUS_TIME: no event is
        // stale before the first timestamp has been recorded.
        assert!(!event_older(1000, 0));
        assert!(!event_older(u32::MAX, 0));
        let latest = 5u32;
        assert!(event_older(u32::MAX - 2, latest));
        assert!(!event_older(10, latest));
        assert!(!event_older(latest, latest));
    }

    #[test]
    fn location_change_must_belong_to_focused_witnessed_input() {
        use super::*;
        let witness = Witness { root: 10, input: 11, thread: 12 };
        let caret = Moved { hwnd: 11, id_object: OBJID_CARET.0, time: 50 };
        assert!(text_move_allowed(&caret, 12, 11, Some(witness)));
        assert!(text_move_allowed(&caret, 0, 11, Some(witness)));
        assert!(!text_move_allowed(&caret, 13, 11, Some(witness)));
        assert!(!text_move_allowed(&caret, 12, 11, None));
        let foreign = Moved { hwnd: 12, ..caret };
        assert!(!text_move_allowed(&foreign, 12, 11, Some(witness)));
        let client = Moved { id_object: OBJID_CLIENT.0, ..caret };
        assert!(text_move_allowed(&client, 12, 11, Some(witness)));
        assert!(!text_move_allowed(&client, 12, 11, Some(Witness { input: 13, ..witness })));
        assert!(text_move_allowed(&client, 0, 11, None));
    }

    #[test]
    fn uia_element_state_requires_enabled_focused_and_onscreen() {
        use super::*;
        assert_eq!(element_state_verdict(Some(true), Some(true), Some(false)), V_POS);
        assert_eq!(element_state_verdict(Some(false), Some(true), Some(false)), V_NEG);
        assert_eq!(element_state_verdict(Some(true), Some(false), Some(false)), V_NEG);
        assert_eq!(element_state_verdict(Some(true), Some(true), Some(true)), V_NEG);
        assert_eq!(element_state_verdict(None, Some(true), Some(false)), V_MAYBE);
        assert_eq!(element_state_verdict(Some(true), Some(true), None), V_MAYBE);
    }

    #[test]
    fn window_level_events_invalidate_only_the_active_root() {
        use super::*;
        let target = 100isize;
        assert!(should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW.0, 100, 100, target, true
        ));
        assert!(should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW.0, 101, 100, target, true
        ));
        assert!(should_invalidate_backdrop(
            EVENT_OBJECT_SHOW, OBJID_WINDOW.0, 100, 100, target, true
        ));
        assert!(should_invalidate_backdrop(
            EVENT_OBJECT_HIDE, OBJID_WINDOW.0, 100, 100, target, true
        ));
        // Caret/child/virtual events must not recompose the backdrop while typing.
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_CARET.0, 100, 100, target, true
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_CLIENT.0, 100, 100, target, true
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_SHOW, OBJID_CLIENT.0, 100, 100, target, true
        ));
        // Foreign windows and inactive/hidden states do not invalidate.
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW.0, 200, 200, target, true
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW.0, 100, 100, target, false
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_FOCUS, OBJID_WINDOW.0, 100, 100, target, true
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_SHOW, OBJID_WINDOW.0, 0, 0, target, true
        ));
        assert!(!should_invalidate_backdrop(
            EVENT_OBJECT_SHOW, OBJID_WINDOW.0, 100, 100, 0, true
        ));
    }

    #[test]
    fn layout_polling_follows_authorization_edges() {
        use super::*;
        assert_eq!(polling_change(false, false), PollingChange::None);
        assert_eq!(polling_change(false, true), PollingChange::Start);
        assert_eq!(polling_change(true, true), PollingChange::None);
        assert_eq!(polling_change(true, false), PollingChange::Stop);
    }

    #[test]
    fn bounded_uia_shutdown_joins_completion_and_detaches_on_timeout() {
        use super::*;
        assert_eq!(shutdown_outcome(Ok(())), ShutdownOutcome::Completed);
        assert_eq!(
            shutdown_outcome(Err(mpsc::RecvTimeoutError::Disconnected)),
            ShutdownOutcome::Completed
        );
        assert_eq!(
            shutdown_outcome(Err(mpsc::RecvTimeoutError::Timeout)),
            ShutdownOutcome::Detached
        );
    }
}
