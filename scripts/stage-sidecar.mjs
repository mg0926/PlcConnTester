// Builds (if needed) and stages the Rust backend binary as a Tauri v2 sidecar
// at src-tauri/binaries/plc-conn-tester-backend-<target-triple>[.exe].
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const isWindows = process.platform === 'win32';
const ext = isWindows ? '.exe' : '';

function detectTargetTriple() {
  if (process.env.TAURI_ENV_TARGET_TRIPLE) {
    return process.env.TAURI_ENV_TARGET_TRIPLE.trim();
  }
  const out = execFileSync('rustc', ['--print', 'host-tuple'], { encoding: 'utf8' }).trim();
  if (!out) throw new Error('rustc --print host-tuple에서 대상 트리플을 확인할 수 없습니다.');
  return out;
}

const triple = detectTargetTriple();
const releaseMode = !process.argv.includes('--debug');
const profileDir = releaseMode ? 'release' : 'debug';
const cargoTargetDir = process.env.CARGO_TARGET_DIR || join(root, 'backend', 'target');
const buildTarget = process.env.CARGO_BUILD_TARGET || '';
const sourceExe = join(cargoTargetDir, buildTarget, profileDir, `plc-conn-tester-backend${ext}`);

const forceBuild = process.argv.includes('--build') || !existsSync(sourceExe);
if (forceBuild) {
  const args = ['build', '--locked', '--manifest-path', join(root, 'backend', 'Cargo.toml')];
  if (releaseMode) args.push('--release');
  if (buildTarget) args.push('--target', buildTarget);
  console.log(`[stage-sidecar] Rust 백엔드 빌드 중 (${profileDir})...`);
  execFileSync('cargo', args, { cwd: root, stdio: 'inherit' });
}

if (!existsSync(sourceExe)) {
  throw new Error(`백엔드 실행 파일을 찾을 수 없습니다: ${sourceExe}`);
}

const destDir = join(root, 'src-tauri', 'binaries');
mkdirSync(destDir, { recursive: true });
const destExe = join(destDir, `plc-conn-tester-backend-${triple}${ext}`);

const needsCopy =
  !existsSync(destExe) ||
  statSync(sourceExe).mtimeMs > statSync(destExe).mtimeMs ||
  statSync(sourceExe).size !== statSync(destExe).size;

if (needsCopy) {
  copyFileSync(sourceExe, destExe);
  console.log(`[stage-sidecar] 사이드카 스테이징 완료: ${destExe}`);
} else {
  console.log(`[stage-sidecar] 최신 사이드카가 이미 준비되어 있습니다: ${destExe}`);
}
