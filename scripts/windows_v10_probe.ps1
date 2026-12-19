param([string]$Bin='target\release\lng.exe',[int]$WaitMs=2500)
# Safe local WinForms probe for LNG v10 auto-edit. Drives ONLY its own
# disposable WinForms form; never targets terminals, shells, browsers, chats,
# or any pre-existing foreground window. No command is executed and no text
# is submitted anywhere. AutoCorrect must already be enabled (on = 1).
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LngV10Probe {
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w,out int pid);
 [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,uint m,IntPtr a,IntPtr b);
 [DllImport("user32.dll")] public static extern uint SendInput(uint n,Input[] v,int size);
 public static bool SetLayout(IntPtr w,long hkl){ return PostMessage(w,0x50,IntPtr.Zero,new IntPtr(hkl)); }
 [StructLayout(LayoutKind.Explicit,Size=40)] public struct Input {
  [FieldOffset(0)] public uint type;
  [FieldOffset(8)] public ushort vk;
  [FieldOffset(12)] public uint flags;
 }
 public static int Owner(IntPtr w){int p;GetWindowThreadProcessId(w,out p);return p;}
 public static long Layout(IntPtr w){int p;return GetKeyboardLayout(GetWindowThreadProcessId(w,out p)).ToInt64()&65535;}
 public static void Keys(params ushort[] vk){
  var v=new Input[vk.Length*2];int i=0;
  foreach(var k in vk){
   v[i++]=new Input{type=1,vk=k}; v[i++]=new Input{type=1,vk=k,flags=2};
  }
  if(SendInput((uint)v.Length,v,40)!=v.Length)throw new Exception("SendInput failed");
 }
 public static void Undo(){
  var v=new Input[]{
   new Input{type=1,vk=0x11}, new Input{type=1,vk=0x5A},
   new Input{type=1,vk=0x5A,flags=2}, new Input{type=1,vk=0x11,flags=2}
  };
  if(SendInput((uint)v.Length,v,40)!=v.Length)throw new Exception("Undo SendInput failed");
 }
}
'@
if($env:OS -ne 'Windows_NT'){throw 'Run this probe on an interactive Windows desktop.'}
$key='HKCU:\Software\LngPill'
$auto=0
try{$auto=[int](Get-ItemPropertyValue -LiteralPath $key -Name AutoCorrect -ErrorAction Stop)}catch{}
if($auto -ne 1){throw 'Enable AutoCorrect in the LNG tray menu before running this probe.'}
$oldApp=Get-Process lng -ErrorAction SilentlyContinue
if($oldApp){throw 'Close LNG before running this probe.'}
$bin=(Resolve-Path $Bin).Path
$failed=0; $passed=0
function Check([string]$name,[bool]$ok,[string]$detail=''){
 if($ok){$script:passed++; Write-Host "PASS $name"}
 else{$script:failed++; Write-Host "FAIL $name $detail"}
}
function Pump([int]$ms){
 $stop=[Diagnostics.Stopwatch]::StartNew()
 do{[Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 5}while($stop.ElapsedMilliseconds -lt $ms)
}
function Wait-Until([scriptblock]$cond,[int]$ms=$WaitMs){
 $stop=[Diagnostics.Stopwatch]::StartNew()
 do{
  [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10
  if(& $cond){return $true}
 }while($stop.ElapsedMilliseconds -lt $ms)
 return $false
}
$script:form=$null
function Require-FixtureForeground([IntPtr]$h){
 if([LngV10Probe]::GetForegroundWindow() -ne $h){throw 'Fixture lost foreground; aborting synthetic input.'}
}
function Send-FixtureText([IntPtr]$h,[string]$ascii){
 Require-FixtureForeground $h
 $keys=@()
 foreach($c in $ascii.ToUpperInvariant()){
  if($c -eq ' '){$keys+=[uint16]0x20}
  elseif($c -ge 'A' -and $c -le 'Z'){$keys+=[uint16][int][char]$c}
  else{throw "Unsupported fixture character: $c"}
 }
 [LngV10Probe]::Keys([uint16[]]$keys)
}
function Send-FixtureUndo([IntPtr]$h){
 Require-FixtureForeground $h
 [LngV10Probe]::Undo()
}
function Set-FixtureLayout([IntPtr]$h,[long]$hkl){
 # WM_INPUTLANGCHANGEREQUEST=0x50, full HKL e.g. 0x04090409 EN, 0x04190419 RU.
 if(-not [LngV10Probe]::SetLayout($h,$hkl)){throw 'PostMessage layout failed'}
 return Wait-Until { [LngV10Probe]::Layout($h) -eq ($hkl -band 0xFFFF) } 1500
}
function Close-FixtureApp($app){
 if($app -and -not $app.HasExited){
  $tray=[LngV10Probe]::FindWindow('LngTray',$null)
  if($tray -eq [IntPtr]::Zero -or [LngV10Probe]::Owner($tray) -ne $app.Id){return}
  [void][LngV10Probe]::PostMessage($tray,0x12,[IntPtr]::Zero,[IntPtr]::Zero)
  if(-not $app.WaitForExit(4000)){Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue}
 }
}
$clipSaved=$null; $clipTested=$false; $clipSentinel='lng-v10-probe-' + [Guid]::NewGuid().ToString('N')
try{
 try{
  $clipSaved=Get-Clipboard -Raw -ErrorAction Stop
  Set-Clipboard -Value $clipSentinel -ErrorAction Stop
  $clipTested=$true
 }catch{$clipSaved=$null; $clipTested=$false}
 $app=Start-Process $bin -WindowStyle Hidden -PassThru
 try{
  $ready=Wait-Until {
   $tray=[LngV10Probe]::FindWindow('LngTray',$null)
   $tray -ne [IntPtr]::Zero -and [LngV10Probe]::Owner($tray) -eq $app.Id
  } 3000
  Check 'lng starts and owns tray window' $ready
  if(-not $ready){throw 'LNG failed to start'}
  Pump 350

  $form=[Windows.Forms.Form]::new()
  $script:form=$form
  $form.Text='LNG v10 local safety probe'
  $form.Width=420; $form.Height=320
  $txt=[Windows.Forms.TextBox]::new(); $txt.Location=[Drawing.Point]::new(15,20); $txt.Width=360
  $rtb=[Windows.Forms.RichTextBox]::new(); $rtb.Location=[Drawing.Point]::new(15,60); $rtb.Width=360; $rtb.Height=70
  $pwd=[Windows.Forms.TextBox]::new(); $pwd.Location=[Drawing.Point]::new(15,145); $pwd.Width=360; $pwd.UseSystemPasswordChar=$true
  $ro=[Windows.Forms.TextBox]::new(); $ro.Location=[Drawing.Point]::new(15,185); $ro.Width=360; $ro.ReadOnly=$true
  $form.Controls.AddRange(@($txt,$rtb,$pwd,$ro))
  $form.Show()
  [void][LngV10Probe]::SetForegroundWindow($form.Handle)
  $fg=Wait-Until { [LngV10Probe]::GetForegroundWindow() -eq $form.Handle } 1500
  Check 'fixture form owns foreground' $fg
  if(-not $fg){throw 'Fixture could not become foreground; refusing to send input.'}

  # Enabled native TextBox: correction, layout confirmation, no focus steal,
  # clipboard preservation, single-step undo restored to typed word.
  $txt.Text=''
  $txt.Focus(); Pump 120
  Check 'TextBox starts in EN layout' (Set-FixtureLayout $form.Handle 0x04090409)
  Send-FixtureText $form.Handle 'ghbdtn '
  $corrected=Wait-Until { $txt.Text -eq "привет " -and [LngV10Probe]::Layout($form.Handle) -eq 0x0419 }
  Check 'TextBox corrected text and actual layout' $corrected ("text='" + $txt.Text + "' layout=0x" + ([LngV10Probe]::Layout($form.Handle)).ToString('X4'))
  Pump 120
  Check 'TextBox correction did not steal foreground' ([LngV10Probe]::GetForegroundWindow() -eq $form.Handle)
  Pump 1150
  Check 'foreground still fixture after cue TTL' ([LngV10Probe]::GetForegroundWindow() -eq $form.Handle)
  if($clipTested){
   $clipOk=((Get-Clipboard -Raw -ErrorAction SilentlyContinue) -eq $clipSentinel)
   Check 'clipboard sentinel unchanged' $clipOk
  } else {
   Write-Host 'SKIP clipboard sentinel (Get-Clipboard/Set-Clipboard unavailable in this host)'
  }
  if($corrected){
   Send-FixtureUndo $form.Handle
   $undoOk=Wait-Until { $txt.Text -eq 'ghbdtn ' } 1200
   Check 'TextBox undo restores typed word' $undoOk ("text='" + $txt.Text + "'")
  }

  # Enabled native RichTextBox: EM_STOPGROUPTYPING separates the Undo group.
  $rtb.Text=''
  $rtb.Focus(); Pump 120
  Check 'RichTextBox reset to EN layout' (Set-FixtureLayout $form.Handle 0x04090409)
  Send-FixtureText $form.Handle 'ghbdtn '
  $rtbOk=Wait-Until { $rtb.Text -eq "привет " -and [LngV10Probe]::Layout($form.Handle) -eq 0x0419 }
  Check 'RichTextBox corrected text and actual layout' $rtbOk ("text='" + $rtb.Text + "' layout=0x" + ([LngV10Probe]::Layout($form.Handle)).ToString('X4'))
  Pump 100
  Check 'RichTextBox correction did not steal foreground' ([LngV10Probe]::GetForegroundWindow() -eq $form.Handle)
  if($rtbOk){
   Send-FixtureUndo $form.Handle
   $rtbUndo=Wait-Until { $rtb.Text -eq 'ghbdtn ' } 1200
   Check 'RichTextBox single undo restores typed word' $rtbUndo ("text='" + $rtb.Text + "'")
  }

  # Password field: surface gate must abstain (no text rewrite, no layout switch).
  $pwd.Text=''
  $pwd.Focus(); Pump 120
  [void](Set-FixtureLayout $form.Handle 0x04090409)
  Send-FixtureText $form.Handle 'ghbdtn '
  Pump 500
  Check 'password field never rewritten' ($pwd.Text -eq 'ghbdtn ') ("text='" + $pwd.Text + "'")
  Check 'password field layout unchanged' ([LngV10Probe]::Layout($form.Handle) -eq 0x0409)

  # Read-only field: surface gate must abstain.
  $ro.Text=''
  $ro.Focus(); Pump 120
  [void](Set-FixtureLayout $form.Handle 0x04090409)
  Send-FixtureText $form.Handle 'ghbdtn '
  Pump 500
  Check 'read-only field never rewritten' ($ro.Text -notlike '*привет*') ("text='" + $ro.Text + "'")
  Check 'read-only field layout unchanged' ([LngV10Probe]::Layout($form.Handle) -eq 0x0409)
  Check 'fixture still owns foreground at end' ([LngV10Probe]::GetForegroundWindow() -eq $form.Handle)
 } finally {
  if($script:form){$script:form.Close(); $script:form.Dispose()}
  Close-FixtureApp $app
 }
} finally {
 if($clipSaved -ne $null){try{Set-Clipboard -Value $clipSaved -ErrorAction SilentlyContinue}catch{}}
}
Write-Host ("RESULT passed={0} failed={1}" -f $passed,$failed)
if($failed -gt 0){exit 1}else{exit 0}
