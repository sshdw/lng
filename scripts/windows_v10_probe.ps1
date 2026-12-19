param([string]$Bin='target\release\lng.exe')
# Safe local fixture probe for LNG v10 auto-edit.
#
# Compiles a tiny disposable WinForms fixture EXE in a temp folder so the
# fixture host process is a benign standalone image (not pwsh.exe, which the
# fail-closed process policy correctly treats as a terminal). The fixture
# drives ONLY its own form/controls and never targets terminals, shells,
# browsers, chats, or any pre-existing foreground window. No command is
# executed or submitted. AutoCorrect must already be enabled (on = 1).
#
# It exercises:
#  - WinForms TextBox/RichTextBox: underlying WinForms classes take the
#    UIA/SendInput path.
#  - Raw Win32 EDIT / RichEdit50W child windows: native EM_REPLACESEL path
#    (EM_STOPGROUPTYPING, bounded WM_GETTEXT readback, caret check).
#  - Password/read-only abstention, foreground/no-focus-steal, undo.
# Visual cue appearance is NOT inspected here; see docs/testing/WINDOWS-V10-MANUAL.md.
$ErrorActionPreference='Stop'
if($env:OS -ne 'Windows_NT'){throw 'Run this probe on an interactive Windows desktop.'}
$key='HKCU:\Software\LngPill'
$auto=0
try{$auto=[int](Get-ItemPropertyValue -LiteralPath $key -Name AutoCorrect -ErrorAction Stop)}catch{}
if($auto -ne 1){throw 'Enable AutoCorrect in the LNG tray menu before running this probe.'}
$oldApp=Get-Process lng -ErrorAction SilentlyContinue
if($oldApp){throw 'Close LNG before running this probe.'}
$bin=(Resolve-Path $Bin).Path
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LngV10ProbeWin {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c,string t);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w,out int p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,uint m,IntPtr a,IntPtr b);
 public static int Owner(IntPtr w){int p;GetWindowThreadProcessId(w,out p);return p;}
}
'@
$fixtureSource=@'
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

