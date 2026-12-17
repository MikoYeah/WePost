import type { KVItem } from '../types';

export type BulkMode = 'headers' | 'params' | 'env';

function makeId(prefix: string, idx: number) {
  return `${prefix}_${Date.now()}_${idx}_${Math.random().toString(36).slice(2, 5)}`;
}

function stripOuterQuotes(val: string): string {
  const t = val.trim();
  if (
    (t.startsWith('"') && t.endsWith('"') && t.length >= 2) ||
    (t.startsWith("'") && t.endsWith("'") && t.length >= 2)
  ) {
    return t.slice(1, -1);
  }
  return t;
}

const HTTP_REQUEST_LINE_RE =
  /^(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|CONNECT|TRACE)\s+\S+\s+HTTP\/[\d.]+$/i;

const DEVTOOLS_SECTION_TITLE_RE = /^(Request Headers|Response Headers|General|Provisional headers are shown)$/i;

// Single-token HTTP header name (optionally with trailing colon, or HTTP/2 pseudo-header like `:authority`)
const BARE_HEADER_KEY_RE = /^:?[A-Za-z][A-Za-z0-9_-]*:?$/;

// Standard `Header-Name: value` where header name is a valid token without spaces before the colon
const COLON_HEADER_RE = /^([A-Za-z0-9_!#$%&'*+.^`|~-]+)\s*:\s*(.*)$/;

// Space/Tab separated `Header-Name value` (e.g. `accept */*`, `origin https://example.com`, `dnt 1`)
const SPACE_HEADER_RE = /^([A-Za-z][A-Za-z0-9_-]*)\s+(.+)$/;

function isBareHeaderKeyLine(line: string): boolean {
  const t = line.trim();
  if (!t || t.includes(' ') || t.includes('\t')) return false;
  return BARE_HEADER_KEY_RE.test(t);
}

/**
 * Detects Chrome / Edge / Firefox DevTools parsed Request Headers copy where keys and values
 * alternate on consecutive lines, e.g.:
 *   accept
 *   *\/*
 *   origin
 *   https://go.wesub.cc
 *   user-agent
 *   Mozilla/5.0 ...
 */
function tryParseAlternatingHeaders(rawLines: string[]): KVItem[] | null {
  const cleanLines: { text: string; enabled: boolean }[] = [];
  for (const rawLine of rawLines) {
    let t = rawLine.trim();
    if (!t) continue;
    if (HTTP_REQUEST_LINE_RE.test(t) || DEVTOOLS_SECTION_TITLE_RE.test(t)) continue;
    let enabled = true;
    if (t.startsWith('//')) {
      enabled = false;
      t = t.slice(2).trim();
    } else if (t.startsWith('#') || t.startsWith('~')) {
      enabled = false;
      t = t.slice(1).trim();
    }
    if (t) cleanLines.push({ text: t, enabled });
  }

  if (cleanLines.length < 2 || cleanLines.length % 2 !== 0) return null;

  const pairCount = cleanLines.length / 2;
  let validKeyLines = 0;
  let hasSingleLineColonPairOnOdd = false;

  for (let i = 0; i < cleanLines.length; i += 2) {
    const keyLine = cleanLines[i].text;
    const valLine = cleanLines[i + 1].text;

    // If an even line already has `Key: Value` with a non-empty value (not a pseudo-header),
    // it's standard single-line format, not alternating 2-line format.
    if (!keyLine.startsWith(':')) {
      const colonMatch = COLON_HEADER_RE.exec(keyLine);
      if (colonMatch && colonMatch[2].trim().length > 0) {
        return null;
      }
    }

    if (isBareHeaderKeyLine(keyLine)) {
      validKeyLines += 1;
    }

    // If the value line looks like a standard `Key: Value` header (and NOT a URL like https://...),
    // double check carefully
    if (!valLine.startsWith('http://') && !valLine.startsWith('https://')) {
      const valColon = COLON_HEADER_RE.exec(valLine);
      if (valColon && valColon[2].trim().length > 0 && /^[A-Za-z][A-Za-z0-9_-]*$/.test(valColon[1])) {
        // Could be a header value containing a colon (e.g. `u=1` no, `foo: bar` rare)
        // Only treat as suspicious if keyLine wasn't bare
        if (!isBareHeaderKeyLine(keyLine)) {
          hasSingleLineColonPairOnOdd = true;
        }
      }
    }
  }

  if (hasSingleLineColonPairOnOdd) return null;
  if (validKeyLines < pairCount) return null;

  const items: KVItem[] = [];
  for (let i = 0; i < cleanLines.length; i += 2) {
    const rawKey = cleanLines[i].text;
    const rawVal = cleanLines[i + 1].text;
    // Skip HTTP/2 pseudo-headers (:authority, :method, :path, :scheme)
    if (rawKey.startsWith(':')) continue;
    const key = rawKey.replace(/:$/, '').trim();
    if (!key) continue;
    items.push({
      id: makeId('h', items.length),
      key,
      value: rawVal,
      enabled: cleanLines[i].enabled,
    });
  }

  return items;
}

/**
 * Parses bulk text into KVItem[].
 * Supports:
 * - JSON object: {"Accept": "application/json"}
 * - Query string (params mode): ?a=1&b=2 or a=1&b=2
 * - Chrome DevTools alternating-line copy: "accept\n*\/*\norigin\nhttps://..." AND "Accept:\napplication/json"
 * - Standard lines: Key: Value / Key\tValue / Key Value (space-separated in headers mode) / key=value
 * - Disabled lines prefixed with //, #, or ~
 * - Automatically ignores HTTP/2 pseudo-headers (:authority, :method, :path, :scheme) in headers mode
 */
export function parseBulkKV(raw: string, mode: BulkMode): KVItem[] {
  const trimmed = raw.trim();
  if (!trimmed) return [];

  // 1. Try JSON object
  if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
    try {
      const obj = JSON.parse(trimmed) as unknown;
      if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
        return Object.entries(obj as Record<string, unknown>).map(([k, v], idx) => ({
          id: makeId(mode[0], idx),
          key: k.trim(),
          value: v === null || v === undefined ? '' : typeof v === 'string' ? v : JSON.stringify(v),
          enabled: true,
        }));
      }
    } catch {
      // fall through to line parser
    }
  }

  const rawLines = raw.split(/\r?\n/);

  // 2. Single-line query string for params mode (e.g. ?foo=1&bar=2 or foo=1&bar=2)
  if (mode === 'params' && rawLines.filter((l) => l.trim()).length === 1) {
    const single = trimmed;
    const qIdx = single.indexOf('?');
    const qs = qIdx !== -1 ? single.slice(qIdx + 1) : single;
    if (qs.includes('=') && (qs.includes('&') || qIdx !== -1)) {
      const items: KVItem[] = [];
      const sp = new URLSearchParams(qs);
      let idx = 0;
      sp.forEach((value, key) => {
        if (key.trim()) {
          items.push({ id: makeId('p', idx++), key: key.trim(), value, enabled: true });
        }
      });
      if (items.length > 0) return items;
    }
  }

  // 2.5 Chrome DevTools alternating-line headers block (key on odd line, value on even line)
  if (mode === 'headers') {
    const alternating = tryParseAlternatingHeaders(rawLines);
    if (alternating) return alternating;
  }

  // 3. Line-by-line parser (handles colon, tab, whitespace, and mixed alternating lines)
  const items: KVItem[] = [];
  for (let i = 0; i < rawLines.length; i++) {
    let line = rawLines[i].trim();
    if (!line) continue;

    // Skip HTTP request line or Chrome DevTools section title
    if (mode === 'headers' && (HTTP_REQUEST_LINE_RE.test(line) || DEVTOOLS_SECTION_TITLE_RE.test(line))) {
      continue;
    }

    // Check disabled comment prefix
    let enabled = true;
    if (line.startsWith('//')) {
      enabled = false;
      line = line.slice(2).trim();
    } else if (line.startsWith('#')) {
      if (mode === 'env') continue; // real comments in .env files
      enabled = false;
      line = line.slice(1).trim();
    } else if (line.startsWith('~')) {
      enabled = false;
      line = line.slice(1).trim();
    }

    if (!line) continue;

    // Skip HTTP/2 pseudo-headers in headers mode (e.g. :authority, :method, :path, :scheme)
    if (mode === 'headers' && line.startsWith(':')) {
      const isBarePseudo = /^:[a-z][a-z0-9-]*:?$/i.test(line);
      if (isBarePseudo && i + 1 < rawLines.length) {
        const nextLine = rawLines[i + 1].trim();
        if (nextLine && !isBareHeaderKeyLine(nextLine)) i++;
      }
      continue;
    }

    // Remove optional "export " prefix in .env files
    if (mode === 'env' && line.startsWith('export ')) {
      line = line.slice(7).trim();
    }

    let key = '';
    let value = '';

    // Check Tab-separated first (copied from tables / spreadsheets / DevTools)
    const tabIdx = line.indexOf('\t');
    if (tabIdx > 0) {
      key = line.slice(0, tabIdx).trim().replace(/:$/, '');
      value = line.slice(tabIdx + 1).trim();
    } else if (mode === 'headers') {
      const colonMatch = COLON_HEADER_RE.exec(line);
      const spaceMatch = SPACE_HEADER_RE.exec(line);

      if (colonMatch) {
        key = colonMatch[1].trim();
        value = colonMatch[2].trim();
        // Chrome DevTools alternating-line format with trailing colon: "Accept:\napplication/json"
        if (!value && i + 1 < rawLines.length) {
          const next = rawLines[i + 1].trim();
          if (next && !isBareHeaderKeyLine(next)) {
            value = next;
            i++;
          }
        }
      } else if (spaceMatch) {
        // Space-separated header: e.g. "accept */*", "origin https://go.wesub.cc", "dnt 1"
        key = spaceMatch[1].trim();
        value = spaceMatch[2].trim();
      } else if (isBareHeaderKeyLine(line) && i + 1 < rawLines.length) {
        // Mixed alternating-line header without trailing colon: "accept\n*/*"
        const next = rawLines[i + 1].trim();
        key = line.replace(/:$/, '').trim();
        if (next && !COLON_HEADER_RE.test(next)) {
          value = next;
          i++;
        } else if (next && (next.startsWith('http://') || next.startsWith('https://'))) {
          value = next;
          i++;
        }
      } else {
        const eqIdx = line.indexOf('=');
        if (eqIdx > 0) {
          key = line.slice(0, eqIdx).trim();
          value = line.slice(eqIdx + 1).trim();
        } else {
          key = line;
          value = '';
        }
      }
    } else {
      // params or env: prefer '=' over ':', but allow ':' if no '='
      const eqIdx = line.indexOf('=');
      const colonIdx = line.indexOf(':');
      if (eqIdx > 0 && (colonIdx === -1 || eqIdx < colonIdx)) {
        key = line.slice(0, eqIdx).trim();
        value = line.slice(eqIdx + 1).trim();
      } else if (colonIdx > 0) {
        key = line.slice(0, colonIdx).trim();
        value = line.slice(colonIdx + 1).trim();
      } else {
        key = line;
        value = '';
      }
    }

    if (mode === 'env') {
      value = stripOuterQuotes(value);
    }

    if (key) {
      items.push({
        id: makeId(mode[0], items.length),
        key,
        value,
        enabled,
      });
    }
  }

  return items;
}

