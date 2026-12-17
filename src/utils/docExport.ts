import type { EnvConfig, TreeNode } from '../types';
import { generateCodeSnippet } from './codegen';

interface FlatEndpoint {
  id: string;
  name: string;
  folderPath: string[];
  method: string;
  url: string;
  docs: string;
  params: { key: string; value: string; enabled: boolean }[];
  headers: { key: string; value: string; enabled: boolean }[];
  bodyType: string;
  body: string;
  graphqlQuery?: string;
  curl: string;
}

function collectEndpoints(
  rootNode: TreeNode,
  allNodes: TreeNode[],
  env: EnvConfig
): FlatEndpoint[] {
  const out: FlatEndpoint[] = [];
  const walk = (parentId: string, path: string[]) => {
    for (const n of allNodes) {
      if (n.parentId !== parentId) continue;
      if (n.type === 'request') {
        const method = n.method || 'GET';
        if (method === 'WS' || method === 'GRPC' || method === 'PLUGIN') continue;
        let curl = '';
        try {
          curl = generateCodeSnippet('curl', n, env, false);
        } catch {
          curl = `curl -X ${method} "${n.url || ''}"`;
        }
        out.push({
          id: n.id,
          name: n.name,
          folderPath: path,
          method,
          url: n.url || '',
          docs: n.docs || '',
          params: (n.params || []).filter((p) => p.key.trim()),
          headers: (n.headers || []).filter((h) => h.key.trim()),
          bodyType: n.bodyType || 'none',
          body: n.body || '',
          graphqlQuery: n.graphqlQuery,
          curl,
        });
      } else {
        walk(n.id, [...path, n.name]);
      }
    }
  };
  walk(rootNode.id, []);
  return out;
}

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function extractOpenApiPath(rawUrl: string): {
  server: string | null;
  path: string;
  pathParams: string[];
} {
  const trimmed = (rawUrl || '').trim();
  let server: string | null = null;
  let pathPart = trimmed;

  const protoIdx = trimmed.indexOf('://');
  if (protoIdx > 0) {
    const after = trimmed.slice(protoIdx + 3);
    const slashIdx = after.indexOf('/');
    if (slashIdx >= 0) {
      server = trimmed.slice(0, protoIdx + 3 + slashIdx);
      pathPart = after.slice(slashIdx);
    } else {
      server = trimmed;
      pathPart = '/';
    }
  } else {
    const varMatch = trimmed.match(/^(\{\{[^}]+\}\})(\/.*)?$/);
    if (varMatch) {
      server = varMatch[1];
      pathPart = varMatch[2] || '/';
    }
  }

  pathPart = pathPart.split('?')[0] || '/';
  if (!pathPart.startsWith('/')) pathPart = `/${pathPart}`;

  const pathParams: string[] = [];
  const normalized = pathPart
    .replace(/\{\{\s*([^}]+)\s*\}\}/g, (_m, k) => {
      const name = String(k).trim();
      if (!pathParams.includes(name)) pathParams.push(name);
      return `{${name}}`;
    })
    .replace(/:([a-zA-Z0-9_]+)/g, (_m, k) => {
      if (!pathParams.includes(k)) pathParams.push(k);
      return `{${k}}`;
    });

  return { server, path: normalized, pathParams };
}

export function exportCollectionToOpenApi(
  rootNode: TreeNode,
  allNodes: TreeNode[],
  env: EnvConfig
): string {
  const endpoints = collectEndpoints(rootNode, allNodes, env);
  const serversSet = new Set<string>();
  const paths: Record<string, Record<string, unknown>> = {};

  for (const ep of endpoints) {
    const { server, path, pathParams } = extractOpenApiPath(ep.url);
    if (server && !server.includes('{{')) serversSet.add(server);

    const methodKey = ep.method.toLowerCase();
    const parameters: Record<string, unknown>[] = [];

    for (const pp of pathParams) {
      parameters.push({
        name: pp,
        in: 'path',
        required: true,
        schema: { type: 'string' },
      });
    }
    for (const p of ep.params) {
      if (!p.enabled) continue;
      parameters.push({
        name: p.key,
        in: 'query',
        required: false,
        example: p.value,
        schema: { type: 'string' },
      });
    }
    for (const h of ep.headers) {
      if (!h.enabled || h.key.toLowerCase() === 'content-type') continue;
      parameters.push({
        name: h.key,
        in: 'header',
        required: false,
        example: h.value,
        schema: { type: 'string' },
      });
    }

    const op: Record<string, unknown> = {
      summary: ep.name,
      description: ep.docs || undefined,
      tags: ep.folderPath.length > 0 ? [ep.folderPath.join(' / ')] : [rootNode.name],
      parameters: parameters.length > 0 ? parameters : undefined,
      responses: {
        '200': {
          description: 'Successful response',
        },
      },
    };

    if (ep.bodyType === 'json' && ep.body.trim()) {
      let example: unknown = ep.body;
      try {
        example = JSON.parse(ep.body);
      } catch {
        // keep raw string
      }
      op.requestBody = {
        content: {
          'application/json': {
            schema: { type: 'object' },
            example,
          },
        },
      };
    } else if (ep.bodyType === 'text' && ep.body.trim()) {
      op.requestBody = {
        content: {
          'text/plain': {
            schema: { type: 'string' },
            example: ep.body,
          },
        },
      };
    }

    if (!paths[path]) paths[path] = {};
    paths[path][methodKey] = op;
  }

  for (const [k, v] of Object.entries(env.vars || {})) {
    if (/base_?url|host|api_?url/i.test(k) && v.startsWith('http')) {
      serversSet.add(v);
    }
  }

  const doc = {
    openapi: '3.0.3',
    info: {
      title: rootNode.name,
      version: '1.0.0',
      description: `Exported from WePost (${new Date().toISOString().slice(0, 10)})`,
    },
    servers: Array.from(serversSet).map((url) => ({ url })),
    paths,
  };

  return JSON.stringify(doc, null, 2);
}

