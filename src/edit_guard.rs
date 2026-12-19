//! Pure safety seams for cross-app automatic correction.
//!
//! Everything in this module is platform-independent so the decision tables
//! can be compiled and executed on Linux with `rustc --test src/edit_guard.rs`
//! as well as in the Windows binary test suite. Win32/UIA code in
//! `auto_edit.rs` only gathers evidence and performs the single edit; policy,
//! verification drivers, quarantine identity, cue state and cue geometry live
//! here. No user content is stored in any key or state.

#![allow(dead_code)]

use std::collections::VecDeque;

/// Bounded string part for a surface identity key (class or image name).
pub const MAX_KEY_PART: usize = 64;
/// Maximum remembered quarantined surfaces per session.
pub const QUARANTINE_CAP: usize = 16;
/// Verified-edit cue lifetime in milliseconds (short, one-shot).
pub const CUE_TTL_MS: u64 = 1000;

/// Bounded UIA readback schedule. Total sleep is 4 + 12 + 24 = 40 ms.
pub const READBACK_RETRY_MS: [u64; 3] = [4, 12, 24];
pub const READBACK_BUDGET_MS: u64 = 64;

/// Bounded post-request layout confirmation schedule. Total sleep is
/// 4 + 12 + 24 + 48 = 88 ms, capped by the overall budget.
pub const LAYOUT_CONFIRM_RETRY_MS: [u64; 4] = [4, 12, 24, 48];
pub const LAYOUT_CONFIRM_BUDGET_MS: u64 = 100;

// ---------------------------------------------------------------------------
// Surface capability / ownership policy
// ---------------------------------------------------------------------------

pub fn normalize_class(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// Lowercase basename of a Windows image path (accepts either separator).
pub fn normalize_image_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .trim()
        .to_ascii_lowercase()
}

/// Known terminal/console window classes. Scintilla is handled separately as
/// plugin-owned and the practice window separately as practice-owned.
pub const TERMINAL_CLASSES: &[&str] = &[
    "consolewindowclass",
    "cascadia_hosting_window_class",
    "mintty",
    "putty",
    "virtualconsoleclass",
    "conemu",
    "cygwin",
    "xterm",
];

/// Non-text action/shell controls that must never receive simulated edits.
pub const ACTION_CLASSES: &[&str] = &[
    "shell_traywnd",
    "progman",
    "workerw",
    "cabinetwclass",
    "directuihwnd",
    "toolbarwindow32",
    "button",
    "static",
    "systabcontrol32",
    "syslistview32",
    "systreeview32",
    "listbox",
    "combolbox",
    "scrollbar",
    "msctls_trackbar32",
    "msctls_progress32",
    "msctls_statusbar32",
];

/// Action/dialog classes and roots. Common Win32 file Open/Save/rename and
/// Office/credential dialogs host native Edit controls inside these roots;
/// the global prose/correction path must never edit their filename fields.
pub const ACTION_DIALOG_CLASSES: &[&str] = &["#32770", "nuidialog"];
pub const ACTION_DIALOG_PREFIXES: &[&str] = &["bosa_sdm_", "credential dialog"];

/// Process image basenames known to host terminals/consoles/shells.
pub const TERMINAL_PROCESSES: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "powershell_ise.exe",
    "wsl.exe",
    "wslhost.exe",
    "bash.exe",
    "zsh.exe",
    "fish.exe",
    "mintty.exe",
    "putty.exe",
    "kitty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "wezterm.exe",
    "conemu64.exe",
    "conemu.exe",
    "hyper.exe",
    "tabby.exe",
    "terminus.exe",
    "fluentterminal.system",
    "git-bash.exe",
    "cmder.exe",
    "nu.exe",
    "nushell.exe",
    "xshell.exe",
    "securecrt.exe",
    "mobaxterm.exe",
    "termius.exe",
];

/// Shared terminal stems matching optional 32/64-bit suffixes.
pub const TERMINAL_PROCESS_STEMS: &[&str] = &[
    "windowsterminal",
    "conemu",
    "wezterm-gui",
    "alacritty",
    "kitty",
    "hyper",
    "tabby",
    "terminus",
    "wslhost",
    "xshell",
    "securecrt",
    "nu",
    "nushell",
    "zsh",
    "fish",
];

/// Terminal prefixes for versioned/vendor-suffixed image names (e.g.
/// MobaXterm_Personal_*.exe, Xshell*, SecureCRT*, Termius*, cmder*).
pub const TERMINAL_PROCESS_PREFIXES: &[&str] = &[
    "mobaxterm",
    "xshell",
    "securecrt",
    "termius",
    "cmder",
];

/// Process image basenames known to host code editors / IDEs. Their text
/// surfaces (including embedded browser/Electron panes, terminals and
/// rename prompts) are deliberately out of scope for automatic correction.
pub const CODE_PROCESSES: &[&str] = &[
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
    "vscodium.exe",
    "trae.exe",
    "trae-cn.exe",
    "zed.exe",
    "sublime_text.exe",
    "atom.exe",
    "notepad++.exe",
    "devenv.exe",
    "eclipse.exe",
    "netbeans64.exe",
    "netbeans.exe",
    "ssms.exe",
    "ssms18.exe",
    "sqlwb.exe",
    "idea64.exe",
    "idea.exe",
    "pycharm64.exe",
    "pycharm.exe",
    "webstorm64.exe",
    "webstorm.exe",
    "clion64.exe",
    "clion.exe",
    "goland64.exe",
    "goland.exe",
    "rider64.exe",
    "rider.exe",
    "phpstorm64.exe",
    "phpstorm.exe",
    "rubymine64.exe",
    "rubymine.exe",
    "datagrip64.exe",
    "datagrip.exe",
    "dataspell64.exe",
    "dataspell.exe",
    "aqua64.exe",
    "aqua.exe",
    "writerside64.exe",
    "writerside.exe",
    "rustrover64.exe",
    "rustrover.exe",
    "studio64.exe",
    "fleet.exe",
    "gvim.exe",
    "vim.exe",
    "nvim-qt.exe",
    "neovim-qt.exe",
    "emacs.exe",
];

/// Shared editor stems matching optional 32/64-bit suffixes (JetBrains,
/// VSCodium, Trae, Sublime/Atom/Zed, SSMS, Visual Studio, etc.).
pub const CODE_PROCESS_STEMS: &[&str] = &[
    "code",
    "cursor",
    "windsurf",
    "vscodium",
    "zed",
    "sublime_text",
    "atom",
    "notepad++",
    "devenv",
    "eclipse",
    "netbeans",
    "idea",
    "pycharm",
    "webstorm",
    "clion",
    "goland",
    "rider",
    "phpstorm",
    "rubymine",
    "datagrip",
    "dataspell",
    "aqua",
    "writerside",
    "rustrover",
    "studio",
    "fleet",
    "ssms",
];

pub const CODE_PROCESS_PREFIXES: &[&str] = &["code - insiders", "trae", "ssms"];

/// Shell/action/security UI processes (Explorer rename/search/address bar,
/// Start/Search/Lock/logon/credential/Open With/ApplicationFrameHost hosts).
/// Explorer file operations are actions, not prose, so the whole process is
/// default-denied.
pub const SHELL_PROCESSES: &[&str] = &[
    "explorer.exe",
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "applicationframehost.exe",
    "openwith.exe",
    "lockapp.exe",
    "logonui.exe",
    "winlogon.exe",
    "consent.exe",
    "credentialuibroker.exe",
    "credentialui.exe",
    "shellhost.exe",
    "useraccountcontrolsettings.exe",
    "mmc.exe",
    "regedit.exe",
    "taskmgr.exe",
    "rundll32.exe",
    "control.exe",
    "dllhost.exe",
];

pub const SHELL_PROCESS_STEMS: &[&str] = &[
    "credentialuibroker",
    "credentialui",
    "openwith",
    "consent",
];

