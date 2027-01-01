# Inspect QT's locally built x64 MSI and create a private administrative image.
# Run only with a trusted installer. This never invokes a normal installation.
param(
    [Parameter(Mandatory=$true)][string]$Msi,
    [Parameter(Mandatory=$true)][string]$Payload,
    [Parameter(Mandatory=$true)][string]$Version,
    [Parameter(Mandatory=$true)][string]$Scratch
)
$ErrorActionPreference = 'Stop'
$file = (Get-Item -LiteralPath $Msi).FullName
$source = (Get-Item -LiteralPath $Payload).FullName
$work = (New-Item -ItemType Directory -Path $Scratch).FullName
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.OpenDatabase($file, 0)
function Assert-Column([string]$Query, [string]$Expected) {
    $view = $db.OpenView($Query)
    [void]$view.Execute()
    $row = $view.Fetch()
    if (!$row -or $row.StringData(1) -cne $Expected -or $view.Fetch()) {
        throw "Expected one '$Expected' for $Query"
    }
    [void]$view.Close()
}
function Read-Rows([string]$Query, [int]$Columns) {
    $view = $db.OpenView($Query)
    try {
        [void]$view.Execute()
        while ($row = $view.Fetch()) {
            $values = @(for ($i = 1; $i -le $Columns; $i++) { [string]$row.StringData($i) })
            [pscustomobject]@{ Values = $values }
        }
    } finally {
        [void]$view.Close()
    }
}
function Read-One([string]$Query, [int]$Columns) {
    $rows = @(Read-Rows $Query $Columns)
    if ($rows.Count -ne 1) { throw "Expected one row for $Query, got $($rows.Count)" }
    return $rows[0]
}
if ($db.SummaryInformation(0).Property(7) -notlike 'x64;*') { throw 'Expected x64' }
foreach ($pair in @{ProductName='qt';ProductVersion=$Version;Manufacturer='qt contributors';ALLUSERS='1'}.GetEnumerator()) {
    Assert-Column "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='$($pair.Key)'" $pair.Value
}
foreach ($id in 'ApplicationStartMenuShortcut','ApplicationDesktopShortcut') {
    Assert-Column "SELECT ``Target`` FROM ``Shortcut`` WHERE ``Shortcut``='$id'" '[!Path]'
}
foreach ($id in 'Path','qt_cli') {
    Assert-Column "SELECT ``Feature_`` FROM ``FeatureComponents`` WHERE ``Component_``='$id'" 'MainProgram'
}
# cargo-packager 0.11.8 derives UUIDv5(DNS, "qt.app.x64").
# This identity must remain stable across versions for major upgrades.
$upgradeCode = '6910FA78-B426-5A01-887F-5FC419B4BF3E'
$property = Read-One "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='UpgradeCode'" 1
if ($property.Values[0] -ine "{$upgradeCode}") { throw "Unexpected UpgradeCode: $($property.Values[0])" }
Assert-Column "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='REINSTALLMODE'" 'amus'

