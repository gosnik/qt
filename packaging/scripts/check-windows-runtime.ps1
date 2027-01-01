# Check trusted, unpacked Windows package binaries without relying on the
# developer's PATH or installed VC redistributables. No installation is performed.
param(
    [Parameter(Mandatory=$true)][string]$BinDirectory,
    [Parameter(Mandatory=$true)][string]$Version
)
$ErrorActionPreference = 'Stop'

# Read both ordinary and delay-load import tables directly. This also verifies
# the executable architecture without requiring Visual Studio on PATH.
if (-not ("QtPeImports" -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

public sealed class QtPeImports {
    private readonly byte[] data;
    private readonly int sections, sectionCount;
    private readonly uint headers;
    private readonly ulong imageBase;

    private ushort U16(int p) {
        if (p < 0 || p > data.Length - 2) throw new InvalidDataException("Invalid PE offset");
        return BitConverter.ToUInt16(data, p);
    }
    private uint U32(int p) {
        if (p < 0 || p > data.Length - 4) throw new InvalidDataException("Invalid PE offset");
        return BitConverter.ToUInt32(data, p);
    }
    private ulong U64(int p) {
        if (p < 0 || p > data.Length - 8) throw new InvalidDataException("Invalid PE offset");
        return BitConverter.ToUInt64(data, p);
    }
    private int Offset(uint rva, uint length) {
        ulong end = (ulong)rva + length;
        if (end <= headers && end <= (ulong)data.Length) return (int)rva;
        for (int i = 0; i < sectionCount; i++) {
            int s = checked(sections + 40 * i);
            uint start = U32(s + 12), size = U32(s + 16), raw = U32(s + 20);
            if (rva >= start && end <= (ulong)start + size) {
                ulong pos = (ulong)raw + rva - start;
                if (pos + length <= (ulong)data.Length) return checked((int)pos);
            }
        }
        throw new InvalidDataException("Unmapped PE RVA");
    }
    private string Name(uint rva) {
        var bytes = new List<byte>();
        for (uint i = 0; i < 260; i++) {
            byte b = data[Offset(checked(rva + i), 1)];
            if (b == 0) {
                if (bytes.Count == 0) break;
                return Encoding.ASCII.GetString(bytes.ToArray());
            }
            if (b < 33 || b > 126) break;
            bytes.Add(b);
        }
        throw new InvalidDataException("Invalid PE import name");
    }
    private void Directory(HashSet<string> names, uint rva, uint size, bool delay) {
        if (rva == 0 && size == 0) return;
        if (rva == 0 || size == 0) throw new InvalidDataException("Invalid PE import directory");
        uint stride = delay ? 32u : 20u;
        for (uint at = 0; at <= size && size - at >= stride; at = checked(at + stride)) {
            int p = Offset(checked(rva + at), stride);
            bool empty = true;
            for (uint j = 0; j < stride; j += 4)
                if (U32(checked(p + (int)j)) != 0) { empty = false; break; }
            if (empty) return;
            uint name = U32(p + (delay ? 4 : 12));
            if (delay && (U32(p) & 1) == 0) {
                if ((ulong)name < imageBase || (ulong)name - imageBase > UInt32.MaxValue)
                    throw new InvalidDataException("Invalid delay import address");
                name = (uint)((ulong)name - imageBase);
            }
            if (name == 0) throw new InvalidDataException("Missing PE import name");
            names.Add(Name(name).ToLowerInvariant());
        }
        throw new InvalidDataException("Unterminated PE import directory");
    }
    private QtPeImports(string path) {
        data = File.ReadAllBytes(path);
        if (U16(0) != 0x5a4d) throw new InvalidDataException("Expected DOS header");
        int pe = checked((int)U32(0x3c));
        if (U32(pe) != 0x00004550 || U16(pe + 4) != 0x8664)
            throw new InvalidDataException("Expected x64 PE");
        sectionCount = U16(pe + 6);
        int optSize = U16(pe + 20), opt = checked(pe + 24);
        if (optSize < 112 || U16(opt) != 0x20b) throw new InvalidDataException("Expected PE32+");
        headers = U32(opt + 60);
        imageBase = U64(opt + 24);
        sections = checked(opt + optSize);
        if (sectionCount == 0 || (long)sections + 40L * sectionCount > data.Length)
            throw new InvalidDataException("Invalid PE sections");
    }
    private string[] Read() {
        int pe = checked((int)U32(0x3c)), opt = checked(pe + 24);
        int optSize = U16(pe + 20);
        uint count = U32(opt + 108);
        var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (int index in new int[] { 1, 13 }) {
            if (count <= index) continue;
            if (112 + (index + 1) * 8 > optSize) throw new InvalidDataException("Invalid PE directories");
            int p = checked(opt + 112 + index * 8);
            Directory(names, U32(p), U32(p + 4), index == 13);
        }
        var result = new string[names.Count];
        names.CopyTo(result);
        Array.Sort(result, StringComparer.OrdinalIgnoreCase);
        return result;
    }
    public static string[] ReadImports(string path) { return new QtPeImports(path).Read(); }
}
'@
}

$dir = (Get-Item -LiteralPath $BinDirectory).FullName
$system = Join-Path $env:SystemRoot 'System32'
if (![Environment]::Is64BitProcess) { throw 'Run this check in 64-bit PowerShell' }
# Windows OS libraries only. A developer-installed DLL in System32 is not
# sufficient evidence that a clean Windows machine supplies it.
$osDlls = @(
    'advapi32','apphelp','authz','avrt','bcrypt','bcryptprimitives','cabinet',
    'cfgmgr32','combase','comctl32','comdlg32','crypt32','cryptbase','cryptnet',
    'd2d1','d3d10','d3d11','d3d12','d3dcompiler_47','dcomp','dbghelp','dinput8',
    'dnsapi','dsound','dwmapi','dwrite','dxcore','dxgi','gdi32','gdi32full','glu32',
    'hid','imm32','iphlpapi','kernel32','kernelbase','ksuser','mf','mfplat',
    'mfreadwrite','mmdevapi','msimg32','mswsock','msvcrt','ncrypt','netapi32',
    'normaliz','ntdll','ntmarta','ole32','oleacc','oleaut32','opengl32','powrprof',
    'propsys','psapi','rasapi32','rpcrt4','runtimeobject','secur32','setupapi',
    'shcore','shell32','shlwapi','ucrtbase','uiautomationcore','urlmon','user32','userenv',
    'usp10','uxtheme','version','win32u','windowscodecs','winhttp','wininet','winmm',
    'winspool.drv','wintrust','winusb','wldap32','ws2_32','wtsapi32','xinput1_4'
)
$pending = New-Object 'System.Collections.Generic.Queue[string]'
$seen = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
foreach ($name in 'qt.exe','qt-cli.exe') { $pending.Enqueue((Join-Path $dir $name)) }
while ($pending.Count) {
    $path = $pending.Dequeue()
    if (!$seen.Add($path)) { continue }
    $imports = [QtPeImports]::ReadImports($path)
    if (!$imports.Count) { throw "No imports found in $path" }
    Write-Output ("PE x64 {0}: {1}" -f (Split-Path $path -Leaf), ($imports -join ', '))
    foreach ($dll in $imports) {
        if ($dll -notmatch '^[a-z0-9_.-]+\.(dll|drv)$') { throw "Unsafe import $dll in $path" }
        if ($dll -match '^(vcruntime|msvcp|msvcr[0-9]|concrt|vcomp|vccorlib|msvcm)') {
            throw "VC redistributable import $dll in $path; build with static CRT"
        }
        $bundled = Join-Path $dir $dll
        if (Test-Path -LiteralPath $bundled -PathType Leaf) {
            $pending.Enqueue($bundled)
            continue
        }
        if ($dll -match '^(api|ext)-ms-win-[a-z0-9-]+\.dll$') { continue }
        $stem = if ($dll.EndsWith('.drv')) { $dll } else { [IO.Path]::GetFileNameWithoutExtension($dll) }
        if ($osDlls -notcontains $stem -or !(Test-Path -LiteralPath (Join-Path $system $dll) -PathType Leaf)) {
            throw "Unbundled non-OS dependency $dll in $path"
        }
    }
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('qt-runtime-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$oldPath = $env:Path
$oldHome = $env:QT_HOME
$oldAgent = $env:QT_CODING_AGENT_DIR
$oldOffline = $env:PI_OFFLINE
try {
    $env:Path = "$system;$env:SystemRoot"
    $env:QT_HOME = $work
    $env:QT_CODING_AGENT_DIR = $work
    $env:PI_OFFLINE = '1'
    foreach ($name in 'qt.exe','qt-cli.exe') {
        $stdout = Join-Path $work "$name.stdout"
        $stderr = Join-Path $work "$name.stderr"
        $process = Start-Process -FilePath (Join-Path $dir $name) -ArgumentList '--version' `
            -WorkingDirectory $dir -RedirectStandardOutput $stdout -RedirectStandardError $stderr -Wait -PassThru
        if ($process.ExitCode -ne 0) { throw "$name failed to start ($($process.ExitCode))" }
        $actual = (Get-Content -LiteralPath $stdout -Raw).Trim()
        if ($actual -cne $Version) { throw "$name version '$actual' differs from '$Version'" }
        if ((Get-Item -LiteralPath $stderr).Length -ne 0) { throw "$name wrote to stderr" }
        $hash = (Get-FileHash -LiteralPath (Join-Path $dir $name) -Algorithm SHA256).Hash
        Write-Output "$name $actual SHA256=$hash (system-only PATH)"
    }
    $project = Join-Path $work 'project'
    $agent = Join-Path $work 'private-home'
    New-Item -ItemType Directory -Path $project,$agent | Out-Null
    $env:QT_CODING_AGENT_DIR = $agent
    $env:QT_HOME = $agent
    $cases = @(
        @{ args = '--help'; expect = 'qt - desktop coding agent' }
        @{ args = 'serve --help'; expect = 'Usage: qt-cli serve' }
        @{ args = '--headless --help'; expect = 'Usage: qt-cli serve' }
    )
    # Never try a GUI launch on somebody's interactive desktop.
    if ((Get-Process -Id $PID).SessionId -eq 0) {
        $cases += @{ args = '--cwd . --no-extensions'; reject = $true }
    } else {
        Write-Output 'Skipping the noninteractive desktop rejection check outside Session 0'
    }
    foreach ($case in $cases) {
        $process = Start-Process -FilePath (Join-Path $dir 'qt.exe') -ArgumentList $case.args `
            -WorkingDirectory $project -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
        # Retain the process handle for ExitCode on Windows PowerShell 5.
        $null = $process.Handle
        if (!$process.WaitForExit(30000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "qt $($case.args) hung"
        }
        $process.WaitForExit()
        $output = [IO.File]::ReadAllText($stdout)
        $errors = [IO.File]::ReadAllText($stderr)
        if ($case.reject) {
            if ($process.ExitCode -ne 1 -or $errors -notlike '*interactive Windows desktop*qt-cli*' -or
                $errors -match 'panicked' -or $output) {
                throw "Expected a clean noninteractive desktop diagnostic. Exit $($process.ExitCode). $errors"
            }
        } elseif ($process.ExitCode -ne 0 -or !$output.Contains($case.expect) -or $errors) {
            throw "qt $($case.args) failed. Exit $($process.ExitCode). $errors"
        }
        Write-Output "qt $($case.args) exit $($process.ExitCode)"
    }
    if (Get-ChildItem -LiteralPath $project,$agent -Force) {
        throw 'Startup checks unexpectedly created project or agent state'
    }
} finally {
    $env:Path = $oldPath
    $env:QT_HOME = $oldHome
    $env:QT_CODING_AGENT_DIR = $oldAgent
    $env:PI_OFFLINE = $oldOffline
    Remove-Item -LiteralPath $work -Recurse -Force
}