export function exportCollectionToHtmlDoc(
  rootNode: TreeNode,
  allNodes: TreeNode[],
  env: EnvConfig
): string {
  const endpoints = collectEndpoints(rootNode, allNodes, env);
  const title = escapeHtml(rootNode.name);
  const generatedAt = new Date().toLocaleString();

  const sidebarItems = endpoints
    .map(
      (ep, i) => `
      <a class="nav-item" href="#ep-${i}" data-search="${escapeHtml(`${ep.method} ${ep.name} ${ep.url} ${ep.folderPath.join(' ')}`).toLowerCase()}">
        <span class="badge m-${escapeHtml(ep.method.toLowerCase())}">${escapeHtml(ep.method)}</span>
        <span class="nav-title">${escapeHtml(ep.name)}</span>
      </a>`
    )
    .join('\n');

  const cards = endpoints
    .map((ep, i) => {
      const folderBadge =
        ep.folderPath.length > 0
          ? `<div class="folder">${escapeHtml(ep.folderPath.join(' / '))}</div>`
          : '';
      const docsHtml = ep.docs.trim()
        ? `<div class="docs">${escapeHtml(ep.docs).replace(/\n/g, '<br/>')}</div>`
        : '';
      const paramsTable =
        ep.params.length > 0
          ? `<h4>Query Parameters</h4><table><thead><tr><th>Key</th><th>Value</th><th>Enabled</th></tr></thead><tbody>${ep.params
              .map(
                (p) =>
                  `<tr><td><code>${escapeHtml(p.key)}</code></td><td><code>${escapeHtml(p.value)}</code></td><td>${p.enabled ? 'Yes' : 'No'}</td></tr>`
              )
              .join('')}</tbody></table>`
          : '';
      const headersTable =
        ep.headers.length > 0
          ? `<h4>Headers</h4><table><thead><tr><th>Header</th><th>Value</th></tr></thead><tbody>${ep.headers
              .filter((h) => h.enabled)
              .map(
                (h) =>
                  `<tr><td><code>${escapeHtml(h.key)}</code></td><td><code>${escapeHtml(h.value)}</code></td></tr>`
              )
              .join('')}</tbody></table>`
          : '';
      const bodyBlock =
        ep.bodyType !== 'none' && (ep.body.trim() || ep.graphqlQuery?.trim())
          ? `<h4>Request Body (${escapeHtml(ep.bodyType)})</h4><pre><code>${escapeHtml(
              ep.bodyType === 'graphql' ? ep.graphqlQuery || '' : ep.body
            )}</code></pre>`
          : '';

      return `
      <section class="card" id="ep-${i}" data-search="${escapeHtml(`${ep.method} ${ep.name} ${ep.url} ${ep.folderPath.join(' ')}`).toLowerCase()}">
        ${folderBadge}
        <div class="card-head">
          <span class="badge m-${escapeHtml(ep.method.toLowerCase())}">${escapeHtml(ep.method)}</span>
          <h2>${escapeHtml(ep.name)}</h2>
        </div>
        <div class="url-box"><code>${escapeHtml(ep.url || '(empty URL)')}</code></div>
        ${docsHtml}
        ${paramsTable}
        ${headersTable}
        ${bodyBlock}
        <h4>cURL</h4>
        <div class="curl-wrap">
          <button class="copy-btn" onclick="copyCode(this)">Copy</button>
          <pre><code>${escapeHtml(ep.curl)}</code></pre>
        </div>
      </section>`;
    })
    .join('\n');

  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>${title} — API Documentation (WePost)</title>
<style>
  :root { --bg:#fafafa; --panel:#fff; --text:#18181b; --muted:#71717a; --border:#e4e4e7; --code:#f4f4f5; }
  [data-theme="dark"] { --bg:#0f1115; --panel:#161920; --text:#f4f4f5; --muted:#a1a1aa; --border:#27272a; --code:#1e222b; }
  * { box-sizing:border-box; }
  body { margin:0; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; background:var(--bg); color:var(--text); display:flex; min-height:100vh; }
  aside { width:280px; border-right:1px solid var(--border); background:var(--panel); padding:16px; position:sticky; top:0; height:100vh; overflow-y:auto; flex-shrink:0; }
  main { flex:1; max-width:920px; padding:28px 36px; }
  h1 { font-size:17px; margin:0 0 4px; }
  .meta { font-size:12px; color:var(--muted); margin-bottom:14px; }
  .search { width:100%; padding:7px 10px; border-radius:7px; border:1px solid var(--border); background:var(--bg); color:var(--text); font-size:12.5px; margin-bottom:12px; }
  .nav-item { display:flex; align-items:center; gap:8px; padding:6px 8px; border-radius:6px; text-decoration:none; color:var(--text); font-size:12.5px; }
  .nav-item:hover { background:var(--code); }
  .nav-title { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .badge { font-size:10px; font-weight:700; padding:2px 6px; border-radius:4px; font-family:ui-monospace,monospace; flex-shrink:0; }
  .m-get { background:#10b98122; color:#10b981; }
  .m-post { background:#3b82f622; color:#3b82f6; }
  .m-put,.m-patch { background:#f59e0b22; color:#f59e0b; }
  .m-delete { background:#ef444422; color:#ef4444; }
  .card { background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:20px; margin-bottom:18px; }
  .card-head { display:flex; align-items:center; gap:10px; margin-bottom:10px; }
  .card-head h2 { margin:0; font-size:16px; }
  .folder { font-size:11px; color:var(--muted); margin-bottom:6px; }
  .url-box { background:var(--code); padding:8px 12px; border-radius:6px; font-size:12.5px; word-break:break-all; margin-bottom:12px; }
  .docs { font-size:13px; color:var(--muted); margin-bottom:12px; line-height:1.6; }
  h4 { font-size:12px; text-transform:uppercase; letter-spacing:0.04em; color:var(--muted); margin:14px 0 6px; }
  table { width:100%; border-collapse:collapse; font-size:12.5px; }
  th, td { text-align:left; padding:6px 8px; border-bottom:1px solid var(--border); }
  pre { background:var(--code); padding:12px; border-radius:7px; overflow-x:auto; font-size:12px; line-height:1.5; margin:0; }
  .curl-wrap { position:relative; }
  .copy-btn { position:absolute; top:8px; right:8px; font-size:11px; padding:3px 8px; border-radius:5px; border:1px solid var(--border); background:var(--panel); color:var(--text); cursor:pointer; }
  .theme-btn { float:right; font-size:11px; padding:3px 8px; border-radius:5px; border:1px solid var(--border); background:var(--bg); color:var(--text); cursor:pointer; }
  @media (max-width: 760px) { body { flex-direction:column; } aside { width:100%; height:auto; position:static; } }
</style>
</head>
<body>
  <aside>
    <button class="theme-btn" onclick="toggleTheme()">Theme</button>
    <h1>${title}</h1>
    <div class="meta">${endpoints.length} endpoints · WePost</div>
    <input class="search" placeholder="Filter endpoints..." oninput="filterDocs(this.value)" />
    <nav>${sidebarItems}</nav>
  </aside>
  <main>
    <div class="meta">Generated by WePost on ${escapeHtml(generatedAt)}</div>
    ${cards || '<p>No HTTP endpoints in this collection.</p>'}
  </main>
<script>
  function toggleTheme() {
    document.documentElement.dataset.theme = document.documentElement.dataset.theme === 'dark' ? '' : 'dark';
  }
  function filterDocs(q) {
    const s = q.trim().toLowerCase();
    document.querySelectorAll('[data-search]').forEach((el) => {
      el.style.display = !s || el.dataset.search.includes(s) ? '' : 'none';
    });
  }
  function copyCode(btn) {
    const code = btn.parentElement.querySelector('code').textContent;
    navigator.clipboard.writeText(code).then(() => {
      btn.textContent = 'Copied!';
      setTimeout(() => (btn.textContent = 'Copy'), 1400);
    });
  }
</script>
</body>
</html>`;
}

export function triggerTextDownload(filename: string, content: string, mimeType: string): void {
  const blob = new Blob([content], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}
