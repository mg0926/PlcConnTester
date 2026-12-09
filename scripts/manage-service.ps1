#Requires -Version 5.1
<#
.SYNOPSIS
    PlcConnTester Rust 백엔드 Windows Service 현장 설치·시작·중지·재시작·상태·제거 스크립트.
.EXAMPLE
    .\scripts\manage-service.ps1 -Action install -StartType Auto -BindAddr "127.0.0.1:3001"
    .\scripts\manage-service.ps1 -Action status
    .\scripts\manage-service.ps1 -Action stop
    .\scripts\manage-service.ps1 -Action uninstall
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("install", "uninstall", "start", "stop", "restart", "status")]
    [string]$Action,

    [string]$ServiceName = "PlcConnTester",
    [string]$InstallDir = "C:\Program Files\PlcConnTester",
    [string]$BindAddr = "127.0.0.1:3001",
    [ValidateSet("auto", "demand")]
    [string]$StartType = "auto",
    [string]$Account = "NT AUTHORITY\LocalService",
    [string]$SourceExe = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

$Root = Split-Path -Parent $PSScriptRoot
$InstalledExe = Join-Path $InstallDir "plc-conn-tester-backend.exe"

if ($Action -ne "status" -and -not (Test-IsAdmin)) {
    throw "Windows Service '$Action' 작업은 관리자 권한 PowerShell에서 실행해야 합니다."
}

switch ($Action) {
    "install" {
        $CandidateExe = if ($SourceExe -ne "") {
            $SourceExe
        } elseif (Test-Path (Join-Path $Root "backend\target\release\plc-conn-tester-backend.exe")) {
            Join-Path $Root "backend\target\release\plc-conn-tester-backend.exe"
        } elseif (Test-Path (Join-Path $Root "src-tauri\binaries\plc-conn-tester-backend-x86_64-pc-windows-msvc.exe")) {
            Join-Path $Root "src-tauri\binaries\plc-conn-tester-backend-x86_64-pc-windows-msvc.exe"
        } elseif (Test-Path $InstalledExe) {
            $InstalledExe
        } else {
            throw "백엔드 실행 파일(plc-conn-tester-backend.exe)을 찾을 수 없습니다. 먼저 cargo build --release --manifest-path backend/Cargo.toml을 실행하거나 -SourceExe를 지정하세요."
        }

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir "configs") | Out-Null

        if ((Resolve-Path $CandidateExe).Path -ne $InstalledExe) {
            Copy-Item -Path $CandidateExe -Destination $InstalledExe -Force
        }

        # 웹 SPA 정적 파일이 빌드되어 있으면 실행 파일 옆 frontend\dist로 함께 배치
        $DistSrc = Join-Path $Root "frontend\dist"
        if (Test-Path $DistSrc) {
            $DistDst = Join-Path $InstallDir "frontend\dist"
            New-Item -ItemType Directory -Force -Path $DistDst | Out-Null
            Copy-Item -Path (Join-Path $DistSrc "*") -Destination $DistDst -Recurse -Force
        }

        # configs 폴더만 서비스 계정에 수정 권한 부여 (최소 권한 원칙)
        $ConfigsDir = Join-Path $InstallDir "configs"
        if ($Account -notmatch "LocalSystem") {
            & icacls.exe $ConfigsDir /grant "${Account}:(OI)(CI)M" /T /Q | Out-Null
        }

        & $InstalledExe service install --name $ServiceName --start $StartType --account $Account --bind $BindAddr
        if ($LASTEXITCODE -ne 0) { throw "서비스 등록 실패 (exit=$LASTEXITCODE)" }

        & $InstalledExe service start --name $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "서비스 시작 실패 (exit=$LASTEXITCODE)" }

        Write-Host "헬스 체크 확인 중: http://$BindAddr/api/health" -ForegroundColor Cyan
        $health = Invoke-RestMethod -Uri "http://$BindAddr/api/health" -TimeoutSec 5
        Write-Host "서비스 설치 및 가동 성공: status=$($health.status), service=$($health.service)" -ForegroundColor Green
    }

    "start" {
        if (-not (Test-Path $InstalledExe)) { throw "설치된 백엔드 실행 파일이 없습니다: $InstalledExe" }
        & $InstalledExe service start --name $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "서비스 시작 실패 (exit=$LASTEXITCODE)" }
    }

    "stop" {
        if (-not (Test-Path $InstalledExe)) {
            & sc.exe stop $ServiceName
        } else {
            & $InstalledExe service stop --name $ServiceName
        }
        if ($LASTEXITCODE -ne 0) { throw "서비스 중지 실패 (exit=$LASTEXITCODE)" }
    }

    "restart" {
        if (-not (Test-Path $InstalledExe)) { throw "설치된 백엔드 실행 파일이 없습니다: $InstalledExe" }
        & $InstalledExe service stop --name $ServiceName
        & $InstalledExe service start --name $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "서비스 재시작 실패 (exit=$LASTEXITCODE)" }
    }

    "status" {
        if (Test-Path $InstalledExe) {
            & $InstalledExe service status --name $ServiceName
        } else {
            & sc.exe queryex $ServiceName
        }
    }

    "uninstall" {
        if (Test-Path $InstalledExe) {
            & $InstalledExe service uninstall --name $ServiceName
            if ($LASTEXITCODE -ne 0) { throw "서비스 제거 실패 (exit=$LASTEXITCODE)" }
        } else {
            & sc.exe stop $ServiceName | Out-Null
            & sc.exe delete $ServiceName
            if ($LASTEXITCODE -ne 0) { throw "sc.exe delete 실패 (exit=$LASTEXITCODE)" }
        }
    }
}
