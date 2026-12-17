import type { AuthConfig, BodyType, EnvConfig, KVItem, TreeNode } from '../types';

export function resolveTemplate(raw: string, env: EnvConfig): string {
  return raw.replace(/\{\{(\w+)\}\}/g, (_, k: string) =>
    Object.prototype.hasOwnProperty.call(env.vars, k) ? env.vars[k] : `{{${k}}}`
  );
}

export function getEffectiveBodyType(node: TreeNode): BodyType {
  if (node.bodyType) return node.bodyType;
  if (node.graphqlQuery && node.graphqlQuery.trim().length > 0) return 'graphql';
  if (node.multipartFields && node.multipartFields.length > 0) return 'multipart';
  if (node.formParams && node.formParams.length > 0) return 'form';
  if (node.body && node.body.trim().length > 0) {
    const t = node.body.trim();
    return t.startsWith('{') || t.startsWith('[') ? 'json' : 'text';
  }
  return 'none';
}

/**
 * Parses query string from URL into KVItem[] while preserving disabled items from existingParams.
 * Keeps {{var}} templates un-mangled.
 */
export function syncParamsFromUrl(url: string, existingParams: KVItem[] = []): KVItem[] {
  const disabledExisting = existingParams.filter((p) => !p.enabled);
  const enabledExisting = existingParams.filter((p) => p.enabled);

  const qIdx = url.indexOf('?');
  if (qIdx === -1) {
    return disabledExisting;
  }

  const hashIdx = url.indexOf('#', qIdx);
  const queryStr = hashIdx === -1 ? url.slice(qIdx + 1) : url.slice(qIdx + 1, hashIdx);
  if (!queryStr) {
    return disabledExisting;
  }

  const parsedEnabled: KVItem[] = [];
  const pairs = queryStr.split('&');
  pairs.forEach((pair, idx) => {
    if (!pair) return;
    const eqIdx = pair.indexOf('=');
    const rawKey = eqIdx === -1 ? pair : pair.slice(0, eqIdx);
    const rawVal = eqIdx === -1 ? '' : pair.slice(eqIdx + 1);
    const safeDecode = (s: string) => {
      try {
        return decodeURIComponent(s.replace(/\+/g, ' '));
      } catch {
        return s;
      }
    };
    const key = safeDecode(rawKey);
    const value = safeDecode(rawVal);
    const reuseId = enabledExisting[idx]?.id || `p_${Date.now()}_${idx}`;
    parsedEnabled.push({ id: reuseId, key, value, enabled: true });
  });

  return [...parsedEnabled, ...disabledExisting];
}

/**
 * Updates URL's query string to reflect enabled params while keeping base URL and {{var}} readable.
 */
export function syncUrlFromParams(url: string, params: KVItem[]): string {
  const qIdx = url.indexOf('?');
  const hashIdx = url.indexOf('#');
  const base =
    qIdx !== -1
      ? url.slice(0, qIdx)
      : hashIdx !== -1
      ? url.slice(0, hashIdx)
      : url;
  const hash = hashIdx !== -1 ? url.slice(hashIdx) : '';

  const enabled = params.filter((p) => p.enabled && p.key.trim().length > 0);
  if (enabled.length === 0) {
    return `${base}${hash}`;
  }

  const encodeKeepTemplate = (s: string) =>
    s
      .split(/(\{\{\w+\}\})/g)
      .map((part) => (/^\{\{\w+\}\}$/.test(part) ? part : encodeURIComponent(part)))
      .join('');

  const qs = enabled
    .map((p) => `${encodeKeepTemplate(p.key)}=${encodeKeepTemplate(p.value)}`)
    .join('&');
  return `${base}?${qs}${hash}`;
}

export function buildFinalUrl(
  rawUrl: string,
  params: KVItem[] | undefined,
  env: EnvConfig,
  auth?: AuthConfig
): string {
  const qIdx = rawUrl.indexOf('?');
  const hashIdx = rawUrl.indexOf('#');
  const rawBase =
    qIdx !== -1
      ? rawUrl.slice(0, qIdx)
      : hashIdx !== -1
      ? rawUrl.slice(0, hashIdx)
      : rawUrl;
  const rawHash = hashIdx !== -1 ? rawUrl.slice(hashIdx) : '';

  let finalUrl = resolveTemplate(rawBase, env);

  const queryPairs: [string, string][] = [];
  const enabledParams = (params || []).filter((p) => p.enabled && p.key.trim());
  if (enabledParams.length > 0) {
    for (const p of enabledParams) {
      queryPairs.push([resolveTemplate(p.key, env), resolveTemplate(p.value, env)]);
    }
  } else if (qIdx !== -1) {
    // Fallback if URL had raw query string not mirrored in params
    const rawQs = hashIdx === -1 ? rawUrl.slice(qIdx + 1) : rawUrl.slice(qIdx + 1, hashIdx);
    const resolvedQs = resolveTemplate(rawQs, env);
    if (resolvedQs) {
      finalUrl += `?${resolvedQs}`;
    }
  }

  if (auth?.type === 'apikey' && auth.apiKeyIn === 'query' && auth.apiKeyName?.trim()) {
    queryPairs.push([
      resolveTemplate(auth.apiKeyName.trim(), env),
      resolveTemplate(auth.apiKeyValue || '', env),
    ]);
  }

  if (queryPairs.length > 0) {
    const qs = queryPairs
      .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
      .join('&');
    finalUrl += (finalUrl.includes('?') ? '&' : '?') + qs;
  }

  return `${finalUrl}${rawHash}`;
}