export function serializeBulkKV(items: KVItem[], mode: 'headers' | 'params'): string {
  const sep = mode === 'headers' ? ': ' : '=';
  return items
    .filter((item) => item.key.trim() || item.value.trim())
    .map((item) => `${item.enabled ? '' : '// '}${item.key}${sep}${item.value}`)
    .join('\n');
}

export function parseBulkEnv(raw: string): Record<string, string> {
  const items = parseBulkKV(raw, 'env');
  const vars: Record<string, string> = {};
  for (const item of items) {
    if (item.enabled && item.key.trim()) {
      vars[item.key.trim()] = item.value;
    }
  }
  return vars;
}

export function serializeBulkEnv(vars: Record<string, string>): string {
  return Object.entries(vars)
    .map(([k, v]) => `${k}=${v}`)
    .join('\n');
}

/**
 * Checks if a pasted clipboard string should trigger smart multi-row paste
 * when pasted into a single Key input field.
 */
export function shouldSmartPaste(text: string, mode: 'headers' | 'params'): boolean {
  const trimmed = text.trim();
  if (!trimmed) return false;
  if (trimmed.includes('\n')) return true;
  if (trimmed.startsWith('{') && trimmed.endsWith('}')) return true;
  if (trimmed.includes('\t')) return true;
  if (mode === 'headers' && (/^[\w-]+\s*:\s*\S+/.test(trimmed) || SPACE_HEADER_RE.test(trimmed))) {
    return true;
  }
  if (mode === 'params' && ((trimmed.includes('=') && trimmed.includes('&')) || /^[^=\s]+=\S+$/.test(trimmed))) {
    return true;
  }
  return false;
}
