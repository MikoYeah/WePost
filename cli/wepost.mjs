#!/usr/bin/env node
/**
 * WePost CLI — Zero-dependency .wepost Collection & CI Test Runner (Node 20+)
 *
 * Usage:
 *   node cli/wepost.mjs run <workspace-or-dir> [--env <name>] [--data <file.csv|json>]
 *                         [--reporter text|json|junit] [--output <path>] [--timeout <ms>]
 */

import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const C = {
  reset: '\x1b[0m',
  bold: '\x1b[1m',
  dim: '\x1b[2m',
  green: '\x1b[32m',
  red: '\x1b[31m',
  yellow: '\x1b[33m',
  cyan: '\x1b[36m',
};

const HTTP_METHOD_BLOCKS = new Set(['get', 'post', 'put', 'delete', 'patch', 'head', 'options']);
const BRACE_AWARE_BLOCKS = new Set([
  'body:json',
  'body',
  'body:graphql',
  'body:graphql:vars',
  'script:post-response',
  'script:pre-request',
]);

function printHelp() {
  console.log(`
${C.bold}WePost CLI v0.1.1${C.reset} — Native .wepost Collection & CI Runner

${C.bold}Usage:${C.reset}
  wepost run <dir> [options]

${C.bold}Options:${C.reset}
  --env <name>          Environment name in <dir>/environments/<name>.wepost
  --data <file>         CSV or JSON array file for data-driven iterations
  --reporter <type>     Output format: text (default), json, junit
  --output <path>       Write JSON or JUnit XML report to file
  --timeout <ms>        Request timeout in ms (default: 30000)
  -h, --help            Show help
`);
}

function parseArgs(argv) {
  const args = { cmd: '', target: '', env: '', data: '', reporter: 'text', output: '', timeout: 30000, vars: {} };
  const rest = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '-h' || a === '--help') {
      args.help = true;
    } else if (a === '--workspace') {
      args.target = argv[++i] || '';
    } else if (a === '--env') {
      args.env = argv[++i] || '';
    } else if (a === '--var') {
      const pair = argv[++i] || '';
      const eq = pair.indexOf('=');
      if (eq > 0) args.vars[pair.slice(0, eq).trim()] = pair.slice(eq + 1);
    } else if (a === '--data') {
      args.data = argv[++i] || '';
    } else if (a === '--reporter') {
      args.reporter = argv[++i] || 'text';
    } else if (a === '--output') {
      args.output = argv[++i] || '';
    } else if (a === '--timeout') {
      const n = Number(argv[++i]);
      if (!Number.isFinite(n) || n <= 0) {
        throw new Error('Invalid --timeout value; expected positive integer milliseconds');
      }
      args.timeout = n;
    } else {
      rest.push(a);
    }
  }
  args.cmd = rest[0] || '';
  if (!args.target) args.target = rest[1] || '.';
  return args;
}

function redactUrlForReport(rawUrl) {
  try {
    const u = new URL(rawUrl);
    if (u.password) u.password = 'REDACTED';
    for (const [k] of [...u.searchParams.entries()]) {
      if (/token|secret|key|pass|auth|sig/i.test(k)) {
        u.searchParams.set(k, '{{REDACTED}}');
      }
    }
    return u.toString();
  } catch {
    return rawUrl;
  }
}

function resolveTemplate(str, vars) {
  return String(str || '').replace(/\{\{([^}]+)\}\}/g, (match, rawKey) => {
    const k = rawKey.trim();
    return Object.prototype.hasOwnProperty.call(vars, k) ? String(vars[k]) : match;
  });
}

