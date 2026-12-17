import type { EnvConfig, KVItem, Method, TreeNode } from '../types';
import { buildFinalUrl, buildResolvedBody, buildResolvedHeaders } from './format';

export interface ParsedCurl {
  name: string;
  method: Method;
  url: string;
  headers: KVItem[];
  params: KVItem[];
  body: string;
}

function tokenizeShell(input: string): string[] {
  // Join line continuations
  const normalized = input.replace(/\\\r?\n/g, ' ').trim();
  const tokens: string[] = [];
  let current = '';
  let quote: "'" | '"' | null = null;
  let escape = false;

  for (let i = 0; i < normalized.length; i++) {
    const ch = normalized[i];
    if (escape) {
      current += ch;
      escape = false;
      continue;
    }
    if (ch === '\\' && quote !== "'") {
      escape = true;
      continue;
    }
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
      continue;
    }
    if (ch === "'" || ch === '"') {
      // Handle $'...' ANSI-C quoting prefix
      if (ch === "'" && current.endsWith('$')) {
        current = current.slice(0, -1);
      }
      quote = ch;
      continue;
    }
    if (/\s/.test(ch)) {
      if (current.length > 0) {
        tokens.push(current);
        current = '';
      }
      continue;
    }
    current += ch;
  }

  if (current.length > 0) tokens.push(current);
  return tokens;
}

export function parseCurlCommand(raw: string): ParsedCurl | null {
  const tokens = tokenizeShell(raw);
  if (tokens.length === 0) return null;

  let i = 0;
  if (tokens[0].toLowerCase() === 'curl') i = 1;

  let method: Method | null = null;
  let fullUrl = '';
  const headers: KVItem[] = [];
  const dataParts: string[] = [];

  for (; i < tokens.length; i++) {
    const t = tokens[i];
    if (t === '-X' || t === '--request') {
      const m = (tokens[++i] || '').toUpperCase();
      if (['GET', 'POST', 'PUT', 'DELETE', 'PATCH'].includes(m)) {
        method = m as Method;
      }
    } else if (t === '-H' || t === '--header') {
      const hdr = tokens[++i] || '';
      const sep = hdr.indexOf(':');
      if (sep > 0) {
        headers.push({
          id: `h_${Date.now()}_${headers.length}`,
          key: hdr.slice(0, sep).trim(),
          value: hdr.slice(sep + 1).trim(),
          enabled: true,
        });
      }
    } else if (
      t === '-d' ||
      t === '--data' ||
      t === '--data-raw' ||
      t === '--data-binary' ||
      t === '--data-ascii' ||
      t === '--data-urlencode'
    ) {
      const val = tokens[++i] ?? '';
      dataParts.push(val);
    } else if (t === '-u' || t === '--user') {
      const creds = tokens[++i] || '';
      try {
        const encoded = btoa(creds);
        headers.push({
          id: `h_${Date.now()}_${headers.length}`,
          key: 'Authorization',
          value: `Basic ${encoded}`,
          enabled: true,
        });
      } catch {
        // ignore invalid base64
      }
    } else if (t === '-A' || t === '--user-agent') {
      const ua = tokens[++i] || '';
      headers.push({
        id: `h_${Date.now()}_${headers.length}`,
        key: 'User-Agent',
        value: ua,
        enabled: true,
      });
    } else if (t === '--url') {
      fullUrl = tokens[++i] || fullUrl;
    } else if (t === '-G' || t === '--get') {
      method = 'GET';
    } else if (t.startsWith('http://') || t.startsWith('https://') || t.startsWith('{{')) {
      if (!fullUrl) fullUrl = t;
    } else if (!t.startsWith('-') && !fullUrl && t.includes('.')) {
      fullUrl = t.startsWith('http') ? t : `https://${t}`;
    }
  }

  if (!fullUrl) return null;

  const bodyRaw = dataParts.join('&');
  let formattedBody = bodyRaw;
  if (bodyRaw) {
    try {
      formattedBody = JSON.stringify(JSON.parse(bodyRaw), null, 2);
    } catch {
      formattedBody = bodyRaw;
    }
  }

  const finalMethod: Method = method || (bodyRaw ? 'POST' : 'GET');

  // Extract query params from URL cleanly
  const params: KVItem[] = [];
  let cleanUrl = fullUrl;
  const qIndex = fullUrl.indexOf('?');
  if (qIndex !== -1) {
    cleanUrl = fullUrl.slice(0, qIndex);
    const qs = fullUrl.slice(qIndex + 1);
    const sp = new URLSearchParams(qs);
    let idx = 0;
    sp.forEach((value, key) => {
      params.push({
        id: `p_${Date.now()}_${idx++}`,
        key,
        value,
        enabled: true,
      });
    });
  }

  let name = 'Imported Request';
  try {
    const parsed = new URL(cleanUrl.startsWith('http') ? cleanUrl : `https://${cleanUrl}`);
    const segs = parsed.pathname.split('/').filter(Boolean);
    name = segs.length > 0 ? `${finalMethod} /${segs.slice(-2).join('/')}` : `${finalMethod} ${parsed.host}`;
  } catch {
    name = `${finalMethod} ${cleanUrl.slice(0, 28)}`;
  }

  return {
    name,
    method: finalMethod,
    url: cleanUrl,
    headers,
    params,
    body: formattedBody,
  };
}

function shellEscapeSingle(s: string): string {
  return `'${s.replace(/'/g, `'\\''`)}'`;
}

export function generateCurlCommand(node: TreeNode, env: EnvConfig): string {
  const method = node.method || 'GET';
  const url = buildFinalUrl(node.url || '', node.params, env, node.auth);
  const headers = buildResolvedHeaders(node.headers, env, node.auth, node.bodyType);
  const body = buildResolvedBody(node, env);

  const parts: string[] = [`curl -X ${method} ${shellEscapeSingle(url)}`];

  for (const [k, v] of Object.entries(headers)) {
    parts.push(`  -H ${shellEscapeSingle(`${k}: ${v}`)}`);
  }

  if (body) {
    parts.push(`  -d ${shellEscapeSingle(body)}`);
  }

  return parts.join(' \\\n');
}
