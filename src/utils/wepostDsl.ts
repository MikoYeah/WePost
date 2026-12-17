import type { AssertionOperator, AssertionRule, AuthConfig, BodyType, KVItem, Method, TreeNode } from '../types';
import { getEffectiveBodyType } from './format';

export function serializeWePostDsl(node: TreeNode): string {
  if (node.type !== 'request') return '';
  const sections: string[] = [];

  sections.push(`meta {\n  id: ${node.id}\n  name: ${node.name}\n  type: http\n}`);
  sections.push(`${(node.method || 'GET').toLowerCase()} {\n  url: ${node.url || ''}\n}`);

  const params = (node.params || [])
    .filter((p) => p.key.trim() || p.value.trim())
    .map((p) => `  ${p.enabled ? '' : '~'}${p.key}: ${p.value}`);
  if (params.length > 0) {
    sections.push(`params {\n${params.join('\n')}\n}`);
  }

  const headers = (node.headers || [])
    .filter((h) => h.key.trim() || h.value.trim())
    .map((h) => `  ${h.enabled ? '' : '~'}${h.key}: ${h.value}`);
  if (headers.length > 0) {
    sections.push(`headers {\n${headers.join('\n')}\n}`);
  }

  if (node.auth && node.auth.type !== 'none') {
    if (node.auth.type === 'bearer') {
      sections.push(`auth:bearer {\n  token: ${node.auth.token || ''}\n}`);
    } else if (node.auth.type === 'basic') {
      sections.push(
        `auth:basic {\n  username: ${node.auth.username || ''}\n  password: ${node.auth.password || ''}\n}`
      );
    } else if (node.auth.type === 'apikey') {
      sections.push(
        `auth:apikey {\n  key: ${node.auth.apiKeyName || 'X-API-Key'}\n  value: ${node.auth.apiKeyValue || ''}\n  in: ${node.auth.apiKeyIn || 'header'}\n}`
      );
    }
  }

  const bodyType = getEffectiveBodyType(node);
  if (bodyType === 'graphql') {
    if (node.graphqlQuery && node.graphqlQuery.trim().length > 0) {
      const indented = node.graphqlQuery
        .split('\n')
        .map((line) => `  ${line}`)
        .join('\n');
      sections.push(`body:graphql {\n${indented}\n}`);
    }
    if (node.graphqlVariables && node.graphqlVariables.trim().length > 0) {
      const indented = node.graphqlVariables
        .split('\n')
        .map((line) => `  ${line}`)
        .join('\n');
      sections.push(`body:graphql:vars {\n${indented}\n}`);
    }
  } else if (bodyType === 'form') {
    const formLines = (node.formParams || [])
      .filter((p) => p.key.trim() || p.value.trim())
      .map((p) => `  ${p.enabled ? '' : '~'}${p.key}: ${p.value}`);
    if (formLines.length > 0) {
      sections.push(`body:form-urlencoded {\n${formLines.join('\n')}\n}`);
    }
  } else if (bodyType !== 'none' && node.body && node.body.length > 0) {
    const block = bodyType === 'text' ? 'body:text' : 'body:json';
    const indented = node.body
      .split('\n')
      .map((line) => `  ${line}`)
      .join('\n');
    sections.push(`${block} {\n${indented}\n}`);
  }

  if (node.assertions && node.assertions.length > 0) {
    const assertLines = node.assertions
      .filter((a) => a.expression.trim().length > 0)
      .map(
        (a) =>
          `  ${a.enabled ? '' : '~'}${a.expression.trim()}: ${a.operator}${
            a.expected ? ` ${a.expected}` : ''
          }`
      );
    if (assertLines.length > 0) {
      sections.push(`assert {\n${assertLines.join('\n')}\n}`);
    }
  }

  if (node.preScript && node.preScript.trim().length > 0) {
    const indented = node.preScript
      .split('\n')
      .map((line) => `  ${line}`)
      .join('\n');
    sections.push(`script:pre-request {\n${indented}\n}`);
  }

  if (node.postScript && node.postScript.trim().length > 0) {
    const indented = node.postScript
      .split('\n')
      .map((line) => `  ${line}`)
      .join('\n');
    sections.push(`script:post-response {\n${indented}\n}`);
  }

  if (node.docs && node.docs.trim().length > 0) {
    const indented = node.docs
      .split('\n')
      .map((line) => `  ${line}`)
      .join('\n');
    sections.push(`docs {\n${indented}\n}`);
  }

  return `${sections.join('\n\n')}\n`;
}

