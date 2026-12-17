import type { SseEventItem, StoredCookie } from '../types';

export function parseSetCookieHeader(raw: string, requestUrl: string): StoredCookie | null {
  let reqHost = '';
  let reqPath = '/';
  try {
    const parsed = new URL(requestUrl);
    reqHost = parsed.hostname.toLowerCase();
    reqPath = parsed.pathname || '/';
  } catch {
    return null;
  }

  const parts = raw
    .split(';')
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return null;

  const firstEq = parts[0].indexOf('=');
  if (firstEq <= 0) return null;

  const name = parts[0].slice(0, firstEq).trim();
  const value = parts[0].slice(firstEq + 1).trim();
  if (!name) return null;

  let domain = reqHost;
  let path = reqPath.includes('/') ? reqPath.slice(0, reqPath.lastIndexOf('/') + 1) || '/' : '/';
  let expiresAt: number | undefined;
  let httpOnly = false;
  let secure = false;
  let sameSite: StoredCookie['sameSite'];

  for (let i = 1; i < parts.length; i++) {
    const attr = parts[i];
    const eq = attr.indexOf('=');
    const attrName = (eq === -1 ? attr : attr.slice(0, eq)).trim().toLowerCase();
    const attrVal = eq === -1 ? '' : attr.slice(eq + 1).trim();

    if (attrName === 'domain' && attrVal) {
      domain = attrVal.replace(/^\./, '').toLowerCase();
    } else if (attrName === 'path' && attrVal) {
      path = attrVal;
    } else if (attrName === 'max-age' && attrVal) {
      const secs = Number(attrVal);
      if (!Number.isNaN(secs)) {
        expiresAt = Date.now() + secs * 1000;
      }
    } else if (attrName === 'expires' && attrVal && expiresAt === undefined) {
      const ts = Date.parse(attrVal);
      if (!Number.isNaN(ts)) expiresAt = ts;
    } else if (attrName === 'httponly') {
      httpOnly = true;
    } else if (attrName === 'secure') {
      secure = true;
    } else if (attrName === 'samesite' && attrVal) {
      const lower = attrVal.toLowerCase();
      if (lower === 'strict') sameSite = 'Strict';
      else if (lower === 'lax') sameSite = 'Lax';
      else if (lower === 'none') sameSite = 'None';
    }
  }

  return {
    id: `ck_${domain}_${path}_${name}`,
    domain,
    path,
    name,
    value,
    expiresAt,
    httpOnly,
    secure,
    sameSite,
  };
}

/**
 * Parses either a browser `Cookie: a=1; b=2` header OR one or more `Set-Cookie: ...` lines
 * into StoredCookie entries for the specified fallback domain.
 */
export function parseRawCookieInput(raw: string, fallbackDomain: string): StoredCookie[] {
  const cleanDomain = fallbackDomain.trim().replace(/^https?:\/\//i, '').split('/')[0].replace(/^\./, '').toLowerCase();
  if (!cleanDomain) return [];

  const results: StoredCookie[] = [];
  const lines = raw
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);

  for (const line of lines) {
    if (/^set-cookie\s*:/i.test(line)) {
      const parsed = parseSetCookieHeader(line.replace(/^set-cookie\s*:/i, '').trim(), `https://${cleanDomain}/`);
      if (parsed) results.push(parsed);
      continue;
    }

    const stripped = line.replace(/^cookie\s*:/i, '').trim();
    const looksLikeSetCookie = /;\s*(path|domain|expires|max-age|httponly|secure|samesite)\b/i.test(stripped);
    if (looksLikeSetCookie) {
      const parsed = parseSetCookieHeader(stripped, `https://${cleanDomain}/`);
      if (parsed) results.push(parsed);
      continue;
    }

    for (const seg of stripped.split(';')) {
      const s = seg.trim();
      const eq = s.indexOf('=');
      if (eq <= 0) continue;
      const name = s.slice(0, eq).trim();
      const value = s.slice(eq + 1).trim();
      if (!name) continue;
      results.push({
        id: `ck_${cleanDomain}_/_${name}`,
        domain: cleanDomain,
        path: '/',
        name,
        value,
      });
    }
  }

  return results;
}

export function mergeCookies(existing: StoredCookie[], incoming: StoredCookie[]): StoredCookie[] {
  const map = new Map<string, StoredCookie>();
  const now = Date.now();

  for (const ck of existing) {
    if (ck.expiresAt !== undefined && ck.expiresAt <= now) continue;
    map.set(`${ck.domain}|${ck.path}|${ck.name}`, ck);
  }

  for (const ck of incoming) {
    const key = `${ck.domain}|${ck.path}|${ck.name}`;
    if (ck.expiresAt !== undefined && ck.expiresAt <= now) {
      map.delete(key);
    } else {
      map.set(key, ck);
    }
  }

  return Array.from(map.values());
}

export function getMatchingCookieHeader(cookies: StoredCookie[], requestUrl: string): string | null {
  let host = '';
  let pathname = '/';
  let isHttps = false;
  try {
    const u = new URL(requestUrl);
    host = u.hostname.toLowerCase();
    pathname = u.pathname || '/';
    isHttps = u.protocol === 'https:';
  } catch {
    return null;
  }

  const now = Date.now();
  const matched = cookies.filter((ck) => {
    if (ck.expiresAt !== undefined && ck.expiresAt <= now) return false;
    if (ck.secure && !isHttps) return false;
    const domain = ck.domain.toLowerCase();
    const domainMatch = host === domain || host.endsWith(`.${domain}`);
    if (!domainMatch) return false;
    const pathMatch = pathname.startsWith(ck.path || '/');
    return pathMatch;
  });

  if (matched.length === 0) return null;
  return matched.map((c) => `${c.name}=${c.value}`).join('; ');
}