export function buildResolvedHeaders(
  headers: KVItem[] | undefined,
  env: EnvConfig,
  auth?: AuthConfig,
  bodyType?: BodyType
): Record<string, string> {
  const out: Record<string, string> = {};
  (headers || []).forEach((h) => {
    if (h.enabled && h.key.trim()) {
      out[h.key.trim()] = resolveTemplate(h.value, env);
    }
  });

  const hasHeader = (name: string) =>
    Object.keys(out).some((k) => k.toLowerCase() === name.toLowerCase());

  if (auth) {
    if (auth.type === 'bearer' && auth.token?.trim() && !hasHeader('authorization')) {
      out['Authorization'] = `Bearer ${resolveTemplate(auth.token.trim(), env)}`;
    } else if (auth.type === 'basic' && !hasHeader('authorization')) {
      const user = resolveTemplate(auth.username || '', env);
      const pass = resolveTemplate(auth.password || '', env);
      try {
        out['Authorization'] = `Basic ${btoa(`${user}:${pass}`)}`;
      } catch {
        // ignore non-latin1 btoa edge cases
      }
    } else if (
      auth.type === 'oauth2' &&
      auth.oauth2?.accessToken?.trim() &&
      !hasHeader('authorization')
    ) {
      const prefix = (auth.oauth2.headerPrefix || 'Bearer').trim();
      const token = resolveTemplate(auth.oauth2.accessToken.trim(), env);
      out['Authorization'] = prefix ? `${prefix} ${token}` : token;
    } else if (
      auth.type === 'apikey' &&
      (auth.apiKeyIn || 'header') === 'header' &&
      auth.apiKeyName?.trim()
    ) {
      const keyName = resolveTemplate(auth.apiKeyName.trim(), env);
      if (!hasHeader(keyName)) {
        out[keyName] = resolveTemplate(auth.apiKeyValue || '', env);
      }
    }
  }

  if (bodyType === 'form' && !hasHeader('content-type')) {
    out['Content-Type'] = 'application/x-www-form-urlencoded';
  } else if ((bodyType === 'json' || bodyType === 'graphql') && !hasHeader('content-type')) {
    out['Content-Type'] = 'application/json';
  }

  return out;
}

export function buildResolvedBody(node: TreeNode, env: EnvConfig): string | null {
  if ((node.method || 'GET') === 'GET') return null;
  const bodyType = getEffectiveBodyType(node);
  if (bodyType === 'none' || bodyType === 'multipart') return null;
  if (bodyType === 'graphql') {
    const resolvedQuery = resolveTemplate(node.graphqlQuery || '', env).trim();
    if (!resolvedQuery) return null;
    const resolvedVars = resolveTemplate(node.graphqlVariables || '', env).trim();
    if (resolvedVars) {
      try {
        return JSON.stringify({ query: resolvedQuery, variables: JSON.parse(resolvedVars) });
      } catch {
        return JSON.stringify({ query: resolvedQuery });
      }
    }
    return JSON.stringify({ query: resolvedQuery });
  }
  if (bodyType === 'form') {
    const enabled = (node.formParams || []).filter((p) => p.enabled && p.key.trim());
    if (enabled.length === 0) return null;
    return enabled
      .map(
        (p) =>
          `${encodeURIComponent(resolveTemplate(p.key, env))}=${encodeURIComponent(
            resolveTemplate(p.value, env)
          )}`
      )
      .join('&');
  }
  const raw = node.body || '';
  return raw ? resolveTemplate(raw, env) : null;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}

export function formatRelativeTime(timestamp: number): string {
  const diffSec = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
  if (diffSec < 10) return 'just now';
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  const diffDay = Math.floor(diffHr / 24);
  return `${diffDay}d ago`;
}

export function tryPrettyJson(raw: string): { formatted: string; isJson: boolean } {
  const trimmed = raw.trim();
  if (!trimmed) return { formatted: '', isJson: false };
  try {
    const parsed = JSON.parse(trimmed);
    return { formatted: JSON.stringify(parsed, null, 2), isJson: true };
  } catch {
    return { formatted: raw, isJson: false };
  }
}