function appendQueryParams(rawUrl, params, vars) {
  if (!Array.isArray(params) || params.length === 0) return rawUrl;
  const resolved = [];
  for (const [k, v] of params) {
    const rk = resolveTemplate(k, vars);
    if (!rk) continue;
    resolved.push([rk, resolveTemplate(v, vars)]);
  }
  if (resolved.length === 0) return rawUrl;
  try {
    const u = new URL(rawUrl);
    for (const [k, v] of resolved) {
      u.searchParams.append(k, v);
    }
    return u.toString();
  } catch {
    const sp = new URLSearchParams();
    for (const [k, v] of resolved) sp.append(k, v);
    return `${rawUrl}${rawUrl.includes('?') ? '&' : '?'}${sp.toString()}`;
  }
}

function scanBracesInLine(line, state, supportSingleQuotes) {
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (state.inQuote) {
      if (state.escaped) {
        state.escaped = false;
      } else if (ch === '\\') {
        state.escaped = true;
      } else if (ch === state.inQuote) {
        state.inQuote = null;
      }
      continue;
    }
    if (ch === '"' || (supportSingleQuotes && ch === "'")) {
      state.inQuote = ch;
    } else if (ch === '{') {
      state.depth++;
    } else if (ch === '}') {
      state.depth--;
    }
  }
}

function parseWePostFile(content, filePath) {
  const req = {
    filePath,
    name: path.basename(filePath, '.wepost'),
    method: 'GET',
    url: '',
    params: [],
    headers: [],
    formParams: [],
    bodyType: 'none',
    body: '',
    graphqlQuery: '',
    graphqlVariables: '',
    auth: { type: 'none' },
    assertions: [],
    postScript: '',
  };

  let block = null;
  let lines = [];
  let braceState = { depth: 0, inQuote: null, escaped: false };

  const parseKv = (arr, target) => {
    for (const raw of arr) {
      const t = raw.trim();
      if (!t || t.startsWith('~')) continue;
      const idx = t.indexOf(':');
      if (idx === -1) continue;
      target.push([t.slice(0, idx).trim(), t.slice(idx + 1).trim()]);
    }
  };

  const flush = (b, arr) => {
    const unindent = () => arr.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    if (b === 'meta') {
      for (const l of arr) {
        const idx = l.indexOf(':');
        if (idx !== -1 && l.slice(0, idx).trim() === 'name') req.name = l.slice(idx + 1).trim();
      }
    } else if (HTTP_METHOD_BLOCKS.has(b)) {
      req.method = b.toUpperCase();
      for (const l of arr) {
        const idx = l.indexOf(':');
        if (idx !== -1 && l.slice(0, idx).trim() === 'url') req.url = l.slice(idx + 1).trim();
      }
    } else if (b === 'params') {
      parseKv(arr, req.params);
    } else if (b === 'headers') {
      parseKv(arr, req.headers);
    } else if (b === 'body:form-urlencoded') {
      req.bodyType = 'form';
      parseKv(arr, req.formParams);
    } else if (b === 'body:json' || b === 'body') {
      req.bodyType = 'json';
      req.body = unindent();
    } else if (b === 'body:text') {
      req.bodyType = 'text';
      req.body = unindent();
    } else if (b === 'body:graphql') {
      req.bodyType = 'graphql';
      req.graphqlQuery = unindent();
    } else if (b === 'body:graphql:vars') {
      req.graphqlVariables = unindent();
    } else if (b === 'auth:bearer') {
      const pairs = [];
      parseKv(arr, pairs);
      req.auth = { type: 'bearer', token: Object.fromEntries(pairs).token || '' };
    } else if (b === 'auth:basic') {
      const pairs = [];
      parseKv(arr, pairs);
      const map = Object.fromEntries(pairs);
      req.auth = { type: 'basic', username: map.username || '', password: map.password || '' };
    } else if (b === 'auth:apikey') {
      const pairs = [];
      parseKv(arr, pairs);
      const map = Object.fromEntries(pairs);
      req.auth = { type: 'apikey', apiKeyName: map.key || 'X-API-Key', apiKeyValue: map.value || '', apiKeyIn: map.in || 'header' };
    } else if (b === 'assert') {
      for (const raw of arr) {
        const t = raw.trim();
        if (!t || t.startsWith('~')) continue;
        const idx = t.indexOf(':');
        if (idx === -1) continue;
        const expression = t.slice(0, idx).trim();
        const rhs = t.slice(idx + 1).trim();
        const sp = rhs.indexOf(' ');
        const operator = sp === -1 ? rhs : rhs.slice(0, sp).trim();
        const expected = sp === -1 ? '' : rhs.slice(sp + 1).trim();
        req.assertions.push({ expression, operator, expected });
      }
    } else if (b === 'script:post-response') {
      req.postScript = unindent();
    }
  };

  for (const line of content.split(/\r?\n/)) {
    if (block) {
      if (BRACE_AWARE_BLOCKS.has(block)) {
        const supportSingle = block.startsWith('script:');
        scanBracesInLine(line, braceState, supportSingle);
        if (braceState.depth <= 0 && !braceState.inQuote && line.trim() === '}') {
          flush(block, lines);
          block = null;
          lines = [];
          braceState = { depth: 0, inQuote: null, escaped: false };
        } else {
          lines.push(line);
        }
      } else if (line === '}') {
        flush(block, lines);
        block = null;
        lines = [];
      } else {
        lines.push(line);
      }
    } else {
      const t = line.trim();
      if (t.endsWith('{')) {
        block = t.slice(0, -1).trim().toLowerCase();
        lines = [];
        braceState = { depth: 1, inQuote: null, escaped: false };
      }
    }
  }
  return req;
}

