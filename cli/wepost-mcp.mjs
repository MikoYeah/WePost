#!/usr/bin/env node
/**
 * WePost MCP Server (Model Context Protocol — stdio JSON-RPC 2.0, zero dependencies, Node 20+)
 *
 * Allows AI coding agents (Antigravity, Claude Code, Cursor, Codex, Gemini CLI) to inspect,
 * create, and execute `.wepost` API requests & declarative test assertions directly.
 *
 * Usage:
 *   node cli/wepost-mcp.mjs [--workspace /path/to/wepost-workspace]
 */

import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

let defaultWorkspace = path.resolve(process.cwd());
let liveUrl = process.env.WEPOST_MCP_URL || '';
const argv = process.argv.slice(2);
for (let i = 0; i < argv.length; i++) {
  if ((argv[i] === '--workspace' || argv[i] === '-w') && argv[i + 1]) {
    defaultWorkspace = path.resolve(argv[++i]);
  } else if (argv[i] === '--live') {
    if (argv[i + 1] && !argv[i + 1].startsWith('-')) {
      liveUrl = argv[++i];
    } else {
      liveUrl = 'http://127.0.0.1:4524';
    }
  }
}

function canonicalizeIfExists(targetPath) {
  const abs = path.resolve(targetPath);
  try {
    return fs.realpathSync(abs);
  } catch {
    return abs;
  }
}

const canonicalDefaultWorkspace = canonicalizeIfExists(defaultWorkspace);

const HTTP_METHOD_BLOCKS = new Set(['get', 'post', 'put', 'delete', 'patch', 'head', 'options']);
const BRACE_AWARE_BLOCKS = new Set([
  'body:json',
  'body',
  'body:graphql',
  'body:graphql:vars',
  'script:post-response',
  'script:pre-request',
]);

function isWithinRoot(root, candidate) {
  const rel = path.relative(root, candidate);
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function findDeepestExistingAncestor(targetPath) {
  let cur = path.resolve(targetPath);
  while (true) {
    if (fs.existsSync(cur)) return cur;
    const parent = path.dirname(cur);
    if (parent === cur) return cur;
    cur = parent;
  }
}

/**
 * Resolve a path relative to `baseDir` and enforce strict containment inside
 * `canonicalDefaultWorkspace` (including symlink resolution via `fs.realpathSync`).
 */
function assertContainedPath(baseDir, inputPath, label, { requireRelative = false } = {}) {
  if (typeof inputPath !== 'string' || inputPath.trim() === '') {
    throw new Error(`Invalid ${label}: path must be a non-empty string`);
  }
  if (inputPath.includes('\0')) {
    throw new Error(`Invalid ${label}: null byte not allowed`);
  }
  if (requireRelative && path.isAbsolute(inputPath)) {
    throw new Error(`Access denied: ${label} must be a relative path within the workspace`);
  }

  const resolved = path.resolve(baseDir, inputPath);
  if (!isWithinRoot(canonicalDefaultWorkspace, resolved)) {
    throw new Error(`Access denied: ${label} escapes workspace root`);
  }
  if (!isWithinRoot(baseDir, resolved)) {
    throw new Error(`Access denied: ${label} escapes workspace boundary`);
  }

  if (fs.existsSync(resolved)) {
    const real = fs.realpathSync(resolved);
    if (!isWithinRoot(canonicalDefaultWorkspace, real) || !isWithinRoot(baseDir, real)) {
      throw new Error(`Access denied: ${label} resolves outside workspace root`);
    }
    return real;
  }

  // For non-existent target (e.g. new file creation), verify canonical nearest existing ancestor
  const ancestor = findDeepestExistingAncestor(resolved);
  const realAncestor = canonicalizeIfExists(ancestor);
  if (!isWithinRoot(canonicalDefaultWorkspace, realAncestor)) {
    throw new Error(`Access denied: ${label} parent resolves outside workspace root`);
  }
  const tail = path.relative(ancestor, resolved);
  const canonicalCandidate = path.resolve(realAncestor, tail);
  if (!isWithinRoot(canonicalDefaultWorkspace, canonicalCandidate)) {
    throw new Error(`Access denied: ${label} escapes workspace root`);
  }
  return canonicalCandidate;
}

function resolveSafeWorkspace(workspaceArg) {
  if (!workspaceArg) return canonicalDefaultWorkspace;
  return assertContainedPath(canonicalDefaultWorkspace, workspaceArg, 'workspace');
}

function resolveSafeEnvPath(ws, envName) {
  if (typeof envName !== 'string' || envName.trim() === '') {
    throw new Error('Invalid env: environment name must be non-empty');
  }
  if (envName.includes('/') || envName.includes('\\') || envName.includes('..') || envName.includes('\0')) {
    throw new Error('Access denied: env name contains invalid path characters');
  }
  const envDir = path.resolve(ws, 'environments');
  const candidate = assertContainedPath(ws, path.join('environments', `${envName}.wepost`), 'env');
  const canonicalEnvDir = canonicalizeIfExists(envDir);
  if (!isWithinRoot(canonicalEnvDir, candidate)) {
    throw new Error('Access denied: env escapes environments directory');
  }
  return candidate;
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

function setHeaderCaseInsensitive(headers, key, value) {
  const lower = key.toLowerCase();
  for (const existing of Object.keys(headers)) {
    if (existing.toLowerCase() === lower) {
      delete headers[existing];
    }
  }
  headers[key] = value;
}

function hasHeaderCaseInsensitive(headers, key) {
  const lower = key.toLowerCase();
  return Object.keys(headers).some((k) => k.toLowerCase() === lower);
}

function walkWePostFiles(dir, rootBoundary = canonicalDefaultWorkspace) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name.startsWith('.') || entry.name === 'environments' || entry.name === 'node_modules') continue;
    const full = path.join(dir, entry.name);
    let real;
    try {
      real = fs.realpathSync(full);
    } catch {
      continue;
    }
    if (!isWithinRoot(rootBoundary, real)) continue;
    if (entry.isDirectory()) out.push(...walkWePostFiles(real, rootBoundary));
    else if (entry.name.endsWith('.wepost')) out.push(real);
  }
  return out;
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

