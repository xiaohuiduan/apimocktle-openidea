@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0zig-cc.ps1" %*
exit /b %ERRORLEVEL%