function parseEnvFile(filePath) {
  const vars = {};
  if (!fs.existsSync(filePath)) return vars;
  let inVars = false;
  for (const line of fs.readFileSync(filePath, 'utf8').split(/\r?\n/)) {
    const t = line.trim();
    if (t === 'vars {') {
      inVars = true;
      continue;
    }
    if (inVars && t === '}') {
      inVars = false;
      continue;
    }
    if (inVars && t && !t.startsWith('~')) {
      const idx = t.indexOf(':');
      if (idx !== -1) vars[t.slice(0, idx).trim()] = t.slice(idx + 1).trim();
    }
  }
  return vars;
}

function walkWePostFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name.startsWith('.') || entry.name === 'environments' || entry.name === 'node_modules') continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walkWePostFiles(full));
    } else if (entry.name.endsWith('.wepost') && entry.name !== 'wepost.json') {
      out.push(full);
    }
  }
  return out;
}

/**
 * RFC 4180 compliant CSV parser supporting quoted fields, embedded commas,
 * escaped double quotes (`""`), and embedded newlines.
 */
function parseCsvRecords(input) {
  const text = input.replace(/^\uFEFF/, '');
  const rows = [];
  let row = [];
  let field = '';
  let inQuotes = false;
  let i = 0;

  while (i < text.length) {
    const ch = text[i];
    if (inQuotes) {
      if (ch === '"') {
        if (i + 1 < text.length && text[i + 1] === '"') {
          field += '"';
          i += 2;
        } else {
          inQuotes = false;
          i++;
        }
      } else {
        field += ch;
        i++;
      }
    } else if (ch === '"' && field.length === 0) {
      inQuotes = true;
      i++;
    } else if (ch === ',') {
      row.push(field);
      field = '';
      i++;
    } else if (ch === '\r') {
      row.push(field);
      field = '';
      if (row.some((cell) => cell !== '')) rows.push(row);
      row = [];
      i += text[i + 1] === '\n' ? 2 : 1;
    } else if (ch === '\n') {
      row.push(field);
      field = '';
      if (row.some((cell) => cell !== '')) rows.push(row);
      row = [];
      i++;
    } else {
      field += ch;
      i++;
    }
  }
  row.push(field);
  if (row.some((cell) => cell !== '')) rows.push(row);
  return rows;
}

