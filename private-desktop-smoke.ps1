param([string]$Exe = (Join-Path $PSScriptRoot 'target\release\lng.exe'))
$ErrorActionPreference='Stop'
$cs=@'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class LngPrivateDesktop
{
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct STARTUPINFO {
    public uint cb; public string lpReserved, lpDesktop, lpTitle;
    public uint dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
    public ushort wShowWindow, cbReserved2;
    public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PROCESS_INFORMATION {
    public IntPtr hProcess, hThread;
    public uint dwProcessId, dwThreadId;
  }
  private delegate bool EnumCallback(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  private static extern IntPtr CreateDesktop(string name, IntPtr dev, IntPtr mode, uint flags, uint access, IntPtr security);
  [DllImport("user32.dll", SetLastError=true)]
  private static extern bool CloseDesktop(IntPtr desktop);
  [DllImport("user32.dll", SetLastError=true)]
  private static extern bool EnumDesktopWindows(IntPtr desktop, EnumCallback cb, IntPtr lParam);
  [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder name, int max);
  [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")] private static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
  [DllImport("user32.dll", SetLastError=true)] private static extern bool PostThreadMessage(uint id, uint msg, UIntPtr w, IntPtr l);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  private static extern bool CreateProcess(string exe, IntPtr cmd, IntPtr pSec, IntPtr tSec, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO start, out PROCESS_INFORMATION info);
  [DllImport("kernel32.dll")] private static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll")] private static extern bool GetExitCodeProcess(IntPtr h, out uint code);
  [DllImport("kernel32.dll")] private static extern bool TerminateProcess(IntPtr h, uint code);
  [DllImport("kernel32.dll")] private static extern bool CloseHandle(IntPtr h);


  [StructLayout(LayoutKind.Sequential)]
  private struct MemoryEx2 {
    public uint cb,PageFaultCount;
    public UIntPtr PeakWorkingSet,WorkingSet,QuotaPeakPaged,QuotaPaged,QuotaPeakNonPaged,QuotaNonPaged,Pagefile,PeakPagefile,PrivateUsage,PrivateWorkingSet;
    public ulong SharedCommitUsage;
  }
  [DllImport("kernel32.dll",EntryPoint="K32GetProcessMemoryInfo",SetLastError=true)]
  private static extern bool ProcessMemoryInfo(IntPtr h, ref MemoryEx2 memory, uint bytes);
  private static string PrivateWorkingSet(IntPtr process) {
    MemoryEx2 m=new MemoryEx2(); m.cb=(uint)Marshal.SizeOf<MemoryEx2>();
    return ProcessMemoryInfo(process,ref m,m.cb)? m.PrivateWorkingSet.ToUInt64().ToString()+" commit="+m.PrivateUsage.ToUInt64():"unavailable";
  }
  private static PROCESS_INFORMATION Start(string exe, string desk) {
    var si = new STARTUPINFO(); si.cb = (uint) Marshal.SizeOf<STARTUPINFO>(); si.lpDesktop = desk;
    PROCESS_INFORMATION p;
    if (!CreateProcess(exe, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, System.IO.Path.GetDirectoryName(exe), ref si, out p))
      throw new Win32Exception(Marshal.GetLastWin32Error(), "CreateProcess on isolated desktop");
    return p;
  }
  private static void Reap(PROCESS_INFORMATION p) {
    if (p.hProcess == IntPtr.Zero) return;
    if (WaitForSingleObject(p.hProcess,0) != 0) {
      PostThreadMessage(p.dwThreadId, 0x0012, UIntPtr.Zero, IntPtr.Zero);
      if (WaitForSingleObject(p.hProcess,2000) != 0) {
        TerminateProcess(p.hProcess, 98);
        WaitForSingleObject(p.hProcess,1000);
      }
    }
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
  }
  private static int Count(IntPtr d, uint pid, ref IntPtr pill, ref IntPtr tray) {
    var hp=IntPtr.Zero; var ht=IntPtr.Zero; int n=0;
    EnumCallback cb=(hwnd,l)=>{
      uint windowPid; GetWindowThreadProcessId(hwnd,out windowPid);
      if(windowPid!=pid) return true;
      var cls=new StringBuilder(128); GetClassName(hwnd,cls,128);
      if(cls.ToString()=="LngPill"){hp=hwnd;n++;}
      if(cls.ToString()=="LngTray"){ht=hwnd;n++;}
      return true;
    };
    EnumDesktopWindows(d,cb,IntPtr.Zero);
    pill=hp; tray=ht; return n;
  }

  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  private struct TestClass {
    public uint style; public TestWndProc proc; public int clsExtra,wndExtra;
    public IntPtr instance,icon,cursor,background; public string menu,name;
  }
  [StructLayout(LayoutKind.Sequential)]
  private struct TestMessage {
    public IntPtr hwnd; public uint message; public UIntPtr wParam; public IntPtr lParam; public uint time;
    public int x,y; public uint reserved;
  }
  [StructLayout(LayoutKind.Sequential)]
  private struct TestRect { public int left,top,right,bottom; }
  private delegate IntPtr TestWndProc(IntPtr hwnd, uint msg, UIntPtr w, IntPtr l);
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode)] private static extern IntPtr GetModuleHandle(string name);
  [DllImport("user32.dll",SetLastError=true)] private static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] private static extern ushort RegisterClass(ref TestClass cls);
  [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
  private static extern IntPtr CreateWindowEx(uint ex,string cls,string title,uint style,int x,int y,int w,int h,IntPtr parent,IntPtr menu,IntPtr i,IntPtr data);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern IntPtr DefWindowProc(IntPtr hwnd,uint msg,UIntPtr w,IntPtr l);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern int GetMessage(out TestMessage msg,IntPtr hwnd,uint first,uint last);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern IntPtr DispatchMessage(ref TestMessage msg);
  [DllImport("user32.dll")] private static extern IntPtr SetFocus(IntPtr hwnd);
  [DllImport("user32.dll")] private static extern IntPtr GetFocus();
  [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr hwnd,int command);
  [DllImport("user32.dll")] private static extern bool DestroyWindow(IntPtr hwnd);
  [DllImport("user32.dll")] private static extern void PostQuitMessage(int exit);
  [DllImport("user32.dll")] private static extern void NotifyWinEvent(uint ev,IntPtr hwnd,int obj,int child);
  [DllImport("user32.dll",SetLastError=true)] private static extern bool PostMessage(IntPtr hwnd,uint msg,UIntPtr w,IntPtr l);
  [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr hwnd,out TestRect rect);


  [DllImport("user32.dll")] private static extern int GetKeyboardLayoutList(int max,[Out] IntPtr[] list);
  [DllImport("user32.dll")] private static extern IntPtr GetKeyboardLayout(uint id);
  [DllImport("user32.dll",SetLastError=true)] private static extern IntPtr SendMessageTimeout(IntPtr hwnd,uint msg,UIntPtr w,IntPtr l,uint flags,uint timeout,out UIntPtr result);
  [DllImport("user32.dll")] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
  private static IntPtr Pack(int x,int y) { return new IntPtr(unchecked((int)(((uint)y<<16)|((uint)x&0xffff)))); }
  private sealed class EmptyFixture : IDisposable {
    private readonly IntPtr desktop;
    private readonly ManualResetEventSlim ready = new ManualResetEventSlim();
    private readonly Thread thread;
    private readonly TestWndProc wndProc;
    private IntPtr fixture, edit, password, button;
    private Exception fault;
    private volatile bool keptFocus;
    private int layoutMessages;
    private long requestedLayout;
    public EmptyFixture(IntPtr d) {
      desktop=d; wndProc=WndProc; thread=new Thread(Loop); thread.IsBackground=true; thread.Start();
      if(!ready.Wait(5000)) throw new InvalidOperationException("Fixture startup timed out.");
      if(fault!=null) throw fault;
    }
    private IntPtr WndProc(IntPtr h,uint msg,UIntPtr w,IntPtr l) {
      if(msg==0x0050){
        Interlocked.Exchange(ref requestedLayout,l.ToInt64());
        Interlocked.Increment(ref layoutMessages);
        // Observe routing only. Do not forward or apply a layout change.
        return IntPtr.Zero;
      }
      if(msg==0x8092){
        ulong item=w.ToUInt64(); IntPtr chosen=item==1 ? edit : item==2 ? password : button;
        SetFocus(chosen);
        // Test-scope WinEvent for an empty synthetic control on our private desktop.
        NotifyWinEvent(0x8005,chosen,-4,0);
        return IntPtr.Zero;
      }
      if(msg==0x8093){
        keptFocus = GetFocus() == (w.ToUInt64()==2 ? password : edit);
        return IntPtr.Zero;
      }
      if(msg==0x0010){PostQuitMessage(0);return IntPtr.Zero;}
      return DefWindowProc(h,msg,w,l);
    }
    private void Loop() {
      try {
        if(!SetThreadDesktop(desktop)) throw new Win32Exception(Marshal.GetLastWin32Error(),"SetThreadDesktop fixture");
        var c=new TestClass(); c.proc=wndProc; c.name="LngEmptyFixture_"+Guid.NewGuid().ToString("N");c.instance=GetModuleHandle(null);
        if(RegisterClass(ref c)==0) throw new Win32Exception(Marshal.GetLastWin32Error(),"Register fixture");
        fixture=CreateWindowEx(0,c.name,"Lng empty fixture",0x00CF0000,300,260,340,220,IntPtr.Zero,IntPtr.Zero,c.instance,IntPtr.Zero);
        if(fixture==IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(),"Create fixture");
        edit=CreateWindowEx(0,"EDIT","",0x50810080,20,30,180,24,fixture,IntPtr.Zero,c.instance,IntPtr.Zero);
        password=CreateWindowEx(0,"EDIT","",0x508100A0,20,86,180,24,fixture,IntPtr.Zero,c.instance,IntPtr.Zero);
        button=CreateWindowEx(0,"BUTTON","",0x50010000,20,140,100,24,fixture,IntPtr.Zero,c.instance,IntPtr.Zero);
        if(edit==IntPtr.Zero||password==IntPtr.Zero||button==IntPtr.Zero)
          throw new Win32Exception(Marshal.GetLastWin32Error(),"Create empty controls");
        ShowWindow(fixture,4);
        ready.Set();
        TestMessage message;
        while(GetMessage(out message,IntPtr.Zero,0,0)>0) DispatchMessage(ref message);
      } catch(Exception e){fault=e; ready.Set();}
      finally {if(fixture!=IntPtr.Zero) DestroyWindow(fixture);}
    }
    public void Choose(uint item) {
      if(!PostMessage(fixture,0x8092,new UIntPtr(item),IntPtr.Zero))
        throw new Win32Exception(Marshal.GetLastWin32Error(),"Send fixture focus action");
    }
    public bool FocusUnchanged(uint item) {
      keptFocus=false;
      PostMessage(fixture,0x8093,new UIntPtr(item),IntPtr.Zero);
      for (int n=0;n<10&&!keptFocus;n++) Thread.Sleep(20);
      return keptFocus;
    }

    public string VerifyLocalLayoutMessage(IntPtr pill) {
      int n=GetKeyboardLayoutList(0,null);
      if(n<2) return "switch click not tested (only one installed layout on private desktop)";
      var list=new IntPtr[n]; n=GetKeyboardLayoutList(n,list);
      if(n<2) return "switch click not tested (layout list changed)";
      uint unused; uint threadId=GetWindowThreadProcessId(fixture,out unused);
      uint active=unchecked((uint)GetKeyboardLayout(threadId).ToInt64());
      int activeIndex=Array.FindIndex(list,x=>unchecked((uint)x.ToInt64())==active);
      if(activeIndex<0 && active!=0) activeIndex=n;
      int lastSegment = activeIndex==n ? n : n-1;
      UIntPtr result;
      if(SendMessageTimeout(pill,0x0021,UIntPtr.Zero,IntPtr.Zero,2,1000,out result)==IntPtr.Zero||result.ToUInt64()!=3)
        throw new InvalidOperationException("WM_MOUSEACTIVATE did not return MA_NOACTIVATE.");
      TestRect r; IntPtr oldDpi=SetThreadDpiAwarenessContext(new IntPtr(-4));
      try{ if(!GetWindowRect(pill,out r)) throw new InvalidOperationException("Missing pill bounds."); } finally {if(oldDpi!=IntPtr.Zero) SetThreadDpiAwarenessContext(oldDpi);}
      int w=r.right-r.left,h=r.bottom-r.top, inset=(int)(h*0.55), y=h/2;
      int before=Volatile.Read(ref layoutMessages);
      if(SendMessageTimeout(pill,0x0084,UIntPtr.Zero,Pack(r.left+1,r.top+1),2,1000,out result)==IntPtr.Zero||unchecked((int)result.ToUInt64())!=-1)
        throw new InvalidOperationException("Shadow hit-test was not HTTRANSPARENT.");
      PostMessage(pill,0x0201,UIntPtr.Zero,Pack(1,1));
      Thread.Sleep(120);
      if(Volatile.Read(ref layoutMessages)!=before) throw new InvalidOperationException("Shadow click routed a layout request.");
      if(activeIndex==0||activeIndex==lastSegment){
        PostMessage(pill,0x0201,UIntPtr.Zero,Pack(activeIndex==0?inset:w-1-inset,y));
        Thread.Sleep(120);
        if(Volatile.Read(ref layoutMessages)!=before) throw new InvalidOperationException("Active test route: active="+active.ToString("X")+", requested="+Interlocked.Read(ref requestedLayout).ToString("X")+", activeIndex="+activeIndex+", n="+n+", size="+w+"x"+h+", clickInset="+inset);
      }
      int expected=activeIndex==0?n-1:0;
      PostMessage(pill,0x0201,UIntPtr.Zero,Pack(expected==0?inset:w-1-inset,y));
      for(int i=0;i<10&&Volatile.Read(ref layoutMessages)==before;i++) Thread.Sleep(50);
      if(activeIndex==-1 && Volatile.Read(ref layoutMessages)==before) {
        PostMessage(pill,0x0201,UIntPtr.Zero,Pack(w-1-inset,y));
        for(int i=0;i<10&&Volatile.Read(ref layoutMessages)==before;i++) Thread.Sleep(50);
      }
      long routed=Interlocked.Read(ref requestedLayout);
      if(Volatile.Read(ref layoutMessages)!=before+1 ||
         (activeIndex==-1 ? Array.FindIndex(list,x=>x.ToInt64()==routed)<0 : routed!=list[expected].ToInt64()))
        throw new InvalidOperationException("Expected one installed-layout request at the synthetic owner.");
      if(!FocusUnchanged(1)) throw new InvalidOperationException("Synthetic Edit focus changed on pill click.");
      if(unchecked((uint)GetKeyboardLayout(threadId).ToInt64())!=active)
        throw new InvalidOperationException("Fixture layout unexpectedly changed; test intercept should prevent native change.");
      return "shadow passed through, one loaded-layout request reached exact synthetic owner; no change to focus/layout, native active-layout oracle available="+(activeIndex!=-1);
    }
    public void Dispose() {
      if(fixture!=IntPtr.Zero) PostMessage(fixture,0x0010,UIntPtr.Zero,IntPtr.Zero);
      thread.Join(2000);
    }
  }
  private static bool WaitVisible(IntPtr hwnd,bool visible) {
    for(int i=0;i<40;i++){ if(IsWindowVisible(hwnd)==visible)return true; Thread.Sleep(50); }
    return IsWindowVisible(hwnd)==visible;
  }
  private static string VerifyEmptyControls(IntPtr desktop,IntPtr pill) {
    using(var test=new EmptyFixture(desktop)) {
      test.Choose(1);
      if(!WaitVisible(pill,true)) return "synthetic Edit did not become visible on unswitched desktop";
      Thread.Sleep(300);
      TestRect box; GetWindowRect(pill,out box);
      if(!IsWindowVisible(pill)||box.right<=box.left||box.bottom<=box.top)
        throw new InvalidOperationException("Synthetic Edit pill did not stay visible with positive bounds.");
      bool focusUnchanged = test.FocusUnchanged(1);
      string switchResult = test.VerifyLocalLayoutMessage(pill);
      test.Choose(3);
      if(!WaitVisible(pill,false)) throw new InvalidOperationException("Synthetic Button did not hide pill.");
      test.Choose(2);
      if(!WaitVisible(pill,true)) throw new InvalidOperationException("Empty synthetic password control did not show pill.");
      test.Choose(3);
      if(!WaitVisible(pill,false)) throw new InvalidOperationException("Second synthetic Button did not hide pill.");
      return "empty Edit showed and stayed, empty password showed, Button hid; synthetic focus unchanged="+focusUnchanged+"; "+switchResult;
    }
  }
  public static string Run(string exe) {
    string desk="LngValidation_"+Guid.NewGuid().ToString("N");
    // No SwitchDesktop: both launches remain on a new, empty private desktop.
    IntPtr d=CreateDesktop(desk,IntPtr.Zero,IntPtr.Zero,0,0x01ff,IntPtr.Zero);
    if(d==IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(),"CreateDesktop");
    var one=new PROCESS_INFORMATION(); var two=new PROCESS_INFORMATION();
    try {
      one=Start(exe,desk);
      IntPtr pill=IntPtr.Zero, tray=IntPtr.Zero;
      for(int i=0;i<60;i++){
        if(Count(d,one.dwProcessId,ref pill,ref tray)==2) break;
        if(WaitForSingleObject(one.hProcess,0)==0) {
          uint code; GetExitCodeProcess(one.hProcess,out code);
          throw new InvalidOperationException("First launch exited before private windows; existing same-session mutex or startup failure. Exit "+code);
        }
        Thread.Sleep(100);
      }
      if(pill==IntPtr.Zero||tray==IntPtr.Zero) throw new InvalidOperationException("Private windows did not initialize.");
      uint ex=unchecked((uint)GetWindowLongPtr(pill,-20).ToInt64());
      const uint required=0x08080088; const uint prohibited=0x00040020;
      if((ex&required)!=required || (ex&prohibited)!=0)
        throw new InvalidOperationException("Unexpected pill ex-style 0x"+ex.ToString("X"));
      if(IsWindowVisible(pill)||IsWindowVisible(tray)) throw new InvalidOperationException("Windows should be hidden before private text focus.");
      two=Start(exe,desk);
      if(WaitForSingleObject(two.hProcess,3000)!=0) throw new InvalidOperationException("Duplicate did not exit.");
      uint second; if(!GetExitCodeProcess(two.hProcess,out second)||second!=0) throw new InvalidOperationException("Duplicate exit was not zero.");
      IntPtr p2=IntPtr.Zero,t2=IntPtr.Zero;
      if(Count(d,two.dwProcessId,ref p2,ref t2)!=0||Count(d,one.dwProcessId,ref pill,ref tray)!=2)
        throw new InvalidOperationException("Unexpected windows after duplicate.");
      Thread.Sleep(10000);
      string privateAtStartup = PrivateWorkingSet(one.hProcess);
      string focus = VerifyEmptyControls(d,pill);
      Thread.Sleep(10000);
      string privateAfterControls=PrivateWorkingSet(one.hProcess);
      long workingSet; using(var p=Process.GetProcessById((int)one.dwProcessId)) workingSet=p.WorkingSet64;
      if(!PostThreadMessage(one.dwThreadId,0x0012,UIntPtr.Zero,IntPtr.Zero)||WaitForSingleObject(one.hProcess,3000)!=0)
        throw new InvalidOperationException("Clean quit timed out.");
      uint first; if(!GetExitCodeProcess(one.hProcess,out first)||first!=0) throw new InvalidOperationException("Clean quit was not zero.");
      return "PASS: verified actual release startup, hidden no-activate tool window flags, duplicate exits 0, private clean quit; total working set after 10s=" + workingSet + " bytes; private working set startup=" + privateAtStartup + ", after widgets=" + privateAfterControls + " bytes; " + focus;
    } finally {
      Reap(two); Reap(one); CloseDesktop(d);
    }
  }
}
'@
Add-Type -TypeDefinition $cs
[LngPrivateDesktop]::Run((Resolve-Path -LiteralPath $Exe).Path)