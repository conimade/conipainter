param(
    [string]$Abi = "arm64-v8a"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { $cargo = "cargo" }

$ndkRoot = $env:ANDROID_NDK_HOME
if (-not $ndkRoot -or -not (Test-Path $ndkRoot)) {
    $sdk = $env:ANDROID_HOME
    if (-not $sdk) { $sdk = "D:\soft\Android\Sdk" }
    $ndkBase = Join-Path $sdk "ndk"
    if (-not (Test-Path $ndkBase)) { throw "Android NDK not found. Set ANDROID_NDK_HOME." }
    $latest = Get-ChildItem $ndkBase -Directory | Sort-Object Name -Descending | Select-Object -First 1
    $ndkRoot = $latest.FullName
}
$hostTag = "windows-x86_64"
$bin = Join-Path $ndkRoot "toolchains\llvm\prebuilt\$hostTag\bin"
if (-not (Test-Path $bin)) {
    $hostTag = "linux-x86_64"
    $bin = Join-Path $ndkRoot "toolchains\llvm\prebuilt\$hostTag\bin"
}
$api = 29
switch ($Abi) {
    "arm64-v8a" { $triple = "aarch64-linux-android" }
    "x86_64"    { $triple = "x86_64-linux-android" }
    default { throw "Unsupported ABI: $Abi" }
}

$clang = Join-Path $bin "clang.exe"
if (-not (Test-Path $clang)) { $clang = Join-Path $bin "clang" }
$llvmAr = Join-Path $bin "llvm-ar.exe"
if (-not (Test-Path $llvmAr)) { $llvmAr = Join-Path $bin "llvm-ar" }
$clangCmd = Join-Path $bin "$triple$api-clang.cmd"

if (Test-Path $clangCmd) {
    # NDK wrapper sets sysroot/target/API exactly like ndk-build.
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = if ($triple -eq "aarch64-linux-android") { $clangCmd } else { $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER }
    if ($triple -eq "x86_64-linux-android") { $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $clangCmd }
}
# Direct clang with explicit --target works on every host without relying on .cmd execution.
$env:RUSTFLAGS = "-C debuginfo=0 -C link-arg=--target=$triple$api"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
$env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $clang
$env:CC_aarch64_linux_android = $clang
$env:AR_aarch64_linux_android = $llvmAr
$env:CC_x86_64_linux_android = $clang
$env:AR_x86_64_linux_android = $llvmAr
$env:CARGO_BUILD_JOBS = "1"

Push-Location $root
try {
    & $cargo build --release -j 1 --target $triple --manifest-path "core\Cargo.toml"
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$src = Join-Path $root "core\target\$triple\release\libconipainter_core.so"
$dstDir = Join-Path $root "app\src\main\jniLibs\$Abi"
New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
Copy-Item $src (Join-Path $dstDir "libconipainter_core.so") -Force
Write-Host "Installed $Abi libconipainter_core.so"
