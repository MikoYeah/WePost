import type {
  ApiResponse,
  AssertionOperator,
  AssertionRule,
  EnvConfig,
  TestAssertionResult,
} from '../types';
import { resolveTemplate } from './format';

export const ASSERTION_OPERATORS: { id: AssertionOperator; label: string; needsValue: boolean }[] = [
  { id: 'eq', label: '==', needsValue: true },
  { id: 'neq', label: '!=', needsValue: true },
  { id: 'gt', label: '>', needsValue: true },
  { id: 'gte', label: '>=', needsValue: true },
  { id: 'lt', label: '<', needsValue: true },
  { id: 'lte', label: '<=', needsValue: true },
  { id: 'contains', label: 'contains', needsValue: true },
  { id: 'notContains', label: '!contains', needsValue: true },
  { id: 'matches', label: 'regex', needsValue: true },
  { id: 'isDefined', label: 'isDefined', needsValue: false },
  { id: 'isUndefined', label: 'isUndefined', needsValue: false },
  { id: 'isNumber', label: 'isNumber', needsValue: false },
  { id: 'isString', label: 'isString', needsValue: false },
  { id: 'isBoolean', label: 'isBoolean', needsValue: false },
  { id: 'isArray', label: 'isArray', needsValue: false },
];

export function operatorNeedsValue(op: AssertionOperator): boolean {
  return ASSERTION_OPERATORS.find((o) => o.id === op)?.needsValue ?? true;
}

function getPathValue(root: unknown, path: string): unknown {
  if (!path) return root;
  const tokens: string[] = [];
  const regex = /[^.[\]]+|\[(\d+|"[^"]*"|'[^']*')\]/g;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(path)) !== null) {
    const raw = match[1] !== undefined ? match[1] : match[0];
    tokens.push(raw.replace(/^['"]|['"]$/g, ''));
  }

  let cur: unknown = root;
  for (const seg of tokens) {
    if (cur === null || cur === undefined) return undefined;
    if (Array.isArray(cur)) {
      if (seg === 'length') {
        cur = cur.length;
      } else {
        const idx = Number(seg);
        cur = Number.isInteger(idx) ? cur[idx] : undefined;
      }
    } else if (typeof cur === 'object') {
      cur = (cur as Record<string, unknown>)[seg];
    } else {
      return undefined;
    }
  }
  return cur;
}

function resolveExpression(expr: string, res: ApiResponse, parsedBody: unknown): unknown {
  const clean = expr.trim();
  if (clean === 'res.status' || clean === 'status') return res.status;
  if (clean === 'res.time' || clean === 'res.duration' || clean === 'time') return res.duration_ms;
  if (clean === 'res.size' || clean === 'size') return res.size_bytes;
  if (clean === 'res.body' || clean === 'body') return parsedBody;

  if (clean.startsWith('res.headers.')) {
    const key = clean.slice('res.headers.'.length).toLowerCase();
    const found = res.headers.find(([k]) => k.toLowerCase() === key);
    return found ? found[1] : undefined;
  }

  if (clean.startsWith('res.body.')) {
    return getPathValue(parsedBody, clean.slice('res.body.'.length));
  }
  if (clean.startsWith('res.body[')) {
    return getPathValue(parsedBody, clean.slice('res.body'.length));
  }
  if (clean.startsWith('body.')) {
    return getPathValue(parsedBody, clean.slice('body.'.length));
  }

  // Fallback: evaluate directly against parsed JSON body
  return getPathValue(parsedBody, clean);
}

function parseExpectedValue(raw: string): unknown {
  const trimmed = raw.trim();
  if (trimmed === 'true') return true;
  if (trimmed === 'false') return false;
  if (trimmed === 'null') return null;
  if (trimmed !== '' && !Number.isNaN(Number(trimmed))) return Number(trimmed);
  return trimmed;
}

function formatVal(v: unknown): string {
  if (v === undefined) return 'undefined';
  if (typeof v === 'string') return JSON.stringify(v);
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

export function evaluateAssertions(
  rules: AssertionRule[] | undefined,
  res: ApiResponse,
  env: EnvConfig
): TestAssertionResult[] {
  const activeRules = (rules || []).filter((r) => r.enabled && r.expression.trim().length > 0);
  if (activeRules.length === 0) return [];

  let parsedBody: unknown = res.body;
  try {
    parsedBody = JSON.parse(res.body);
  } catch {
    parsedBody = res.body;
  }

  return activeRules.map((rule) => {
    const expr = rule.expression.trim();
    const expectedRaw = resolveTemplate(rule.expected || '', env);
    const actual = resolveExpression(expr, res, parsedBody);
    const expectedVal = parseExpectedValue(expectedRaw);
    const opLabel = ASSERTION_OPERATORS.find((o) => o.id === rule.operator)?.label || rule.operator;
    const name = operatorNeedsValue(rule.operator)
      ? `${expr} ${opLabel} ${expectedRaw}`
      : `${expr} ${opLabel}`;

    let passed = false;
    try {
      switch (rule.operator) {
        case 'eq':
          passed = actual === expectedVal || String(actual) === expectedRaw.trim();
          break;
        case 'neq':
          passed = actual !== expectedVal && String(actual) !== expectedRaw.trim();
          break;
        case 'gt':
          passed = Number(actual) > Number(expectedRaw);
          break;
        case 'gte':
          passed = Number(actual) >= Number(expectedRaw);
          break;
        case 'lt':
          passed = Number(actual) < Number(expectedRaw);
          break;
        case 'lte':
          passed = Number(actual) <= Number(expectedRaw);
          break;
        case 'contains':
          passed = Array.isArray(actual)
            ? actual.map(String).includes(expectedRaw.trim())
            : String(actual ?? '').includes(expectedRaw);
          break;
        case 'notContains':
          passed = Array.isArray(actual)
            ? !actual.map(String).includes(expectedRaw.trim())
            : !String(actual ?? '').includes(expectedRaw);
          break;
        case 'matches':
          passed = new RegExp(expectedRaw).test(String(actual ?? ''));
          break;
        case 'isDefined':
          passed = actual !== undefined && actual !== null;
          break;
        case 'isUndefined':
          passed = actual === undefined || actual === null;
          break;
        case 'isNumber':
          passed = typeof actual === 'number' && !Number.isNaN(actual);
          break;
        case 'isString':
          passed = typeof actual === 'string';
          break;
        case 'isBoolean':
          passed = typeof actual === 'boolean';
          break;
        case 'isArray':
          passed = Array.isArray(actual);
          break;
      }
    } catch (err) {
      return { name, passed: false, error: String(err) };
    }

    return passed
      ? { name, passed: true }
      : {
          name,
          passed: false,
          error: operatorNeedsValue(rule.operator)
            ? `Actual ${formatVal(actual)} did not satisfy ${opLabel} ${formatVal(expectedVal)}`
            : `Actual ${formatVal(actual)} did not satisfy ${opLabel}`,
        };
  });
}