static class LngV10FixtureMain
{
    [StructLayout(LayoutKind.Explicit, Size = 40)]
    struct INPUT
    {
        [FieldOffset(0)] public uint type;
        [FieldOffset(8)] public ushort vk;
        [FieldOffset(12)] public uint flags;
    }

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint tid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] v, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateWindowExW(uint ex, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr param);
    [DllImport("user32.dll")] static extern IntPtr SetFocus(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")] static extern IntPtr SendMessageStr(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")] static extern IntPtr SendMessageBuf(IntPtr h, uint m, IntPtr w, StringBuilder l);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr LoadLibrary(string name);

    const uint WM_SETTEXT = 0x000C;
    const uint WM_GETTEXT = 0x000D;
    const uint WM_GETTEXTLENGTH = 0x000E;
    const uint WM_INPUTLANGCHANGEREQUEST = 0x0050;

    static int passed = 0;
    static int failed = 0;
    static StringBuilder log = new StringBuilder();
    static Form form;
    static IntPtr formHandle;

    static void Check(string name, bool ok, string detail)
    {
        if (ok) { passed++; log.AppendLine("PASS " + name); }
        else { failed++; log.AppendLine("FAIL " + name + (detail == null ? "" : " " + detail)); }
    }

    static void Pump(int ms)
    {
        Stopwatch sw = Stopwatch.StartNew();
        do { Application.DoEvents(); Thread.Sleep(5); } while (sw.ElapsedMilliseconds < ms);
    }

    static bool WaitUntil(Func<bool> cond, int ms)
    {
        Stopwatch sw = Stopwatch.StartNew();
        do
        {
            Application.DoEvents();
            Thread.Sleep(10);
            if (cond()) return true;
        } while (sw.ElapsedMilliseconds < ms);
        return false;
    }

    static void RequireForeground()
    {
        if (GetForegroundWindow() != formHandle) throw new Exception("fixture lost foreground; refusing to send input");
    }

    static void SendKeys(ushort[] keys)
    {
        RequireForeground();
        INPUT[] v = new INPUT[keys.Length * 2];
        for (int i = 0; i < keys.Length; i++)
        {
            v[i * 2] = new INPUT(); v[i * 2].type = 1; v[i * 2].vk = keys[i];
            v[i * 2 + 1] = new INPUT(); v[i * 2 + 1].type = 1; v[i * 2 + 1].vk = keys[i]; v[i * 2 + 1].flags = 2;
        }
        if (SendInput((uint)v.Length, v, 40) != (uint)v.Length) throw new Exception("SendInput failed");
    }

    static void TypeAscii(string s)
    {
        ushort[] keys = new ushort[s.Length];
        for (int i = 0; i < s.Length; i++)
        {
            char c = s[i];
            if (c == ' ') keys[i] = 0x20;
            else if (c >= 'a' && c <= 'z') keys[i] = (ushort)(c - 'a' + 'A');
            else if (c >= 'A' && c <= 'Z') keys[i] = (ushort)c;
            else throw new Exception("unsupported fixture character");
        }
        SendKeys(keys);
    }

    static void SendUndo()
    {
        RequireForeground();
        INPUT[] v = new INPUT[4];
        v[0].type = 1; v[0].vk = 0x11;                 // Ctrl down
        v[1].type = 1; v[1].vk = 0x5A;                 // Z down
        v[2].type = 1; v[2].vk = 0x5A; v[2].flags = 2; // Z up
        v[3].type = 1; v[3].vk = 0x11; v[3].flags = 2; // Ctrl up
        if (SendInput(4, v, 40) != 4) throw new Exception("Undo SendInput failed");
    }

    static long Layout()
    {
        uint pid;
        GetWindowThreadProcessId(formHandle, out pid);
        return GetKeyboardLayout(pid).ToInt64() & 0xFFFF;
    }

    static bool SetLayout(long hkl)
    {
        if (!PostMessage(formHandle, WM_INPUTLANGCHANGEREQUEST, IntPtr.Zero, new IntPtr(hkl))) return false;
        return WaitUntil(delegate { return Layout() == (hkl & 0xFFFF); }, 1500);
    }

    static string GetText(IntPtr h)
    {
        int n = (int)SendMessage(h, WM_GETTEXTLENGTH, IntPtr.Zero, IntPtr.Zero);
        if (n <= 0) return "";
        StringBuilder sb = new StringBuilder(n + 2);
        SendMessageBuf(h, WM_GETTEXT, (IntPtr)(n + 1), sb);
        return sb.ToString();
    }

    static void SetText(IntPtr h, string s)
    {
        SendMessageStr(h, WM_SETTEXT, IntPtr.Zero, s);
    }

    [STAThread]
    static int Main(string[] args)
    {
        string outPath = args.Length > 0 ? args[0] : "lng_v10_probe_result.txt";
        try
        {
            Application.EnableVisualStyles();
            form = new Form();
            form.Text = "LNG v10 local safety fixture";
            form.Width = 430;
            form.Height = 400;
            form.StartPosition = FormStartPosition.Manual;
            form.Location = new Point(40, 40);
            TextBox txt = new TextBox();
            txt.Location = new Point(15, 20); txt.Width = 370;
            RichTextBox rtb = new RichTextBox();
            rtb.Location = new Point(15, 60); rtb.Width = 370; rtb.Height = 70;
            TextBox pwd = new TextBox();
            pwd.Location = new Point(15, 145); pwd.Width = 370; pwd.UseSystemPasswordChar = true;
            TextBox ro = new TextBox();
            ro.Location = new Point(15, 185); ro.Width = 370; ro.ReadOnly = true;
            form.Controls.Add(txt);
            form.Controls.Add(rtb);
            form.Controls.Add(pwd);
            form.Controls.Add(ro);
            form.Show();
            formHandle = form.Handle;
            SetForegroundWindow(formHandle);
            bool fg = WaitUntil(delegate { SetForegroundWindow(formHandle); return GetForegroundWindow() == formHandle; }, 1500);
            Check("fixture form owns foreground", fg, "");
            if (!fg) throw new Exception("fixture could not become foreground");
            Pump(300);

            // Raw Win32 native controls (exact EDIT / RichEdit50W classes, not
            // WinForms wrapper classes) exercise the native EM_REPLACESEL path.
            IntPtr rawEdit = CreateWindowExW(0, "EDIT", "", 0x50810080u, 15, 225, 370, 24, formHandle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            LoadLibrary("Msftedit.dll");
            IntPtr rawRich = CreateWindowExW(0, "RichEdit50W", "", 0x50A10084u, 15, 255, 370, 60, formHandle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            if (rawRich == IntPtr.Zero)
            {
                LoadLibrary("Riched20.dll");
                rawRich = CreateWindowExW(0, "RichEdit20W", "", 0x50A10084u, 15, 255, 370, 60, formHandle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            }
            Check("raw native Edit control created", rawEdit != IntPtr.Zero, "");
            Check("raw native RichEdit control created", rawRich != IntPtr.Zero, "");

            // 1) WinForms TextBox -> UIA/SendInput path.
            txt.Text = "";
            txt.Focus(); Pump(120);
            Check("WinForms TextBox EN layout", SetLayout(0x04090409), "layout=0x" + Layout().ToString("X4"));
            TypeAscii("ghbdtn ");
            bool ok = WaitUntil(delegate { return txt.Text == "привет " && Layout() == 0x0419; }, 2500);
            Check("WinForms TextBox (UIA/SendInput) corrected text+layout", ok, "text='" + txt.Text + "' layout=0x" + Layout().ToString("X4"));
            Pump(120);
            Check("WinForms TextBox correction kept foreground", GetForegroundWindow() == formHandle, "");
            Pump(1150);
            Check("WinForms TextBox cue TTL kept foreground", GetForegroundWindow() == formHandle, "");
            if (ok)
            {
                txt.Focus(); Pump(60);
                SendUndo();
                bool undo = WaitUntil(delegate { return txt.Text == "ghbdtn "; }, 1500);
                Check("WinForms TextBox undo restores typed word", undo, "text='" + txt.Text + "'");
            }

            // 2) WinForms RichTextBox -> UIA/SendInput path.
            rtb.Text = "";
            rtb.Focus(); Pump(120);
            Check("WinForms RichTextBox EN layout", SetLayout(0x04090409), "layout=0x" + Layout().ToString("X4"));
            TypeAscii("ghbdtn ");
            ok = WaitUntil(delegate { return rtb.Text == "привет " && Layout() == 0x0419; }, 2500);
            Check("WinForms RichTextBox (UIA/SendInput) corrected text+layout", ok, "text='" + rtb.Text + "' layout=0x" + Layout().ToString("X4"));
            Pump(100);
            Check("WinForms RichTextBox correction kept foreground", GetForegroundWindow() == formHandle, "");
            if (ok)
            {
                rtb.Focus(); Pump(60);
                SendUndo();
                bool undo = WaitUntil(delegate { return rtb.Text == "ghbdtn "; }, 1500);
                Check("WinForms RichTextBox undo restores typed word", undo, "text='" + rtb.Text + "'");
            }

            // 3) Raw Win32 Edit -> native EM_REPLACESEL + WM_GETTEXT readback.
            if (rawEdit != IntPtr.Zero)
            {
                SetText(rawEdit, "");
                SetFocus(rawEdit); Pump(120);
                Check("raw Edit EN layout", SetLayout(0x04090409), "layout=0x" + Layout().ToString("X4"));
                TypeAscii("ghbdtn ");
                ok = WaitUntil(delegate { return GetText(rawEdit) == "привет " && Layout() == 0x0419; }, 2500);
                Check("raw Edit (native) corrected text+layout", ok, "text='" + GetText(rawEdit) + "' layout=0x" + Layout().ToString("X4"));
                Pump(100);
                Check("raw Edit correction kept foreground", GetForegroundWindow() == formHandle, "");
                if (ok)
                {
                    SetFocus(rawEdit); Pump(60);
                    SendUndo();
                    bool undo = WaitUntil(delegate { return GetText(rawEdit) == "ghbdtn "; }, 1500);
                    Check("raw Edit undo restores typed word", undo, "text='" + GetText(rawEdit) + "'");
                }
            }

            // 4) Raw Win32 RichEdit -> native EM_STOPGROUPTYPING + EM_REPLACESEL.
            if (rawRich != IntPtr.Zero)
            {
                SetText(rawRich, "");
                SetFocus(rawRich); Pump(120);
                Check("raw RichEdit EN layout", SetLayout(0x04090409), "layout=0x" + Layout().ToString("X4"));
                TypeAscii("ghbdtn ");
                ok = WaitUntil(delegate { return GetText(rawRich) == "привет " && Layout() == 0x0419; }, 2500);
                Check("raw RichEdit (native) corrected text+layout", ok, "text='" + GetText(rawRich) + "' layout=0x" + Layout().ToString("X4"));
                Pump(100);
                Check("raw RichEdit correction kept foreground", GetForegroundWindow() == formHandle, "");
                if (ok)
                {
                    SetFocus(rawRich); Pump(60);
                    SendUndo();
                    bool undo = WaitUntil(delegate { return GetText(rawRich) == "ghbdtn "; }, 1500);
                    Check("raw RichEdit single undo restores typed word", undo, "text='" + GetText(rawRich) + "'");
                }
            }

            // 5) Password field must abstain (no rewrite, layout unchanged).
            pwd.Text = "";
            pwd.Focus(); Pump(120);
            SetLayout(0x04090409);
            TypeAscii("ghbdtn ");
            Pump(500);
            Check("password field never rewritten", pwd.Text == "ghbdtn ", "text='" + pwd.Text + "'");
            Check("password field layout unchanged", Layout() == 0x0409, "layout=0x" + Layout().ToString("X4"));

            // 6) Read-only field must abstain.
            ro.Text = "";
            ro.Focus(); Pump(120);
            SetLayout(0x04090409);
            TypeAscii("ghbdtn ");
            Pump(500);
            Check("read-only field never rewritten", !ro.Text.Contains("привет"), "text='" + ro.Text + "'");
            Check("read-only field layout unchanged", Layout() == 0x0409, "layout=0x" + Layout().ToString("X4"));
            Check("fixture still owns foreground at end", GetForegroundWindow() == formHandle, "");
        }
        catch (Exception ex)
        {
            failed++;
            log.AppendLine("FAIL exception: " + ex.Message);
        }
        finally
        {
            try { if (form != null) form.Close(); } catch { }
        }
        log.AppendLine("RESULT passed=" + passed + " failed=" + failed);
        try { File.WriteAllText(outPath, log.ToString()); } catch { }
        return failed == 0 ? 0 : 1;
    }
}
'@
$tmp=Join-Path ([IO.Path]::GetTempPath()) ('lng-v10-probe-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
$src=Join-Path $tmp 'fixture.cs'
$exe=Join-Path $tmp 'lng_v10_fixture.exe'
$result=Join-Path $tmp 'result.txt'
$csc=Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if(-not (Test-Path -LiteralPath $csc)){$csc=Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319\csc.exe'}
if(-not (Test-Path -LiteralPath $csc)){throw 'csc.exe (.NET Framework 4.x) not found'}
$clipSaved=$null; $clipTested=$false; $clipOk=$true
$clipSentinel='lng-v10-probe-' + [Guid]::NewGuid().ToString('N')
$app=$null
$failedExtra=0
try{
 try{
  $clipSaved=Get-Clipboard -Raw -ErrorAction Stop
  Set-Clipboard -Value $clipSentinel -ErrorAction Stop
  $clipTested=$true
 }catch{$clipSaved=$null; $clipTested=$false}
 Set-Content -LiteralPath $src -Value $fixtureSource -Encoding UTF8
 & $csc /nologo /target:winexe /out:$exe /r:System.dll /r:System.Core.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll $src | Out-Null
 if($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exe)){throw 'fixture compile failed'}
 $app=Start-Process -FilePath $bin -WindowStyle Hidden -PassThru
 $readyStop=[Diagnostics.Stopwatch]::StartNew()
 $ready=$false
 do{
  Start-Sleep -Milliseconds 50
  $tray=[LngV10ProbeWin]::FindWindow('LngTray',$null)
  if($tray -ne [IntPtr]::Zero -and [LngV10ProbeWin]::Owner($tray) -eq $app.Id){$ready=$true;break}
 }while($readyStop.ElapsedMilliseconds -lt 3000)
 if(-not $ready){throw 'LNG tray window was not ready'}
 Start-Sleep -Milliseconds 400
 $fixture=Start-Process -FilePath $exe -ArgumentList ('"' + $result + '"') -PassThru
 if(-not $fixture.WaitForExit(30000)){Stop-Process -Id $fixture.Id -Force -ErrorAction SilentlyContinue; throw 'fixture timed out'}
 if(Test-Path -LiteralPath $result){Get-Content -LiteralPath $result | ForEach-Object {Write-Host $_}}else{Write-Host 'FAIL fixture produced no result file'; $failedExtra++}
 if($fixture.ExitCode -ne 0){$failedExtra++}
 if($clipTested){
  $clipOk=((Get-Clipboard -Raw -ErrorAction SilentlyContinue) -eq $clipSentinel)
  if($clipOk){Write-Host 'PASS clipboard sentinel unchanged'}else{Write-Host 'FAIL clipboard sentinel changed'; $failedExtra++}
 }else{Write-Host 'SKIP clipboard sentinel (Get-Clipboard/Set-Clipboard unavailable)'}
} finally {
 if($app -and -not $app.HasExited){
  $tray=[LngV10ProbeWin]::FindWindow('LngTray',$null)
  if($tray -ne [IntPtr]::Zero -and [LngV10ProbeWin]::Owner($tray) -eq $app.Id){
   [void][LngV10ProbeWin]::PostMessage($tray,0x12,[IntPtr]::Zero,[IntPtr]::Zero)
   if(-not $app.WaitForExit(4000)){Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue}
  }
 }
 if($clipSaved -ne $null){try{Set-Clipboard -Value $clipSaved -ErrorAction SilentlyContinue}catch{}}
 Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
if($failedExtra -gt 0){exit 1}else{exit 0}