function parseWePost(content, filePath) {
  const req = {
    file: filePath,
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
    docs: '',
  };

  let block = null;
  let lines = [];
  let braceState = { depth: 0, inQuote: null, escaped: false };

  const parseKv = (arr, target) => {
    for (const raw of arr) {
      const t = raw.trim();
      if (!t || t.startsWith('~')) continue;
      const idx = t.indexOf(':');
      if (idx !== -1) target.push([t.slice(0, idx).trim(), t.slice(idx + 1).trim()]);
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
    } else if (b === 'params') parseKv(arr, req.params);
    else if (b === 'headers') parseKv(arr, req.headers);
    else if (b === 'body:form-urlencoded') {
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
      const p = [];
      parseKv(arr, p);
      req.auth = { type: 'bearer', token: Object.fromEntries(p).token || '' };
    } else if (b === 'auth:basic') {
      const p = [];
      parseKv(arr, p);
      const m = Object.fromEntries(p);
      req.auth = { type: 'basic', username: m.username || '', password: m.password || '' };
    } else if (b === 'auth:apikey') {
      const p = [];
      parseKv(arr, p);
      const m = Object.fromEntries(p);
      req.auth = { type: 'apikey', apiKeyName: m.key || 'X-API-Key', apiKeyValue: m.value || '', apiKeyIn: m.in || 'header' };
    } else if (b === 'assert') {
      for (const raw of arr) {
        const t = raw.trim();
        if (!t || t.startsWith('~')) continue;
        const idx = t.indexOf(':');
        if (idx === -1) continue;
        const expression = t.slice(0, idx).trim();
        const rhs = t.slice(idx + 1).trim();
        const sp = rhs.indexOf(' ');
        req.assertions.push({
          expression,
          operator: sp === -1 ? rhs : rhs.slice(0, sp).trim(),
          expected: sp === -1 ? '' : rhs.slice(sp + 1).trim(),
        });
      }
    } else if (b === 'docs') {
      req.docs = unindent();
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
      } else lines.push(line);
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
    if (t === 'vars {') { inVars = true; continue; }
    if (inVars && t === '}') { inVars = false; continue; }
    if (inVars && t && !t.startsWith('~')) {
      const idx = t.indexOf(':');
      if (idx !== -1) vars[t.slice(0, idx).trim()] = t.slice(idx + 1).trim();
    }
  }
  return vars;
}

