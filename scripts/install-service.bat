@echo off
setlocal
REM PlcConnTester Windows Service 현장 설치 및 자동 시작 래퍼 (관리자 권한 필요)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0manage-service.ps1" -Action install %*
exit /b %ERRORLEVEL%
