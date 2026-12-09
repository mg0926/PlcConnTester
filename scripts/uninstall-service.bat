@echo off
setlocal
REM PlcConnTester Windows Service 중지 및 등록 제거 래퍼 (관리자 권한 필요)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0manage-service.ps1" -Action uninstall %*
exit /b %ERRORLEVEL%
