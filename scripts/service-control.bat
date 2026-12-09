@echo off
setlocal
REM 사용법: service-control.bat [start|stop|restart|status]
set ACTION=%~1
if "%ACTION%"=="" set ACTION=status
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0manage-service.ps1" -Action %ACTION%
exit /b %ERRORLEVEL%
