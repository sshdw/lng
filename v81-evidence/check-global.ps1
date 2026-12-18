param([string]$Bin='target\release\lng.exe',[switch]$Edge,[switch]$WebOnly,[switch]$QtOnly)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Fixture {
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w,out int pid);
 [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,uint m,IntPtr a,IntPtr b);
 [DllImport("user32.dll")] public static extern uint SendInput(uint n,Input[] v,int size);
 [StructLayout(LayoutKind.Explicit,Size=40)] public struct Input {
  [FieldOffset(0)] public uint type;
  [FieldOffset(8)] public ushort vk;
  [FieldOffset(12)] public uint flags;
 }
 public static int Owner(IntPtr w){int p;GetWindowThreadProcessId(w,out p);return p;}
 public static long Layout(IntPtr w){int p;return GetKeyboardLayout(GetWindowThreadProcessId(w,out p)).ToInt64()&65535;}
 public static void Type(IntPtr h,string ascii){
  if(h==IntPtr.Zero || h!=GetForegroundWindow())throw new Exception("Test host lost focus");
  var v=new Input[2*ascii.Length];int i=0;
  foreach(var c in ascii.ToUpperInvariant()){
   if(c!=' ' && (c<'A'||c>'Z'))throw new Exception("Unsupported fixture");
   v[i++]=new Input{type=1,vk=c}; v[i++]=new Input{type=1,vk=c,flags=2};
  }
  if(SendInput((uint)v.Length,v,40)!=v.Length)throw new Exception("Failed synthetic input");
 }
}
'@
function Wait-Fixture([int]$ms) {
 $stop=[Diagnostics.Stopwatch]::StartNew()
 do{[Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 3}while($stop.ElapsedMilliseconds -lt $ms)
}
function Close-Pill($app) {
 if($app -and !$app.HasExited){
   $tray=[Fixture]::FindWindow('LngTray',$null)
   if([Fixture]::Owner($tray) -ne $app.Id){throw 'Not the expected LNG instance'}
   [void][Fixture]::PostMessage($tray,0x12,0,0)
   if(!$app.WaitForExit(4000)){throw 'LNG exit timeout'}
 }
}
$oldApp=Get-Process lng -ErrorAction SilentlyContinue
if($oldApp){throw 'Close LNG before testing'}
$key='HKCU:\Software\LngPill'
if((Get-ItemPropertyValue -LiteralPath $key AutoCorrect) -ne 1){throw 'Turn on AutoCorrect before testing.'}
$bin=(Resolve-Path $Bin).Path
$app=Start-Process $bin -WindowStyle Hidden -PassThru
$failed=0
try{
 Wait-Fixture 600
 if($app.HasExited){throw 'Failed to start'}
 if(!$WebOnly -and !$QtOnly){ foreach($kind in 'TextBox','RichTextBox','Password','ReadOnly','Correct','KZ','Russian','Midword','Fast'){
   $form=[Windows.Forms.Form]::new()
   $form.Text="LNG local test $kind"
   $edit=if($kind -eq 'RichTextBox'){[Windows.Forms.RichTextBox]::new()}else{[Windows.Forms.TextBox]::new()}
   try{
    $edit.Width=240
    $edit.Location=[Drawing.Point]::new(15,50)
    if($kind -eq 'Password'){$edit.UseSystemPasswordChar=$true}
    if($kind -eq 'ReadOnly'){$edit.ReadOnly=$true}
    if($kind -eq 'Midword'){$edit.Text='suffix';$edit.Select(0,0)}
    $form.Controls.Add($edit)
    $form.Show()
    [void][Fixture]::SetForegroundWindow($form.Handle)
    if([Fixture]::GetForegroundWindow() -ne $form.Handle){
      [Windows.Automation.AutomationElement]::FromHandle($edit.Handle).SetFocus()
    }
    [void]$edit.Focus()
    Wait-Fixture 160
    $layout=switch($kind){'KZ'{0x043f043f} 'Russian'{0x04190419} default{0x04090409}}
    [void][Fixture]::PostMessage($form.Handle,0x50,0,$layout)
    Wait-Fixture 260
    if(!$edit.Focused -or [Fixture]::Layout($form.Handle) -ne ($layout -band 65535)){throw "Invalid test focus or layout $kind"}
    if($kind -eq 'Midword'){$edit.Select(0,0)}
    $send=switch($kind){'Correct'{'hello '} 'Russian'{'hello '} 'Fast'{'ghbdtn x'} default{'ghbdtn '}}
    $expected=switch($kind){'ReadOnly'{''} 'Correct'{'hello '} 'Password'{'ghbdtn '} 'KZ'{'привет '} 'Russian'{'hello '} 'Midword'{'ghbdtn suffix'} 'Fast'{'ghbdtn x'} default{'привет '}}
    $end=switch($kind){'TextBox'{1049} 'RichTextBox'{1049} 'KZ'{1087} default{1033}}
    [Fixture]::Type($form.Handle,$send)
    Wait-Fixture 430
    $pass=$edit.Text -ceq $expected -and [Fixture]::Layout($form.Handle) -eq $end
    "$kind text=$($edit.Text -ceq $expected) layout=$([Fixture]::Layout($form.Handle)) pass=$pass"
    if(!$pass){$failed++}
    if($pass -and $kind -in 'TextBox','RichTextBox','Russian'){
      $edit.Undo()
      $original=if($kind -eq 'Russian'){'руддщ '}else{'ghbdtn '}
      $undo=$edit.Text -ceq $original
      "Undo=$undo"
      if(!$undo){$failed++}
    }
   }finally{$form.Dispose()}
 }
 } if($Edge -or $WebOnly){& "$PSScriptRoot\check-web.ps1"}
if($QtOnly){
$q=uv python find 3.12
& $q v81-evidence/check-qt.py | Tee-Object v81-evidence/qt.txt
if($LASTEXITCODE){throw 'Qt fixture failed'}
}
}finally{Close-Pill $app}
if($failed){throw "$failed test failure(s)"}
