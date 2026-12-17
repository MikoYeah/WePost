import type { ApiResponse, ScriptLogEntry, TestAssertionResult } from '../types';
import { hmacSha256Hex, md5Hex, sha256Hex } from './authEngine';

export interface PreScriptInput {
  script: string;
  method: string;
  url: string;
  headers: Record<string, string>;
  body: string | null;
  envVars: Record<string, string>;
}

export interface PreScriptResult {
  url: string;
  headers: Record<string, string>;
  body: string | null;
  envVars: Record<string, string>;
  envUpdates: { key: string; value: string | null }[];
  logs: ScriptLogEntry[];
  error?: string;
}

export interface PostScriptInput {
  script: string;
  method: string;
  url: string;
  headers: Record<string, string>;
  body: string | null;
  response: ApiResponse;
  envVars: Record<string, string>;
}

export interface PostScriptResult {
  envVars: Record<string, string>;
  envUpdates: { key: string; value: string | null }[];
  logs: ScriptLogEntry[];
  tests: TestAssertionResult[];
  error?: string;
}

function formatArg(arg: unknown): string {
  if (typeof arg === 'string') return arg;
  if (arg === undefined) return 'undefined';
  if (arg === null) return 'null';
  if (arg instanceof Error) return arg.message;
  try {
    return JSON.stringify(arg);
  } catch {
    return String(arg);
  }
}

function createConsole(phase: 'pre' | 'post', logs: ScriptLogEntry[]) {
  const push = (level: ScriptLogEntry['level'], args: unknown[]) => {
    logs.push({ phase, level, message: args.map(formatArg).join(' ') });
  };
  return {
    log: (...args: unknown[]) => push('log', args),
    info: (...args: unknown[]) => push('info', args),
    warn: (...args: unknown[]) => push('warn', args),
    error: (...args: unknown[]) => push('error', args),
  };
}

