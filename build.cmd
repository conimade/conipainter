@echo off
setlocal EnableExtensions

cd /d "%~dp0"

if not exist "gradlew.bat" (
  echo [build] gradlew.bat not found in %CD%
  exit /b 1
)

set "FAST=0"
if /I "%~1"=="--fast" set "FAST=1"
if /I "%~1"=="fast" set "FAST=1"

echo [build] ConiPainter APK build
echo [build] Working directory: %CD%

if "%FAST%"=="0" (
  echo [build] Cleaning Android build outputs...
  call "gradlew.bat" clean --console=plain
  if errorlevel 1 (
    echo [build] Gradle clean failed.
    exit /b 1
  )

  echo [build] Removing copied JNI libs and Rust target outputs...
  if exist "app\src\main\jniLibs" rmdir /s /q "app\src\main\jniLibs"
  if exist "core\target" rmdir /s /q "core\target"
  if exist "build" rmdir /s /q "build"
)

echo [build] Building Rust core + debug APK from source...
call "gradlew.bat" :app:assembleDebug --console=plain
if errorlevel 1 (
  echo [build] APK build failed.
  exit /b 1
)

set "APK=app\build\outputs\apk\debug\app-debug.apk"
if not exist "%APK%" (
  echo [build] Build finished but APK was not found: %APK%
  exit /b 1
)

for %%I in ("%APK%") do set "APK_FULL=%%~fI"
for %%I in ("%APK%") do set "APK_SIZE=%%~zI"

echo.
echo [build] Build succeeded:
echo         %APK_FULL%
echo         %APK_SIZE% bytes
echo.
echo Install with:
echo         adb install -r "%APK_FULL%"
exit /b 0
