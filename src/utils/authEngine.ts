import type { AuthConfig, AwsSigV4Config, EnvConfig, OAuth2Config, TreeNode } from '../types';
import { resolveTemplate } from './format';

/**
 * Resolves inherited auth by walking up the parentId chain when auth.type === 'inherit'.
 */
export function resolveEffectiveAuth(
  node: TreeNode,
  allNodes: TreeNode[]
): { effectiveAuth: AuthConfig; inheritedFrom?: string } {
  const own = node.auth;
  if (own && own.type !== 'inherit') {
    return { effectiveAuth: own };
  }
  if (!own) {
    return { effectiveAuth: { type: 'none' } };
  }

  const byId = new Map(allNodes.map((n) => [n.id, n]));
  const seen = new Set<string>([node.id]);
  let curParentId = node.parentId;
  while (curParentId && !seen.has(curParentId)) {
    seen.add(curParentId);
    const parent = byId.get(curParentId);
    if (!parent) break;
    if (parent.auth && parent.auth.type !== 'none' && parent.auth.type !== 'inherit') {
      return { effectiveAuth: parent.auth, inheritedFrom: parent.name };
    }
    curParentId = parent.parentId;
  }

  return { effectiveAuth: { type: 'none' } };
}

function bytesToHex(buf: ArrayBuffer | Uint8Array): string {
  const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
  let out = '';
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i].toString(16).padStart(2, '0');
  }
  return out;
}

function base64UrlEncode(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
}

export async function sha256Hex(data: string): Promise<string> {
  const enc = new TextEncoder().encode(data);
  const hash = await crypto.subtle.digest('SHA-256', enc);
  return bytesToHex(hash);
}

async function hmacSha256(key: ArrayBuffer | Uint8Array, msg: string): Promise<ArrayBuffer> {
  const rawKey = key instanceof Uint8Array ? key : new Uint8Array(key);
  const keyCopy = new Uint8Array(rawKey.byteLength);
  keyCopy.set(rawKey);
  const cryptoKey = await crypto.subtle.importKey(
    'raw',
    keyCopy.buffer,
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign']
  );
  return crypto.subtle.sign('HMAC', cryptoKey, new TextEncoder().encode(msg));
}

export async function hmacSha256Hex(secret: string, msg: string): Promise<string> {
  const sig = await hmacSha256(new TextEncoder().encode(secret), msg);
  return bytesToHex(sig);
}

/**
 * Pure RFC-1321 MD5 hex digest (zero dependencies, used by HTTP Digest Auth & script stdlib).
 */
export function md5Hex(input: string): string {
  const bytes = new TextEncoder().encode(input);
  const bitLen = bytes.length * 8;
  const paddedLen = (((bytes.length + 8) >> 6) + 1) * 64;
  const buf = new Uint8Array(paddedLen);
  buf.set(bytes);
  buf[bytes.length] = 0x80;
  const dv = new DataView(buf.buffer);
  dv.setUint32(paddedLen - 8, bitLen >>> 0, true);
  dv.setUint32(paddedLen - 4, Math.floor(bitLen / 0x100000000), true);

  const s = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
  ];
  const K = new Uint32Array(64);
  for (let i = 0; i < 64; i++) {
    K[i] = Math.floor(Math.abs(Math.sin(i + 1)) * 0x100000000) >>> 0;
  }

  let a0 = 0x67452301;
  let b0 = 0xefcdab89;
  let c0 = 0x98badcfe;
  let d0 = 0x10325476;

  for (let offset = 0; offset < paddedLen; offset += 64) {
    const M = new Uint32Array(16);
    for (let j = 0; j < 16; j++) M[j] = dv.getUint32(offset + j * 4, true);

    let A = a0;
    let B = b0;
    let C = c0;
    let D = d0;

    for (let i = 0; i < 64; i++) {
      let F = 0;
      let g = 0;
      if (i < 16) {
        F = (B & C) | (~B & D);
        g = i;
      } else if (i < 32) {
        F = (D & B) | (~D & C);
        g = (5 * i + 1) % 16;
      } else if (i < 48) {
        F = B ^ C ^ D;
        g = (3 * i + 5) % 16;
      } else {
        F = C ^ (B | ~D);
        g = (7 * i) % 16;
      }
      F = (F + A + K[i] + M[g]) >>> 0;
      A = D;
      D = C;
      C = B;
      B = (B + ((F << s[i]) | (F >>> (32 - s[i])))) >>> 0;
    }

    a0 = (a0 + A) >>> 0;
    b0 = (b0 + B) >>> 0;
    c0 = (c0 + C) >>> 0;
    d0 = (d0 + D) >>> 0;
  }

  const out = new Uint8Array(16);
  const outView = new DataView(out.buffer);
  outView.setUint32(0, a0, true);
  outView.setUint32(4, b0, true);
  outView.setUint32(8, c0, true);
  outView.setUint32(12, d0, true);
  return bytesToHex(out);
}

