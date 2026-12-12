import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));

function resolve(platform) {
  const output = execFileSync('./node_modules/.bin/expo-modules-autolinking', [
    'resolve', '--platform', platform, '--json',
  ], { cwd: root });
  const matches = JSON.parse(output).modules.filter(m => m.packageName === 'notatnik-core');
  assert.equal(matches.length, 1, `Expected one notatnik-core module on ${platform}`);
  return matches[0];
}

const android = resolve('android');
assert.equal(android.projects[0].modules[0].classifier, 'pl.notatnik.core.NotatnikCoreModule');
const apple = resolve('apple');
assert.equal(apple.pods[0].podName, 'NotatnikCore');
assert.equal(apple.swiftModuleNames[0], 'NotatnikCore');
assert.equal(apple.modules[0].class, 'NotatnikCoreModule');
