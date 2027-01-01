# Run one isolated Windows suite. Keep raw output even on failure.
# The caller supplies a fresh directory and, for loaded runs, a specific
# production rustc process. No other process is enumerated or modified.
[CmdletBinding(DefaultParameterSetName='Idle')]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$Sha256,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory,ParameterSetName='Loaded')][int]$CompilerId,
    [Parameter(Mandatory,ParameterSetName='Loaded')][ValidateSet(1,2)][int]$Run
)
$ErrorActionPreference='Stop'
if ((Get-Process -Id $PID).SessionId -ne 0) {throw 'Expected Session 0'}
$exe=(Resolve-Path -LiteralPath $Executable).Path
if ((Get-FileHash -LiteralPath $exe).Hash -ne $Sha256) {throw 'Executable mismatch'}
$compiler=$null
$name='idle'
if ($PSCmdlet.ParameterSetName -eq 'Loaded') {
    $compiler=Get-Process -Id $CompilerId
    if ($compiler.SessionId -ne 0 -or $compiler.ProcessName -ne 'rustc') {throw 'Expected a session 0 compiler'}
    $null=$compiler.Handle
    $name="loaded-$Run"
}
$root=(New-Item -ItemType Directory -Path $OutputDirectory).FullName
$temp=(New-Item -ItemType Directory -Path "$root/temp").FullName
$homeDir=(New-Item -ItemType Directory -Path "$root/agent").FullName
$Sha256 | Set-Content -Encoding ascii "$root/test-hash.txt"
$info=New-Object System.Diagnostics.ProcessStartInfo
$info.FileName=$exe
$info.Arguments='manuscript::sugarcube::player --ignored --test-threads=1 --nocapture'
$info.UseShellExecute=$false
$info.CreateNoWindow=$true
$info.RedirectStandardOutput=$true
$info.RedirectStandardError=$true
$info.EnvironmentVariables['TEMP']=$temp
$info.EnvironmentVariables['TMP']=$temp
$info.EnvironmentVariables['QT_CODING_AGENT_DIR']=$homeDir
$info.EnvironmentVariables['PI_OFFLINE']='1'
$info.EnvironmentVariables['QT_STORY_LOCK_REPORT']='1'
$clock=[Diagnostics.Stopwatch]::StartNew()
$proc=$null
$outFile=$errFile=$null
$invariant=[Globalization.CultureInfo]::InvariantCulture
try {
    $outFile=[IO.File]::Create("$root/$name.log")
    $errFile=[IO.File]::Create("$root/$name.err")
    # Process.Start retains the process handle, unlike a detached
    # Start-Process -PassThru wrapper on Windows PowerShell 5.1.
    $proc=[Diagnostics.Process]::Start($info)
    $outCopy=$proc.StandardOutput.BaseStream.CopyToAsync($outFile)
    $errCopy=$proc.StandardError.BaseStream.CopyToAsync($errFile)
    $samples=[System.Collections.Generic.List[string]]::new()
    do {
        if ($compiler) {
            $compiler.Refresh()
            $alive=[int](!$compiler.HasExited)
            $cpu=if ($alive) { $compiler.TotalProcessorTime.TotalSeconds } else { 0 }
            $samples.Add([string]::Format($invariant,'{0},{1},{2},{3},{4}',
                $samples.Count,$Run,$clock.Elapsed.TotalSeconds,$cpu,$alive))
        }
    } while (!$proc.WaitForExit(700))
    $elapsed=$clock.Elapsed.TotalSeconds.ToString($invariant)
    $rc=$proc.ExitCode
    if ($null -eq $rc) {throw 'Missing test process status'}
    $count=@(Get-ChildItem -LiteralPath $temp -Force -Directory -Filter 'qt-story-*').Count
    "$name $rc elapsed $elapsed" | Set-Content -Encoding ascii "$root/results.txt"
    "$name remaining $count" | Set-Content -Encoding ascii "$root/profiles.log"
    if ($compiler) {
        'sample,run,seconds,rustc_cpu,rustc_count' | Set-Content -Encoding ascii "$root/load.csv"
        [IO.File]::AppendAllLines("$root/load.csv",$samples,[Text.Encoding]::ASCII)
    }
    if (![Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($outCopy,$errCopy),90000)) {
        throw 'Output pipes remained open after test exit'
    }
} finally {
    if ($outFile) { $outFile.Dispose() }
    if ($errFile) { $errFile.Dispose() }
    if ($proc) { $proc.Dispose() }
    if ($compiler) { $compiler.Dispose() }
}
if ((Get-FileHash -LiteralPath $exe).Hash -ne $Sha256) {throw 'Executable changed'}
Get-Content "$root/results.txt","$root/profiles.log"
if ($rc -ne 0) {exit $rc}
if ($count -ne 0) {throw 'Private profile remained at test exit'}
