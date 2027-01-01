# Exercise qt.exe's GUI-subsystem pipe entry in an isolated Windows build session.
# Keep unexpected residue for inspection. Never enumerate or delete other TEMP roots.
param(
    [Parameter(Mandatory=$true)][string]$Executable,
    [Parameter(Mandatory=$true)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$Sha256
)
$ErrorActionPreference='Stop'
if ((Get-Process -Id $PID).SessionId -ne 0) {throw 'Expected Session 0'}
$exe=(Resolve-Path -LiteralPath $Executable).Path
$job=[IO.Path]::GetTempPath()
if ((Get-FileHash $exe).Hash -ne $Sha256) { throw 'Executable mismatch' }
$root=New-Item -ItemType Directory -Path "$job/qt-owner-check-$([guid]::NewGuid())"
$other=New-Item -ItemType Directory -Path "$root/qt-story-lookalike"
[IO.File]::WriteAllText("$other/keep",'unrelated')
foreach ($case in @('invalid','close','eof','held')) {
 $info=New-Object System.Diagnostics.ProcessStartInfo
 $info.FileName=$exe
 $info.Arguments='--qt-story-profile-owner'
 $info.UseShellExecute=$false
 $info.CreateNoWindow=$true
 $info.RedirectStandardInput=$true
 $info.RedirectStandardOutput=$true
 $info.RedirectStandardError=$true
 $info.WorkingDirectory=$root.FullName
 $info.EnvironmentVariables['TEMP']=$root.FullName
 $info.EnvironmentVariables['TMP']=$root.FullName
 $proc=[Diagnostics.Process]::Start($info)
 $held=$null
 try {
  $stdin=$proc.StandardInput.BaseStream
  $msg=if ($case -eq 'invalid') {"$other`n"} else {"QT-STORY-1`n"}
  $buf=[Text.Encoding]::ASCII.GetBytes($msg)
  $stdin.Write($buf,0,$buf.Length)
  $stdin.Flush()
  if ($case -ne 'invalid') {
   for ($i=0;$i -lt 2;$i++) {
    $read=$proc.StandardOutput.ReadLineAsync()
    if (!$read.Wait(10000)) {throw 'Timed out'}
    $leaf=$read.Result
   }
   if ($leaf -notmatch '^QT-STORY-READY (qt-story-[A-Za-z0-9]+)$') { throw 'No ready marker' }
   $dir=Join-Path $root.FullName $Matches[1]
   $file="$dir/player/fixture"
   [IO.File]::WriteAllText($file,'private')
   if ($case -eq 'held') { $held=[IO.File]::Open($file,'Open','ReadWrite','None') }
   if ($case -eq 'close') { $stdin.WriteByte(1); $stdin.Flush() }
  }
  $proc.StandardInput.Close()
  if ($held) {
   if ($proc.WaitForExit(4800)) { throw 'Owner abandoned lock' }
   try { [IO.Directory]::Move($dir,"$dir-moved"); throw 'Lost pin' } catch [IO.IOException] {}
   $held.Dispose()
  }
  if (!$proc.WaitForExit(15000)) {throw 'Owner did not exit'}
  if (($proc.ExitCode -eq 0) -eq ($case -eq 'invalid')) { throw "Unexpected exit in $case" }
  if ([IO.File]::ReadAllText("$other/keep") -ne 'unrelated') { throw 'Sibling changed' }
  if (@(Get-ChildItem -Force $root.FullName).Count -ne 1) { throw 'Residue' }
  "PASS $case sentinel=unchanged residue=0 exit=$($proc.ExitCode)"
 } finally {
  if ($held) {$held.Dispose()}
  if (!$proc.HasExited) { $proc.StandardInput.Close() }
  $proc.Dispose()
 }
}
[IO.File]::Delete("$other/keep")
[IO.Directory]::Delete($other.FullName)
[IO.Directory]::Delete($root.FullName)
