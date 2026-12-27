import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
const execFileAsync = promisify(execFile);

test('wepost.mjs executes .wepost request, supports --var, negative status assert & redacts URL', async () => {
  const server = http.createServer((req, res) => {
    if (req.url.startsWith('/ok')) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, echo: req.headers['x-test'] || '' }));
    } else {
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'not found' }));
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'wepost-cli-test-'));

  try {
    fs.writeFileSync(
      path.join(tmpDir, '01_ok.wepost'),
      `meta {
  name: Health Check
}
get {
  url: http://127.0.0.1:${port}/ok?api_key=super-secret-123
}
headers {
  X-Test: {{token}}
}
assert {
  res.status: eq 200
  res.body.ok: eq true
}
`,
      'utf8'
    );
    fs.writeFileSync(
      path.join(tmpDir, '02_not_found.wepost'),
      `meta {
  name: Expected 404 Negative Test
}
get {
  url: http://127.0.0.1:${port}/missing
}
assert {
  res.status: eq 404
}
`,
      'utf8'
    );

    const outPath = path.join(tmpDir, 'nested', 'report.json');
    await execFileAsync(
      process.execPath,
      [
        path.resolve('cli/wepost.mjs'),
        'run',
        '--workspace',
        tmpDir,
        '--var',
        'token=hello-ci',
        '--reporter',
        'json',
        '--output',
        outPath,
      ],
      { encoding: 'utf8' }
    );

    const report = JSON.parse(fs.readFileSync(outPath, 'utf8'));
    assert.equal(report.summary.total, 2);
    assert.equal(report.summary.passed, 2);
    assert.equal(report.summary.failed, 0);
    assert.ok(report.results[0].url.includes('REDACTED') || report.results[0].url.includes('%7B%7BREDACTED%7D%7D'));
    assert.ok(!report.results[0].url.includes('super-secret-123'));
  } finally {
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
