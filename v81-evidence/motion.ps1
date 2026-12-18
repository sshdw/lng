Add-Type -AssemblyName PresentationCore
$raw=(Get-ChildItem "$PSScriptRoot/frames" -Filter 'glass-motion-*.bgra')[0]
$w=[int]$raw.BaseName.Split('-')[2]
$h=[int]$raw.BaseName.Split('-')[3]
$frames=[IO.File]::ReadAllBytes($raw.FullName)
Add-Type -TypeDefinition @'
public static class Backdrop {
 public static byte[] Over(byte[] frames,int offset,int width,int height){
  byte[] data=new byte[width*height*4];
  for(int i=0;i<data.Length;i+=4){
    int gray=i<width*height*2 ? 24:51;
    for(int c=0;c<3;c++)data[i+c]=(byte)System.Math.Min(255,frames[offset+i+c]+((255-frames[offset+i+3])*gray+127)/255);
    data[i+3]=255;
  }
  return data;
 }
}
'@
$encoder=[Windows.Media.Imaging.GifBitmapEncoder]::new()
for($f=0;$f -lt 90;$f++){
 $im=[Windows.Media.Imaging.BitmapSource]::Create($w,$h,96,96,[Windows.Media.PixelFormats]::Bgra32,$null,[Backdrop]::Over($frames,($w*$h*4*$f),$w,$h),($w*4))
 $meta=[Windows.Media.Imaging.BitmapMetadata]::new('gif')
 $meta.SetQuery('/grctlext/Delay',[uint16]3)
 $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($im,$null,$meta,$null))
}
$stream=[IO.MemoryStream]::new()
$encoder.Save($stream)
$bytes=$stream.ToArray()
$offset=13
if(($bytes[10] -band 128) -ne 0){$offset+=3*(2 -shl ($bytes[10] -band 7))}
# WPF can drop the frame delay on encode. Set the actual GIF control blocks.
$pos=$offset
$frameCount=0
while($pos -lt $bytes.Length -and $bytes[$pos] -ne 59){
 if($bytes[$pos] -eq 33){
   if($bytes[$pos+1] -eq 249){$bytes[$pos+4]=3; $frameCount++}
   $pos+=2
 }elseif($bytes[$pos] -eq 44){
   $packed=$bytes[$pos+9]
   $pos+=10
   if($packed -band 128){$pos+=3*(2 -shl ($packed -band 7))}
   $pos++
 }else{throw 'Unexpected GIF block'}
 while($bytes[$pos]){$pos+=1+[int]$bytes[$pos]}
 $pos++
}
if($frameCount -ne 90){throw 'Expected 90 frames'}
$loop=[byte[]](@(33,255,11)+[Text.Encoding]::ASCII.GetBytes('NETSCAPE2.0')+@(3,1,0,0,0))
[IO.File]::WriteAllBytes("$PSScriptRoot\LNG-v8.1.gif",[byte[]]($bytes[0..($offset-1)]+$loop+$bytes[$offset..($bytes.Length-1)]))
$stream.Dispose()