function getPathVal(root, expr) {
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

function runAssertions(rules, res, vars) {
  let parsed = res.body;
  try { parsed = JSON.parse(res.body); } catch { /* text */ }
  return rules.map((r) => {
    const expected = resolveTemplate(r.expected || '', vars);
    const expr = r.expression.trim();
    let actual;
    if (expr === 'res.status') actual = res.status;
    else if (expr === 'res.time' || expr === 'res.duration') actual = res.durationMs;
    else if (expr.startsWith('res.headers.')) actual = res.headers[expr.slice(12).toLowerCase()];
    else if (expr.startsWith('res.body.')) actual = getPathVal(parsed, expr.slice(9));
    else if (expr === 'res.body') actual = parsed;
    else actual = getPathVal(parsed, expr);

    let passed = false;
    switch (r.operator) {
      case 'eq': passed = String(actual) === expected; break;
      case 'neq': passed = String(actual) !== expected; break;
      case 'gt': passed = Number(actual) > Number(expected); break;
      case 'gte': passed = Number(actual) >= Number(expected); break;
      case 'lt': passed = Number(actual) < Number(expected); break;
      case 'lte': passed = Number(actual) <= Number(expected); break;
      case 'contains': passed = String(actual ?? '').includes(expected); break;
      case 'notContains': passed = !String(actual ?? '').includes(expected); break;
      case 'matches': passed = new RegExp(expected).test(String(actual ?? '')); break;
      case 'isDefined': passed = actual !== undefined && actual !== null; break;
      case 'isUndefined': passed = actual === undefined || actual === null; break;
      case 'isNumber': passed = typeof actual === 'number'; break;
      case 'isString': passed = typeof actual === 'string'; break;
      case 'isBoolean': passed = typeof actual === 'boolean'; break;
      case 'isArray': passed = Array.isArray(actual); break;
      default: passed = String(actual) === expected;
    }
    return { expression: expr, operator: r.operator, expected, actual, passed };
  });
}

const TOOLS = [
  {
    name: 'wepost_list_requests',
    description: 'List all .wepost API requests inside a WePost workspace directory.',
    inputSchema: {
      type: 'object',
      properties: {
        workspace: { type: 'string', description: 'Optional workspace directory path (must stay inside server workspace)' },
      },
    },
  },
  {
    name: 'wepost_get_request',
    description: 'Read full details (method, URL, headers, body, GraphQL, assertions, docs) of a .wepost request file.',
    inputSchema: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Relative or absolute path inside the workspace to the .wepost request file' },
        workspace: { type: 'string' },
      },
      required: ['file'],
    },
  },
  {
    name: 'wepost_list_environments',
    description: 'List available environments and their variable names in the WePost workspace.',
    inputSchema: {
      type: 'object',
      properties: {
        workspace: { type: 'string' },
      },
    },
  },
  {
    name: 'wepost_run_request',
    description: 'Execute a .wepost request file (or ad-hoc HTTP/GraphQL request) with optional environment variables and declarative assertions.',
    inputSchema: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Path to .wepost request file inside the workspace (omit for ad-hoc request)' },
        workspace: { type: 'string' },
        env: { type: 'string', description: 'Environment name (file in environments/<name>.wepost)' },
        method: { type: 'string', description: 'HTTP method for ad-hoc request' },
        url: { type: 'string', description: 'URL for ad-hoc request' },
        headers: { type: 'object', description: 'Optional header overrides (take precedence over file headers)' },
        body: { type: 'string', description: 'Optional request body for ad-hoc request' },
      },
    },
  },
  {
    name: 'wepost_create_request',
    description: 'Create or update a .wepost request file inside the workspace directory.',
    inputSchema: {
      type: 'object',
      properties: {
        workspace: { type: 'string' },
        relativePath: { type: 'string', description: 'Target relative path ending in .wepost (e.g. Users/GetUser.wepost)' },
        name: { type: 'string' },
        method: { type: 'string', description: 'GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS' },
        url: { type: 'string' },
        headers: { type: 'object' },
        body: { type: 'string' },
        assertions: {
          type: 'array',
          items: {
            type: 'object',
            properties: {
              expression: { type: 'string' },
              operator: { type: 'string' },
              expected: { type: 'string' },
            },
            required: ['expression', 'operator'],
          },
        },
      },
      required: ['relativePath', 'name', 'method', 'url'],
    },
  },
];

