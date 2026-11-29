import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, statSync, writeFileSync, copyFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const config = JSON.parse(readFileSync(join(root, 'scraper/src/provider.json'), 'utf8'));
const tools = process.env.WASM_TOOLS || 'wasm-tools';
const target = 'wasm32-unknown-unknown';
const core = join(root, 'target', target, 'release', `${config.id.replace(/-/g, '_')}_provider.wasm`);
const embedded = join(tmpdir(), `${config.id}-embedded.wasm`);
const component = join(tmpdir(), `${config.id}-component.wasm`);

execFileSync('cargo', ['build', '--release', '--target', target], { cwd: root, stdio: 'inherit' });
execFileSync(tools, ['component', 'embed', '--world', 'provider', join(root, 'wit'), core, '-o', embedded], { stdio: 'inherit' });
execFileSync(tools, ['component', 'new', embedded, '-o', component], { stdio: 'inherit' });
execFileSync(tools, ['validate', component], { stdio: 'inherit' });

const wit = execFileSync(tools, ['component', 'wit', component], { encoding: 'utf8' });
const forbidden = ['wasi:http', 'wasi:sockets'];
const leaked = forbidden.filter(needle => wit.includes(needle));
if (leaked.length) throw new Error(`forbidden imports: ${leaked.join(', ')}`);

const output = join(root, 'scraper', `${config.id}.wasm`);
mkdirSync(join(root, 'scraper'), { recursive: true });
copyFileSync(component, output);
const size = statSync(output).size;
if (size > 500_000) throw new Error(`${config.id} is ${size} bytes, above the 500 KB budget`);
console.log(`${config.id}: ${size} bytes`);
console.log(wit.split('\n').slice(0, 8).join('\n'));