/**
 * Computes RFC-7616 / RFC-2617 HTTP Digest Authorization header from a 401 WWW-Authenticate challenge.
 */
export async function buildDigestAuthHeader(params: {
  wwwAuthenticate: string;
  method: string;
  url: string;
  username: string;
  password: string;
}): Promise<string | null> {
  const hdr = params.wwwAuthenticate.trim();
  if (!/^digest\s+/i.test(hdr)) return null;

  const kv: Record<string, string> = {};
  const regex = /(\w+)=(?:"([^"]*)"|([^\s,]*))/g;
  let m: RegExpExecArray | null;
  while ((m = regex.exec(hdr)) !== null) {
    kv[m[1].toLowerCase()] = m[2] ?? m[3] ?? '';
  }

  const realm = kv.realm || '';
  const nonce = kv.nonce || '';
  if (!nonce) return null;

  const opaque = kv.opaque;
  const algorithm = (kv.algorithm || 'MD5').toUpperCase();
  const qopList = (kv.qop || '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  const qop = qopList.includes('auth') ? 'auth' : qopList[0] || '';

  let uri = '/';
  try {
    const u = new URL(params.url);
    uri = `${u.pathname}${u.search}` || '/';
  } catch {
    uri = params.url;
  }

  const hashFn = async (s: string) =>
    algorithm.startsWith('SHA-256') ? sha256Hex(s) : md5Hex(s);

  const ha1 = await hashFn(`${params.username}:${realm}:${params.password}`);
  const ha2 = await hashFn(`${params.method.toUpperCase()}:${uri}`);

  const nc = '00000001';
  const rnd = new Uint8Array(8);
  crypto.getRandomValues(rnd);
  const cnonce = bytesToHex(rnd);

  const response = qop
    ? await hashFn(`${ha1}:${nonce}:${nc}:${cnonce}:${qop}:${ha2}`)
    : await hashFn(`${ha1}:${nonce}:${ha2}`);

  const parts = [
    `username="${params.username}"`,
    `realm="${realm}"`,
    `nonce="${nonce}"`,
    `uri="${uri}"`,
    `algorithm=${algorithm}`,
    `response="${response}"`,
  ];
  if (qop) {
    parts.push(`qop=${qop}`, `nc=${nc}`, `cnonce="${cnonce}"`);
  }
  if (opaque) {
    parts.push(`opaque="${opaque}"`);
  }
  return `Digest ${parts.join(', ')}`;
}