async function handleToolCall(name, args = {}) {
  const ws = resolveSafeWorkspace(args.workspace);

  if (name === 'wepost_list_requests') {
    const files = walkWePostFiles(ws, ws);
    const items = files.map((f) => {
      const parsed = parseWePost(fs.readFileSync(f, 'utf8'), f);
      return {
        file: path.relative(ws, f),
        name: parsed.name,
        method: parsed.method,
        url: parsed.url,
        bodyType: parsed.bodyType,
        assertions: parsed.assertions.length,
      };
    });
    return { workspace: ws, count: items.length, requests: items };
  }

  if (name === 'wepost_get_request') {
    const full = assertContainedPath(ws, args.file, 'file');
    if (!fs.existsSync(full)) throw new Error(`File not found: ${path.relative(ws, full)}`);
    return parseWePost(fs.readFileSync(full, 'utf8'), path.relative(ws, full));
  }

  if (name === 'wepost_list_environments') {
    const envDir = path.join(ws, 'environments');
    if (!fs.existsSync(envDir)) return { workspace: ws, environments: [] };
    const safeEnvDir = assertContainedPath(ws, 'environments', 'environments');
    const envs = fs
      .readdirSync(safeEnvDir)
      .filter((f) => f.endsWith('.wepost'))
      .map((f) => {
        const envFile = assertContainedPath(safeEnvDir, f, 'env');
        const vars = parseEnvFile(envFile);
        return { name: path.basename(f, '.wepost'), keys: Object.keys(vars) };
      });
    return { workspace: ws, environments: envs };
  }

  if (name === 'wepost_run_request') {
    const vars = args.env ? parseEnvFile(resolveSafeEnvPath(ws, args.env)) : {};
    let method = (args.method || 'GET').toUpperCase();
    let url = args.url || '';
    const headers = {};
    let body = args.body;
    let assertions = [];

    if (args.file) {
      const full = assertContainedPath(ws, args.file, 'file');
      if (!fs.existsSync(full)) throw new Error(`File not found: ${path.relative(ws, full)}`);
      const req = parseWePost(fs.readFileSync(full, 'utf8'), full);
      method = req.method;
      url = resolveTemplate(req.url, vars);
      url = appendQueryParams(url, req.params, vars);

      for (const [k, v] of req.headers) {
        setHeaderCaseInsensitive(headers, k, resolveTemplate(v, vars));
      }

      if (req.auth.type === 'bearer' && req.auth.token) {
        if (!hasHeaderCaseInsensitive(headers, 'Authorization')) {
          setHeaderCaseInsensitive(headers, 'Authorization', `Bearer ${resolveTemplate(req.auth.token, vars)}`);
        }
      } else if (req.auth.type === 'basic') {
        if (!hasHeaderCaseInsensitive(headers, 'Authorization')) {
          const u = resolveTemplate(req.auth.username || '', vars);
          const p = resolveTemplate(req.auth.password || '', vars);
          setHeaderCaseInsensitive(headers, 'Authorization', `Basic ${Buffer.from(`${u}:${p}`).toString('base64')}`);
        }
      } else if (req.auth.type === 'apikey' && req.auth.apiKeyName) {
        if (req.auth.apiKeyIn === 'query') {
          url = appendQueryParams(url, [[req.auth.apiKeyName, req.auth.apiKeyValue || '']], vars);
        } else if (!hasHeaderCaseInsensitive(headers, req.auth.apiKeyName)) {
          setHeaderCaseInsensitive(headers, req.auth.apiKeyName, resolveTemplate(req.auth.apiKeyValue || '', vars));
        }
      }

      if (req.method !== 'GET' && req.method !== 'HEAD' && body === undefined) {
        if (req.bodyType === 'graphql' && req.graphqlQuery) {
          if (!hasHeaderCaseInsensitive(headers, 'Content-Type')) {
            setHeaderCaseInsensitive(headers, 'Content-Type', 'application/json');
          }
          const q = resolveTemplate(req.graphqlQuery, vars);
          let gVars;
          try {
            gVars = req.graphqlVariables ? JSON.parse(resolveTemplate(req.graphqlVariables, vars)) : undefined;
          } catch {
            gVars = undefined;
          }
          body = JSON.stringify(gVars ? { query: q, variables: gVars } : { query: q });
        } else if (req.bodyType === 'form' && req.formParams.length > 0) {
          if (!hasHeaderCaseInsensitive(headers, 'Content-Type')) {
            setHeaderCaseInsensitive(headers, 'Content-Type', 'application/x-www-form-urlencoded');
          }
          body = new URLSearchParams(
            req.formParams.map(([k, v]) => [resolveTemplate(k, vars), resolveTemplate(v, vars)])
          ).toString();
        } else if (req.body) {
          if (req.bodyType === 'json' && !hasHeaderCaseInsensitive(headers, 'Content-Type')) {
            setHeaderCaseInsensitive(headers, 'Content-Type', 'application/json');
          }
          body = resolveTemplate(req.body, vars);
        }
      }
      assertions = req.assertions;
    } else {
      url = resolveTemplate(url, vars);
    }

    // Apply caller args.headers AFTER file headers so explicit overrides always win
    if (args.headers && typeof args.headers === 'object') {
      for (const [k, v] of Object.entries(args.headers)) {
        setHeaderCaseInsensitive(headers, k, resolveTemplate(String(v), vars));
      }
    }

    const start = Date.now();
    const resp = await fetch(url, {
      method,
      headers,
      body: method === 'GET' || method === 'HEAD' ? undefined : body,
      signal: AbortSignal.timeout(30000),
    });
    const text = await resp.text();
    const durationMs = Date.now() - start;
    const respHeaders = {};
    resp.headers.forEach((v, k) => { respHeaders[k.toLowerCase()] = v; });

    const assertResults = runAssertions(
      assertions,
      { status: resp.status, durationMs, body: text, headers: respHeaders },
      vars
    );

    return {
      request: { method, url },
      status: resp.status,
      statusText: resp.statusText,
      durationMs,
      sizeBytes: Buffer.byteLength(text, 'utf8'),
      headers: respHeaders,
      body: text.length > 16384 ? `${text.slice(0, 16384)}\n... [truncated]` : text,
      assertions: assertResults,
    };
  }

  if (name === 'wepost_create_request') {
    if (typeof args.relativePath !== 'string' || !args.relativePath.trim()) {
      throw new Error('Invalid relativePath: must be a non-empty relative path');
    }
    const rel = args.relativePath.endsWith('.wepost') ? args.relativePath : `${args.relativePath}.wepost`;
    const full = assertContainedPath(ws, rel, 'relativePath', { requireRelative: true });
    fs.mkdirSync(path.dirname(full), { recursive: true });
    // Re-verify canonical parent after mkdirSync
    const realParent = fs.realpathSync(path.dirname(full));
    if (!isWithinRoot(canonicalDefaultWorkspace, realParent) || !isWithinRoot(ws, realParent)) {
      throw new Error('Access denied: target directory resolves outside workspace root');
    }

    const sections = [
      `meta {\n  name: ${args.name}\n  type: http\n}`,
      `${String(args.method || 'GET').toLowerCase()} {\n  url: ${args.url}\n}`,
    ];
    if (args.headers && Object.keys(args.headers).length > 0) {
      const hLines = Object.entries(args.headers).map(([k, v]) => `  ${k}: ${v}`);
      sections.push(`headers {\n${hLines.join('\n')}\n}`);
    }
    if (args.body) {
      const ind = String(args.body).split('\n').map((l) => `  ${l}`).join('\n');
      sections.push(`body:json {\n${ind}\n}`);
    }
    if (Array.isArray(args.assertions) && args.assertions.length > 0) {
      const aLines = args.assertions.map(
        (a) => `  ${a.expression}: ${a.operator}${a.expected ? ` ${a.expected}` : ''}`
      );
      sections.push(`assert {\n${aLines.join('\n')}\n}`);
    }
    fs.writeFileSync(full, `${sections.join('\n\n')}\n`, 'utf8');
    return { created: path.relative(ws, full), fullPath: full };
  }

  throw new Error(`Unknown tool: ${name}`);
}