export function getBreadcrumbPath(nodes: TreeNode[], nodeId: string): TreeNode[] {
  const map = new Map(nodes.map((n) => [n.id, n]));
  const chain: TreeNode[] = [];
  const seen = new Set<string>();
  let cur = map.get(nodeId);
  while (cur && !seen.has(cur.id)) {
    seen.add(cur.id);
    chain.unshift(cur);
    cur = cur.parentId ? map.get(cur.parentId) : undefined;
  }
  return chain;
}

export function isDescendant(nodes: TreeNode[], ancestorId: string, candidateId: string | null): boolean {
  if (!candidateId) return false;
  const map = new Map(nodes.map((n) => [n.id, n]));
  const seen = new Set<string>();
  let cur = map.get(candidateId);
  while (cur && !seen.has(cur.id)) {
    if (cur.id === ancestorId) return true;
    seen.add(cur.id);
    cur = cur.parentId ? map.get(cur.parentId) : undefined;
  }
  return false;
}

export type ResponseFormat = 'json' | 'html' | 'xml' | 'javascript' | 'raw' | 'hex' | 'base64';

export function detectResponseFormat(body: string, contentType: string): ResponseFormat {
  const ct = contentType.toLowerCase();
  if (ct.includes('json')) return 'json';
  if (ct.includes('text/html') || ct.includes('xhtml')) return 'html';
  if (ct.includes('xml') || ct.includes('svg')) return 'xml';
  if (ct.includes('javascript') || ct.includes('ecmascript')) return 'javascript';

  const trimmed = body.trim();
  if (!trimmed) return 'raw';
  if ((trimmed.startsWith('{') || trimmed.startsWith('[')) && tryPrettyJson(trimmed).isJson) {
    return 'json';
  }
  if (/^<!doctype\s+html/i.test(trimmed) || /^<html[\s>]/i.test(trimmed)) {
    return 'html';
  }
  if (/^<\?xml[\s?]/i.test(trimmed) || /^<svg[\s>]/i.test(trimmed)) {
    return 'xml';
  }
  return 'raw';
}

const VOID_HTML_TAGS = new Set([
  'area',
  'base',
  'br',
  'col',
  'embed',
  'hr',
  'img',
  'input',
  'link',
  'meta',
  'param',
  'source',
  'track',
  'wbr',
]);

export function prettyFormatMarkup(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 400_000) return raw;
  const tokens = trimmed.replace(/>\s*</g, '>\n<').split('\n');
  let indent = 0;
  const out: string[] = [];

  for (const token of tokens) {
    const line = token.trim();
    if (!line) continue;
    const isClosing = /^<\/[^>]+>/.test(line);
    const isCommentOrDecl = /^<!--/.test(line) || /^<![A-Z]/i.test(line) || /^<\?/.test(line);
    const isSelfClosing = /\/>$/.test(line);
    const openMatch = line.match(/^<([a-zA-Z0-9:-]+)[\s>]/);
    const tagName = openMatch ? openMatch[1].toLowerCase() : '';
    const hasInlineClose = tagName ? new RegExp(`</${tagName}\\s*>$`, 'i').test(line) : false;

    if (isClosing) {
      indent = Math.max(0, indent - 1);
    }

    out.push(`${'  '.repeat(indent)}${line}`);

    if (
      openMatch &&
      !isClosing &&
      !isCommentOrDecl &&
      !isSelfClosing &&
      !hasInlineClose &&
      !VOID_HTML_TAGS.has(tagName)
    ) {
      indent += 1;
    }
  }
  return out.join('\n');
}

function toBytes(body: string, bodyBase64?: string): Uint8Array {
  if (bodyBase64) {
    try {
      const bin = atob(bodyBase64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return bytes;
    } catch {
      // fall through
    }
  }
  return new TextEncoder().encode(body);
}

export function formatHexDump(body: string, bodyBase64?: string, maxBytes = 65536): string {
  const bytes = toBytes(body, bodyBase64);
  if (bytes.length === 0) return '';
  const limit = Math.min(bytes.length, maxBytes);
  const lines: string[] = [];

  for (let offset = 0; offset < limit; offset += 16) {
    const addr = offset.toString(16).padStart(8, '0');
    const hexParts: string[] = [];
    let ascii = '';
    for (let i = 0; i < 16; i++) {
      if (offset + i < limit) {
        const b = bytes[offset + i];
        hexParts.push(b.toString(16).padStart(2, '0'));
        ascii += b >= 32 && b <= 126 ? String.fromCharCode(b) : '.';
      } else {
        hexParts.push('  ');
        ascii += ' ';
      }
      if (i === 7) hexParts.push('');
    }
    lines.push(`${addr}  ${hexParts.join(' ')}  |${ascii}|`);
  }

  if (bytes.length > maxBytes) {
    lines.push(`\n... truncated (${formatBytes(bytes.length)} total, showing first ${formatBytes(maxBytes)})`);
  }
  return lines.join('\n');
}

export function encodeToBase64(body: string, bodyBase64?: string): string {
  if (bodyBase64) return bodyBase64;
  if (!body) return '';
  const bytes = new TextEncoder().encode(body);
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}