function rfc3986Encode(str: string): string {
  return encodeURIComponent(str).replace(
    /[!'()*]/g,
    (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`
  );
}

/**
 * Pure WebCrypto RFC-compliant AWS Signature Version 4 request signer.
 * Returns headers to merge into the outgoing request (X-Amz-Date, X-Amz-Content-Sha256,
 * optional X-Amz-Security-Token, and Authorization).
 */
export async function signAwsSigV4(params: {
  method: string;
  url: string;
  headers: Record<string, string>;
  body: string | null;
  config: AwsSigV4Config;
  env: EnvConfig;
}): Promise<Record<string, string>> {
  const accessKeyId = resolveTemplate(params.config.accessKeyId || '', params.env).trim();
  const secretAccessKey = resolveTemplate(params.config.secretAccessKey || '', params.env).trim();
  const sessionToken = resolveTemplate(params.config.sessionToken || '', params.env).trim();
  const region = resolveTemplate(params.config.region || 'us-east-1', params.env).trim() || 'us-east-1';
  const service = resolveTemplate(params.config.service || 'execute-api', params.env).trim() || 'execute-api';

  if (!accessKeyId || !secretAccessKey) {
    return {};
  }

  let parsedUrl: URL;
  try {
    parsedUrl = new URL(params.url);
  } catch {
    return {};
  }

  const now = new Date();
  const amzDate = now
    .toISOString()
    .replace(/[:-]|\.\d{3}/g, ''); // YYYYMMDDTHHMMSSZ
  const dateStamp = amzDate.slice(0, 8); // YYYYMMDD

  const payloadHash = await sha256Hex(params.body || '');

  const canonicalUri =
    parsedUrl.pathname
      .split('/')
      .map((seg) => rfc3986Encode(decodeURIComponent(seg)))
      .join('/') || '/';

  const queryPairs: [string, string][] = [];
  parsedUrl.searchParams.forEach((v, k) => {
    queryPairs.push([rfc3986Encode(k), rfc3986Encode(v)]);
  });
  queryPairs.sort((a, b) => (a[0] === b[0] ? a[1].localeCompare(b[1]) : a[0].localeCompare(b[0])));
  const canonicalQuery = queryPairs.map(([k, v]) => `${k}=${v}`).join('&');

  const signHeaders: Record<string, string> = {
    host: parsedUrl.host,
    'x-amz-content-sha256': payloadHash,
    'x-amz-date': amzDate,
  };
  if (sessionToken) {
    signHeaders['x-amz-security-token'] = sessionToken;
  }

  // Include content-type if already set on the request
  for (const [k, v] of Object.entries(params.headers)) {
    const lk = k.toLowerCase();
    if (lk === 'content-type') {
      signHeaders[lk] = v.trim();
    }
  }

  const sortedKeys = Object.keys(signHeaders).sort();
  const canonicalHeaders = sortedKeys
    .map((k) => `${k}:${signHeaders[k].replace(/\s+/g, ' ').trim()}\n`)
    .join('');
  const signedHeaders = sortedKeys.join(';');

  const canonicalRequest = [
    params.method.toUpperCase(),
    canonicalUri,
    canonicalQuery,
    canonicalHeaders,
    signedHeaders,
    payloadHash,
  ].join('\n');

  const credentialScope = `${dateStamp}/${region}/${service}/aws4_request`;
  const canonicalHash = await sha256Hex(canonicalRequest);
  const stringToSign = ['AWS4-HMAC-SHA256', amzDate, credentialScope, canonicalHash].join('\n');

  const kDate = await hmacSha256(new TextEncoder().encode(`AWS4${secretAccessKey}`), dateStamp);
  const kRegion = await hmacSha256(kDate, region);
  const kService = await hmacSha256(kRegion, service);
  const kSigning = await hmacSha256(kService, 'aws4_request');
  const signature = bytesToHex(await hmacSha256(kSigning, stringToSign));

  const authorization = `AWS4-HMAC-SHA256 Credential=${accessKeyId}/${credentialScope}, SignedHeaders=${signedHeaders}, Signature=${signature}`;

  const out: Record<string, string> = {
    'X-Amz-Date': amzDate,
    'X-Amz-Content-Sha256': payloadHash,
    Authorization: authorization,
  };
  if (sessionToken) {
    out['X-Amz-Security-Token'] = sessionToken;
  }
  return out;
}

export async function generatePkcePair(): Promise<{ verifier: string; challenge: string }> {
  const raw = new Uint8Array(48);
  crypto.getRandomValues(raw);
  const verifier = base64UrlEncode(raw);
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier));
  const challenge = base64UrlEncode(new Uint8Array(digest));
  return { verifier, challenge };
}

export function buildOAuth2AuthorizeUrl(
  cfg: OAuth2Config,
  env: EnvConfig,
  pkceChallenge?: string
): string {
  const base = resolveTemplate(cfg.authUrl || '', env).trim();
  if (!base) return '';
  const url = new URL(base);
  url.searchParams.set('response_type', 'code');
  const clientId = resolveTemplate(cfg.clientId || '', env).trim();
  if (clientId) url.searchParams.set('client_id', clientId);
  const redirectUri = resolveTemplate(cfg.redirectUri || '', env).trim();
  if (redirectUri) url.searchParams.set('redirect_uri', redirectUri);
  const scope = resolveTemplate(cfg.scope || '', env).trim();
  if (scope) url.searchParams.set('scope', scope);
  if (pkceChallenge && cfg.usePkce !== false) {
    url.searchParams.set('code_challenge', pkceChallenge);
    url.searchParams.set('code_challenge_method', 'S256');
  }
  return url.toString();
}

export function buildOAuth2TokenBody(
  cfg: OAuth2Config,
  env: EnvConfig,
  options?: { code?: string; codeVerifier?: string }
): { tokenUrl: string; body: string; headers: Record<string, string> } {
  const tokenUrl = resolveTemplate(cfg.tokenUrl || '', env).trim();
  const params = new URLSearchParams();
  params.set('grant_type', cfg.grantType);

  const clientId = resolveTemplate(cfg.clientId || '', env).trim();
  const clientSecret = resolveTemplate(cfg.clientSecret || '', env).trim();
  if (clientId) params.set('client_id', clientId);
  if (clientSecret) params.set('client_secret', clientSecret);

  const scope = resolveTemplate(cfg.scope || '', env).trim();
  if (scope) params.set('scope', scope);

  if (cfg.grantType === 'password') {
    const username = resolveTemplate(cfg.username || '', env).trim();
    const password = resolveTemplate(cfg.password || '', env);
    if (username) params.set('username', username);
    if (password) params.set('password', password);
  } else if (cfg.grantType === 'authorization_code') {
    const redirectUri = resolveTemplate(cfg.redirectUri || '', env).trim();
    if (redirectUri) params.set('redirect_uri', redirectUri);
    if (options?.code?.trim()) params.set('code', options.code.trim());
    if (options?.codeVerifier) params.set('code_verifier', options.codeVerifier);
  }

  return {
    tokenUrl,
    body: params.toString(),
    headers: {
      'Content-Type': 'application/x-www-form-urlencoded',
      Accept: 'application/json',
    },
  };
}
