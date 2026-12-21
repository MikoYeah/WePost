import type {
  AssertionOperator,
  AssertionRule,
  AuthConfig,
  BodyType,
  KVItem,
  Method,
  MultipartField,
  TreeNode,
} from '../types';
import { importWsdlSpec } from './wsdl';

export interface ImportedCollectionResult {
  format: 'postman' | 'openapi' | 'bruno' | 'wsdl';
  collectionName: string;
  nodes: TreeNode[];
  requestCount: number;
  baseUrlVar?: string;
}

const VALID_METHODS = new Set<Method>(['GET', 'POST', 'PUT', 'DELETE', 'PATCH', 'WS', 'GRPC']);

function normalizeMethod(raw?: string): Method {
  const upper = (raw || 'GET').toUpperCase();
  if (VALID_METHODS.has(upper as Method)) return upper as Method;
  return 'GET';
}

function makeId(prefix: string): string {
  return `${prefix}_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
}

// ---------------------------------------------------------------------------
// Postman Collection v2.0 / v2.1 Importer
// ---------------------------------------------------------------------------

interface PostmanKV {
  key?: string;
  value?: string;
  description?: string | { content?: string };
  disabled?: boolean;
}

interface PostmanAuthEntry {
  key?: string;
  value?: string;
}

interface PostmanItem {
  name?: string;
  item?: PostmanItem[];
  request?: {
    method?: string;
    header?: PostmanKV[];
    url?:
      | string
      | {
          raw?: string;
          query?: PostmanKV[];
        };
    body?: {
      mode?: string;
      raw?: string;
      urlencoded?: PostmanKV[];
      formdata?: (PostmanKV & { type?: string; src?: string })[];
      graphql?: { query?: string; variables?: string };
      options?: { raw?: { language?: string } };
    };
    auth?: {
      type?: string;
      bearer?: PostmanAuthEntry[];
      basic?: PostmanAuthEntry[];
      digest?: PostmanAuthEntry[];
      apikey?: PostmanAuthEntry[];
    };
    description?: string | { content?: string };
  };
}

function extractDescription(desc?: string | { content?: string }): string {
  if (!desc) return '';
  if (typeof desc === 'string') return desc;
  return desc.content || '';
}

function parsePostmanAuth(
  auth?: NonNullable<PostmanItem['request']>['auth']
): AuthConfig | undefined {
  if (!auth?.type || auth.type === 'noauth') return { type: 'none' };
  const findVal = (arr: PostmanAuthEntry[] | undefined, key: string) =>
    arr?.find((e) => e.key === key)?.value || '';

  if (auth.type === 'bearer') {
    return { type: 'bearer', token: findVal(auth.bearer, 'token') };
  }
  if (auth.type === 'basic') {
    return {
      type: 'basic',
      username: findVal(auth.basic, 'username'),
      password: findVal(auth.basic, 'password'),
    };
  }
  if (auth.type === 'digest') {
    return {
      type: 'digest',
      username: findVal(auth.digest, 'username'),
      password: findVal(auth.digest, 'password'),
    };
  }
  if (auth.type === 'apikey') {
    const loc = findVal(auth.apikey, 'in') === 'query' ? 'query' : 'header';
    return {
      type: 'apikey',
      apiKeyName: findVal(auth.apikey, 'key') || 'X-API-Key',
      apiKeyValue: findVal(auth.apikey, 'value'),
      apiKeyIn: loc,
    };
  }
  return { type: 'none' };
}

function importPostmanCollection(doc: {
  info?: { name?: string };
  item?: PostmanItem[];
}): ImportedCollectionResult {
  const collectionName = doc.info?.name?.trim() || 'Imported Collection';
  const collectionId = makeId('c');
  const nodes: TreeNode[] = [
    { id: collectionId, name: collectionName, type: 'collection', parentId: null },
  ];
  let requestCount = 0;

  const walk = (items: PostmanItem[], parentId: string) => {
    for (const entry of items) {
      if (Array.isArray(entry.item)) {
        const folderId = makeId('f');
        nodes.push({
          id: folderId,
          name: entry.name?.trim() || 'Folder',
          type: 'folder',
          parentId,
        });
        walk(entry.item, folderId);
        continue;
      }

      if (!entry.request) continue;
      const req = entry.request;
      const rawUrl = typeof req.url === 'string' ? req.url : req.url?.raw || '';
      const params: KVItem[] =
        typeof req.url === 'object' && Array.isArray(req.url?.query)
          ? req.url.query
              .filter((q) => q.key)
              .map((q) => ({
                id: makeId('p'),
                key: q.key || '',
                value: q.value || '',
                description: extractDescription(q.description),
                enabled: !q.disabled,
              }))
          : [];

      const headers: KVItem[] = Array.isArray(req.header)
        ? req.header
            .filter((h) => h.key)
            .map((h) => ({
              id: makeId('h'),
              key: h.key || '',
              value: h.value || '',
              description: extractDescription(h.description),
              enabled: !h.disabled,
            }))
        : [];

      let bodyType: BodyType = 'none';
      let body = '';
      let formParams: KVItem[] = [];
      let multipartFields: MultipartField[] | undefined;
      let graphqlQuery: string | undefined;
      let graphqlVariables: string | undefined;

      if (req.body?.mode === 'raw' && req.body.raw) {
        body = req.body.raw;
        const lang = req.body.options?.raw?.language?.toLowerCase();
        const trimmed = body.trim();
        bodyType =
          lang === 'json' || trimmed.startsWith('{') || trimmed.startsWith('[') ? 'json' : 'text';
      } else if (req.body?.mode === 'graphql' && req.body.graphql) {
        bodyType = 'graphql';
        graphqlQuery = req.body.graphql.query || '';
        graphqlVariables = req.body.graphql.variables || '{}';
      } else if (req.body?.mode === 'formdata' && Array.isArray(req.body.formdata)) {
        bodyType = 'multipart';
        multipartFields = req.body.formdata
          .filter((f) => f.key)
          .map((f) => ({
            id: makeId('mp'),
            key: f.key || '',
            value: f.type === 'file' ? f.src || f.value || '' : f.value || '',
            description: extractDescription(f.description),
            kind: f.type === 'file' ? 'file' : 'text',
            enabled: !f.disabled,
          }));
      } else if (req.body?.mode === 'urlencoded' && Array.isArray(req.body.urlencoded)) {
        bodyType = 'form';
        formParams = req.body.urlencoded
          .filter((f) => f.key)
          .map((f) => ({
            id: makeId('fp'),
            key: f.key || '',
            value: f.value || '',
            description: extractDescription(f.description),
            enabled: !f.disabled,
          }));
      }

      nodes.push({
        id: makeId('r'),
        name: entry.name?.trim() || rawUrl || 'Request',
        type: 'request',
        parentId,
        method: normalizeMethod(req.method),
        url: rawUrl,
        params,
        headers,
        bodyType,
        body,
        graphqlQuery,
        graphqlVariables,
        formParams,
        multipartFields,
        auth: parsePostmanAuth(req.auth),
        docs: extractDescription(req.description),
      });
      requestCount += 1;
    }
  };

  if (Array.isArray(doc.item)) {
    walk(doc.item, collectionId);
  }

  return { format: 'postman', collectionName, nodes, requestCount };
}

// ---------------------------------------------------------------------------
// OpenAPI 3.x / Swagger 2.0 JSON Importer
// ---------------------------------------------------------------------------

function resolveJsonRef(
  ref: string,
  rootDoc: Record<string, unknown>
): Record<string, unknown> | undefined {
  if (!ref.startsWith('#/')) return undefined;
  const parts = ref
    .slice(2)
    .split('/')
    .map((p) => p.replace(/~1/g, '/').replace(/~0/g, '~'));
  let cur: unknown = rootDoc;
  for (const part of parts) {
    if (!cur || typeof cur !== 'object') return undefined;
    cur = (cur as Record<string, unknown>)[part];
  }
  return cur && typeof cur === 'object' ? (cur as Record<string, unknown>) : undefined;
}

function buildExampleFromSchema(
  schema: Record<string, unknown> | undefined,
  rootDoc: Record<string, unknown>,
  depth = 0
): unknown {
  if (!schema || depth > 5) return {};
  if (typeof schema.$ref === 'string') {
    const target = resolveJsonRef(schema.$ref, rootDoc);
    return buildExampleFromSchema(target, rootDoc, depth + 1);
  }
  if (Array.isArray(schema.allOf)) {
    const merged: Record<string, unknown> = {};
    for (const sub of schema.allOf) {
      const part = buildExampleFromSchema(sub as Record<string, unknown>, rootDoc, depth + 1);
      if (part && typeof part === 'object' && !Array.isArray(part)) {
        Object.assign(merged, part);
      }
    }
    return merged;
  }
  if ('example' in schema) return schema.example;
  if (schema.type === 'string') return typeof schema.default === 'string' ? schema.default : '';
  if (schema.type === 'number' || schema.type === 'integer') {
    return typeof schema.default === 'number' ? schema.default : 0;
  }
  if (schema.type === 'boolean') return typeof schema.default === 'boolean' ? schema.default : false;
  if (schema.type === 'array') {
    const items = schema.items as Record<string, unknown> | undefined;
    return [buildExampleFromSchema(items, rootDoc, depth + 1)];
  }
  if (schema.properties && typeof schema.properties === 'object') {
    const obj: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(schema.properties as Record<string, unknown>)) {
      obj[k] = buildExampleFromSchema(v as Record<string, unknown>, rootDoc, depth + 1);
    }
    return obj;
  }
  return {};
}

function extractOpenApiDefaultAuth(doc: Record<string, unknown>): AuthConfig | undefined {
  const components = doc.components as Record<string, unknown> | undefined;
  const schemes = (components?.securitySchemes || doc.securityDefinitions) as
    | Record<string, Record<string, unknown>>
    | undefined;
  if (!schemes || typeof schemes !== 'object') return undefined;

  for (const scheme of Object.values(schemes)) {
    if (!scheme || typeof scheme !== 'object') continue;
    const type = String(scheme.type || '').toLowerCase();
    const httpScheme = String(scheme.scheme || '').toLowerCase();
    if (type === 'http' && httpScheme === 'bearer') {
      return { type: 'bearer', token: '{{token}}' };
    }
    if ((type === 'http' && httpScheme === 'basic') || type === 'basic') {
      return { type: 'basic', username: '{{username}}', password: '{{password}}' };
    }
    if (type === 'apikey') {
      return {
        type: 'apikey',
        apiKeyName: typeof scheme.name === 'string' ? scheme.name : 'X-API-Key',
        apiKeyValue: '{{apiKey}}',
        apiKeyIn: scheme.in === 'query' ? 'query' : 'header',
      };
    }
  }
  return undefined;
}

function importOpenApiSpec(doc: Record<string, unknown>): ImportedCollectionResult {
  const info = (doc.info || {}) as { title?: string; description?: string };
  const collectionName = info.title?.trim() || 'OpenAPI Service';
  const collectionId = makeId('c');
  const defaultAuth = extractOpenApiDefaultAuth(doc);
  const nodes: TreeNode[] = [
    {
      id: collectionId,
      name: collectionName,
      type: 'collection',
      parentId: null,
      auth: defaultAuth,
      docs: info.description,
    },
  ];

  // Determine base URL
  let baseUrlVar: string | undefined;
  const servers = doc.servers as { url?: string }[] | undefined;
  if (Array.isArray(servers) && servers[0]?.url) {
    baseUrlVar = servers[0].url.replace(/\/$/, '');
  } else if (typeof doc.host === 'string' && doc.host) {
    const schemes = doc.schemes as string[] | undefined;
    const scheme = schemes?.[0] || 'https';
    const basePath = typeof doc.basePath === 'string' ? doc.basePath : '';
    baseUrlVar = `${scheme}://${doc.host}${basePath}`.replace(/\/$/, '');
  }

  const tagFolders = new Map<string, string>();
  const ensureTagFolder = (tag?: string): string => {
    const clean = tag?.trim();
    if (!clean) return collectionId;
    const existing = tagFolders.get(clean);
    if (existing) return existing;
    const folderId = makeId('f');
    nodes.push({ id: folderId, name: clean, type: 'folder', parentId: collectionId });
    tagFolders.set(clean, folderId);
    return folderId;
  };

  const paths = (doc.paths || {}) as Record<string, Record<string, unknown>>;
  const httpVerbs = ['get', 'post', 'put', 'delete', 'patch'];
  let requestCount = 0;

  for (const [pathKey, pathItem] of Object.entries(paths)) {
    if (!pathItem || typeof pathItem !== 'object') continue;
    for (const verb of httpVerbs) {
      const op = pathItem[verb] as Record<string, unknown> | undefined;
      if (!op || typeof op !== 'object') continue;

      const tags = op.tags as string[] | undefined;
      const parentId = ensureTagFolder(tags?.[0]);
      const summary = typeof op.summary === 'string' ? op.summary.trim() : '';
      const opDesc = typeof op.description === 'string' ? op.description.trim() : '';
      const name = summary || `${verb.toUpperCase()} ${pathKey}`;

      const rawParams = [
        ...((pathItem.parameters as Record<string, unknown>[] | undefined) || []),
        ...((op.parameters as Record<string, unknown>[] | undefined) || []),
      ];

      const params: KVItem[] = [];
      const headers: KVItem[] = [];

      for (const p of rawParams) {
        const pIn = String(p.in || '').toLowerCase();
        const pName = String(p.name || '').trim();
        if (!pName) continue;
        const pDesc = typeof p.description === 'string' ? p.description : '';
        const pExample = p.example !== undefined ? String(p.example) : '';
        if (pIn === 'query') {
          params.push({
            id: makeId('p'),
            key: pName,
            value: pExample,
            description: pDesc,
            enabled: Boolean(p.required),
          });
        } else if (pIn === 'header') {
          headers.push({
            id: makeId('h'),
            key: pName,
            value: pExample,
            description: pDesc,
            enabled: true,
          });
        }
      }

      let bodyType: BodyType = 'none';
      let body = '';
      const requestBody = op.requestBody as
        | { content?: Record<string, { schema?: Record<string, unknown>; example?: unknown }> }
        | undefined;
      const jsonContent = requestBody?.content?.['application/json'];
      if (jsonContent) {
        bodyType = 'json';
        const sample =
          jsonContent.example !== undefined
            ? jsonContent.example
            : buildExampleFromSchema(jsonContent.schema, doc);
        body = JSON.stringify(sample, null, 2);
        if (!headers.some((h) => h.key.toLowerCase() === 'content-type')) {
          headers.push({
            id: makeId('h'),
            key: 'Content-Type',
            value: 'application/json',
            enabled: true,
          });
        }
      }

      const docs = [summary ? `# ${summary}` : '', opDesc].filter(Boolean).join('\n\n');
      const urlPrefix = baseUrlVar ? '{{baseUrl}}' : '';

      nodes.push({
        id: makeId('r'),
        name,
        type: 'request',
        parentId,
        method: normalizeMethod(verb),
        url: `${urlPrefix}${pathKey}`,
        params,
        headers,
        bodyType,
        body,
        formParams: [],
        auth: defaultAuth ? { type: 'inherit' } : { type: 'none' },
        docs,
      });
      requestCount += 1;
    }
  }

  return { format: 'openapi', collectionName, nodes, requestCount, baseUrlVar };
}

