param([string]$Bin='lng-v8.1\lng.exe',[switch]$WithNpp)
$ErrorActionPreference='Stop'
if(Get-Process -Name lng -ErrorAction SilentlyContinue){throw 'Close only your own test instance before running this isolated test.'}
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Probe {
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w,out int pid);
 [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr w,IntPtr after,string cls,string title);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr w,uint m,IntPtr a,IntPtr b);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,uint m,IntPtr a,IntPtr b);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")] static extern IntPtr GetText(IntPtr w,uint msg,IntPtr a,StringBuilder b);
 delegate bool ChildProc(IntPtr h,IntPtr p);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h,ChildProc cb,IntPtr p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder b,int n);
 public static IntPtr Child(IntPtr h,string cls){
   var r=IntPtr.Zero;
   if(h!=IntPtr.Zero)EnumChildWindows(h,(c,p)=>{var b=new StringBuilder(80);GetClassName(c,b,80);if(IsWindowVisible(c)&&b.ToString()==cls){r=c;return false;}return true;},IntPtr.Zero);
   return r;
 }
 public static int Owner(IntPtr w){int p;GetWindowThreadProcessId(w,out p);return p;}
 public static long Layout(IntPtr w){int p;return GetKeyboardLayout(GetWindowThreadProcessId(w,out p)).ToInt64()&65535;}
 public static string Value(IntPtr w,bool npp){
    if(!npp){var b=new StringBuilder(50);GetText(w,13,(IntPtr)50,b);return b.ToString();}
    long n=SendMessage(w,2006,IntPtr.Zero,IntPtr.Zero).ToInt64();
    if(n<0||n>48)return "Unexpected test length";
    byte[] data=new byte[n];
    for(int i=0;i<n;i++)data[i]=(byte)SendMessage(w,2007,(IntPtr)i,IntPtr.Zero).ToInt64();
    return Encoding.UTF8.GetString(data);
 }
}
'@
$Bin=(Resolve-Path $Bin).Path
$key='HKCU:\Software\LngPill'
$exists=Test-Path -LiteralPath $key
$old=Get-ItemPropertyValue $key AutoCorrect -ErrorAction SilentlyContinue
function Confirm-TestWindow([IntPtr]$Handle,[int]$OwnerId){
 if($Handle -eq 0 -or [Probe]::Owner($Handle) -ne $OwnerId){throw 'Unexpected host'}
}
function Test-Editor([bool]$npp){
 $instance=$null
 try{
  if($npp) {
    $dir=(Resolve-Path 'target/npp-clean').Path
    $plugin=Join-Path $dir 'plugins\LNG'
    if(!(Test-Path $plugin)){New-Item -ItemType Directory $plugin | Out-Null}
    Copy-Item (Join-Path (Split-Path $Bin) "plugins\LNG\LNG.dll") "$plugin/LNG.dll" -Force
    $instance=Start-Process -FilePath "$dir/notepad++.exe" -ArgumentList '-multiInst','-nosession' -WorkingDirectory $dir -PassThru
    $cls='Scintilla'
  }else{
    $instance=Start-Process -FilePath $Bin -ArgumentList '--practice' -PassThru
    $cls='RICHEDIT50W'
  }
  $child=[IntPtr]::Zero
  foreach($i in 1..60){
    Start-Sleep -Milliseconds 100
    $instance.Refresh()
    $root=$instance.MainWindowHandle
    if($root -ne 0){
      $child=[Probe]::Child($root,$cls)
      if($child -ne 0 -and [Probe]::IsWindowVisible($child)){break}
    }
  }
  if($instance.HasExited){throw "Host exited $($instance.ExitCode)"}
  Confirm-TestWindow $root $instance.Id
  Write-Output "child=$child root=$root owner=$($instance.Id)"
  Confirm-TestWindow $child $instance.Id
  Start-Sleep -Milliseconds 650
  if($npp) {Write-Output "Loaded adapter: $($instance.Modules.ModuleName -contains 'LNG.dll')"}
  Write-Output "Host $cls foreground=$([Probe]::GetForegroundWindow() -eq $root) visiblePill=$([Probe]::IsWindowVisible([Probe]::FindWindow('LngPill',$null)))"
  if(![Probe]::IsWindowVisible([Probe]::FindWindow('LngPill',$null))){throw 'Pill missing'}
  if([Probe]::Value($child,$npp).Length -ne 0){throw 'Expected fresh empty test document.'}
  foreach($case in @(@(0x04090409,'ghbdtn ','привет ',1049),@(0x04190419,'руддщ ','hello ',1033))){
    [void][Probe]::SendMessage($root,0x0050,0,$case[0])
    Start-Sleep -Milliseconds 130
    foreach($letter in $case[1].ToCharArray()){
      Confirm-TestWindow $child $instance.Id
      [void][Probe]::PostMessage($child,0x0102,[int]$letter,1)
      Start-Sleep -Milliseconds 40
    }
    Start-Sleep -Milliseconds 320
    $actual=[Probe]::Value($child,$npp)
    Write-Output "Input=$($case[1]) match=$($actual -ceq $case[2]) layout=$([Probe]::Layout($child)) expected=$($case[3])"
    if([Probe]::Layout($child) -ne $case[3]){throw 'Unexpected target layout'}
    if($actual -cne $case[2]){throw 'Incorrect edit'}
    [void][Probe]::SendMessage($child,$(if($npp){2176}else{0x0304}),0,0)
    Start-Sleep -Milliseconds 120
    if([Probe]::Value($child,$npp) -cne $case[1]){throw 'Undo failed'}
    Write-Output 'Undo restored input'
    if($npp){[void][Probe]::SendMessage($child,2004,0,0)}
    else{[void][Probe]::SendMessage($child,0xb1,0,-1);[void][Probe]::SendMessage($child,0x303,0,0)}
  }
  foreach($guard in @(@(0x04090409,'https '),@(0x043f043f,'руддщ '),@(0x04090409,'GhBdTn '),@(0x04090409,'ghbdtn '))) {
    if($guard[1] -ceq 'ghbdtn '){Set-ItemProperty -LiteralPath $key -Name AutoCorrect -Value 0}
    [void][Probe]::SendMessage($root,0x0050,0,$guard[0])
    Start-Sleep -Milliseconds 120
    if([Probe]::Layout($child) -ne ($guard[0] -band 65535)){throw 'Unexpected test layout'}
    foreach($letter in $guard[1].ToCharArray()){
       Confirm-TestWindow $child $instance.Id
       [void][Probe]::PostMessage($child,0x0102,[int]$letter,1)
       Start-Sleep -Milliseconds 20
    }
    Start-Sleep -Milliseconds 90
    if([Probe]::Value($child,$npp) -cne $guard[1] -or [Probe]::Layout($child) -ne ($guard[0] -band 65535)){throw "Unexpected mutation in $cls"}
    if($npp){[void][Probe]::SendMessage($child,2004,0,0)}
    else{[void][Probe]::SendMessage($child,0xb1,0,-1);[void][Probe]::SendMessage($child,0x303,0,0)}
  }
  Write-Output 'Protected token, KZ, mixed case and disabled correction checks passed'
  Set-ItemProperty -LiteralPath $key -Name AutoCorrect -Value 1
 }finally{
  if($instance -and !$instance.HasExited){
    if($npp -and $child -ne 0 -and [Probe]::Owner($child) -eq $instance.Id -and [Probe]::Value($child,$npp).Length -eq 0){[void][Probe]::SendMessage($child,2014,0,0)}
    [void]$instance.CloseMainWindow()
    if(!$instance.WaitForExit(2500)){Write-Output 'Test host waiting for close'}
  }
 }
}
try{
 if(!$exists){New-Item -Path $key | Out-Null}
 New-ItemProperty -Path $key -Name AutoCorrect -Value 1 -PropertyType DWord -Force | Out-Null
 $app=Start-Process -FilePath $Bin -PassThru -WindowStyle Hidden
 Start-Sleep -Milliseconds 800
 Test-Editor $false
 if($WithNpp){Test-Editor $true}
}finally{
 if($null -eq $old){Remove-ItemProperty -LiteralPath $key -Name AutoCorrect -ErrorAction SilentlyContinue}
 else{Set-ItemProperty $key -Name AutoCorrect -Value $old}
 if(!$exists -and (Get-Item $key).ValueCount -eq 0 -and (Get-Item $key).SubKeyCount -eq 0){Remove-Item -LiteralPath $key}
 if($app -and !$app.HasExited){
    $tray=[Probe]::FindWindow('LngTray',$null)
    if([Probe]::Owner($tray) -eq $app.Id){[void][Probe]::PostMessage($tray,0x12,0,0)}
    [void]$app.WaitForExit(2500)
 }
}
