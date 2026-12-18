"""Local Qt 5 harness. Run after LNG with correction enabled. No messaging client is used."""
import sys
from pathlib import Path
import ctypes
import time
sys.path.insert(0, str(Path('target/qt-fixture').resolve()))
from PyQt5.QtWidgets import QApplication,QTextEdit,QLineEdit,QWidget,QVBoxLayout
from PyQt5.QtCore import QEventLoop,QTimer
def events(ms):
    loop=QEventLoop()
    QTimer.singleShot(ms,loop.quit)
    loop.exec_()
from ctypes import wintypes
user=ctypes.windll.user32
user.GetForegroundWindow.restype=wintypes.HWND
user.GetKeyboardLayout.restype=ctypes.c_size_t
app=QApplication([])
errors=0
class Input(ctypes.Structure):
    _fields_=[('type',ctypes.c_uint),('pad',ctypes.c_uint),('vk',ctypes.c_ushort),('scan',ctypes.c_ushort),('flags',ctypes.c_uint),('rest',ctypes.c_char*24)]

for kind in [QTextEdit,QLineEdit]:
    host=QWidget()
    box=QVBoxLayout(host)
    edit=kind(host)
    box.addWidget(edit)
    host.setWindowTitle('LNG · disposable Qt test')
    host.show()
    host.activateWindow()
    edit.setFocus()
    events(600)
    h=int(host.winId())
    user.PostMessageW(h,0x50,0,0x04090409)
    events(300)
    assert h==user.GetForegroundWindow() and edit.hasFocus() and (user.GetKeyboardLayout(0)&65535)==1033
    inp=(Input*14)(*[Input(1,0,ord(k),0,f) for k in 'GHBDTN ' for f in [0,2]])
    assert user.SendInput(14,inp,40)==14
    events(600)
    text=edit.toPlainText() if kind==QTextEdit else edit.text()
    layout=user.GetKeyboardLayout(0)&65535
    ok=text=='привет ' and layout==1049
    print(kind.__name__, 'pass',ok, 'untouched',text=='ghbdtn ', 'layout',layout)
    errors+=not ok
    host.close()
sys.exit(errors)