export function parseWePostDsl(dsl: string, existing: TreeNode): Partial<TreeNode> {
  let name = existing.name;
  let method: Method = existing.method || 'GET';
  let url = '';
  const params: KVItem[] = [];
  const headers: KVItem[] = [];
  const formParams: KVItem[] = [];
  let body = '';
  let bodyType: BodyType = 'none';
  let graphqlQuery = '';
  let graphqlVariables = '';
  let auth: AuthConfig = { type: 'none' };
  const assertions: AssertionRule[] = [];
  let preScript = '';
  let postScript = '';
  let docs = '';

  let currentBlock: string | null = null;
  let blockLines: string[] = [];

  const parseKv = (lines: string[], target: KVItem[], prefix: string) => {
    lines.forEach((raw, i) => {
      const trimmed = raw.trim();
      if (!trimmed) return;
      const enabled = !trimmed.startsWith('~');
      const rest = enabled ? trimmed : trimmed.slice(1);
      const idx = rest.indexOf(':');
      if (idx === -1) return;
      target.push({
        id: `${prefix}_${Date.now()}_${i}`,
        key: rest.slice(0, idx).trim(),
        value: rest.slice(idx + 1).trim(),
        enabled,
      });
    });
  };

  const flush = (block: string, lines: string[]) => {
    if (block === 'meta') {
      for (const line of lines) {
        const idx = line.indexOf(':');
        if (idx === -1) continue;
        const k = line.slice(0, idx).trim();
        const v = line.slice(idx + 1).trim();
        if (k === 'name' && v) name = v;
      }
    } else if (['get', 'post', 'put', 'delete', 'patch'].includes(block)) {
      method = block.toUpperCase() as Method;
      for (const line of lines) {
        const idx = line.indexOf(':');
        if (idx === -1) continue;
        const k = line.slice(0, idx).trim();
        const v = line.slice(idx + 1).trim();
        if (k === 'url') url = v;
      }
    } else if (block === 'params') {
      parseKv(lines, params, 'p');
    } else if (block === 'headers') {
      parseKv(lines, headers, 'h');
    } else if (block === 'body:form-urlencoded') {
      bodyType = 'form';
      parseKv(lines, formParams, 'f');
    } else if (block === 'body:json' || block === 'body') {
      bodyType = 'json';
      body = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'body:graphql') {
      bodyType = 'graphql';
      graphqlQuery = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'body:graphql:vars') {
      graphqlVariables = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'body:text') {
      bodyType = 'text';
      body = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'auth:bearer') {
      let token = '';
      for (const line of lines) {
        const idx = line.indexOf(':');
        if (idx !== -1 && line.slice(0, idx).trim() === 'token') token = line.slice(idx + 1).trim();
      }
      auth = { type: 'bearer', token };
    } else if (block === 'auth:basic') {
      let username = '';
      let password = '';
      for (const line of lines) {
        const idx = line.indexOf(':');
        if (idx === -1) continue;
        const k = line.slice(0, idx).trim();
        const v = line.slice(idx + 1).trim();
        if (k === 'username') username = v;
        if (k === 'password') password = v;
      }
      auth = { type: 'basic', username, password };
    } else if (block === 'auth:apikey') {
      let apiKeyName = 'X-API-Key';
      let apiKeyValue = '';
      let apiKeyIn: 'header' | 'query' = 'header';
      for (const line of lines) {
        const idx = line.indexOf(':');
        if (idx === -1) continue;
        const k = line.slice(0, idx).trim();
        const v = line.slice(idx + 1).trim();
        if (k === 'key') apiKeyName = v;
        if (k === 'value') apiKeyValue = v;
        if (k === 'in' && (v === 'header' || v === 'query')) apiKeyIn = v;
      }
      auth = { type: 'apikey', apiKeyName, apiKeyValue, apiKeyIn };
    } else if (block === 'assert') {
      lines.forEach((raw, i) => {
        const trimmed = raw.trim();
        if (!trimmed) return;
        const enabled = !trimmed.startsWith('~');
        const rest = enabled ? trimmed : trimmed.slice(1);
        const idx = rest.indexOf(':');
        if (idx === -1) return;
        const expression = rest.slice(0, idx).trim();
        const rhs = rest.slice(idx + 1).trim();
        const sp = rhs.indexOf(' ');
        const operator = (sp === -1 ? rhs : rhs.slice(0, sp).trim()) as AssertionOperator;
        const expected = sp === -1 ? '' : rhs.slice(sp + 1).trim();
        assertions.push({
          id: `as_${Date.now()}_${i}`,
          expression,
          operator,
          expected,
          enabled,
        });
      });
    } else if (block === 'script:pre-request') {
      preScript = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'script:post-response') {
      postScript = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    } else if (block === 'docs') {
      docs = lines.map((l) => (l.startsWith('  ') ? l.slice(2) : l)).join('\n');
    }
  };

  for (const line of dsl.split('\n')) {
    if (currentBlock) {
      if (line === '}') {
        flush(currentBlock, blockLines);
        currentBlock = null;
        blockLines = [];
      } else {
        blockLines.push(line);
      }
    } else {
      const trimmed = line.trim();
      if (trimmed.endsWith('{')) {
        const b = trimmed.slice(0, -1).trim().toLowerCase();
        if (b) {
          currentBlock = b;
          blockLines = [];
        }
      }
    }
  }

  return {
    name,
    method,
    url,
    params,
    headers,
    body,
    bodyType,
    graphqlQuery: graphqlQuery || undefined,
    graphqlVariables: graphqlVariables || undefined,
    formParams,
    auth,
    assertions: assertions.length > 0 ? assertions : undefined,
    preScript,
    postScript,
    docs,
  };
}
