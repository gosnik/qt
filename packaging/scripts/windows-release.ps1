# Invoked by build-windows.py under Windows PowerShell 5.1.
param(
    [Parameter(Mandatory=$true)][string]$VendorKey,
    [Parameter(Mandatory=$true)][string]$ToolKey
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = Join-Path $HOME 'qt-release'
$tools = "$base\t-$ToolKey\tools"
$vendor = "$base\v-$VendorKey\vendor"
$kit = Join-Path $HOME 'cc-build-tools'
$msvc = "$kit\release-msvc"
$llvm = (Get-ChildItem $kit -Directory -Filter 'llvm-mingw-*' |
    Sort-Object Name -Descending | Select-Object -First 1).FullName
$crt = "$kit\sdkroot\crt"
$sdk = "$kit\sdkroot\sdk"
$target = 'x86_64-pc-windows-msvc'
$env:Path = "$tools;$tools\cmake\data\bin;$msvc;$llvm\bin;$HOME\.cargo\bin;$env:Path"
$env:RUSTUP_TOOLCHAIN = (Get-ChildItem "$HOME\.rustup\toolchains" -Directory -Filter "*-$target" |
    Sort-Object Name -Descending | Select-Object -First 1).Name
if (!$env:RUSTUP_TOOLCHAIN) { throw "Install the $target Rust toolchain" }
$env:CARGO_HOME = "$base\cargo"
$env:CARGO_TARGET_DIR = "$base\out"
$env:LIB = "$crt\lib\x86_64;$sdk\lib\ucrt\x86_64;$sdk\lib\um\x86_64"
$env:INCLUDE = "$crt\include;$sdk\include\ucrt;$sdk\include\shared;$sdk\include\um;$sdk\include\winrt"
$env:CC = 'clang-cl'
$env:CXX = 'clang-cl'
$env:AR = 'llvm-lib'
$env:RC = 'llvm-rc'
$env:CFLAGS = "--no-default-config --target=$target"
$env:CXXFLAGS = $env:CFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
$env:LIBCLANG_PATH = $tools
$env:BINDGEN_EXTRA_CLANG_ARGS = "--target=$target " + (($env:INCLUDE.Split(';') | ForEach-Object { '-I"' + $_.Replace('\','/') + '"' }) -join ' ')
$env:QT_LLAMA_REQUIRE = '1'
$env:QT_LLAMA_GPU_BACKENDS = 'cpu'
$env:QT_LLAMA_BUILD_JOBS = '6'
$env:QT_LLAMA_CMAKE_GENERATOR = 'Ninja'
$archiver = "$llvm/bin/llvm-lib.exe".Replace('\', '/')
$env:QT_LLAMA_CMAKE_ARGS = "-DCMAKE_C_COMPILER_TARGET=$target -DCMAKE_CXX_COMPILER_TARGET=$target -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded -DCMAKE_POLICY_DEFAULT_CMP0091=NEW '-DCMAKE_AR=$archiver' -DGGML_CCACHE=OFF"
# Do not assume the recipient has the builder's CPU instruction extensions.
$env:QT_LLAMA_CMAKE_ARGS += " -DGGML_SSE42=OFF -DGGML_AVX=OFF -DGGML_AVX2=OFF -DGGML_BMI2=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF"

function Expand-CachedInput([string]$Name) {
    $dest = Join-Path $base $Name
    if (Test-Path "$dest\ready") { return }
    $pending = Join-Path $job $Name
    New-Item -ItemType Directory -Path $pending | Out-Null
    tar.exe -xf "$job\$Name.tgz" -C $pending
    if ($LASTEXITCODE) { throw "Unable to unpack $Name" }
    Set-Content "$pending\ready" 'ok'
    Move-Item -LiteralPath $pending -Destination $dest
}

$job = $PSScriptRoot
# Keep native build paths stable for Cargo and CMake. Never share a source
# directory with a developer checkout or an overlapping release job.
$lock = [System.IO.File]::Open("$base\build.lock", 'OpenOrCreate', 'ReadWrite', 'None')
try {
    Expand-CachedInput "v-$VendorKey"
    Expand-CachedInput "t-$ToolKey"
    New-Item -ItemType Directory -Path "$job\src" | Out-Null
    tar.exe -xf "$job\source.tgz" -C "$job\src"
    if ($LASTEXITCODE) { throw 'Unable to unpack source tree' }
    if (Test-Path "$base\src") {
        Move-Item -LiteralPath "$base\src" -Destination "$job\previous"
    }
    Move-Item -LiteralPath "$job\src" -Destination "$base\src"
    # A patch prepared during the previous build can have source timestamps
    # older than that build's fingerprints. Recompile workspace crates from
    # this archive even when Cargo considers the previous artifacts fresh.
    # The third-party vendor and native tool caches remain untouched.
    $stamp = [DateTime]::UtcNow
    Get-ChildItem -LiteralPath "$base\src\crates" -Recurse -File | ForEach-Object {
        $_.LastWriteTimeUtc = $stamp
    }
    New-Item -ItemType Directory -Force $env:CARGO_HOME | Out-Null
@"
[source.crates-io]
replace-with = "locked"
[source.locked]
directory = '$vendor'
"@ | Set-Content -Encoding ASCII "$env:CARGO_HOME\config.toml"
    Set-Location "$base\src"
    Write-Output "Building both executables with $env:RUSTUP_TOOLCHAIN. Cargo may take several minutes to verify vendored dependencies."
    cargo build --frozen --release --target $target -p qt-app -p qt-cli
    if ($LASTEXITCODE) { exit $LASTEXITCODE }

    $version = (Select-String -Path Cargo.toml -Pattern '^version = "([0-9A-Za-z.+-]+)"$' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    $stem = "qt-$version-$target"
    $stage = New-Item -ItemType Directory -Path "$job\$stem"
    $bin = "$env:CARGO_TARGET_DIR\$target\release"
    Copy-Item "$bin\qt.exe","$bin\qt-cli.exe","packaging\icons\qt.ico" -Destination $stage
    Copy-Item "$job\START-HERE.txt","$job\novels.md","$job\THIRD-PARTY-NOTICES.txt" -Destination $stage

    # Check imports explicitly. A successful launch on a developer machine
    # alone might have picked up a globally installed VC++ redistributable.
    foreach ($name in 'qt.exe','qt-cli.exe') {
        $headers = & "$llvm\bin\llvm-objdump.exe" -p "$stage\$name"
        if ($LASTEXITCODE) { throw "Could not inspect $name" }
        # LLVM prints "DLL name" (lowercase n) for the export table's own name.
        $imports = $headers | Select-String -CaseSensitive 'DLL Name:\s+(\S+)'
        if (!$imports) { throw "No PE imports found in $name" }
        foreach ($match in $imports) {
            $dll = $match.Matches[0].Groups[1].Value
            if ($dll -match '^(api|ext)-ms-') { continue }
            if ($dll -match '^(msvcp|vcruntime|concrt|vcomp)\d+' -or
                !(Test-Path -LiteralPath "$env:SystemRoot\System32\$dll")) {
                throw "$name needs an unbundled runtime library: $dll"
            }
        }
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    # Windows PowerShell's .NET Framework can emit backslashes from
    # CreateFromDirectory. Write portable ZIP entry names explicitly.
    Add-Type -AssemblyName System.IO.Compression
    $zip = [IO.Compression.ZipFile]::Open("$job\release.zip", 'Create')
    try {
        foreach ($file in Get-ChildItem -LiteralPath $stage.FullName -File) {
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $file.FullName, "$stem/$($file.Name)", 'Optimal') | Out-Null
        }
    } finally {
        $zip.Dispose()
    }
    [IO.Compression.ZipFile]::ExtractToDirectory("$job\release.zip", "$job\verify")
    Set-Location "$job\verify\$stem"
    & "$job\check-windows-runtime.ps1" -BinDirectory "$job\verify\$stem" -Version $version
    # Publish the receipt last. A partial ZIP must not be retrievable after
    # an SSH interruption, even if the file is already visible.
    $hash = (Get-FileHash -LiteralPath "$job\release.zip" -Algorithm SHA256).Hash
    Set-Content -LiteralPath "$job\verified.tmp" -Value $hash -Encoding ASCII
    Move-Item -LiteralPath "$job\verified.tmp" -Destination "$job\verified.sha256"
    Write-Output "Verified $stem extracted from the release archive."
} finally {
    $lock.Dispose()
}