/// Known credential/secret stores; password fields are also gated per control.
pub const SECRET_PROCESSES: &[&str] = &[
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
    "dashlane.exe",
    "lastpass.exe",
    "keeper.exe",
    "nordpass.exe",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceOwner {
    GlobalHook,
    Plugin,
    Practice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnershipClaims {
    pub global: bool,
    pub plugin: bool,
    pub practice: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    None,
    Single(SurfaceOwner),
    Conflict,
}

/// Global, plugin and practice ownership are mutually exclusive.
pub fn resolve_ownership(claims: OwnershipClaims) -> Ownership {
    let count = usize::from(claims.global) + usize::from(claims.plugin) + usize::from(claims.practice);
    if count > 1 {
        Ownership::Conflict
    } else if claims.global {
        Ownership::Single(SurfaceOwner::GlobalHook)
    } else if claims.plugin {
        Ownership::Single(SurfaceOwner::Plugin)
    } else if claims.practice {
        Ownership::Single(SurfaceOwner::Practice)
    } else {
        Ownership::None
    }
}

/// Class/process evidence gathered before deciding whether the global
/// automatic path may touch a surface. Process fields are `None` when the
/// query is unavailable (for example elevated/protected hosts or overlong
/// image paths); process evidence is required and unknown is fail-closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceCaps {
    pub root_class: String,
    pub input_class: String,
    pub root_process: Option<String>,
    pub input_process: Option<String>,
    pub control_password: Option<bool>,
    pub control_readonly: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    NativeEdit,
    NativeRichEdit,
    ProseUia,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceDeny {
    PluginOwned,
    PracticeOwned,
    Terminal,
    CodeEditor,
    ShellActionSurface,
    ActionControl,
    ActionDialog,
    SecretSurface,
    ReadOnlySurface,
    UnknownInput,
    UnknownProcess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceDecision {
    Allow(SurfaceKind),
    Deny(SurfaceDeny),
}

fn class_in(classes: &[&str], list: &[&str]) -> bool {
    classes.iter().any(|class| list.contains(class))
}

fn is_action_dialog(class: &str) -> bool {
    ACTION_DIALOG_CLASSES.contains(&class)
        || ACTION_DIALOG_PREFIXES.iter().any(|prefix| class.starts_with(prefix))
}

fn image_stem(image: &str) -> &str {
    image.strip_suffix(".exe").unwrap_or(image)
}

fn stem_variant(base: &str, stem: &str) -> bool {
    base == stem
        || base.strip_suffix("64") == Some(stem)
        || base.strip_suffix("32") == Some(stem)
}

fn image_matches(image: &str, exact: &[&str], prefixes: &[&str], stems: &[&str]) -> bool {
    if image.is_empty() {
        return false;
    }
    if exact.contains(&image) {
        return true;
    }
    let base = image_stem(image);
    prefixes
        .iter()
        .any(|prefix| image.starts_with(prefix) || base.starts_with(prefix))
        || stems.iter().any(|stem| stem_variant(base, stem))
}

fn process_evidence_complete(caps: &SurfaceCaps) -> bool {
    [caps.root_process.as_deref(), caps.input_process.as_deref()]
        .into_iter()
        .all(|name| {
            name.map(normalize_image_name)
                .is_some_and(|name| !name.is_empty())
        })
}

fn classify_process_danger(caps: &SurfaceCaps) -> Option<SurfaceDeny> {
    for image in [
        caps.root_process.as_deref(),
        caps.input_process.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(normalize_image_name)
    {
        if image.is_empty() {
            continue;
        }
        if image_matches(
            &image,
            TERMINAL_PROCESSES,
            TERMINAL_PROCESS_PREFIXES,
            TERMINAL_PROCESS_STEMS,
        ) {
            return Some(SurfaceDeny::Terminal);
        }
        if image_matches(&image, CODE_PROCESSES, CODE_PROCESS_PREFIXES, CODE_PROCESS_STEMS) {
            return Some(SurfaceDeny::CodeEditor);
        }
        if image_matches(&image, SHELL_PROCESSES, &[], SHELL_PROCESS_STEMS) {
            return Some(SurfaceDeny::ShellActionSurface);
        }
        if image_matches(&image, SECRET_PROCESSES, &[], &[]) {
            return Some(SurfaceDeny::SecretSurface);
        }
    }
    None
}

/// Default-deny decision table. Native Edit/RichEdit classes are allowed
/// after style password/read-only checks and only with resolved, safe
/// process evidence for both root and input windows; every other generic
/// class is only allowed onto the prose UIA path, which still requires
/// affirmative explicit non-password/editability/selection/range evidence in
/// `uia_edit_allowed`. Unknown/None process evidence fails closed.
pub fn evaluate_surface(caps: &SurfaceCaps) -> SurfaceDecision {
    if caps.control_password == Some(true) {
        return SurfaceDecision::Deny(SurfaceDeny::SecretSurface);
    }
    if caps.control_readonly == Some(true) {
        return SurfaceDecision::Deny(SurfaceDeny::ReadOnlySurface);
    }
    let root = normalize_class(&caps.root_class);
    let input = normalize_class(&caps.input_class);
    if root.is_empty() && input.is_empty() {
        return SurfaceDecision::Deny(SurfaceDeny::UnknownInput);
    }
    let classes = [root.as_str(), input.as_str()];
    if classes.contains(&"lngpractice") {
        return SurfaceDecision::Deny(SurfaceDeny::PracticeOwned);
    }
    if classes.contains(&"scintilla") {
        return SurfaceDecision::Deny(SurfaceDeny::PluginOwned);
    }
    if class_in(&classes, TERMINAL_CLASSES) {
        return SurfaceDecision::Deny(SurfaceDeny::Terminal);
    }
    if class_in(&classes, ACTION_CLASSES) {
        return SurfaceDecision::Deny(SurfaceDeny::ActionControl);
    }
    if classes.iter().any(|class| is_action_dialog(class)) {
        return SurfaceDecision::Deny(SurfaceDeny::ActionDialog);
    }
    if input.is_empty() {
        return SurfaceDecision::Deny(SurfaceDeny::UnknownInput);
    }
    if let Some(deny) = classify_process_danger(caps) {
        return SurfaceDecision::Deny(deny);
    }
    if !process_evidence_complete(caps) {
        return SurfaceDecision::Deny(SurfaceDeny::UnknownProcess);
    }
    if input == "edit" {
        return SurfaceDecision::Allow(SurfaceKind::NativeEdit);
    }
    if input.starts_with("richedit") {
        return SurfaceDecision::Allow(SurfaceKind::NativeRichEdit);
    }
    SurfaceDecision::Allow(SurfaceKind::ProseUia)
}

/// Ownership claims implied by surface evidence. The global claim is true
/// only when `evaluate_surface` allows the surface, so plugin/practice
/// surfaces can never carry both global and dedicated ownership.
pub fn ownership_claims(caps: &SurfaceCaps) -> OwnershipClaims {
    let root = normalize_class(&caps.root_class);
    let input = normalize_class(&caps.input_class);
    let classes = [root.as_str(), input.as_str()];
    OwnershipClaims {
        global: matches!(evaluate_surface(caps), SurfaceDecision::Allow(_)),
        plugin: classes.contains(&"scintilla"),
        practice: classes.contains(&"lngpractice"),
    }
}

/// The only owner permitted to apply global automatic correction, if any.
pub fn global_edit_owner(caps: &SurfaceCaps) -> Option<SurfaceOwner> {
    match resolve_ownership(ownership_claims(caps)) {
        Ownership::Single(SurfaceOwner::GlobalHook) => Some(SurfaceOwner::GlobalHook),
        _ => None,
    }
}

/// Single-adapter admission gate used by the global apply path: the surface
/// must resolve to sole global ownership and pass the capability policy.
pub fn admitted_surface(caps: &SurfaceCaps) -> Option<SurfaceKind> {
    if global_edit_owner(caps) != Some(SurfaceOwner::GlobalHook) {
        return None;
    }
    match evaluate_surface(caps) {
        SurfaceDecision::Allow(kind) => Some(kind),
        SurfaceDecision::Deny(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Affirmative UIA editability evidence
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaControlKind {
    Edit,
    Document,
    ComboBox,
    Other,
}

/// Affirmative UIA evidence required before any read or write. `None` means
/// the provider did not supply the property; unknown is not consent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiaEditability {
    pub kind: UiaControlKind,
    pub password: Option<bool>,
    pub enabled: bool,
    pub focused: bool,
    pub host_matches: bool,
    pub value_readonly: Option<bool>,
    pub range_readonly: Option<bool>,
    pub collapsed_selection: bool,
    pub bounded_range: bool,
}

/// Existing value/range read-only rule: at least one explicit `false`, and
/// neither explicit `true`.
pub fn editable(control: Option<bool>, range: Option<bool>) -> bool {
    !matches!(
        (control, range),
        (Some(true), _) | (_, Some(true)) | (None, None)
    )
}

/// Non-vacuous bounded-range evidence derived from the actual bounded text
/// read: 1..=max UTF-16 units were read (the caller's `read_at` additionally
/// checks the minimum/preceding boundary before returning).
pub fn bounded_read_evidence(text_chars: usize, max_chars: usize) -> bool {
    text_chars > 0 && max_chars > 0 && text_chars <= max_chars
}

pub fn uia_edit_allowed(evidence: &UiaEditability) -> bool {
    let kind_ok = matches!(
        evidence.kind,
        UiaControlKind::Edit | UiaControlKind::Document | UiaControlKind::ComboBox
    );
    let control_ok = !matches!(
        evidence.kind,
        UiaControlKind::ComboBox
    ) || evidence.value_readonly == Some(false);
    kind_ok
        && evidence.password == Some(false)
        && evidence.enabled
        && evidence.focused
        && evidence.host_matches
        && evidence.collapsed_selection
        && evidence.bounded_range
        && editable(evidence.value_readonly, evidence.range_readonly)
        && control_ok
}

// ---------------------------------------------------------------------------
// Session quarantine (bounded identity, no user content)
// ---------------------------------------------------------------------------

fn bounded_part(value: &str) -> String {
    value.chars().take(MAX_KEY_PART).collect()
}

/// Bounded identity of a surface that failed write verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceKey {
    pub root: usize,
    pub root_class: String,
    pub input_class: String,
    pub process: String,
}

impl SurfaceKey {
    pub fn new(root: usize, root_class: &str, input_class: &str, process: Option<&str>) -> Self {
        let process = process
            .map(normalize_image_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "-".to_string());
        Self {
            root,
            root_class: bounded_part(&normalize_class(root_class)),
            input_class: bounded_part(&normalize_class(input_class)),
            process: bounded_part(&process),
        }
    }

    pub fn from_caps(root: usize, caps: &SurfaceCaps) -> Self {
        let process = caps
            .input_process
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .or(caps.root_process.as_deref());
        Self::new(root, &caps.root_class, &caps.input_class, process)
    }
}

/// Fixed-capacity FIFO quarantine. A mismatching surface is skipped for the
/// rest of the enabled session; disabling/enabling clears the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quarantine {
    entries: VecDeque<SurfaceKey>,
}

impl Quarantine {
    pub const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn contains(&self, key: &SurfaceKey) -> bool {
        self.entries.iter().any(|entry| entry == key)
    }

    /// Returns false when this exact key was already quarantined.
    pub fn insert(&mut self, key: SurfaceKey) -> bool {
        if self.contains(&key) {
            return false;
        }
        while self.entries.len() >= QUARANTINE_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back(key);
        true
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl Default for Quarantine {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Bounded readback and layout confirmation drivers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadbackVerdict {
    Confirmed,
    Mismatch,
    Unavailable,
    Aborted,
}

pub fn tail_matches(expected: &str, observed: Option<&str>) -> bool {
    !expected.is_empty() && observed.is_some_and(|text| text.ends_with(expected))
}

/// Pure single-observation helper for synchronous native readback.
pub fn readback_observed(expected: &str, observed: Option<&str>) -> ReadbackVerdict {
    match observed {
        Some(text) if !expected.is_empty() && text.ends_with(expected) => ReadbackVerdict::Confirmed,
        Some(_) => ReadbackVerdict::Mismatch,
        None => ReadbackVerdict::Unavailable,
    }
}

/// Bounded native suffix check over UTF-16 units.
pub fn native_suffix_matches(text: &[u16], start: usize, end: usize, expected: &str) -> bool {
    if expected.is_empty() || start > end {
        return false;
    }
    let want: Vec<u16> = expected.encode_utf16().collect();
    if end.saturating_sub(start) != want.len() {
        return false;
    }
    text.get(start..end).is_some_and(|slice| slice == want.as_slice())
}

/// Bounded UIA text readback: reads up to four times with the existing
/// 4/12/24 ms spacing (40 ms total sleep), checking `valid` before every read
/// and after every wait. A mismatch never triggers a second write; the caller
/// quarantines the surface when this returns anything except `Confirmed`.
pub fn confirm_readback<V, R, N, S>(
    expected: &str,
    max_wait_ms: u64,
    mut valid: V,
    mut read: R,
    mut now: N,
    mut sleep: S,
) -> ReadbackVerdict
where
    V: FnMut() -> bool,
    R: FnMut() -> Option<String>,
    N: FnMut() -> u64,
    S: FnMut(u64),
{
    if expected.is_empty() {
        return ReadbackVerdict::Mismatch;
    }
    let start = now();
    let mut saw_text = false;
    if !valid() {
        return ReadbackVerdict::Aborted;
    }
    match read() {
        Some(text) if text.ends_with(expected) => return ReadbackVerdict::Confirmed,
        Some(_) => saw_text = true,
        None => {}
    }
    for delay in READBACK_RETRY_MS {
        let elapsed = now().saturating_sub(start);
        if elapsed >= max_wait_ms {
            break;
        }
        let wait = delay.min(max_wait_ms.saturating_sub(elapsed));
        if wait > 0 {
            sleep(wait);
        }
        if !valid() {
            return ReadbackVerdict::Aborted;
        }
        match read() {
            Some(text) if text.ends_with(expected) => return ReadbackVerdict::Confirmed,
            Some(_) => saw_text = true,
            None => {}
        }
    }
    if !valid() {
        ReadbackVerdict::Aborted
    } else if saw_text {
        ReadbackVerdict::Mismatch
    } else {
        ReadbackVerdict::Unavailable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutVerdict {
    Confirmed,
    Failed,
    Aborted,
}

pub fn hkl_low(hkl: u32) -> u16 {
    (hkl & 0xFFFF) as u16
}

pub fn layout_matches(target_low: u16, actual: Option<u32>) -> bool {
    actual.is_some_and(|hkl| hkl_low(hkl) == target_low)
}

/// Pure single-flight guard matching the atomic guard used by the
/// layout-confirmation worker: at most one confirmation may be in flight;
/// duplicates are skipped rather than queued, and finishing clears the slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConfirmFlight {
    in_flight: bool,
}

impl ConfirmFlight {
    pub const fn new() -> Self {
        Self { in_flight: false }
    }

    pub fn begin(&mut self) -> bool {
        if self.in_flight {
            false
        } else {
            self.in_flight = true;
            true
        }
    }

    pub fn finish(&mut self) {
        self.in_flight = false;
    }

    pub fn in_flight(self) -> bool {
        self.in_flight
    }
}

/// Cue permission after the background layout-confirmation worker finishes.
/// Only a confirmed automatic edit that is still current (serial, foreground
/// window/input, modifiers) may emit a cue; manual edits, layout
/// failure/rejection and stale context never cue.
pub fn confirmation_cue_allowed(
    verdict: LayoutVerdict,
    automatic: bool,
    still_current: bool,
) -> bool {
    verdict == LayoutVerdict::Confirmed && automatic && still_current
}

/// Bounded confirmation that the foreground input thread's HKL actually
/// became `target_low` after posting the layout request. The reader, clock
/// and sleep are injected so retries/timeouts are testable without Windows.
/// `valid` must check serial/focus/foreground (not the old layout, which is
/// expected to change) before and after every wait.
pub fn confirm_layout<V, R, N, S>(
    target_low: u16,
    max_wait_ms: u64,
    mut valid: V,
    mut read: R,
    mut now: N,
    mut sleep: S,
) -> LayoutVerdict
where
    V: FnMut() -> bool,
    R: FnMut() -> Option<u32>,
    N: FnMut() -> u64,
    S: FnMut(u64),
{
    let start = now();
    if !valid() {
        return LayoutVerdict::Aborted;
    }
    if layout_matches(target_low, read()) {
        return LayoutVerdict::Confirmed;
    }
    for delay in LAYOUT_CONFIRM_RETRY_MS {
        let elapsed = now().saturating_sub(start);
        if elapsed >= max_wait_ms {
            break;
        }
        let wait = delay.min(max_wait_ms.saturating_sub(elapsed));
        if wait > 0 {
            sleep(wait);
        }
        if !valid() {
            return LayoutVerdict::Aborted;
        }
        if layout_matches(target_low, read()) {
            return LayoutVerdict::Confirmed;
        }
    }
    if valid() {
        LayoutVerdict::Failed
    } else {
        LayoutVerdict::Aborted
    }
}

// ---------------------------------------------------------------------------
// Verified-edit cue state machine and geometry
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueKind {
    EnToRu,
    RuToEn,
}

impl CueKind {
    pub fn text(self) -> &'static str {
        match self {
            CueKind::EnToRu => "EN → RU",
            CueKind::RuToEn => "RU → EN",
        }
    }
}

/// Identity of one verified automatic edit. `serial`/`root`/`input` are
/// numeric/window identity only; no typed or corrected text is retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueRequest {
    pub serial: usize,
    pub root: usize,
    pub input: usize,
    pub target_low: u16,
    pub kind: CueKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueGate {
    pub auto_enabled: bool,
    /// False for manual Pause/Break checks; only automatic edits may cue.
    pub automatic: bool,
    pub text_verified: bool,
    pub layout_confirmed: bool,
    /// Serial/foreground/input/generation still match and the pill is shown
    /// for this exact owner.
    pub current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueIgnore {
    Disabled,
    Manual,
    TextUnverified,
    LayoutUnconfirmed,
    Stale,
    Duplicate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueAdmit {
    Show,
    Ignore(CueIgnore),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveCue {
    pub request: CueRequest,
    pub shown_at: u64,
    pub expires_at: u64,
}

/// Effect of a cue transition. Cue state never activates/focuses a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueStep {
    pub changed: bool,
    pub visible: bool,
    pub deadline: Option<u64>,
    pub activate_window: bool,
}

impl CueStep {
    fn none() -> Self {
        Self {
            changed: false,
            visible: false,
            deadline: None,
            activate_window: false,
        }
    }
}

/// Display-only cue state. Deliberately separate from layout permission,
/// labels, active segment and hit-testing: admitting/expiring a cue never
/// changes which layout clicks or drags may request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CueState {
    active: Option<ActiveCue>,
}

impl CueState {
    pub const fn new() -> Self {
        Self { active: None }
    }

    pub fn active(&self) -> Option<ActiveCue> {
        self.active
    }

    pub fn admit(&mut self, request: CueRequest, gate: CueGate, now: u64) -> CueAdmit {
        if !gate.auto_enabled {
            return CueAdmit::Ignore(CueIgnore::Disabled);
        }
        if !gate.automatic {
            return CueAdmit::Ignore(CueIgnore::Manual);
        }
        if !gate.text_verified {
            return CueAdmit::Ignore(CueIgnore::TextUnverified);
        }
        if !gate.layout_confirmed {
            return CueAdmit::Ignore(CueIgnore::LayoutUnconfirmed);
        }
        if !gate.current {
            return CueAdmit::Ignore(CueIgnore::Stale);
        }
        if self.active.is_some_and(|active| now >= active.expires_at) {
            self.active = None;
        }
        if self.active.is_some_and(|active| active.request == request) {
            return CueAdmit::Ignore(CueIgnore::Duplicate);
        }
        self.active = Some(ActiveCue {
            request,
            shown_at: now,
            expires_at: now.saturating_add(CUE_TTL_MS),
        });
        CueAdmit::Show
    }

    pub fn expire(&mut self, now: u64) -> CueStep {
        let Some(active) = self.active else {
            return CueStep::none();
        };
        if now >= active.expires_at {
            self.active = None;
            CueStep {
                changed: true,
                visible: false,
                deadline: None,
                activate_window: false,
            }
        } else {
            CueStep {
                changed: false,
                visible: true,
                deadline: Some(active.expires_at),
                activate_window: false,
            }
        }
    }

    /// Drop the cue if its window/generation/serial is no longer current or
    /// its deadline passed. Stale window/generation never paints a cue.
    pub fn invalidate_if(&mut self, now: u64, still_current: bool) -> CueStep {
        let Some(active) = self.active else {
            return CueStep::none();
        };
        if !still_current || now >= active.expires_at {
            self.active = None;
            CueStep {
                changed: true,
                visible: false,
                deadline: None,
                activate_window: false,
            }
        } else {
            CueStep {
                changed: false,
                visible: true,
                deadline: Some(active.expires_at),
                activate_window: false,
            }
        }
    }

    pub fn clear(&mut self) -> CueStep {
        let changed = self.active.take().is_some();
        CueStep {
            changed,
            visible: false,
            deadline: None,
            activate_window: false,
        }
    }

    pub fn visible(&self, now: u64) -> bool {
        self.active.is_some_and(|active| now < active.expires_at)
    }

    pub fn step(&self, now: u64) -> CueStep {
        match self.active {
            Some(active) if now < active.expires_at => CueStep {
                changed: false,
                visible: true,
                deadline: Some(active.expires_at),
                activate_window: false,
            },
            _ => CueStep::none(),
        }
    }
}

pub fn cue_font_px(font_px: f32) -> f32 {
    (font_px * 0.82).max(1.0)
}

pub fn cue_pad_x(pad_x: i32) -> i32 {
    (pad_x / 2).max(2)
}

pub fn cue_gap(gap: i32) -> i32 {
    ((gap * 3) / 4).max(2)
}

/// Pure geometry of the in-pill cue slot appended after the layout labels.
/// `label_right` is the right edge of the last label segment (before the
/// pill's right inset). The cue slot never overlaps label segments and the
/// active capsule track ends at `label_w - inset`, left of `cue_x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueGeometry {
    pub label_w: i32,
    pub cue_x: i32,
    pub cue_w: i32,
    pub body_w: i32,
}

pub fn cue_geometry(
    label_right: i32,
    inset: i32,
    gap: i32,
    cue_text_w: i32,
    cue_pad_x: i32,
) -> CueGeometry {
    let label_w = label_right.saturating_add(inset);
    let cue_x = label_right.saturating_add(cue_gap(gap));
    let cue_w = cue_text_w
        .max(0)
        .saturating_add(cue_pad_x.max(0).saturating_mul(2));
    let body_w = cue_x.saturating_add(cue_w).saturating_add(inset);
    CueGeometry {
        label_w,
        cue_x,
        cue_w,
        body_w,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Raw class-only evidence with no process images (unknown/failed query).
    fn caps(root: &str, input: &str) -> SurfaceCaps {
        SurfaceCaps {
            root_class: root.to_string(),
            input_class: input.to_string(),
            ..SurfaceCaps::default()
        }
    }

    /// Complete benign process evidence for both root and input windows.
    fn benign(root: &str, input: &str) -> SurfaceCaps {
        SurfaceCaps {
            root_process: Some("notepad.exe".to_string()),
            input_process: Some("notepad.exe".to_string()),
            ..caps(root, input)
        }
    }

    /// Both root and input resolve to the same process image.
    fn proc_caps(root: &str, input: &str, process: &str) -> SurfaceCaps {
        SurfaceCaps {
            root_process: Some(process.to_string()),
            input_process: Some(process.to_string()),
            ..caps(root, input)
        }
    }

    fn good_uia() -> UiaEditability {
        UiaEditability {
            kind: UiaControlKind::Edit,
            password: Some(false),
            enabled: true,
            focused: true,
            host_matches: true,
            value_readonly: Some(false),
            range_readonly: None,
            collapsed_selection: true,
            bounded_range: true,
        }
    }

    fn good_gate() -> CueGate {
        CueGate {
            auto_enabled: true,
            automatic: true,
            text_verified: true,
            layout_confirmed: true,
            current: true,
        }
    }

    fn cue_req(serial: usize, kind: CueKind) -> CueRequest {
        CueRequest {
            serial,
            root: 100,
            input: 101,
            target_low: match kind {
                CueKind::EnToRu => 0x0419,
                CueKind::RuToEn => 0x0409,
            },
            kind,
        }
    }

    // ---- surface policy ----

    #[test]
    fn existing_plugin_practice_and_terminal_classes_are_default_denied() {
        assert_eq!(
            evaluate_surface(&benign("Notepad++", "Scintilla")),
            SurfaceDecision::Deny(SurfaceDeny::PluginOwned)
        );
        assert_eq!(
            evaluate_surface(&benign("Notepad++", "SCINTILLA")),
            SurfaceDecision::Deny(SurfaceDeny::PluginOwned)
        );
        assert_eq!(
            evaluate_surface(&benign("LngPractice", "Edit")),
            SurfaceDecision::Deny(SurfaceDeny::PracticeOwned)
        );
        for class in [
            "ConsoleWindowClass",
            "CASCADIA_HOSTING_WINDOW_CLASS",
            "mintty",
            "PuTTY",
            "VirtualConsoleClass",
            "ConEmu",
            "xterm",
        ] {
            assert_eq!(
                evaluate_surface(&benign(class, "Edit")),
                SurfaceDecision::Deny(SurfaceDeny::Terminal),
                "{class}"
            );
        }
    }

    #[test]
    fn action_dialog_roots_and_classes_never_allow_native_or_uia_edits() {
        // Common Open/Save/rename and Office/credential dialogs host an Edit
        // or UIA prose control under an action-dialog root/class.
        for (root, input) in [
            ("#32770", "Edit"),
            ("#32770", "RichEdit20W"),
            ("#32770", "Chrome_WidgetWin_1"),
            ("bosa_sdm_msword", "Edit"),
            ("bosa_sdm_excel", "Edit"),
            ("BOSA_SDM_OUTLOOK", "Edit"),
            ("Credential Dialog Xaml Host", "Edit"),
            ("NUIDialog", "Edit"),
        ] {
            let c = proc_caps(root, input, "notepad.exe");
            assert_eq!(
                evaluate_surface(&c),
                SurfaceDecision::Deny(SurfaceDeny::ActionDialog),
                "{root} / {input}"
            );
            assert_eq!(admitted_surface(&c), None, "{root} / {input}");
            // Even if the dialog process is unknown, dialog class stays denied.
            assert_eq!(
                evaluate_surface(&caps(root, input)),
                SurfaceDecision::Deny(SurfaceDeny::ActionDialog)
            );
        }
    }

    #[test]
    fn terminal_process_names_deny_even_inside_generic_edit_or_ide_classes() {
        for process in [
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe",
            r"C:\Windows\System32\conhost.exe",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell_ise.exe",
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\Windows\System32\wsl.exe",
            r"C:\Windows\System32\wslhost.exe",
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\Program Files\Git\usr\bin\zsh.exe",
            r"C:\Program Files\Git\usr\bin\mintty.exe",
            r"C:\Program Files\PuTTY\putty.exe",
            r"C:\Users\u\AppData\Local\Programs\kitty\kitty.exe",
            r"C:\Program Files\Alacritty\alacritty.exe",
            r"C:\Program Files\WezTerm\wezterm-gui.exe",
            r"C:\Program Files\ConEmu\ConEmu64.exe",
            r"C:\Program Files\cmder\cmder.exe",
            r"C:\Program Files\nu\nu.exe",
            r"C:\Program Files\Nushell\nushell.exe",
            r"C:\Program Files\Hyper\hyper.exe",
            r"C:\Program Files\Tabby\tabby.exe",
            r"C:\Program Files\Terminus\terminus.exe",
            r"C:\Program Files\NetSarang\Xshell\Xshell.exe",
            r"C:\Program Files\NetSarang\Xshell 8\Xshell8.exe",
            r"C:\Program Files\VanDyke\SecureCRT\SecureCRT.exe",
            r"C:\Program Files\MobaXterm\MobaXterm_Personal_24.0.exe",
            r"C:\Users\u\AppData\Local\Programs\Termius\Termius.exe",
        ] {
            for class in [
                "Edit",
                "HwndWrapper[DefaultDomain;;1234]",
                "SunAwtFrame",
                "Chrome_WidgetWin_1",
                "CASCADIA_HOSTING_WINDOW_CLASS",
            ] {
                let c = proc_caps(class, "Edit", process);
                assert_eq!(
                    evaluate_surface(&c),
                    SurfaceDecision::Deny(SurfaceDeny::Terminal),
                    "{process} / {class}"
                );
            }
        }
        let mut c = benign("GenericWindow", "Edit");
        c.input_process = Some("pwsh.exe".into());
        c.root_process = Some("benign.exe".into());
        assert_eq!(evaluate_surface(&c), SurfaceDecision::Deny(SurfaceDeny::Terminal));
    }

    #[test]
    fn code_editors_and_ides_deny_by_process_even_with_edit_or_webview_classes() {
        for process in [
            r"C:\Users\u\AppData\Local\Programs\Microsoft VS Code\Code.exe",
            r"C:\Users\u\AppData\Local\Programs\Microsoft VS Code Insiders\Code - Insiders.exe",
            r"C:\Users\u\AppData\Local\Programs\cursor\Cursor.exe",
            r"C:\Users\u\AppData\Local\Programs\VSCodium\VSCodium.exe",
            r"C:\Users\u\AppData\Local\Programs\Trae\Trae.exe",
            r"C:\Users\u\AppData\Local\Programs\Trae CN\Trae-CN.exe",
            r"C:\Users\u\AppData\Local\Programs\Windsurf\Windsurf.exe",
            r"C:\Program Files\JetBrains\IntelliJ IDEA 2025\bin\idea64.exe",
            r"C:\Program Files\JetBrains\PyCharm\bin\pycharm64.exe",
            r"C:\Program Files\JetBrains\WebStorm\bin\webstorm64.exe",
            r"C:\Program Files\JetBrains\CLion\bin\clion64.exe",
            r"C:\Program Files\JetBrains\GoLand\bin\goland64.exe",
            r"C:\Program Files\JetBrains\Rider\bin\rider64.exe",
            r"C:\Program Files\JetBrains\PhpStorm\bin\phpstorm64.exe",
            r"C:\Program Files\JetBrains\RubyMine\bin\rubymine64.exe",
            r"C:\Program Files\JetBrains\DataSpell\bin\dataspell64.exe",
            r"C:\Program Files\JetBrains\Aqua\bin\aqua64.exe",
            r"C:\Program Files\JetBrains\Writerside\bin\writerside64.exe",
            r"C:\Program Files\JetBrains\RustRover\bin\rustrover64.exe",
            r"C:\Program Files\JetBrains\DataGrip\bin\datagrip64.exe",
            r"C:\Program Files\Android\Android Studio\bin\studio64.exe",
            r"C:\Users\u\AppData\Local\Programs\Fleet\Fleet.exe",
            r"C:\Program Files\Sublime Text\sublime_text.exe",
            r"C:\Users\u\AppData\Local\Programs\Atom\atom.exe",
            r"C:\Program Files\Zed\zed.exe",
            r"C:\Program Files\Microsoft SQL Server Management Studio 20\Common7\IDE\Ssms.exe",
            r"C:\Program Files (x86)\Microsoft SQL Server Management Studio 18\Common7\IDE\Ssms.exe",
            r"C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe",
            r"C:\Program Files\Notepad++\notepad++.exe",
            r"C:\Program Files\Eclipse\eclipse.exe",
            r"C:\Program Files\NetBeans\netbeans64.exe",
            r"C:\Program Files\Vim\gvim.exe",
        ] {
            for class in [
                "Edit",
                "HwndWrapper[DefaultDomain;;1234]",
                "SunAwtFrame",
                "Chrome_WidgetWin_1",
                "Chrome_RenderWidgetHostHWND",
            ] {
                let c = proc_caps(class, "Edit", process);
                assert_eq!(
                    evaluate_surface(&c),
                    SurfaceDecision::Deny(SurfaceDeny::CodeEditor),
                    "{process} / {class}"
                );
            }
        }
        let mut forward_slash = benign("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND");
        forward_slash.root_process = Some("C:/Apps/Cursor/Cursor.exe".into());
        forward_slash.input_process = Some("C:/Apps/Cursor/Cursor.exe".into());
        assert_eq!(
            evaluate_surface(&forward_slash),
            SurfaceDecision::Deny(SurfaceDeny::CodeEditor)
        );
        // Shared stems cover unlisted 32/64-bit variants of listed IDEs.
        let variant = proc_caps("SunAwtFrame", "Edit", r"C:\JetBrains\GoLand\bin\goland.exe");
        assert_eq!(evaluate_surface(&variant), SurfaceDecision::Deny(SurfaceDeny::CodeEditor));
    }

    #[test]
    fn shell_action_and_secret_hosts_and_classes_are_denied() {
        for process in [
            "explorer.exe",
            "SearchHost.exe",
            "SearchApp.exe",
            "StartMenuExperienceHost.exe",
            "ShellExperienceHost.exe",
            "ApplicationFrameHost.exe",
            "OpenWith.exe",
            "LockApp.exe",
            "LogonUI.exe",
            "winlogon.exe",
            "consent.exe",
            "CredentialUIBroker.exe",
            "CredentialUI.exe",
            "shellhost.exe",
            "UserAccountControlSettings.exe",
            "mmc.exe",
            "regedit.exe",
            "taskmgr.exe",
            "rundll32.exe",
            "control.exe",
            "dllhost.exe",
        ] {
            for class in ["Edit", "HwndWrapper[DefaultDomain;;1]", "Chrome_WidgetWin_1"] {
                let c = proc_caps("#32770", class, process);
                // Process denial precedes the dialog-class reason here unless
                // class is checked first; both must deny.
                assert!(
                    matches!(
                        evaluate_surface(&c),
                        SurfaceDecision::Deny(
                            SurfaceDeny::ShellActionSurface | SurfaceDeny::ActionDialog
                        )
                    ),
                    "{process} / {class}"
                );
                let generic_root = proc_caps("GenericWindow", class, process);
                assert_eq!(
                    evaluate_surface(&generic_root),
                    SurfaceDecision::Deny(SurfaceDeny::ShellActionSurface),
                    "{process} / {class}"
                );
            }
        }
        for process in [
            "KeePass.exe",
            "KeePassXC.exe",
            "1Password.exe",
            "Bitwarden.exe",
            "Dashlane.exe",
            "LastPass.exe",
            "Keeper.exe",
            "NordPass.exe",
        ] {
            assert_eq!(
                evaluate_surface(&proc_caps("GenericWindow", "Edit", process)),
                SurfaceDecision::Deny(SurfaceDeny::SecretSurface),
                "{process}"
            );
        }
        for class in [
            "CabinetWClass",
            "DirectUIHWND",
            "Shell_TrayWnd",
            "Progman",
            "WorkerW",
            "ToolbarWindow32",
            "Button",
            "Static",
            "SysListView32",
        ] {
            assert_eq!(
                evaluate_surface(&benign(class, "Edit")),
                SurfaceDecision::Deny(SurfaceDeny::ActionControl),
                "{class}"
            );
        }
    }

    #[test]
    fn prose_capable_browsers_electron_chat_and_office_stay_eligible_for_uia_gate() {
        for (root, input, process) in [
            ("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND", "chrome.exe"),
            ("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND", "msedge.exe"),
            ("MozillaWindowClass", "MozillaWindowClass", "firefox.exe"),
            ("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND", "ChatGPT.exe"),
            ("Chrome_WidgetWin_1", "Chrome_WidgetWin_1", "Telegram.exe"),
            ("Chrome_WidgetWin_1", "Chrome_WidgetWin_1", "Discord.exe"),
            ("Chrome_WidgetWin_1", "Chrome_WidgetWin_1", "WhatsApp.exe"),
            ("OpusApp", "_WwG", "WINWORD.EXE"),
            ("XLMAIN", "EXCEL7", "excel.exe"),
            ("rctrl_renwnd32", "_WwG", "OUTLOOK.EXE"),
            ("Chrome_WidgetWin_1", "Chrome_WidgetWin_1", "Slack.exe"),
        ] {
            let c = proc_caps(root, input, process);
            assert_eq!(
                evaluate_surface(&c),
                SurfaceDecision::Allow(SurfaceKind::ProseUia),
                "{process}"
            );
            assert_eq!(admitted_surface(&c), Some(SurfaceKind::ProseUia));
        }
        assert_eq!(
            evaluate_surface(&proc_caps("Notepad", "Edit", "notepad.exe")),
            SurfaceDecision::Allow(SurfaceKind::NativeEdit)
        );
        assert_eq!(
            evaluate_surface(&proc_caps("Notepad", "RichEdit20W", "notepad.exe")),
            SurfaceDecision::Allow(SurfaceKind::NativeRichEdit)
        );
        assert_eq!(
            evaluate_surface(&proc_caps("Notepad", "RICHEDIT50W", "notepad.exe")),
            SurfaceDecision::Allow(SurfaceKind::NativeRichEdit)
        );
        // Normal benign apps with resolved process evidence resolve.
        for (root, input, process) in [
            ("Notepad", "Edit", "notepad.exe"),
            ("WindowsForms10.Window.8.app.0", "WindowsForms10.EDIT.app.0", "lng_v10_fixture.exe"),
            ("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND", "Codex.exe"),
        ] {
            let kind = match input {
                "Edit" => SurfaceKind::NativeEdit,
                _ => SurfaceKind::ProseUia,
            };
            assert_eq!(
                evaluate_surface(&proc_caps(root, input, process)),
                SurfaceDecision::Allow(kind),
                "{process}"
            );
        }
    }

    #[test]
    fn unknown_or_incomplete_process_evidence_fails_closed() {
        // Class-only fallback is gone: process evidence is required even for
        // Native Edit and generic UIA prose controls.
        for c in [
            caps("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND"),
            caps("Notepad", "Edit"),
            caps("Notepad", "RichEdit20W"),
            caps("OpusApp", "_WwG"),
        ] {
            assert_eq!(
                evaluate_surface(&c),
                SurfaceDecision::Deny(SurfaceDeny::UnknownProcess),
                "{c:?}"
            );
            assert_eq!(admitted_surface(&c), None, "{c:?}");
        }
        // Both root and input must be proven safe; one missing/empty side
        // abstains.
        let mut root_only = caps("Notepad", "Edit");
        root_only.root_process = Some("notepad.exe".into());
        assert_eq!(
            evaluate_surface(&root_only),
            SurfaceDecision::Deny(SurfaceDeny::UnknownProcess)
        );
        let mut input_only = caps("Notepad", "Edit");
        input_only.input_process = Some("notepad.exe".into());
        assert_eq!(
            evaluate_surface(&input_only),
            SurfaceDecision::Deny(SurfaceDeny::UnknownProcess)
        );
        let mut empty = caps("Notepad", "Edit");
        empty.root_process = Some("".into());
        empty.input_process = Some("  ".into());
        assert_eq!(
            evaluate_surface(&empty),
            SurfaceDecision::Deny(SurfaceDeny::UnknownProcess)
        );
        // Known-dangerous classes still report their specific denial even
        // when process evidence is unavailable.
        assert_eq!(
            evaluate_surface(&caps("ConsoleWindowClass", "Edit")),
            SurfaceDecision::Deny(SurfaceDeny::Terminal)
        );
        assert_eq!(
            evaluate_surface(&caps("LngPractice", "Edit")),
            SurfaceDecision::Deny(SurfaceDeny::PracticeOwned)
        );
        assert_eq!(
            evaluate_surface(&caps("Notepad++", "Scintilla")),
            SurfaceDecision::Deny(SurfaceDeny::PluginOwned)
        );
        assert_eq!(
            evaluate_surface(&caps("#32770", "Edit")),
            SurfaceDecision::Deny(SurfaceDeny::ActionDialog)
        );
        assert_eq!(
            evaluate_surface(&caps("Button", "Edit")),
            SurfaceDecision::Deny(SurfaceDeny::ActionControl)
        );
        assert_eq!(
            evaluate_surface(&caps("Dialog", "")),
            SurfaceDecision::Deny(SurfaceDeny::UnknownInput)
        );
        assert_eq!(
            evaluate_surface(&caps("", "")),
            SurfaceDecision::Deny(SurfaceDeny::UnknownInput)
        );
    }

    #[test]
    fn explicit_password_and_readonly_controls_deny_before_process_or_class() {
        let mut c = benign("Notepad", "Edit");
        c.control_password = Some(true);
        assert_eq!(evaluate_surface(&c), SurfaceDecision::Deny(SurfaceDeny::SecretSurface));
        c.control_password = Some(false);
        c.control_readonly = Some(true);
        assert_eq!(evaluate_surface(&c), SurfaceDecision::Deny(SurfaceDeny::ReadOnlySurface));
        c.control_readonly = Some(false);
        assert_eq!(evaluate_surface(&c), SurfaceDecision::Allow(SurfaceKind::NativeEdit));
    }

    #[test]
    fn image_name_normalization_strips_path_and_case() {
        assert_eq!(
            normalize_image_name(r"C:\Program Files\JetBrains\IntelliJ IDEA\bin\idea64.exe"),
            "idea64.exe"
        );
        assert_eq!(normalize_image_name("/usr/bin/Pwsh.Exe"), "pwsh.exe");
        assert_eq!(normalize_image_name("  Cursor.EXE  "), "cursor.exe");
        assert_eq!(normalize_class("  ConsoleWindowClass "), "consolewindowclass");
        assert_eq!(image_stem("idea64.exe"), "idea64");
        assert!(stem_variant("idea64", "idea"));
        assert!(stem_variant("idea32", "idea"));
        assert!(stem_variant("idea", "idea"));
        assert!(!stem_variant("idea64x", "idea"));
    }

    #[test]
    fn global_plugin_and_practice_ownership_can_never_both_apply() {
        assert_eq!(
            resolve_ownership(OwnershipClaims { global: true, ..Default::default() }),
            Ownership::Single(SurfaceOwner::GlobalHook)
        );
        assert_eq!(
            resolve_ownership(OwnershipClaims { plugin: true, ..Default::default() }),
            Ownership::Single(SurfaceOwner::Plugin)
        );
        assert_eq!(
            resolve_ownership(OwnershipClaims { practice: true, ..Default::default() }),
            Ownership::Single(SurfaceOwner::Practice)
        );
        assert_eq!(resolve_ownership(OwnershipClaims::default()), Ownership::None);
        for claims in [
            OwnershipClaims { global: true, plugin: true, practice: false },
            OwnershipClaims { global: true, plugin: false, practice: true },
            OwnershipClaims { global: false, plugin: true, practice: true },
            OwnershipClaims { global: true, plugin: true, practice: true },
        ] {
            assert_eq!(resolve_ownership(claims), Ownership::Conflict, "{claims:?}");
        }

        let edit = benign("Notepad", "Edit");
        assert_eq!(global_edit_owner(&edit), Some(SurfaceOwner::GlobalHook));
        assert_eq!(admitted_surface(&edit), Some(SurfaceKind::NativeEdit));

        let scintilla = proc_caps("Notepad++", "Scintilla", "notepad++.exe");
        let claims = ownership_claims(&scintilla);
        assert!(claims.plugin && !claims.global && !claims.practice);
        assert_eq!(global_edit_owner(&scintilla), None);
        assert_eq!(admitted_surface(&scintilla), None);

        let practice = proc_caps("LngPractice", "Edit", "lng.exe");
        let claims = ownership_claims(&practice);
        assert!(claims.practice && !claims.global && !claims.plugin);
        assert_eq!(global_edit_owner(&practice), None);
        assert_eq!(admitted_surface(&practice), None);

        // A mixed/conflicting surface (practice root with a plugin child) is
        // neither globally editable nor assigned two owners silently.
        let conflict = proc_caps("LngPractice", "Scintilla", "lng.exe");
        let claims = ownership_claims(&conflict);
        assert!(claims.plugin && claims.practice && !claims.global);
        assert_eq!(resolve_ownership(claims), Ownership::Conflict);
        assert_eq!(global_edit_owner(&conflict), None);
        assert_eq!(admitted_surface(&conflict), None);

        // Explicit ownership conflict cannot be admitted even if a mock
        // policy were permissive: the admission helper requires exactly one
        // GlobalHook owner.
        assert_eq!(admitted_surface(&benign("Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND")), Some(SurfaceKind::ProseUia));
    }

    // ---- affirmative UIA evidence ----

    #[test]
    fn uia_editability_requires_positive_evidence_for_every_dimension() {
        assert!(uia_edit_allowed(&good_uia()));
        assert!(editable(Some(false), None));
        assert!(editable(None, Some(false)));
        assert!(!editable(None, None));
        assert!(!editable(Some(true), Some(false)));
        assert!(!editable(Some(false), Some(true)));

        let mut doc = good_uia();
        doc.kind = UiaControlKind::Document;
        doc.value_readonly = None;
        doc.range_readonly = Some(false);
        assert!(uia_edit_allowed(&doc));

        let mut combo = good_uia();
        combo.kind = UiaControlKind::ComboBox;
        assert!(uia_edit_allowed(&combo));
        combo.value_readonly = None;
        combo.range_readonly = Some(false);
        assert!(!uia_edit_allowed(&combo)); // writable value still required

        let mut c = good_uia();
        c.kind = UiaControlKind::Other;
        assert!(!uia_edit_allowed(&c));
        for mutate in [
            |e: &mut UiaEditability| e.password = None,
            |e: &mut UiaEditability| e.password = Some(true),
            |e: &mut UiaEditability| e.enabled = false,
            |e: &mut UiaEditability| e.focused = false,
            |e: &mut UiaEditability| e.host_matches = false,
            |e: &mut UiaEditability| e.value_readonly = Some(true),
            |e: &mut UiaEditability| e.range_readonly = Some(true),
            |e: &mut UiaEditability| e.collapsed_selection = false,
            |e: &mut UiaEditability| e.bounded_range = false,
            |e: &mut UiaEditability| {
                e.value_readonly = None;
                e.range_readonly = None;
            },
        ] {
            let mut e = good_uia();
            mutate(&mut e);
            assert!(!uia_edit_allowed(&e), "{e:?}");
        }
    }

    #[test]
    fn bounded_read_evidence_is_derived_from_the_actual_read_window() {
        assert!(bounded_read_evidence(1, 200));
        assert!(bounded_read_evidence(200, 200));
        assert!(!bounded_read_evidence(0, 200));
        assert!(!bounded_read_evidence(201, 200));
        assert!(!bounded_read_evidence(10, 0));
    }

    // ---- quarantine ----

    #[test]
    fn quarantine_is_bounded_deduplicated_and_has_no_text_content() {
        let mut q = Quarantine::new();
        assert!(q.is_empty());
        let a = SurfaceKey::new(10, "Notepad", "Edit", Some(r"C:\Windows\notepad.exe"));
        let b = SurfaceKey::new(11, "Notepad", "Edit", Some(r"C:\Windows\notepad.exe"));
        assert!(q.insert(a.clone()));
        assert!(!q.insert(a.clone()));
        assert!(q.contains(&a));
        assert!(!q.contains(&b));
        assert!(q.insert(b.clone()));
        assert_eq!(q.len(), 2);

        for i in 0..(QUARANTINE_CAP + 5) {
            let key = SurfaceKey::new(100 + i, "Dialog", "Edit", Some("app.exe"));
            assert!(q.insert(key));
        }
        assert_eq!(q.len(), QUARANTINE_CAP);
        assert!(!q.contains(&a));
        assert!(!q.contains(&b));
        let newest = SurfaceKey::new(100 + QUARANTINE_CAP + 4, "Dialog", "Edit", Some("app.exe"));
        assert!(q.contains(&newest));
        q.clear();
        assert!(q.is_empty());

        let long = "X".repeat(500);
        let long_key = SurfaceKey::new(1, &long, &long, Some(&long));
        assert_eq!(long_key.input_class.len(), MAX_KEY_PART);
        assert_eq!(long_key.root_class.len(), MAX_KEY_PART);
        assert_eq!(long_key.process.len(), MAX_KEY_PART);
        assert_eq!(long_key.root, 1);

        let mut c = caps("Notepad", "Edit");
        c.root_process = Some(r"C:\Tools\app.exe".into());
        let from_caps = SurfaceKey::from_caps(42, &c);
        assert_eq!(from_caps.process, "app.exe");
        assert_eq!(from_caps.root, 42);
        let empty = SurfaceKey::from_caps(0, &caps("", ""));
        assert_eq!(empty.process, "-");
    }

    // ---- readback ----

    #[test]
    fn readback_tail_and_native_suffix_helpers_are_exact() {
        assert!(tail_matches("привет ", Some("context привет ")));
        assert!(!tail_matches("привет ", Some("context привет")));
        assert!(!tail_matches("привет ", None));
        assert!(!tail_matches("", Some("anything")));
        assert_eq!(
            readback_observed("привет ", Some("x привет ")),
            ReadbackVerdict::Confirmed
        );
        assert_eq!(readback_observed("привет ", Some("привет")), ReadbackVerdict::Mismatch);
        assert_eq!(readback_observed("привет ", None), ReadbackVerdict::Unavailable);

        let text: Vec<u16> = "xxxxпривет ".encode_utf16().collect();
        let start = "xxxx".encode_utf16().count();
        let end = text.len();
        assert!(native_suffix_matches(&text, start, end, "привет "));
        assert!(!native_suffix_matches(&text, start, end, "привет"));
        assert!(!native_suffix_matches(&text, start - 1, end, "привет "));
        assert!(!native_suffix_matches(&text, end, end, ""));
        assert!(!native_suffix_matches(&text, end + 1, end + 2, "x"));
    }

    #[test]
    fn readback_driver_confirms_after_bounded_retries_and_never_writes() {
        let now = Cell::new(1_000u64);
        let mut sleeps = Vec::new();
        let scripted = vec![Some("old".to_string()), None, Some("pre привет ".to_string())];
        let mut reads = scripted.into_iter();
        let mut calls = 0;
        let verdict = confirm_readback(
            "привет ",
            READBACK_BUDGET_MS,
            || true,
            || {
                calls += 1;
                reads.next().flatten()
            },
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, ReadbackVerdict::Confirmed);
        assert_eq!(calls, 3);
        assert_eq!(sleeps, vec![4, 12]);
        assert!(sleeps.iter().sum::<u64>() <= 40);

        let now = Cell::new(2_000u64);
        let mut sleeps = Vec::new();
        let mut calls = 0;
        let verdict = confirm_readback(
            "привет ",
            READBACK_BUDGET_MS,
            || true,
            || {
                calls += 1;
                Some("still old".to_string())
            },
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, ReadbackVerdict::Mismatch);
        assert_eq!(calls, 4);
        assert_eq!(sleeps, vec![4, 12, 24]);
        assert_eq!(now.get() - 2_000, 40);
    }

    #[test]
    fn readback_driver_reports_unavailable_and_aborts_on_stale_context() {
        let now = Cell::new(0u64);
        let verdict = confirm_readback(
            "x",
            64,
            || true,
            || None,
            || now.get(),
            |ms| now.set(now.get() + ms),
        );
        assert_eq!(verdict, ReadbackVerdict::Unavailable);

        let now = Cell::new(0u64);
        let mut valid_calls = 0;
        let mut reads = 0;
        let verdict = confirm_readback(
            "x",
            64,
            || {
                valid_calls += 1;
                valid_calls <= 2
            },
            || {
                reads += 1;
                Some("old".to_string())
            },
            || now.get(),
            |ms| now.set(now.get() + ms),
        );
        assert_eq!(verdict, ReadbackVerdict::Aborted);
        // Initial valid, initial read, one retry read, then abort on valid.
        assert_eq!(reads, 2);
        assert_eq!(valid_calls, 3);

        let now = Cell::new(0u64);
        let mut sleeps = Vec::new();
        let verdict = confirm_readback(
            "x",
            10,
            || true,
            || Some("old".to_string()),
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, ReadbackVerdict::Mismatch);
        assert!(sleeps.iter().sum::<u64>() <= 10);
        assert_eq!(now.get(), 10);
    }

    // ---- layout confirmation ----

    #[test]
    fn layout_confirmation_matches_low_hkl_and_retries_with_injected_clock() {
        assert_eq!(hkl_low(0x0419_0419), 0x0419);
        assert!(layout_matches(0x0419, Some(0x0419_0419)));
        assert!(!layout_matches(0x0419, Some(0x043F_043F)));
        assert!(!layout_matches(0x0419, None));

        let now = Cell::new(100u64);
        let mut sleeps = Vec::new();
        let reads = vec![Some(0x0409_0409), None, Some(0x0419_0419)];
        let mut reads = reads.into_iter();
        let mut calls = 0;
        let verdict = confirm_layout(
            0x0419,
            LAYOUT_CONFIRM_BUDGET_MS,
            || true,
            || {
                calls += 1;
                reads.next().flatten()
            },
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Confirmed);
        assert_eq!(calls, 3);
        assert_eq!(sleeps, vec![4, 12]);

        let now = Cell::new(0u64);
        let mut sleeps = Vec::new();
        let verdict = confirm_layout(
            0x0419,
            LAYOUT_CONFIRM_BUDGET_MS,
            || true,
            || Some(0x043F_043F), // Kazakh, never matches RU
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Failed);
        assert_eq!(sleeps, vec![4, 12, 24, 48]);
        assert!(sleeps.iter().sum::<u64>() <= LAYOUT_CONFIRM_BUDGET_MS);
    }

    #[test]
    fn layout_confirmation_aborts_on_stale_context_and_respects_budget() {
        let now = Cell::new(0u64);
        let mut valid_calls = 0;
        let mut reads = 0;
        let mut sleeps = Vec::new();
        let verdict = confirm_layout(
            0x0419,
            LAYOUT_CONFIRM_BUDGET_MS,
            || {
                valid_calls += 1;
                valid_calls <= 2
            },
            || {
                reads += 1;
                Some(0x0409_0409)
            },
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Aborted);
        assert_eq!(reads, 2);
        assert_eq!(sleeps, vec![4, 12]);

        let now = Cell::new(1_000u64);
        let mut sleeps = Vec::new();
        let verdict = confirm_layout(
            0x0419,
            20,
            || true,
            || Some(0x0409_0409),
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Failed);
        assert!(sleeps.iter().sum::<u64>() <= 20);
        assert_eq!(now.get() - 1_000, 20);

        // Immediate confirmation never sleeps.
        let now = Cell::new(5u64);
        let mut slept = false;
        let verdict = confirm_layout(
            0x0409,
            100,
            || true,
            || Some(0x0409_0409),
            || now.get(),
            |_| slept = true,
        );
        assert_eq!(verdict, LayoutVerdict::Confirmed);
        assert!(!slept);
    }

    #[test]
    fn layout_confirm_worker_flight_and_cue_permission_are_bounded_and_stale_safe() {
        let mut flight = ConfirmFlight::new();
        assert!(!flight.in_flight());
        assert!(flight.begin());
        assert!(flight.in_flight());
        assert!(!flight.begin()); // duplicate request skipped, never queued
        flight.finish();
        assert!(!flight.in_flight());
        assert!(flight.begin()); // reusable only after the worker exits
        flight.finish();
        flight.finish(); // idempotent drop-guard reset
        assert!(!flight.in_flight());

        // Only a confirmed, automatic, still-current edit may cue.
        assert!(confirmation_cue_allowed(LayoutVerdict::Confirmed, true, true));
        assert!(!confirmation_cue_allowed(LayoutVerdict::Confirmed, false, true)); // manual
        assert!(!confirmation_cue_allowed(LayoutVerdict::Confirmed, true, false)); // stale
        assert!(!confirmation_cue_allowed(LayoutVerdict::Failed, true, true));
        assert!(!confirmation_cue_allowed(LayoutVerdict::Aborted, true, true));

        // Stale serial/foreground cancels before spending the budget: the
        // worker exits quickly, sleeps stay bounded, and no cue is allowed.
        let now = Cell::new(0u64);
        let mut sleeps = Vec::new();
        let mut valid_calls = 0;
        let verdict = confirm_layout(
            0x0419,
            LAYOUT_CONFIRM_BUDGET_MS,
            || {
                valid_calls += 1;
                valid_calls <= 1
            },
            || Some(0x0409_0409),
            || now.get(),
            |ms| {
                sleeps.push(ms);
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Aborted);
        assert_eq!(valid_calls, 2);
        assert_eq!(sleeps, vec![4]);
        assert!(!confirmation_cue_allowed(verdict, true, true));

        // Worst case layout failure: total worker sleep/time stays within the
        // 100 ms budget, then the worker exits with no cue.
        let now = Cell::new(0u64);
        let mut total = 0u64;
        let verdict = confirm_layout(
            0x0419,
            LAYOUT_CONFIRM_BUDGET_MS,
            || true,
            || Some(0x0409_0409),
            || now.get(),
            |ms| {
                total += ms;
                now.set(now.get() + ms);
            },
        );
        assert_eq!(verdict, LayoutVerdict::Failed);
        assert_eq!(total, 88);
        assert!(total <= LAYOUT_CONFIRM_BUDGET_MS);
        assert_eq!(now.get(), total);
        assert!(!confirmation_cue_allowed(verdict, true, true));
    }

    // ---- cue state machine ----

    #[test]
    fn verified_automatic_edit_shows_one_shot_cue_and_expires_once() {
        let mut state = CueState::new();
        assert_eq!(CueKind::EnToRu.text(), "EN → RU");
        assert_eq!(CueKind::RuToEn.text(), "RU → EN");
        let req = cue_req(7, CueKind::EnToRu);
        assert_eq!(state.admit(req, good_gate(), 500), CueAdmit::Show);
        let active = state.active().unwrap();
        assert_eq!(active.shown_at, 500);
        assert_eq!(active.expires_at, 500 + CUE_TTL_MS);
        assert!(state.visible(500));
        assert!(state.visible(500 + CUE_TTL_MS - 1));
        assert!(!state.visible(500 + CUE_TTL_MS));
        let step = state.step(600);
        assert!(step.visible && step.deadline == Some(1_500) && !step.activate_window);
        let before = state.expire(1_499);
        assert!(!before.changed && before.visible && before.deadline == Some(1_500));
        assert!(!before.activate_window);
        let at = state.expire(1_500);
        assert!(at.changed && !at.visible && at.deadline.is_none() && !at.activate_window);
        assert!(state.active().is_none());
        let again = state.expire(1_600);
        assert!(!again.changed && !again.visible);
        assert!(CUE_TTL_MS >= 900 && CUE_TTL_MS <= 1200);
    }

    #[test]
    fn cue_rejects_disabled_manual_failed_unconfirmed_and_stale_edits() {
        let req = cue_req(1, CueKind::EnToRu);
        let cases = [
            (CueGate { auto_enabled: false, ..good_gate() }, CueIgnore::Disabled),
            (CueGate { automatic: false, ..good_gate() }, CueIgnore::Manual),
            (CueGate { text_verified: false, ..good_gate() }, CueIgnore::TextUnverified),
            (CueGate { layout_confirmed: false, ..good_gate() }, CueIgnore::LayoutUnconfirmed),
            (CueGate { current: false, ..good_gate() }, CueIgnore::Stale),
        ];
        for (gate, expected) in cases {
            let mut state = CueState::new();
            assert_eq!(state.admit(req, gate, 0), CueAdmit::Ignore(expected), "{gate:?}");
            assert!(state.active().is_none(), "{gate:?}");
        }
        // A rejected request never disturbs an already verified cue.
        let mut state = CueState::new();
        assert_eq!(state.admit(req, good_gate(), 0), CueAdmit::Show);
        let other = cue_req(2, CueKind::RuToEn);
        assert_eq!(
            state.admit(other, CueGate { current: false, ..good_gate() }, 10),
            CueAdmit::Ignore(CueIgnore::Stale)
        );
        assert_eq!(state.active().unwrap().request, req);
        // Manual Pause correction never replaces or creates a cue.
        assert_eq!(
            state.admit(other, CueGate { automatic: false, ..good_gate() }, 10),
            CueAdmit::Ignore(CueIgnore::Manual)
        );
        assert_eq!(state.active().unwrap().request, req);
    }

    #[test]
    fn duplicate_verified_event_does_not_extend_or_rearm_cue() {
        let mut state = CueState::new();
        let req = cue_req(9, CueKind::RuToEn);
        assert_eq!(state.admit(req, good_gate(), 100), CueAdmit::Show);
        assert_eq!(
            state.admit(req, good_gate(), 900),
            CueAdmit::Ignore(CueIgnore::Duplicate)
        );
        assert_eq!(state.active().unwrap().expires_at, 1_100);
        // After expiry the same identity is no longer a duplicate.
        assert_eq!(state.admit(req, good_gate(), 1_100), CueAdmit::Show);
        assert_eq!(state.active().unwrap().shown_at, 1_100);
        assert_eq!(state.active().unwrap().expires_at, 2_100);
        // A distinct verified edit replaces the cue with a fresh deadline.
        let next = cue_req(10, CueKind::EnToRu);
        assert_eq!(state.admit(next, good_gate(), 1_200), CueAdmit::Show);
        assert_eq!(state.active().unwrap().request, next);
        assert_eq!(state.active().unwrap().expires_at, 2_200);
    }

    #[test]
    fn stale_generation_or_manual_invalidation_clears_cue() {
        let mut state = CueState::new();
        let req = cue_req(3, CueKind::EnToRu);
        assert_eq!(state.admit(req, good_gate(), 0), CueAdmit::Show);
        let step = state.invalidate_if(100, false);
        assert!(step.changed && !step.visible && !step.activate_window);
        assert!(state.active().is_none());
        assert!(!state.invalidate_if(100, true).changed);

        assert_eq!(state.admit(req, good_gate(), 0), CueAdmit::Show);
        assert!(!state.invalidate_if(100, true).changed);
        let expired = state.invalidate_if(CUE_TTL_MS, true);
        assert!(expired.changed && !expired.visible);
        assert_eq!(state.clear(), CueStep::none());
        assert!(state.admit(req, good_gate(), 0) == CueAdmit::Show);
        assert!(state.clear().changed);
        assert!(!state.clear().changed);
    }

    // ---- cue geometry ----

    #[test]
    fn cue_slot_geometry_never_overlaps_labels_or_the_active_track() {
        let geom = cue_geometry(88, 3, 6, 54, 5);
        assert_eq!(geom.label_w, 91);
        assert_eq!(geom.cue_x, 92); // 88 + cue_gap(6)=4
        assert_eq!(geom.cue_w, 64); // 54 + 2*5
        assert_eq!(geom.body_w, 159);
        let capsule_track_right = geom.label_w - 3;
        assert!(capsule_track_right <= 88);
        assert!(geom.cue_x > geom.label_w);
        assert!(geom.cue_x > capsule_track_right);

        // Scaled DPI values keep the same invariants.
        for (font_px, pad_x, gap, inset) in [
            (12.0f32, 10, 6, 3),
            (18.0, 15, 9, 5),
            (24.0, 20, 12, 6),
            (30.0, 25, 15, 8),
        ] {
            let cue_pad = cue_pad_x(pad_x);
            let text_w = (cue_font_px(font_px) * (7.0 * 0.72)).ceil() as i32;
            for label_right in [20, 88, 300] {
                let g = cue_geometry(label_right, inset, gap, text_w, cue_pad);
                assert_eq!(g.label_w, label_right + inset);
                assert!(g.cue_x >= label_right + 2);
                assert!(g.cue_x >= g.label_w);
                assert!(g.cue_w > text_w);
                assert_eq!(g.body_w, g.cue_x + g.cue_w + inset);
                assert!(g.label_w - inset < g.cue_x);
            }
        }
        assert!(cue_font_px(1.0) >= 1.0);
        assert!(cue_pad_x(0) >= 2);
        assert!(cue_gap(1) >= 2);
        let negative = cue_geometry(-10, 3, 6, -5, 5);
        assert!(negative.body_w >= 0);
        assert_eq!(negative.cue_w, 10);
    }
}