// ---------------------------------------------------------------------------
// Single Bruno (.bru) File Importer (browser/file-picker fallback)
// ---------------------------------------------------------------------------

function parseSingleBruBlocks(src: string): { name: string; content: string }[] {
  const lines = src.replace(/\r\n/g, '\n').split('\n');
  const out: { name: string; content: string }[] = [];
  let i = 0;

  while (i < lines.length) {
    const trimmed = lines[i].trim();
    if (!trimmed || trimmed.startsWith('#') || trimmed.startsWith('//')) {
      i += 1;
      continue;
    }
    if (trimmed.endsWith('{')) {
      const name = trimmed.slice(0, -1).trim();
      const rawBlock =
        name.startsWith('body:') ||
        name.startsWith('script:') ||
        name === 'tests' ||
        name === 'docs';
      i += 1;
      const bodyLines: string[] = [];
      let depth = 1;
      while (i < lines.length) {
        const line = lines[i];
        if (rawBlock) {
          if (line === '}') {
            i += 1;
            break;
          }
          bodyLines.push(line);
        } else {
          if (line.trim() === '}' && depth === 1) {
            i += 1;
            break;
          }
          for (const ch of line) {
            if (ch === '{') depth += 1;
            else if (ch === '}') depth -= 1;
          }
          if (depth <= 0) {
            i += 1;
            break;
          }
          bodyLines.push(line);
        }
        i += 1;
      }
      const nonEmpty = bodyLines.filter((l) => l.trim().length > 0);
      const minIndent = nonEmpty.reduce((min, l) => {
        const ind = l.length - l.trimStart().length;
        return Math.min(min, ind);
      }, Infinity);
      const cut = Number.isFinite(minIndent) ? minIndent : 0;
      const content = bodyLines.map((l) => (l.length >= cut ? l.slice(cut) : l.trimStart())).join('\n').trimEnd();
      out.push({ name, content });
    } else {
      i += 1;
    }
  }
  return out;
}

