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

let defaultWorkspace = process.cwd();
const argv = process.argv.slice(2);
for (let i = 0; i < argv.length; i++) {
  if ((argv[i] === '--workspace' || argv[i] === '-w') && argv[i + 1]) {
    defaultWorkspace = path.resolve(argv[++i]);
  }
}

function resolveTemplate(str, vars) {
  return String(str || '').replace(/\{\{(\w+)\}\}/g, (_, k) =>
    Object.prototype.hasOwnProperty.call(vars, k) ? vars[k] : `{{${k}}}`
  );
}

function walkWePostFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name.startsWith('.') || entry.name === 'environments' || entry.name === 'node_modules') continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkWePostFiles(full));
    else if (entry.name.endsWith('.wepost')) out.push(full);
  }
  return out;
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
    } else if (['get', 'post', 'put', 'delete', 'patch'].includes(b)) {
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
      if (line === '}') {
        flush(block, lines);
        block = null;
        lines = [];
      } else lines.push(line);
    } else {
      const t = line.trim();
      if (t.endsWith('{')) {
        block = t.slice(0, -1).trim().toLowerCase();
        lines = [];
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
    else if (expr === 'res.time') actual = res.durationMs;
    else if (expr.startsWith('res.headers.')) actual = res.headers[expr.slice(12).toLowerCase()];
    else if (expr.startsWith('res.body.')) actual = getPathVal(parsed, expr.slice(9));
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
      case 'isDefined': passed = actual !== undefined && actual !== null; break;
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
        workspace: { type: 'string', description: 'Optional workspace directory path (defaults to server workspace)' },
      },
    },
  },
  {
    name: 'wepost_get_request',
    description: 'Read full details (method, URL, headers, body, GraphQL, assertions, docs) of a .wepost request file.',
    inputSchema: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'Relative or absolute path to the .wepost request file' },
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
        file: { type: 'string', description: 'Path to .wepost request file (omit for ad-hoc request)' },
        workspace: { type: 'string' },
        env: { type: 'string', description: 'Environment name (file in environments/<name>.wepost)' },
        method: { type: 'string', description: 'HTTP method for ad-hoc request' },
        url: { type: 'string', description: 'URL for ad-hoc request' },
        headers: { type: 'object', description: 'Optional header overrides' },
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
        method: { type: 'string', description: 'GET, POST, PUT, PATCH, DELETE' },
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
  const ws = args.workspace ? path.resolve(args.workspace) : defaultWorkspace;

  if (name === 'wepost_list_requests') {
    const files = walkWePostFiles(ws);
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
    const full = path.isAbsolute(args.file) ? args.file : path.join(ws, args.file);
    if (!fs.existsSync(full)) throw new Error(`File not found: ${full}`);
    return parseWePost(fs.readFileSync(full, 'utf8'), path.relative(ws, full));
  }

  if (name === 'wepost_list_environments') {
    const envDir = path.join(ws, 'environments');
    if (!fs.existsSync(envDir)) return { workspace: ws, environments: [] };
    const envs = fs
      .readdirSync(envDir)
      .filter((f) => f.endsWith('.wepost'))
      .map((f) => {
        const vars = parseEnvFile(path.join(envDir, f));
        return { name: path.basename(f, '.wepost'), keys: Object.keys(vars) };
      });
    return { workspace: ws, environments: envs };
  }

  if (name === 'wepost_run_request') {
    const vars = args.env ? parseEnvFile(path.join(ws, 'environments', `${args.env}.wepost`)) : {};
    let method = (args.method || 'GET').toUpperCase();
    let url = args.url || '';
    const headers = { ...(args.headers || {}) };
    let body = args.body;
    let assertions = [];

    if (args.file) {
      const full = path.isAbsolute(args.file) ? args.file : path.join(ws, args.file);
      if (!fs.existsSync(full)) throw new Error(`File not found: ${full}`);
      const req = parseWePost(fs.readFileSync(full, 'utf8'), full);
      method = req.method;
      url = resolveTemplate(req.url, vars);
      for (const [k, v] of req.headers) headers[k] = resolveTemplate(v, vars);
      if (req.auth.type === 'bearer' && req.auth.token) {
        headers['Authorization'] ||= `Bearer ${resolveTemplate(req.auth.token, vars)}`;
      }
      if (req.method !== 'GET') {
        if (req.bodyType === 'graphql' && req.graphqlQuery) {
          headers['Content-Type'] ||= 'application/json';
          const q = resolveTemplate(req.graphqlQuery, vars);
          body = JSON.stringify({ query: q });
        } else if (req.body) {
          if (req.bodyType === 'json') headers['Content-Type'] ||= 'application/json';
          body = resolveTemplate(req.body, vars);
        }
      }
      assertions = req.assertions;
    } else {
      url = resolveTemplate(url, vars);
    }

    const start = Date.now();
    const resp = await fetch(url, {
      method,
      headers,
      body: method === 'GET' ? undefined : body,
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
    const rel = args.relativePath.endsWith('.wepost') ? args.relativePath : `${args.relativePath}.wepost`;
    const full = path.resolve(ws, rel);
    fs.mkdirSync(path.dirname(full), { recursive: true });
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

let buffer = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', async (chunk) => {
  buffer += chunk;
  let nlIdx;
  while ((nlIdx = buffer.indexOf('\n')) !== -1) {
    const line = buffer.slice(0, nlIdx).trim();
    buffer = buffer.slice(nlIdx + 1);
    if (!line) continue;
    let req;
    try {
      req = JSON.parse(line);
    } catch {
      continue;
    }

    const { id, method, params } = req;
    if (method === 'notifications/initialized') continue;

    try {
      if (method === 'initialize') {
        sendJson({
          jsonrpc: '2.0',
          id,
          result: {
            protocolVersion: '2024-11-05',
            capabilities: { tools: {} },
            serverInfo: { name: 'wepost-mcp', version: '0.8.5' },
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
});
