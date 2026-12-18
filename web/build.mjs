// Builds the page as four readable files in dist/: index.html, styles.css, app.js and worker.js.
// Not minified, so the published files stay legible.
import { build } from 'esbuild';
import { copyFileSync, mkdirSync, readFileSync, statSync } from 'node:fs';

const common = { bundle: true, minify: false, target: 'es2021', legalComments: 'none', logLevel: 'warning', charset: 'utf8' };
mkdirSync('dist', { recursive: true });
await build({ ...common, entryPoints: ['src/app/worker.ts'], format: 'iife', outfile: 'dist/worker.js' });
await build({ ...common, entryPoints: ['src/app/main.tsx'], format: 'iife', jsx: 'automatic', jsxImportSource: 'preact', outfile: 'dist/app.js' });
copyFileSync('src/app/styles.css', 'dist/styles.css');
copyFileSync('src/app/index.html', 'dist/index.html');
for (const f of ['index.html', 'styles.css', 'app.js', 'worker.js']) console.log(f.padEnd(12), (statSync('dist/' + f).size / 1024).toFixed(0), 'KB');
void readFileSync;
