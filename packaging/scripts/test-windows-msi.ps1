# Run only against a trusted QT MSI. Mutates disposable copies, never installs.
# Windows PowerShell 5.1 and Windows Installer COM are required.
param(
    [Parameter(Mandatory=$true)][string]$Msi,
    [Parameter(Mandatory=$true)][string]$Payload,
    [Parameter(Mandatory=$true)][string]$Checker,
    [Parameter(Mandatory=$true)][string]$Scratch
)
$ErrorActionPreference = 'Stop'
$original = (Get-Item -LiteralPath $Msi).FullName
$payloadDir = (Get-Item -LiteralPath $Payload).FullName
$checkFile = (Get-Item -LiteralPath $Checker).FullName
if (!(Test-Path -LiteralPath $payloadDir -PathType Container)) { throw 'Payload must be a directory' }
if (Test-Path -LiteralPath $Scratch) { throw 'Scratch must be a new directory' }
$work = (New-Item -ItemType Directory -Path $Scratch).FullName
$originalHash = (Get-FileHash -LiteralPath $original -Algorithm SHA256).Hash
$installer = New-Object -ComObject WindowsInstaller.Installer

function Execute-Sql($Database, [string]$Sql) {
    $view = $Database.OpenView($Sql)
    try { [void]$view.Execute() } finally { [void]$view.Close() }
}
function Read-Cell($Database, [string]$Sql) {
    $view = $Database.OpenView($Sql)
    try {
        [void]$view.Execute()
        $row = $view.Fetch()
        if (!$row) { throw "No row: $Sql" }
        $value = [string]$row.StringData(1)
        if ($view.Fetch()) { throw "Multiple rows: $Sql" }
        return $value
    } finally { [void]$view.Close() }
}
function Break-DowngradeRule($Database) {
    # Upgrade.Attributes belongs to the primary key, so replace the row rather
    # than attempting an unsupported primary-key UPDATE.
    $view = $Database.OpenView("SELECT ``UpgradeCode``, ``VersionMin``, ``VersionMax``, ``Language``, ``Attributes``, ``Remove``, ``ActionProperty`` FROM ``Upgrade`` WHERE ``ActionProperty``='WIX_DOWNGRADE_DETECTED'")
    try {
        [void]$view.Execute()
        $row = $view.Fetch()
        if (!$row -or $view.Fetch()) { throw 'Expected one downgrade row' }
        $record = $installer.CreateRecord(7)
        foreach ($i in 1,2,3,4,6,7) {
            $value = [string]$row.StringData($i)
            if ($value) { $record.StringData($i) = $value }
        }
        # Remove OnlyDetect: a newer version must never become removable.
        $flags = $row.IntegerData(5)
        if (!($flags -band 2)) { throw 'Original downgrade row is not detect-only' }
        $record.IntegerData(5) = ($flags -band (-bnot 2))
    } finally { [void]$view.Close() }
    Execute-Sql $Database "DELETE FROM ``Upgrade`` WHERE ``ActionProperty``='WIX_DOWNGRADE_DETECTED'"
    $insert = $Database.OpenView("INSERT INTO ``Upgrade`` (``UpgradeCode``, ``VersionMin``, ``VersionMax``, ``Language``, ``Attributes``, ``Remove``, ``ActionProperty``) VALUES (?, ?, ?, ?, ?, ?, ?)")
    try { [void]$insert.Execute($record) } finally { [void]$insert.Close() }
    $flagsAfter = Read-Cell $Database "SELECT ``Attributes`` FROM ``Upgrade`` WHERE ``ActionProperty``='WIX_DOWNGRADE_DETECTED'"
    if (([int]$flagsAfter -band 2) -ne 0) { throw 'Downgrade mutation did not take effect' }
}

# Intercept the checker's first extraction step. If a mutation is not rejected
# by metadata validation, fail immediately without invoking msiexec.
function Start-Process { throw 'NEGATIVE_TEST_REACHED_EXTRACTION' }

$originalDb = $installer.OpenDatabase($original, 0)
try {
    $version = Read-Cell $originalDb "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='ProductVersion'"
    if (!$version) { throw 'Missing ProductVersion' }
} finally {
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($originalDb)
}
$cases = @(
    @{ Name='upgrade-code'; Error='Unexpected UpgradeCode'; Sql="UPDATE ``Property`` SET ``Value``='{00000000-0000-0000-0000-000000000001}' WHERE ``Property``='UpgradeCode'"; Read="SELECT ``Value`` FROM ``Property`` WHERE ``Property``='UpgradeCode'"; Expected='{00000000-0000-0000-0000-000000000001}' },
    @{ Name='shortcut-wkdir'; Error='Shortcut metadata mismatch'; Sql="UPDATE ``Shortcut`` SET ``WkDir``='DesktopFolder' WHERE ``Shortcut``='ApplicationStartMenuShortcut'"; Read="SELECT ``WkDir`` FROM ``Shortcut`` WHERE ``Shortcut``='ApplicationStartMenuShortcut'"; Expected='DesktopFolder' },
    @{ Name='optional-feature'; Error='MainProgram must be mandatory'; Sql="UPDATE ``Feature`` SET ``Attributes``=0 WHERE ``Feature``='MainProgram'"; Read="SELECT ``Attributes`` FROM ``Feature`` WHERE ``Feature``='MainProgram'"; Expected='0' },
    @{ Name='downgrade-rule'; Error='Newer version detection rule mismatch'; Sql=$null; Read=$null; Expected=$null }
)
try {
    foreach ($case in $cases) {
        $copy = Join-Path $work ($case.Name + '.msi')
        Copy-Item -LiteralPath $original -Destination $copy
        (Get-Item -LiteralPath $copy).IsReadOnly = $false
        $db = $installer.OpenDatabase($copy, 1)
        try {
            if ($case.Sql) {
                Execute-Sql $db $case.Sql
                $actual = Read-Cell $db $case.Read
                if ($actual -cne $case.Expected) { throw "Mutation failed: $($case.Name)" }
            } else {
                Break-DowngradeRule $db
            }
            $db.Commit()
        } finally {
            [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
        }
        $db=$null; [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        $extract = Join-Path $work ($case.Name + '-extract')
        $rejected = $false
        try {
            & $checkFile -Msi $copy -Payload $payloadDir -Version $version -Scratch $extract
        } catch {
            $message = $_.Exception.Message
            if (!$message.Contains($case.Error)) {
                throw "Unexpected rejection for $($case.Name): $message"
            }
            $rejected = $true
        }
        if (!$rejected) { throw "Checker accepted $($case.Name)" }
        if (Test-Path -LiteralPath (Join-Path $extract 'admin.log')) { throw 'Extraction was started' }
        Write-Output "PASS $($case.Name): rejected before extraction"
    }
} finally {
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
    if ((Get-FileHash -LiteralPath $original -Algorithm SHA256).Hash -ne $originalHash) {
        throw 'Original MSI changed'
    }
}
Write-Output 'Original MSI unchanged; disposable mutated copies retained in scratch.'