function parseBruKvLines(body: string): { key: string; value: string; enabled: boolean }[] {
  const items: { key: string; value: string; enabled: boolean }[] = [];
  for (const line of body.split('\n')) {
    const t = line.trim();
    if (!t || t.startsWith('#') || t.startsWith('//')) continue;
    const colon = t.indexOf(':');
    if (colon <= 0) continue;
    let key = t.slice(0, colon).trim();
    const value = t.slice(colon + 1).trim();
    let enabled = true;
    if (key.startsWith('~')) {
      enabled = false;
      key = key.slice(1).trim();
    }
    if (key) items.push({ key, value, enabled });
  }
  return items;
}

export function parseSingleBruFile(rawText: string, fileName?: string): ImportedCollectionResult | null {
  const blocks = parseSingleBruBlocks(rawText);
  if (blocks.length === 0) return null;

  let reqName = fileName?.replace(/\.bru$/i, '').trim() || 'Bruno Request';
  let method: Method = 'GET';
  let url = '';
  let foundMethod = false;
  let bodyType: BodyType = 'none';
  let body = '';
  let graphqlQuery: string | undefined;
  let graphqlVariables: string | undefined;
  const headers: KVItem[] = [];
  const params: KVItem[] = [];
  const formParams: KVItem[] = [];
  const assertions: AssertionRule[] = [];
  let auth: AuthConfig = { type: 'none' };
  let docs = '';

  const validOps = new Set<AssertionOperator>([
    'eq', 'neq', 'gt', 'gte', 'lt', 'lte', 'contains', 'notContains',
    'matches', 'isDefined', 'isUndefined', 'isNumber', 'isString', 'isBoolean', 'isArray',
  ]);

  for (const b of blocks) {
    if (b.name === 'meta') {
      const m = Object.fromEntries(parseBruKvLines(b.content).map((i) => [i.key, i.value]));
      if (m.name) reqName = m.name;
      if (m.type === 'graphql') bodyType = 'graphql';
    } else if (['get', 'post', 'put', 'delete', 'patch', 'ws', 'grpc'].includes(b.name)) {
      foundMethod = true;
      method = normalizeMethod(b.name);
      const m = Object.fromEntries(parseBruKvLines(b.content).map((i) => [i.key, i.value]));
      if (m.url) url = m.url;
    } else if (b.name === 'params:query' || b.name === 'query') {
      for (const kv of parseBruKvLines(b.content)) {
        params.push({ id: makeId('p'), key: kv.key, value: kv.value, enabled: kv.enabled });
      }
    } else if (b.name === 'headers') {
      for (const kv of parseBruKvLines(b.content)) {
        headers.push({ id: makeId('h'), key: kv.key, value: kv.value, enabled: kv.enabled });
      }
    } else if (b.name === 'body:json') {
      bodyType = 'json';
      body = b.content;
    } else if (b.name === 'body:text' || b.name === 'body:xml') {
      bodyType = 'text';
      body = b.content;
    } else if (b.name === 'body:graphql') {
      bodyType = 'graphql';
      graphqlQuery = b.content;
    } else if (b.name === 'body:graphql:vars') {
      graphqlVariables = b.content;
    } else if (b.name === 'body:form-urlencoded') {
      bodyType = 'form';
      for (const kv of parseBruKvLines(b.content)) {
        formParams.push({ id: makeId('fp'), key: kv.key, value: kv.value, enabled: kv.enabled });
      }
    } else if (b.name === 'auth:bearer') {
      const m = Object.fromEntries(parseBruKvLines(b.content).map((i) => [i.key, i.value]));
      auth = { type: 'bearer', token: m.token || '' };
    } else if (b.name === 'auth:basic') {
      const m = Object.fromEntries(parseBruKvLines(b.content).map((i) => [i.key, i.value]));
      auth = { type: 'basic', username: m.username || '', password: m.password || '' };
    } else if (b.name === 'auth:apikey') {
      const m = Object.fromEntries(parseBruKvLines(b.content).map((i) => [i.key, i.value]));
      auth = {
        type: 'apikey',
        apiKeyName: m.key || 'X-API-Key',
        apiKeyValue: m.value || '',
        apiKeyIn: m.placement === 'queryparams' ? 'query' : 'header',
      };
    } else if (b.name === 'assert') {
      for (const kv of parseBruKvLines(b.content)) {
        const sp = kv.value.indexOf(' ');
        const first = (sp === -1 ? kv.value : kv.value.slice(0, sp)).trim() as AssertionOperator;
        const rest = sp === -1 ? '' : kv.value.slice(sp + 1).trim();
        const op: AssertionOperator = validOps.has(first) ? first : 'eq';
        assertions.push({
          id: makeId('as'),
          expression: kv.key,
          operator: op,
          expected: validOps.has(first) ? rest : kv.value,
          enabled: kv.enabled,
        });
      }
    } else if (b.name === 'docs') {
      docs = b.content.trim();
    }
  }

  if (!foundMethod && !url) return null;

  const colId = makeId('c');
  return {
    format: 'bruno',
    collectionName: reqName,
    requestCount: 1,
    nodes: [
      { id: colId, name: 'Bruno Import', type: 'collection', parentId: null },
      {
        id: makeId('r'),
        name: reqName,
        type: 'request',
        parentId: colId,
        method,
        url,
        params,
        headers,
        bodyType,
        body,
        graphqlQuery,
        graphqlVariables,
        formParams,
        auth,
        assertions: assertions.length > 0 ? assertions : undefined,
        docs: docs || undefined,
      },
    ],
  };
}

export function parseExternalCollectionJson(
  rawText: string,
  fileName?: string
): ImportedCollectionResult | null {
  try {
    const parsed = JSON.parse(rawText) as Record<string, unknown>;
    if (parsed && typeof parsed === 'object') {
      // Postman Collection v2.0 / v2.1
      const info = parsed.info as Record<string, unknown> | undefined;
      if (
        Array.isArray(parsed.item) &&
        info &&
        (typeof info._postman_id === 'string' ||
          (typeof info.schema === 'string' && info.schema.includes('getpostman.com')) ||
          typeof info.name === 'string')
      ) {
        return importPostmanCollection(parsed as { info?: { name?: string }; item?: PostmanItem[] });
      }

      // OpenAPI 3.x or Swagger 2.0
      if (
        (typeof parsed.openapi === 'string' || typeof parsed.swagger === 'string') &&
        parsed.paths &&
        typeof parsed.paths === 'object'
      ) {
        return importOpenApiSpec(parsed);
      }
    }
  } catch {
    // Not JSON — try WSDL XML or Bruno .bru syntax below
  }

  const wsdlResult = importWsdlSpec(rawText, fileName);
  if (wsdlResult) return wsdlResult;

  return parseSingleBruFile(rawText, fileName);
}
