#Requires -Version 5.1
<#
.SYNOPSIS
    PlcConnTester 현장 배포용 오프라인 MSI 패키지 빌드 스크립트 (OPS-BUILD).
.DESCRIPTION
    1. Rust 백엔드(Release) 빌드 및 Tauri 사이드카 스테이징
    2. 프론트엔드 타입·호스트 경계 검사 및 정적 SPA 빌드
    3. Fixed Version WebView2 런타임(.cab 자동 압축해제 또는 폴더 검증) 감지
    4. Fixed Version WebView2 동봉(존재 시) 또는 표준 Tauri MSI 패키징 수행
#>
[CmdletBinding()]
param(
    [string]$FixedWebView2Path = "src-tauri\webview2-fixed",
    [string]$CabPath = "",
    [switch]$RequireFixedWebView2,
    [switch]$SkipChecks
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $Toolchain = "+stable-x86_64-pc-windows-msvc"
    $ResolvedFixedDir = if ([System.IO.Path]::IsPathRooted($FixedWebView2Path)) {
        $FixedWebView2Path
    } else {
        Join-Path $Root $FixedWebView2Path
    }

    if ($CabPath -ne "") {
        if (-not (Test-Path $CabPath)) {
            throw "지정한 WebView2 Fixed Version .cab 파일을 찾을 수 없습니다: $CabPath"
        }
        Write-Host "[1/4] Fixed Version WebView2 .cab 압축 해제 중 -> $ResolvedFixedDir" -ForegroundColor Cyan
        New-Item -ItemType Directory -Force -Path $ResolvedFixedDir | Out-Null
        & expand.exe $CabPath -F:* $ResolvedFixedDir
        if ($LASTEXITCODE -ne 0) {
            throw "expand.exe 압축 해제 실패 (exit=$LASTEXITCODE)"
        }
        # .cab 내부에 버전 하위 디렉터리가 1개만 생성된 경우 내부 파일을 상위로 평탄화
        if (-not (Test-Path (Join-Path $ResolvedFixedDir "msedgewebview2.exe"))) {
            $nested = Get-ChildItem -Path $ResolvedFixedDir -Directory | Where-Object {
                Test-Path (Join-Path $_.FullName "msedgewebview2.exe")
            } | Select-Object -First 1
            if ($null -ne $nested) {
                Get-ChildItem -Path $nested.FullName -Force | Move-Item -Destination $ResolvedFixedDir -Force
                Remove-Item -Path $nested.FullName -Force -Recurse
            }
        }
    }

    $HasFixedRuntime = Test-Path (Join-Path $ResolvedFixedDir "msedgewebview2.exe")
    if ($RequireFixedWebView2 -and -not $HasFixedRuntime) {
        throw "Fixed Version WebView2 런타임(msedgewebview2.exe)이 없습니다: $ResolvedFixedDir`nMicrosoft 공식 사이트에서 x64 Fixed Version .cab을 받아 -CabPath 옵션으로 지정하거나 docs/DEV_SETUP.md 안내를 따르세요."
    }

    Write-Host "[2/4] Rust 백엔드 릴리스 빌드 및 사이드카 스테이징" -ForegroundColor Cyan
    & cargo $Toolchain build --release --locked --manifest-path backend/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw "백엔드 릴리스 빌드 실패" }
    & node scripts/stage-sidecar.mjs --build
    if ($LASTEXITCODE -ne 0) { throw "사이드카 스테이징 실패" }

    if (-not $SkipChecks) {
        Write-Host "[3/4] 프론트엔드 검사 및 양쪽 Rust Clippy 검증" -ForegroundColor Cyan
        & npm --prefix frontend run check
        if ($LASTEXITCODE -ne 0) { throw "프론트엔드 check 실패" }
        foreach ($manifest in @("backend/Cargo.toml", "src-tauri/Cargo.toml")) {
            & cargo $Toolchain clippy --locked --manifest-path $manifest --all-targets -- -D warnings
            if ($LASTEXITCODE -ne 0) { throw "clippy 실패: $manifest" }
        }
    }

    Write-Host "[4/4] Tauri v2 MSI 패키징 실행" -ForegroundColor Cyan
    if ($HasFixedRuntime) {
        Write-Host "  -> Fixed Version WebView2 오프라인 런타임 동봉 모드 ($ResolvedFixedDir)" -ForegroundColor Green
        $OverlayConfig = @{
            bundle = @{
                windows = @{
                    webviewInstallMode = @{
                        type = "fixedRuntime"
                        path = $ResolvedFixedDir
                    }
                }
            }
        } | ConvertTo-Json -Depth 6 -Compress
        & cargo $Toolchain tauri build --config $OverlayConfig
    } else {
        Write-Host "  -> 표준 MSI 모드 (Fixed WebView2 미감지: 오프라인 동봉이 필요하면 docs/DEV_SETUP.md 참조)" -ForegroundColor Yellow
        & cargo $Toolchain tauri build
    }
    if ($LASTEXITCODE -ne 0) { throw "Tauri MSI 빌드 실패" }

    Write-Host "릴리스 패키징 완료: src-tauri\target\release\bundle\msi\" -ForegroundColor Green
} finally {
    Pop-Location
}