export function parseSseEvents(raw: string): SseEventItem[] {
  if (!raw) return [];
  const normalized = raw.replace(/\r\n/g, '\n');
  const blocks = normalized.split('\n\n');
  const events: SseEventItem[] = [];

  for (const block of blocks) {
    const trimmed = block.trim();
    if (!trimmed) continue;
    let eventName = 'message';
    let id: string | undefined;
    let retry: number | undefined;
    const dataLines: string[] = [];

    for (const line of block.split('\n')) {
      if (line.startsWith(':')) continue; // SSE comment
      const colon = line.indexOf(':');
      if (colon === -1) continue;
      const field = line.slice(0, colon).trim();
      let val = line.slice(colon + 1);
      if (val.startsWith(' ')) val = val.slice(1);
      if (field === 'event') eventName = val || 'message';
      else if (field === 'id') id = val;
      else if (field === 'retry') {
        const n = Number(val);
        if (!Number.isNaN(n)) retry = n;
      } else if (field === 'data') dataLines.push(val);
    }

    if (dataLines.length > 0 || id !== undefined || eventName !== 'message') {
      events.push({
        id,
        event: eventName,
        data: dataLines.join('\n'),
        retry,
      });
    }
  }

  return events;
}

export interface AiStreamSummary {
  isAiStream: boolean;
  content: string;
  reasoning: string;
  done: boolean;
  model?: string;
  finishReason?: string;
  tokenEvents: number;
}

/**
 * Extracts live token text & reasoning traces from common LLM SSE formats:
 * OpenAI / DeepSeek / OpenRouter, Anthropic Claude, Google Gemini, Ollama.
 */
export function extractAiStreamText(events: SseEventItem[]): AiStreamSummary {
  let content = '';
  let reasoning = '';
  let isAiStream = false;
  let done = false;
  let model: string | undefined;
  let finishReason: string | undefined;
  let tokenEvents = 0;

  for (const ev of events) {
    const raw = ev.data.trim();
    if (!raw) continue;
    if (raw === '[DONE]') {
      done = true;
      continue;
    }
    try {
      const obj = JSON.parse(raw) as Record<string, unknown>;
      if (typeof obj.model === 'string' && !model) {
        model = obj.model;
      }

      // OpenAI / DeepSeek / vLLM / Groq / OpenRouter Chat Completions
      if (Array.isArray(obj.choices) && obj.choices.length > 0) {
        const first = obj.choices[0] as Record<string, unknown>;
        const delta = (first.delta || first.message) as Record<string, unknown> | undefined;
        if (delta && typeof delta === 'object') {
          if (typeof delta.content === 'string') {
            content += delta.content;
            isAiStream = true;
            if (delta.content.length > 0) tokenEvents += 1;
          }
          if (typeof delta.reasoning_content === 'string') {
            reasoning += delta.reasoning_content;
            isAiStream = true;
          } else if (typeof delta.reasoning === 'string') {
            reasoning += delta.reasoning;
            isAiStream = true;
          }
        }
        if (typeof first.text === 'string') {
          content += first.text;
          isAiStream = true;
          tokenEvents += 1;
        }
        if (typeof first.finish_reason === 'string' && first.finish_reason) {
          finishReason = first.finish_reason;
          done = true;
        }
        continue;
      }

      // OpenAI Responses API (`response.output_text.delta`)
      if (
        (obj.type === 'response.output_text.delta' || ev.event === 'response.output_text.delta') &&
        typeof obj.delta === 'string'
      ) {
        content += obj.delta;
        isAiStream = true;
        tokenEvents += 1;
        continue;
      }
      if (obj.type === 'response.completed' || ev.event === 'response.completed') {
        done = true;
        continue;
      }

      // Anthropic Claude Messages Streaming
      if (obj.type === 'message_start' && obj.message && typeof obj.message === 'object') {
        const msg = obj.message as Record<string, unknown>;
        if (typeof msg.model === 'string') model = msg.model;
        isAiStream = true;
        continue;
      }
      if (obj.type === 'content_block_delta' && obj.delta && typeof obj.delta === 'object') {
        const delta = obj.delta as Record<string, unknown>;
        if (typeof delta.text === 'string') {
          content += delta.text;
          isAiStream = true;
          tokenEvents += 1;
        }
        if (typeof delta.thinking === 'string') {
          reasoning += delta.thinking;
          isAiStream = true;
        }
        continue;
      }
      if (obj.type === 'message_stop') {
        done = true;
        continue;
      }

      // Google Gemini SSE (`candidates[0].content.parts[].text`)
      if (Array.isArray(obj.candidates) && obj.candidates.length > 0) {
        const cand = obj.candidates[0] as Record<string, unknown>;
        const cObj = cand.content as { parts?: { text?: string; thought?: boolean }[] } | undefined;
        if (Array.isArray(cObj?.parts)) {
          for (const part of cObj.parts) {
            if (typeof part.text === 'string') {
              if (part.thought) reasoning += part.text;
              else content += part.text;
              isAiStream = true;
              tokenEvents += 1;
            }
          }
        }
        if (typeof cand.finishReason === 'string' && cand.finishReason) {
          finishReason = cand.finishReason;
        }
        continue;
      }

      // Ollama streaming
      if (typeof obj.response === 'string' && typeof obj.done === 'boolean') {
        content += obj.response;
        isAiStream = true;
        tokenEvents += 1;
        if (obj.done) done = true;
      }
    } catch {
      // Non-JSON SSE event data — ignore for AI extractor
    }
  }

  return { isAiStream, content, reasoning, done, model, finishReason, tokenEvents };
}