function sendJson(msg) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

async function processMessage(req) {
  const { id, method, params } = req;

  // Live relay mode (`--live` or `WEPOST_MCP_URL`): forwards stdio JSON-RPC directly
  // to the running WePost desktop app's built-in HTTP MCP Server so stdio-only AI clients
  // (e.g. Claude Desktop) get real-time UI sync and all 12 live tools.
  if (liveUrl) {
    try {
      const headers = { 'Content-Type': 'application/json' };
      let token = (process.env.WEPOST_MCP_TOKEN || '').trim();
      if (!token) {
        const candidates = [];
        if (process.env.WEPOST_DATA_DIR) {
          candidates.push(path.join(process.env.WEPOST_DATA_DIR, 'mcp.token'));
        }
        const home = process.env.HOME || process.env.USERPROFILE || '';
        if (home) {
          if (process.platform === 'darwin') {
            candidates.push(path.join(home, 'Library', 'Application Support', 'WePost', 'mcp.token'));
          } else if (process.platform === 'win32' && process.env.APPDATA) {
            candidates.push(path.join(process.env.APPDATA, 'WePost', 'mcp.token'));
          } else {
            candidates.push(path.join(home, '.local', 'share', 'wepost', 'mcp.token'));
            candidates.push(path.join(home, '.config', 'WePost', 'mcp.token'));
          }
        }
        for (const p of candidates) {
          try {
            if (fs.existsSync(p)) {
              const t = fs.readFileSync(p, 'utf8').trim();
              if (t) {
                token = t;
                break;
              }
            }
          } catch {}
        }
      }
      if (token) {
        headers['X-WePost-Token'] = token;
        headers['Authorization'] = `Bearer ${token}`;
      }
      const res = await fetch(liveUrl, {
        method: 'POST',
        headers,
        body: JSON.stringify(req),
        signal: AbortSignal.timeout(30000),
      });
      if (res.status === 202 || id === undefined) return;
      if (!res.ok) {
        const errBody = await res.text().catch(() => '');
        sendJson({
          jsonrpc: '2.0',
          id,
          error: {
            code: -32001,
            message: `Live WePost MCP HTTP ${res.status}: ${errBody.slice(0, 240) || res.statusText}`,
          },
        });
        return;
      }
      const text = await res.text();
      if (text.trim()) {
        process.stdout.write(`${text.trim()}\n`);
      }
    } catch (err) {
      if (id !== undefined) {
        sendJson({
          jsonrpc: '2.0',
          id,
          error: {
            code: -32000,
            message: `Cannot reach live WePost MCP at ${liveUrl} (ensure Built-in MCP Server is enabled in WePost Settings -> Plugins): ${String(err instanceof Error ? err.message : err)}`,
          },
        });
      }
    }
    return;
  }

  if (method === 'notifications/initialized') return;

  try {
    if (method === 'initialize') {
      sendJson({
        jsonrpc: '2.0',
        id,
        result: {
          protocolVersion: '2024-11-05',
          capabilities: { tools: {} },
          serverInfo: { name: 'wepost-mcp', version: '0.1.1' },
        },
      });
    } else if (method === 'ping') {
      sendJson({ jsonrpc: '2.0', id, result: {} });
    } else if (method === 'tools/list') {
      sendJson({ jsonrpc: '2.0', id, result: { tools: TOOLS } });
    } else if (method === 'tools/call') {
      const result = await handleToolCall(params?.name, params?.arguments);
      sendJson({
        jsonrpc: '2.0',
        id,
        result: {
          content: [{ type: 'text', text: JSON.stringify(result, null, 2) }],
        },
      });
    } else if (id !== undefined) {
      sendJson({
        jsonrpc: '2.0',
        id,
        error: { code: -32601, message: `Method not found: ${method}` },
      });
    }
  } catch (err) {
    if (id !== undefined) {
      sendJson({
        jsonrpc: '2.0',
        id,
        result: {
          isError: true,
          content: [{ type: 'text', text: String(err instanceof Error ? err.message : err) }],
        },
      });
    }
  }
}

let buffer = '';
let messageQueue = Promise.resolve();

function enqueueLine(rawLine) {
  const line = rawLine.trim();
  if (!line) return;
  let req;
  try {
    req = JSON.parse(line);
  } catch {
    return;
  }
  messageQueue = messageQueue.then(() => processMessage(req)).catch(() => {});
}

process.stdin.setEncoding('utf8');
process.stdin.on('data', (chunk) => {
  buffer += chunk;
  let nlIdx;
  while ((nlIdx = buffer.indexOf('\n')) !== -1) {
    const line = buffer.slice(0, nlIdx);
    buffer = buffer.slice(nlIdx + 1);
    enqueueLine(line);
  }
});
process.stdin.on('end', () => {
  if (buffer.trim()) {
    enqueueLine(buffer);
    buffer = '';
  }
});
