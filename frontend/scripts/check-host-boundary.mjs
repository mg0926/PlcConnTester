// OPS-BUILD: static, side-effect and dynamic imports must all stay in the bridge.
import { readdir, readFile } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../src/', import.meta.url));
const bridge = join(root, 'lib', 'hostBridge.ts');
const nativeAccess = /['"`]@tauri-apps\/|__TAURI(?:_INTERNALS)?__|\b(?:window|globalThis)\.isTauri\b/;

async function check(directory) {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      await check(path);
    } else if (path !== bridge && /\.(?:svelte|[cm]?[jt]sx?)$/.test(entry.name)) {
      if (nativeAccess.test(await readFile(path, 'utf8'))) {
        console.error(`${relative(root, path)}: Tauri API는 IHostBridge에서만 접근할 수 있습니다.`);
        process.exitCode = 1;
      }
    }
  }
}

await check(root);