function parseDataRows(filePath) {
  if (!filePath) return [{}];
  const raw = fs.readFileSync(filePath, 'utf8');
  const trimmed = raw.trim();
  if (trimmed.startsWith('[') || filePath.endsWith('.json')) {
    const arr = JSON.parse(trimmed);
    return Array.isArray(arr) && arr.length > 0 ? arr : [{}];
  }
  const records = parseCsvRecords(raw);
  if (records.length < 2) return [{}];
  const headers = records[0].map((s) => s.trim());
  return records.slice(1).map((cols) => {
    const rec = {};
    headers.forEach((h, idx) => {
      if (h) rec[h] = cols[idx] ?? '';
    });
    return rec;
  });
}

function getPathValue(root, expr) {
  const tokens = [];
  const regex = /[^.[\]]+|\[(\d+|"[^"]*"|'[^']*')\]/g;
  let m;
  while ((m = regex.exec(expr)) !== null) {
    tokens.push((m[1] ?? m[0]).replace(/^['"]|['"]$/g, ''));
  }
  let cur = root;
  for (const seg of tokens) {
    if (cur == null) return undefined;
    cur = Array.isArray(cur) && seg === 'length' ? cur.length : cur[seg];
  }
  return cur;
}

function evalAssertions(rules, res, vars) {
  let parsedBody = res.body;
  try {
    parsedBody = JSON.parse(res.body);
  } catch {
    // plain text
  }
  return rules.map((r) => {
    const expectedRaw = resolveTemplate(r.expected || '', vars);
    const expr = r.expression.trim();
    let actual;
    if (expr === 'res.status') actual = res.status;
    else if (expr === 'res.time' || expr === 'res.duration') actual = res.durationMs;
    else if (expr.startsWith('res.headers.')) {
      const k = expr.slice('res.headers.'.length).toLowerCase();
      actual = res.headers[k];
    } else if (expr.startsWith('res.body.')) actual = getPathValue(parsedBody, expr.slice('res.body.'.length));
    else if (expr === 'res.body') actual = parsedBody;
    else actual = getPathValue(parsedBody, expr);

    let passed = false;
    switch (r.operator) {
      case 'eq': passed = String(actual) === expectedRaw; break;
      case 'neq': passed = String(actual) !== expectedRaw; break;
      case 'gt': passed = Number(actual) > Number(expectedRaw); break;
      case 'gte': passed = Number(actual) >= Number(expectedRaw); break;
      case 'lt': passed = Number(actual) < Number(expectedRaw); break;
      case 'lte': passed = Number(actual) <= Number(expectedRaw); break;
      case 'contains': passed = String(actual ?? '').includes(expectedRaw); break;
      case 'notContains': passed = !String(actual ?? '').includes(expectedRaw); break;
      case 'matches': passed = new RegExp(expectedRaw).test(String(actual ?? '')); break;
      case 'isDefined': passed = actual !== undefined && actual !== null; break;
      case 'isUndefined': passed = actual === undefined || actual === null; break;
      case 'isNumber': passed = typeof actual === 'number'; break;
      case 'isString': passed = typeof actual === 'string'; break;
      case 'isBoolean': passed = typeof actual === 'boolean'; break;
      case 'isArray': passed = Array.isArray(actual); break;
      default: passed = String(actual) === expectedRaw;
    }
    return {
      name: `${expr} ${r.operator}${expectedRaw ? ` ${expectedRaw}` : ''}`,
      passed,
      error: passed ? undefined : `Actual ${JSON.stringify(actual)} failed ${r.operator} ${expectedRaw}`,
    };
  });
}

function buildJunitXml(results) {
  const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  const failures = results.filter((r) => !r.passed).length;
  const totalSec = (results.reduce((s, r) => s + r.durationMs, 0) / 1000).toFixed(3);
  const cases = results
    .map((r) => {
      const failTag = r.passed
        ? ''
        : `\n      <failure message="${esc(r.error || 'Assertion failed')}" />`;
      return `    <testcase classname="wepost" name="${esc(r.name)}" time="${(r.durationMs / 1000).toFixed(3)}">${failTag}\n    </testcase>`;
    })
    .join('\n');
  return `<?xml version="1.0" encoding="UTF-8"?>\n<testsuites>\n  <testsuite name="WePost CLI" tests="${results.length}" failures="${failures}" time="${totalSec}">\n${cases}\n  </testsuite>\n</testsuites>\n`;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.help || args.cmd !== 'run') {
    printHelp();
    process.exit(args.help ? 0 : 1);
  }

  const targetDir = path.resolve(args.target);
  const wepostFiles = walkWePostFiles(targetDir);
  if (wepostFiles.length === 0) {
    console.error(`${C.red}No .wepost request files found in ${targetDir}${C.reset}`);
    process.exit(1);
  }

  const baseEnv = args.env
    ? parseEnvFile(path.join(targetDir, 'environments', `${args.env}.wepost`))
    : {};
  const dataRows = parseDataRows(args.data);

  // When writing machine-readable JSON/JUnit to stdout (no --output), route human logs to stderr.
  const machineStdout = !args.output && (args.reporter === 'json' || args.reporter === 'junit');
  const logProgress = (msg) => {
    if (machineStdout) process.stderr.write(`${msg}\n`);
    else process.stdout.write(`${msg}\n`);
  };

  const allResults = [];
  logProgress(`${C.bold}WePost CLI${C.reset} · Running ${wepostFiles.length} request(s) × ${dataRows.length} iteration(s)\n`);

  // Inject CI secret overrides via WEPOST_VAR_* env vars and --var flags
  const ciEnvVars = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (k.startsWith('WEPOST_VAR_') && v !== undefined) {
      ciEnvVars[k.slice('WEPOST_VAR_'.length)] = v;
    }
  }
  const mergedBaseEnv = { ...baseEnv, ...ciEnvVars, ...args.vars };

  for (let iter = 0; iter < dataRows.length; iter++) {
    const vars = { ...mergedBaseEnv, ...dataRows[iter] };
    if (dataRows.length > 1) {
      logProgress(`${C.cyan}── Iteration #${iter + 1}${C.reset}`);
    }

    for (const file of wepostFiles) {
      const req = parseWePostFile(fs.readFileSync(file, 'utf8'), file);
      let url = resolveTemplate(req.url, vars);
      url = appendQueryParams(url, req.params, vars);
      const headers = {};
      for (const [k, v] of req.headers) headers[k] = resolveTemplate(v, vars);

      if (req.auth.type === 'bearer' && req.auth.token) {
        headers['Authorization'] = `Bearer ${resolveTemplate(req.auth.token, vars)}`;
      } else if (req.auth.type === 'basic') {
        const u = resolveTemplate(req.auth.username || '', vars);
        const p = resolveTemplate(req.auth.password || '', vars);
        headers['Authorization'] = `Basic ${Buffer.from(`${u}:${p}`).toString('base64')}`;
      } else if (req.auth.type === 'apikey' && req.auth.apiKeyName) {
        if (req.auth.apiKeyIn === 'query') {
          url = appendQueryParams(url, [[req.auth.apiKeyName, req.auth.apiKeyValue || '']], vars);
        } else {
          headers[req.auth.apiKeyName] = resolveTemplate(req.auth.apiKeyValue || '', vars);
        }
      }

      let body = undefined;
      if (req.method !== 'GET' && req.method !== 'HEAD') {
        if (req.bodyType === 'graphql' && req.graphqlQuery) {
          headers['Content-Type'] ||= 'application/json';
          const q = resolveTemplate(req.graphqlQuery, vars);
          let gVars;
          try {
            gVars = req.graphqlVariables ? JSON.parse(resolveTemplate(req.graphqlVariables, vars)) : undefined;
          } catch {
            gVars = undefined;
          }
          body = JSON.stringify(gVars ? { query: q, variables: gVars } : { query: q });
        } else if (req.bodyType === 'form' && req.formParams.length > 0) {
          headers['Content-Type'] ||= 'application/x-www-form-urlencoded';
          body = new URLSearchParams(
            req.formParams.map(([k, v]) => [resolveTemplate(k, vars), resolveTemplate(v, vars)])
          ).toString();
        } else if (req.body) {
          if (req.bodyType === 'json') headers['Content-Type'] ||= 'application/json';
          body = resolveTemplate(req.body, vars);
        }
      }

      const start = Date.now();
      try {
        const resp = await fetch(url, {
          method: req.method,
          headers,
          body,
          signal: AbortSignal.timeout(args.timeout),
        });
        const text = await resp.text();
        const durationMs = Date.now() - start;
        const respHeaders = {};
        resp.headers.forEach((v, k) => {
          respHeaders[k.toLowerCase()] = v;
        });

        const assertions = evalAssertions(
          req.assertions,
          { status: resp.status, durationMs, body: text, headers: respHeaders },
          vars
        );
        const failedAssertions = assertions.filter((a) => !a.passed);
        const hasExplicitStatusAssert = req.assertions.some((a) =>
          String(a.expression || '').trim().toLowerCase() === 'res.status'
        );
        const passed = hasExplicitStatusAssert
          ? failedAssertions.length === 0
          : resp.status < 400 && failedAssertions.length === 0;

        allResults.push({
          iteration: iter + 1,
          name: req.name,
          method: req.method,
          url: redactUrlForReport(url),
          status: resp.status,
          durationMs,
          assertions,
          passed,
          error: failedAssertions.map((a) => a.error).join('; ') || (!hasExplicitStatusAssert && resp.status >= 400 ? `HTTP ${resp.status}` : undefined),
        });

        const badge = passed ? `${C.green}PASS${C.reset}` : `${C.red}FAIL${C.reset}`;
        logProgress(`  ${badge}  ${C.bold}${req.method.padEnd(6)}${C.reset} ${req.name}  ${C.dim}[${resp.status} · ${durationMs}ms]${C.reset}`);
        for (const a of failedAssertions) {
          logProgress(`        ${C.red}✗ ${a.name} — ${a.error}${C.reset}`);
        }
      } catch (err) {
        const durationMs = Date.now() - start;
        allResults.push({
          iteration: iter + 1,
          name: req.name,
          method: req.method,
          url,
          durationMs,
          assertions: [],
          passed: false,
          error: String(err),
        });
        logProgress(`  ${C.red}ERR ${C.reset}  ${C.bold}${req.method.padEnd(6)}${C.reset} ${req.name}  ${C.red}${err}${C.reset}`);
      }
    }
  }

  const passedCount = allResults.filter((r) => r.passed).length;
  const failedCount = allResults.length - passedCount;
  logProgress(`\n${C.bold}Summary:${C.reset} ${C.green}${passedCount} passed${C.reset}, ${failedCount > 0 ? C.red : C.dim}${failedCount} failed${C.reset} (${allResults.length} total)`);

  if (args.output) {
    const outContent =
      args.reporter === 'junit'
        ? buildJunitXml(allResults)
        : JSON.stringify({ summary: { total: allResults.length, passed: passedCount, failed: failedCount }, results: allResults }, null, 2);
    const outDir = path.dirname(path.resolve(args.output));
    fs.mkdirSync(outDir, { recursive: true });
    fs.writeFileSync(args.output, outContent, 'utf8');
    logProgress(`${C.dim}Report written to ${args.output}${C.reset}`);
  } else if (args.reporter === 'json') {
    process.stdout.write(`${JSON.stringify(allResults, null, 2)}\n`);
  } else if (args.reporter === 'junit') {
    process.stdout.write(buildJunitXml(allResults));
  }

  process.exit(failedCount > 0 ? 1 : 0);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
