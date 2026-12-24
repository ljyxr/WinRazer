@echo off
REM WinRazer build helper for this machine (GNU toolchain + LLVM MinGW binutils).
setlocal
set "PATH=C:\Users\Admin\.cargo\bin;C:\Users\Admin\AppData\Local\Microsoft\WinGet\Packages\MartinStorsjo.LLVM-MinGW.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\llvm-mingw-20261215-ucrt-x86_64\bin;%PATH%"
set "LIBRARY_PATH=C:\Users\Admin\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
cd /d "%~dp0"
cargo %*
endlocal