function lookupJsonPath(root: unknown, path: string): unknown {
  if (!path) return root;
  const tokens: string[] = [];
  const regex = /[^.[\]]+|\[(\d+|"[^"]*"|'[^']*')\]/g;
  let m: RegExpExecArray | null;
  while ((m = regex.exec(path)) !== null) {
    tokens.push((m[1] ?? m[0]).replace(/^['"]|['"]$/g, ''));
  }
  let cur: unknown = root;
  for (const seg of tokens) {
    if (cur === null || cur === undefined) return undefined;
    if (Array.isArray(cur)) {
      cur = seg === 'length' ? cur.length : cur[Number(seg)];
    } else if (typeof cur === 'object') {
      cur = (cur as Record<string, unknown>)[seg];
    } else {
      return undefined;
    }
  }
  return cur;
}

function createWePostApi(
  envVars: Record<string, string>,
  envUpdates: { key: string; value: string | null }[]
) {
  const runtimeVars: Record<string, unknown> = {};
  return {
    getEnvVar: (key: string): string | undefined => envVars[key],
    setEnvVar: (key: string, value: unknown) => {
      const strVal = value === null || value === undefined ? '' : String(value);
      envVars[key] = strVal;
      envUpdates.push({ key, value: strVal });
    },
    deleteEnvVar: (key: string) => {
      delete envVars[key];
      envUpdates.push({ key, value: null });
    },
    getVar: (key: string): unknown => runtimeVars[key] ?? envVars[key],
    setVar: (key: string, value: unknown) => {
      runtimeVars[key] = value;
    },
    // Built-in standard library (zero external npm packages needed)
    uuid: () => crypto.randomUUID(),
    timestamp: () => Date.now(),
    isoDate: () => new Date().toISOString(),
    md5: (str: string) => md5Hex(String(str)),
    sha256: (str: string) => sha256Hex(String(str)),
    hmacSha256: (secret: string, msg: string) => hmacSha256Hex(String(secret), String(msg)),
    base64Encode: (str: string) => {
      const bytes = new TextEncoder().encode(String(str));
      let bin = '';
      for (const b of bytes) bin += String.fromCharCode(b);
      return btoa(bin);
    },
    base64Decode: (b64: string) => {
      const bin = atob(String(b64));
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return new TextDecoder().decode(bytes);
    },
    jsonPath: (obj: unknown, expr: string) => lookupJsonPath(obj, expr),
    sleep: (ms: number) => new Promise((r) => setTimeout(r, Math.min(Math.max(0, ms), 15000))),
  };
}

function createExpect(actual: unknown) {
  const buildMatchers = (negated: boolean) => {
    const check = (cond: boolean, msg: string) => {
      const ok = negated ? !cond : cond;
      if (!ok) throw new Error(negated ? `Expected NOT: ${msg}` : msg);
    };
    return {
      toBe: (expected: unknown) =>
        check(
          Object.is(actual, expected),
          `Expected ${formatArg(actual)} to be ${formatArg(expected)}`
        ),
      toEqual: (expected: unknown) =>
        check(
          JSON.stringify(actual) === JSON.stringify(expected),
          `Expected ${formatArg(actual)} to equal ${formatArg(expected)}`
        ),
      toContain: (item: unknown) => {
        const has =
          typeof actual === 'string'
            ? actual.includes(String(item))
            : Array.isArray(actual)
            ? actual.includes(item)
            : false;
        check(has, `Expected ${formatArg(actual)} to contain ${formatArg(item)}`);
      },
      toBeTruthy: () => check(Boolean(actual), `Expected ${formatArg(actual)} to be truthy`),
      toBeFalsy: () => check(!actual, `Expected ${formatArg(actual)} to be falsy`),
      toBeDefined: () =>
        check(actual !== undefined && actual !== null, `Expected value to be defined`),
      toBeGreaterThan: (n: number) =>
        check(Number(actual) > n, `Expected ${formatArg(actual)} to be greater than ${n}`),
      toBeLessThan: (n: number) =>
        check(Number(actual) < n, `Expected ${formatArg(actual)} to be less than ${n}`),
    };
  };

  return {
    ...buildMatchers(false),
    not: buildMatchers(true),
  };
}

export async function runPreRequestScript(input: PreScriptInput): Promise<PreScriptResult> {
  const envVars = { ...input.envVars };
  const envUpdates: { key: string; value: string | null }[] = [];
  const logs: ScriptLogEntry[] = [];

  let url = input.url;
  const headers: Record<string, string> = { ...input.headers };
  let body = input.body;

  if (!input.script.trim()) {
    return { url, headers, body, envVars, envUpdates, logs };
  }

  const reqApi = {
    getMethod: () => input.method,
    getUrl: () => url,
    setUrl: (nextUrl: string) => {
      url = String(nextUrl);
    },
    getHeaders: () => ({ ...headers }),
    getHeader: (name: string) => {
      const found = Object.keys(headers).find((k) => k.toLowerCase() === name.toLowerCase());
      return found ? headers[found] : undefined;
    },
    setHeader: (name: string, value: unknown) => {
      const existing = Object.keys(headers).find((k) => k.toLowerCase() === name.toLowerCase());
      if (existing && existing !== name) delete headers[existing];
      headers[name] = String(value);
    },
    deleteHeader: (name: string) => {
      const existing = Object.keys(headers).find((k) => k.toLowerCase() === name.toLowerCase());
      if (existing) delete headers[existing];
    },
    getBody: () => body,
    setBody: (nextBody: unknown) => {
      body =
        nextBody === null || nextBody === undefined
          ? null
          : typeof nextBody === 'string'
          ? nextBody
          : JSON.stringify(nextBody, null, 2);
    },
  };

  const wepostApi = createWePostApi(envVars, envUpdates);
  const customConsole = createConsole('pre', logs);

  try {
    const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor as new (
      ...args: string[]
    ) => (...vals: unknown[]) => Promise<void>;
    const fn = new AsyncFunction('wepost', 'bru', 'req', 'console', input.script);
    await fn(wepostApi, wepostApi, reqApi, customConsole);
    return { url, headers, body, envVars, envUpdates, logs };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logs.push({ phase: 'pre', level: 'error', message: `Pre-request error: ${message}` });
    return { url, headers, body, envVars, envUpdates, logs, error: message };
  }
}

export async function runPostResponseScript(input: PostScriptInput): Promise<PostScriptResult> {
  const envVars = { ...input.envVars };
  const envUpdates: { key: string; value: string | null }[] = [];
  const logs: ScriptLogEntry[] = [];
  const tests: TestAssertionResult[] = [];

  if (!input.script.trim()) {
    return { envVars, envUpdates, logs, tests };
  }

  let parsedJsonCache: unknown = undefined;
  let parsedJsonAttempted = false;
  const parseJson = () => {
    if (!parsedJsonAttempted) {
      parsedJsonAttempted = true;
      try {
        parsedJsonCache = JSON.parse(input.response.body);
      } catch {
        parsedJsonCache = null;
      }
    }
    return parsedJsonCache;
  };

  const headersObj: Record<string, string> = {};
  for (const [k, v] of input.response.headers) {
    headersObj[k.toLowerCase()] = v;
  }

  const resApi = {
    status: input.response.status,
    statusText: input.response.status_text,
    durationMs: input.response.duration_ms,
    sizeBytes: input.response.size_bytes,
    headers: headersObj,
    body: input.response.body,
    getStatus: () => input.response.status,
    getBody: () => parseJson() ?? input.response.body,
    getHeader: (name: string) => headersObj[name.toLowerCase()],
    json: parseJson,
  };

  const reqApi = {
    getMethod: () => input.method,
    getUrl: () => input.url,
    getHeaders: () => ({ ...input.headers }),
    getBody: () => input.body,
  };

  const testFn = (name: string, fn: () => void) => {
    try {
      fn();
      tests.push({ name, passed: true });
    } catch (err) {
      tests.push({
        name,
        passed: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  };

  const wepostApi = createWePostApi(envVars, envUpdates);
  const customConsole = createConsole('post', logs);

  try {
    const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor as new (
      ...args: string[]
    ) => (...vals: unknown[]) => Promise<void>;
    const fn = new AsyncFunction(
      'wepost',
      'bru',
      'req',
      'res',
      'test',
      'expect',
      'console',
      input.script
    );
    await fn(wepostApi, wepostApi, reqApi, resApi, testFn, createExpect, customConsole);
    return { envVars, envUpdates, logs, tests };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logs.push({ phase: 'post', level: 'error', message: `Post-response error: ${message}` });
    return { envVars, envUpdates, logs, tests, error: message };
  }
}