# MajorUpgrade must replace older and equal versions, and detect/block newer
# versions without removing them. Inspect the compiled MSI rather than WiX XML.
$upgrades = @(Read-Rows "SELECT ``UpgradeCode``, ``VersionMin``, ``VersionMax``, ``Attributes``, ``Remove``, ``ActionProperty`` FROM ``Upgrade``" 6)
if ($upgrades.Count -ne 2) { throw "Expected two Upgrade rows, got $($upgrades.Count)" }
$upgrade = @($upgrades | Where-Object { $_.Values[5] -ceq 'WIX_UPGRADE_DETECTED' })
$downgrade = @($upgrades | Where-Object { $_.Values[5] -ceq 'WIX_DOWNGRADE_DETECTED' })
if ($upgrade.Count -ne 1 -or $downgrade.Count -ne 1) { throw 'Missing major-upgrade detection rows' }
foreach ($row in $upgrades) {
    if ($row.Values[0] -ine "{$upgradeCode}" -or $row.Values[4]) {
        throw 'Upgrade identity or removal scope mismatch'
    }
}
$older = $upgrade[0].Values
$newer = $downgrade[0].Values
$olderFlags = [int]$older[3]
$newerFlags = [int]$newer[3]
if (($older[1] -and $older[1] -ne '0.0.0') -or $older[2] -ne $Version -or
    ($olderFlags -band 2) -or !($olderFlags -band 512) -or ($olderFlags -band 4)) {
    throw 'Older/equal version upgrade rule mismatch'
}
if ($newer[1] -ne $Version -or $newer[2] -or !($newerFlags -band 2) -or ($newerFlags -band 256)) {
    throw 'Newer version detection rule mismatch'
}
Assert-Column "SELECT ``Condition`` FROM ``LaunchCondition`` WHERE ``Condition``='NOT WIX_DOWNGRADE_DETECTED'" 'NOT WIX_DOWNGRADE_DETECTED'
$sequence = @{}
foreach ($action in 'InstallInitialize','RemoveExistingProducts','ProcessComponents') {
    $row = Read-One "SELECT ``Sequence`` FROM ``InstallExecuteSequence`` WHERE ``Action``='$action'" 1
    $sequence[$action] = [int]$row.Values[0]
}
if ($sequence.RemoveExistingProducts -le $sequence.InstallInitialize -or
    $sequence.RemoveExistingProducts -ge $sequence.ProcessComponents) {
    throw 'RemoveExistingProducts must run after InstallInitialize and before ProcessComponents'
}
$feature = Read-One "SELECT ``Level``, ``Directory_``, ``Attributes`` FROM ``Feature`` WHERE ``Feature``='MainProgram'" 3
if ([int]$feature.Values[0] -ne 1 -or $feature.Values[1] -cne 'INSTALLDIR' -or
    !([int]$feature.Values[2] -band 16)) {
    throw 'MainProgram must be mandatory and use INSTALLDIR'
}
foreach ($shortcut in @(
    @{ Id='ApplicationStartMenuShortcut'; Directory='ApplicationProgramsFolder'; Component='ApplicationShortcut' },
    @{ Id='ApplicationDesktopShortcut'; Directory='DesktopFolder'; Component='ApplicationShortcutDesktop' }
)) {
    $row = Read-One "SELECT ``Directory_``, ``Component_``, ``Target``, ``WkDir``, ``Arguments`` FROM ``Shortcut`` WHERE ``Shortcut``='$($shortcut.Id)'" 5
    if ($row.Values[0] -cne $shortcut.Directory -or $row.Values[1] -cne $shortcut.Component -or
        $row.Values[2] -cne '[!Path]' -or $row.Values[3] -cne 'INSTALLDIR' -or $row.Values[4]) {
        throw "Shortcut metadata mismatch: $($shortcut.Id)"
    }
    Assert-Column "SELECT ``Directory_`` FROM ``Component`` WHERE ``Component``='$($shortcut.Component)'" $shortcut.Directory
}
Assert-Column "SELECT ``Directory_Parent`` FROM ``Directory`` WHERE ``Directory``='ApplicationProgramsFolder'" 'ProgramMenuFolder'
Assert-Column "SELECT ``Directory_Parent`` FROM ``Directory`` WHERE ``Directory``='INSTALLDIR'" 'ProgramFiles64Folder'
$desktopFile = Read-One "SELECT ``FileName``, ``Component_`` FROM ``File`` WHERE ``File``='Path'" 2
if ($desktopFile.Values[0] -notmatch '(^|\|)qt\.exe$' -or $desktopFile.Values[1] -cne 'Path') {
    throw 'Shortcut target must resolve to the desktop executable'
}
$process = Start-Process msiexec.exe -ArgumentList "/a `"$file`" /qn TARGETDIR=`"$work`" /l*v `"$work\admin.log`"" -Wait -PassThru
if ($process.ExitCode) { throw "Administrative image failed ($($process.ExitCode)). See $work\admin.log" }
$apps = @(Get-ChildItem $work -Recurse -Filter qt.exe -File)
if ($apps.Count -ne 1) { throw 'Expected one application directory' }
$installed = $apps[0].DirectoryName
foreach ($name in 'qt.exe','qt-cli.exe','novels.md','THIRD-PARTY-NOTICES.txt') {
    $hash = (Get-FileHash -LiteralPath "$installed\$name").Hash
    if ($hash -ne (Get-FileHash -LiteralPath "$source\$name").Hash) { throw "$name mismatch" }
    Write-Output "$hash  $name"
}
$env:Path = "$env:SystemRoot\system32;$env:SystemRoot"
$env:QT_HOME = "$work\profile"
$cli = & "$installed\qt-cli.exe" --version
if ($LASTEXITCODE -or "$cli" -cne $Version) { throw "CLI failed: $cli" }
Write-Output "MSI configured QT_LLAMA_GPU_BACKENDS=$env:QT_LLAMA_GPU_BACKENDS"
$report = Join-Path $work 'gui-version.txt'
$gui = Start-Process -RedirectStandardOutput $report -FilePath "$installed\qt.exe" -ArgumentList '--version' -WorkingDirectory $installed -Wait -PassThru
if ($gui.ExitCode) { throw "Desktop load failed ($($gui.ExitCode))" }
if ((Get-Content -LiteralPath $report -Raw).Trim() -cne $Version) { throw 'Desktop version mismatch' }
Write-Output "Verified x64 qt $Version, required components, shortcuts, restored payload and CLI ($cli)"
