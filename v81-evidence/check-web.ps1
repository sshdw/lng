# Run via check-global.ps1 -Edge. Only the separate, local fixture receives input.
$edgePath=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft\Edge\Application\msedge.exe'
$dir=Join-Path $PWD.Path 'target\lng-edge-test'
[void](New-Item -ItemType Directory $dir -Force)
$errors=0
foreach($tag in 'textarea','contenteditable','password'){
 $id='LNG-'+[guid]::NewGuid().ToString('N')
 $file=Join-Path $dir "$id.html"
 $markup=switch($tag){'textarea'{'<textarea></textarea>'} 'contenteditable'{'<div role="textbox" aria-multiline="true" contenteditable="true"></div>'} 'password'{'<input type="password">'}}
 $want=if($tag -eq 'password'){'ghbdtn '}else{'привет '}
 @"
<!DOCTYPE html><meta charset=utf-8><title>$id</title><body><p>LNG local fixture</p>$markup
<script>
const e=document.querySelector('textarea,input,div');
e.focus();
e.oninput=()=>{let s=(e.value??e.textContent).replace(/\u00a0/g,' ');document.title='$id'+(s==='$want'?' PASS':' EDIT')};
</script>
"@ |Set-Content -Encoding utf8 -LiteralPath $file
 $url=([uri]$file).AbsoluteUri
 $proc=Start-Process -FilePath $edgePath -ArgumentList "--app=$url","--user-data-dir=$dir\profile",'--no-first-run','--no-default-browser-check','--disable-background-networking','--disable-sync' -PassThru
 $hostWindow=$null
 try{
  foreach($i in 1..65){
   Wait-Fixture 110
   $hostWindow=Get-Process msedge -ErrorAction SilentlyContinue | Where-Object {$_.MainWindowTitle.StartsWith($id)} | Select-Object -First 1
   if($hostWindow){break}
  }
  if(!$hostWindow){throw 'Fixture window missing'}
  $handle=$hostWindow.MainWindowHandle
  [void][Fixture]::SetForegroundWindow($handle)
  [void][Fixture]::PostMessage($handle,0x50,0,0x04090409)
  Wait-Fixture 920
  $hostWindow.Refresh()
  if(!$hostWindow.MainWindowTitle.StartsWith($id) -or [Fixture]::Layout($handle) -ne 1033){throw 'Unexpected foreground or layout'}
  [Fixture]::Type($handle,'ghbdtn ')
  Wait-Fixture 800
  $hostWindow.Refresh()
  $pass=$hostWindow.MainWindowTitle.StartsWith("$id PASS")
  $layout=[Fixture]::Layout($handle)
  "Edge $tag pass=$pass layout=$layout"
  if(!$pass -or $layout -ne $(if($tag -eq 'password'){1033}else{1049})){$errors++}
 }finally{
  if($hostWindow){
    $hostWindow.Refresh()
    if($hostWindow.MainWindowTitle.StartsWith($id)){[void]$hostWindow.CloseMainWindow()}
  }
  Wait-Fixture 420
 }
}
if($errors){throw "$errors web test failure(s)"}
